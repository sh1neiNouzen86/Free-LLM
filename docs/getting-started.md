# Getting started

## Requirements

- Rust toolchain (stable, edition 2021)
- Linux display stack: Wayland (default) or X11 for the desktop app
- The catalog is embedded in the binary; no network needed for discovery

## Build

```sh
cargo build --workspace          # debug
cargo build --workspace --release
```

Binaries land in `target/{debug,release}/`:

| Binary | Role |
| --- | --- |
| `free-llm` | Native desktop app (GPUI) |
| `free-llm-cli` | Thin client for a running instance; `serve` subcommand runs the IPC server headlessly |

The desktop app embeds the IPC server, so launching the app is enough for
CLI/agent clients. Run `free-llm-cli serve` only when you want the backend
without a window.

## Desktop app

```sh
./target/release/free-llm
```

Four screens: **Models** (search/filter the catalog), **Chat** (streaming
inference against the selected provider/model), **Provider config** (keys,
base-URL overrides, connection test), **Settings** (defaults, consent, theme).

## CLI

```sh
free-llm-cli providers [--json]
free-llm-cli models <provider> [--json]
free-llm-cli search <query> [--free] [--json]
free-llm-cli chat <provider> <model> [messages…] [--system <text>]
free-llm-cli config get|set …
free-llm-cli key set|delete|has <provider>
free-llm-cli test <provider>
free-llm-cli serve [--socket <path>]
```

The CLI talks only to the local IPC socket — it contains no provider or
catalog logic of its own. API keys are always read from stdin, never from
command-line arguments.

## Pi extension

`extensions/pi/` is a Pi coding-agent extension that exposes three tools
(`free_llm_search`, `free_llm_providers`, `free_llm_chat`) and a
`/free-llm` status command over the same IPC protocol.

Install:

```sh
mkdir -p ~/.pi/agent/extensions/free-llm
cp -r extensions/pi/* ~/.pi/agent/extensions/free-llm/
```

or load ad hoc: `pi -e ./extensions/pi/index.ts`.

Start the backend first (desktop app or `free-llm-cli serve`); the extension
reports a clear hint if it cannot reach the socket.

## Data locations

| Path | Contents |
| --- | --- |
| `$XDG_RUNTIME_DIR/free-llm-ipc.sock` | Local IPC socket (mode 0600) |
| `$XDG_STATE_HOME/free-llm/` (default `~/.local/state/free-llm/`) | Config, conversations, credential fallback |
| OS keyring | API keys when a Secret Service / platform store is available |