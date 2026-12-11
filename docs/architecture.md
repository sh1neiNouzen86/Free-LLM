# Architecture

## Principle

One engine, many frontends. `free-llm-core` owns catalog lookup, credential
resolution, settings, and chat orchestration. The desktop app, the IPC
server, and (indirectly) the CLI all drive that same engine; no frontend
duplicates business logic.

## Crate layout

```
crates/
  catalog/     Embedded provider/model snapshot (providers.json),
               lenient parsing, search, endpoint validation
  providers/   Adapter factory + OpenAI-compatible chat/completions adapter
  inference/   Streaming chat engine (SSE parsing, usage, fallback bookkeeping)
  storage/     Settings, conversations, credentials (OS keyring w/ file
               fallback), secret redaction
  core/        Core: composes the above; single entry point for all frontends
  ipc/         Versioned JSON-over-Unix-socket server + typed client
  cli/         Thin CLI client of the IPC protocol (plus headless `serve`)
  app/         GPUI native desktop application
extensions/pi/ TypeScript Pi coding-agent extension (separate process,
               same wire protocol)
```

Dependency direction: `app → core → {catalog, providers, inference, storage}`
and `ipc → core`; `cli → ipc` only. The app never depends on the CLI.

## Data flow: a chat message

1. Frontend (app render loop, IPC `chat.start`, or extension) submits
   provider + model + message history.
2. `Core::chat` resolves credentials (stored key first, then catalog
   anonymous key), applies settings (temperature, max tokens, base-URL
   override when enabled), builds an adapter via the provider factory.
3. The adapter issues an OpenAI-compatible `POST {base_url}/chat/completions`
   with `stream: true`; `inference` parses SSE frames into `ChatStream`
   events (delta text, done with usage/fallback info, or error).
4. Events are consumed directly by the app, or fanned out to IPC clients as
   `event` lines tagged with the originating stream id.

## Concurrency model

- The GPUI app runs on the main thread; network work happens on a tokio
  multi-thread runtime, results marshalled back via channels.
- The IPC server accepts one connection at a time per socket; chat streams
  are multiplexed by `stream` id within a connection.
- `Core` is `Sync`: settings behind a `Mutex`, catalog immutable after load.

## Deliberate compatibility changes vs. the upstream JS project

- **No browser/webview anywhere.** The UI is native GPUI; the upstream
  website code under `apps/`, `router/`, etc. is retained only as catalog
  data source, not as a runnable product surface.
- **Typed, versioned IPC** (protocol v1, capability negotiation in `hello`)
  replaces the upstream's ad-hoc fetch endpoints. Unversioned or unknown
  methods are rejected with structured errors.
- **Credentials never touch disk in plaintext** when an OS keyring is
  available; the file fallback is mode-restricted and always logged redacted.
- **Free-tier honesty is enforced in code**, not just documented: the
  truly-free search filter excludes providers whose signup requires a credit
  card even when the catalog lists a free tier (see `catalog.md`).
- **No execution of remote content.** Catalog refresh parses JSON only; no
  provider scripts are ever downloaded or run.
- **Consent gate**: the first message to a provider in a session can prompt
  before user data leaves the machine (configurable in Settings).