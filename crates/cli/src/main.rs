//! Free-LLM CLI: a thin client over the local IPC socket.
//!
//! All business logic (catalog, credentials, chat orchestration) lives in
//! `free-llm-core`, driven by the IPC server in `free-llm-ipc`. This binary
//! either talks to a running server (desktop app, or `free-llm serve`) or
//! runs that server headlessly itself.
//!
//! Security note: API keys are only accepted on stdin, never as argv, so
//! they never leak into process listings or shell history.

use std::io::Read;

use anyhow::{Result, bail};
use free_llm_ipc::protocol::WireMessage;

fn main() -> Result<()> {
    // Piping output into `head`/`less` should exit quietly, not panic on SIGPIPE.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }

    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("warn"),
    )
    .init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    rt.block_on(run(args))
}

async fn run(args: Vec<String>) -> Result<()> {
    let command = args.first().map(|s| s.as_str()).unwrap_or("help");
    let rest = &args[1..];

    match command {
        "serve" => serve(rest).await,
        "providers" => providers(rest).await,
        "models" => models(rest).await,
        "search" => search(rest).await,
        "chat" => chat(rest).await,
        "config" => config(rest).await,
        "key" => key(rest).await,
        "test" => test(rest).await,
        "version" => {
            println!("free-llm {} (ipc v{})", env!("CARGO_PKG_VERSION"), free_llm_ipc::PROTOCOL_VERSION);
            Ok(())
        }
        "help" | "--help" | "-h" => {
            print_help();
            Ok(())
        }
        other => bail!("unknown command '{other}' (try 'free-llm help')"),
    }
}

fn print_help() {
    println!(
        "free-llm — talk to a running Free-LLM instance

USAGE:
  free-llm <command> [options]

COMMANDS:
  providers [--json]              List catalog providers
  models <provider> [--json]      List models of a provider
  search <query> [--free] [--json] Search models across providers
  chat <provider> <model> [msgs…] Stream a chat (messages from args or stdin;
                                  --system <text> prepends a system message)
  config get [--json]             Show current settings
  config set [--provider <slug>] [--model <id>] [--base-url <url>]
            [--temperature <f>] [--max-tokens <n>]
  key set <provider>              Store an API key (read from stdin)
  key delete <provider>           Remove a stored API key
  key has <provider>              Check whether a provider is usable
  test <provider>                 Probe the provider endpoint
  serve [--socket <path>]         Run the IPC server headlessly
  version                         Print versions

Keys are always read from stdin, never from command-line arguments."
    );
}

/// Parse `--flag value` style options out of an argument list.
fn opts(args: &[String]) -> (Vec<String>, Vec<(String, String)>, bool) {
    let mut positional = Vec::new();
    let mut flags: Vec<(String, String)> = Vec::new();
    let mut json = false;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--json" {
            json = true;
        } else if a == "--free" {
            flags.push(("free".into(), "true".into()));
        } else if let Some(flag) = a.strip_prefix("--") {
            // --flag=value or --flag value
            if let Some((k, v)) = flag.split_once('=') {
                flags.push((k.to_string(), v.to_string()));
            } else if i + 1 < args.len() && !args[i + 1].starts_with("--") {
                flags.push((flag.to_string(), args[i + 1].clone()));
                i += 1;
            } else {
                flags.push((flag.to_string(), String::new()));
            }
        } else {
            positional.push(a.clone());
        }
        i += 1;
    }
    (positional, flags, json)
}

fn flag<'a>(flags: &'a [(String, String)], name: &str) -> Option<&'a str> {
    flags
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

async fn connect() -> Result<free_llm_ipc::Client> {
    match free_llm_ipc::Client::connect().await {
        Ok(c) => Ok(c),
        Err(e) => bail!(
            "cannot reach the Free-LLM server: {e:#}\nStart the desktop app, or run `free-llm serve` in another terminal."
        ),
    }
}

async fn serve(_args: &[String]) -> Result<()> {
    let core = std::sync::Arc::new(free_llm_core::Core::new()?);
    free_llm_ipc::server::serve(core).await
}

async fn providers(args: &[String]) -> Result<()> {
    let (_, _, json) = opts(args);
    let mut client = connect().await?;
    let providers = client.providers().await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&providers)?);
    } else {
        println!("{:<28} {:<14} {:<8} {:<6} MODELS", "SLUG", "FREE TIER", "VERIFIED", "");
        for p in &providers {
            println!(
                "{:<28} {:<14} {:<8} {:<6} {}",
                p["slug"].as_str().unwrap_or("?"),
                p["free_tier"].as_str().unwrap_or("?"),
                if p["verified"].as_bool().unwrap_or(false) { "yes" } else { "no" },
                "",
                p["model_count"].as_u64().unwrap_or(0),
            );
        }
        println!("\n{} providers in the catalog", providers.len());
    }
    Ok(())
}

async fn models(args: &[String]) -> Result<()> {
    let (positional, _, json) = opts(args);
    let provider = positional
        .first()
        .ok_or_else(|| anyhow::anyhow!("usage: free-llm models <provider>"))?;
    let mut client = connect().await?;
    let models = client.models(provider).await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&models)?);
    } else {
        for m in &models {
            let ctx = m["context"].as_str().unwrap_or("");
            println!("{:<40} {:<24} ctx:{}", m["id"].as_str().unwrap_or("?"), m["name"].as_str().unwrap_or(""), ctx);
        }
        println!("\n{} models", models.len());
    }
    Ok(())
}

