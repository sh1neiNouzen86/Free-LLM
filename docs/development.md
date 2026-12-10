# Development

## Workspace

Cargo workspace, edition 2021, resolver 2. Members: `app`, `catalog`, `cli`,
`core`, `inference`, `ipc`, `providers`, `storage`. Release profile: thin
LTO, one codegen unit, symbols stripped.

## Key dependencies (pinned)

| Crate | Version | Notes |
| --- | --- | --- |
| `gpui` / `gpui_platform` | 0.3.0 | Native rendering, not a webview. Platform display backends are feature-gated; Linux Wayland is enabled via the `wayland` feature on `gpui_platform`. Bump deliberately after reading the upstream changelog. |
| `tokio` | 1 | multi-thread runtime + sync/time/io-util/net/process/signal |
| `reqwest` | 0.12 | `rustls-tls`, no default features; json/stream/gzip |
| `keyring` | 3 | `apple-native`, `windows-native`, `sync-secret-service` |
| `serde` / `serde_json` | 1 | derive |
| `anyhow` / `thiserror` | 1 / 2 | error handling |
| `dirs` | 6 | XDG paths |
| `uuid` | 1 | v4, serde |
| `chrono` | 0.4 | serde |

## Tests

```sh
cargo test --workspace        # 22 suites, all hermetic (no network)
```

Suite map:

| Area | Where | Covers |
| --- | --- | --- |
| Catalog types/search | `crates/catalog/src/types.rs` (unit) + `tests/search.rs` | Embedded snapshot integrity, lenient free-tier parsing (never upgrades), search, truly-free honesty filter, base-URL validation |
| Providers | `crates/providers/src/openai_compat.rs` (unit) | Auth header construction (incl. no header for empty/whitespace keys), SSE parsing, retry/fallback matrix, response-size limits |
| Inference | `crates/inference/src/lib.rs` (unit) | Streaming deltas, completion usage, cancellation, fallback on retryable server errors, no fallback on auth errors |
| Storage | `crates/storage/src/redact.rs`, `config.rs` (unit) + `tests/storage.rs` | Redaction of sk-/bearer/key= shapes, URL userinfo stripping, settings round-trip, 0700/0600 permissions |
| IPC | `crates/ipc/src/protocol.rs` (unit) + `tests/e2e.rs` | Protocol round-trip, end-to-end server/client over a real socket |
| Core | `crates/core` | Composition smoke (`core_end_to_end`) |

Tests never touch the network and never use the user's real keyring;
`XDG_STATE_HOME` is redirected per-test where state dirs matter.

## Conventions

- Frontends never import provider/catalog logic directly; they go through
  `Core` or the IPC protocol.
- Cross-language integration (the Pi extension) uses the versioned IPC wire
  protocol only — never Rust ABI or in-process coupling.
- Secrets: anything that could contain a key passes through `redact::redact`
  before logging or returning over IPC.
- Catalog data changes go through `crates/catalog/data/providers.json`; the
  embedded-snapshot unit test fails loudly if it stops parsing.

## Manual verification

```sh
./target/debug/free-llm                      # app smoke: window opens, no panic
free-llm-cli serve & free-llm-cli version    # headless + CLI round-trip
pi -e ./extensions/pi/index.ts               # extension loads, /free-llm reports
```