async fn search(args: &[String]) -> Result<()> {
    let (positional, flags, json) = opts(args);
    let query = positional
        .first()
        .ok_or_else(|| anyhow::anyhow!("usage: free-llm search <query> [--free]"))?;
    let free_only = flag(&flags, "free").is_some();
    let mut client = connect().await?;
    let results = client.search(query, free_only).await?;
    if json {
        println!("{}", serde_json::to_string_pretty(&results)?);
    } else {
        if results.is_empty() {
            println!("no matches");
        }
        for r in &results {
            println!(
                "{:<20} {:<38} {:<14} {}",
                r["provider_slug"].as_str().unwrap_or("?"),
                r["model"]["id"].as_str().unwrap_or("?"),
                r["free_tier"].as_str().unwrap_or("?"),
                r["provider_name"].as_str().unwrap_or(""),
            );
        }
        println!("\n{} results", results.len());
    }
    Ok(())
}

async fn chat(args: &[String]) -> Result<()> {
    let (positional, flags, json) = opts(args);
    let provider = positional
        .first()
        .ok_or_else(|| anyhow::anyhow!("usage: free-llm chat <provider> <model> [messages…]"))?;
    let model = positional
        .get(1)
        .ok_or_else(|| anyhow::anyhow!("usage: free-llm chat <provider> <model> [messages…]"))?;

    let mut messages: Vec<WireMessage> = Vec::new();
    if let Some(system) = flag(&flags, "system") {
        messages.push(WireMessage { role: "system".into(), content: system.to_string() });
    }
    let mut content = positional[2..].join(" ");
    if content.trim().is_empty() {
        // Read the prompt from stdin when no inline message was given.
        let mut buf = String::new();
        std::io::stdin().read_to_string(&mut buf)?;
        content = buf;
    }
    if content.trim().is_empty() {
        bail!("no prompt given");
    }
    messages.push(WireMessage { role: "user".into(), content });

    let mut client = connect().await?;
    let mut collected = String::new();
    let done = client
        .chat(provider, model, messages, |text| {
            collected.push_str(text);
            if !json {
                print!("{text}");
                use std::io::Write;
                let _ = std::io::stdout().flush();
            }
        })
        .await?;
    if !json {
        println!();
    }
    if json {
        let out = serde_json::json!({
            "text": collected,
            "used_fallback": done.used_fallback,
            "fallback_reason": done.fallback_reason,
            "input_tokens": done.input_tokens,
            "output_tokens": done.output_tokens,
            "elapsed_ms": done.elapsed_ms,
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else if done.used_fallback {
        eprintln!(
            "[note] {}{}",
            done.fallback_reason.unwrap_or_else(|| "fallback used".into()),
            ""
        );
    }
    Ok(())
}

async fn config(args: &[String]) -> Result<()> {
    let (positional, flags, json) = opts(args);
    let action = positional.first().map(|s| s.as_str()).unwrap_or("get");
    let mut client = connect().await?;
    match action {
        "get" => {
            let settings = client.settings().await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&settings)?);
            } else {
                println!("{}", serde_json::to_string_pretty(&settings)?);
            }
        }
        "set" => {
            let mut current = client.settings().await?;
            if let Some(v) = flag(&flags, "provider") {
                current["active_provider"] = serde_json::Value::String(v.to_string());
            }
            if let Some(v) = flag(&flags, "model") {
                current["active_model"] = serde_json::Value::String(v.to_string());
            }
            if let Some(v) = flag(&flags, "base-url") {
                current["base_url_override"] = serde_json::Value::String(v.to_string());
            }
            if let Some(v) = flag(&flags, "temperature") {
                let f: f32 = v.parse().map_err(|_| anyhow::anyhow!("--temperature needs a number"))?;
                current["temperature"] = serde_json::json!(f64::from(f));
            }
            if let Some(v) = flag(&flags, "max-tokens") {
                let n: u32 = v.parse().map_err(|_| anyhow::anyhow!("--max-tokens needs a number"))?;
                current["max_tokens"] = serde_json::Value::Number(n.into());
            }
            client.set_settings(&current).await?;
            println!("saved");
        }
        other => bail!("unknown config action '{other}' (get | set)"),
    }
    Ok(())
}

async fn key(args: &[String]) -> Result<()> {
    let (positional, _, _) = opts(args);
    let action = positional
        .first()
        .ok_or_else(|| anyhow::anyhow!("usage: free-llm key <set|delete|has> <provider>"))?;
    let provider = positional
        .get(1)
        .ok_or_else(|| anyhow::anyhow!("usage: free-llm key <set|delete|has> <provider>"))?;
    let mut client = connect().await?;
    match action.as_str() {
        "set" => {
            println!("API key for '{provider}' (input hidden, read from stdin):");
            let mut buf = String::new();
            std::io::stdin().read_line(&mut buf)?;
            let key = buf.trim().to_string();
            if key.is_empty() {
                bail!("no key provided");
            }
            client.set_key(provider, &key).await?;
            println!("stored in the OS credential store");
        }
        "delete" => {
            client.delete_key(provider).await?;
            println!("deleted");
        }
        "has" => {
            let has = client.has_key(provider).await?;
            println!("{}", if has { "usable" } else { "no credential" });
        }
        other => bail!("unknown key action '{other}' (set | delete | has)"),
    }
    Ok(())
}

async fn test(args: &[String]) -> Result<()> {
    let (positional, _, _) = opts(args);
    let provider = positional
        .first()
        .ok_or_else(|| anyhow::anyhow!("usage: free-llm test <provider>"))?;
    let mut client = connect().await?;
    let message = client.test_provider(provider).await?;
    println!("{message}");
    Ok(())
}