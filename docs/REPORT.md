# Final verification report — 2026-12-10

This report states what was actually built, what was actually verified, and
what remains unverified. Nothing below is claimed beyond what a command or
test demonstrated on this machine.

## What was built

A Rust-native Free-LLM desktop application, no browser/webview:

| Component | Crate | State |
| --- | --- | --- |
| Desktop app (GPUI: Models / Chat / Provider config / Settings) | `free-llm-app` | Working |
| Engine: catalog + credentials + settings + chat orchestration | `free-llm-core` | Working |
| Provider catalog (embedded snapshot + live-refresh feature) | `free-llm-catalog` | Working |
| OpenAI-compatible adapter (streaming, retry, fallback, size caps) | `free-llm-providers` | Working |
| Streaming inference engine (SSE, cancellation, usage) | `free-llm-inference` | Working |
| Storage (settings, conversations, keyring credentials, redaction) | `free-llm-storage` | Working |
| Versioned IPC server/client (Unix socket, capability negotiation) | `free-llm-ipc` | Working |
| Thin CLI client + headless `serve` | `free-llm-cli` | Working |
| Pi coding-agent extension (search/providers/chat tools) | `extensions/pi` | Written, protocol-aligned |

Architecture and deliberate compatibility changes vs. the upstream JS
project are documented in [architecture.md](architecture.md); security
model in [security.md](security.md).

## Verification actually performed

### Automated tests — `cargo test --workspace`

**22 test suites, all passing, zero warnings.** Hermetic (no network, no
real keyring). Coverage:

- Catalog: embedded snapshot parses; free-tier parsing never upgrades;
  truly-free filter excludes trial/expired/card-gated; search by provider
  and model; base-URL SSRF validation (https-only off-loopback, no
  userinfo).
- Providers: auth-header construction (none for empty/whitespace keys),
  SSE parsing, retryable vs. non-retryable error matrix, response-size
  limits, 2 MB body cap / 16 MB stream buffer cap.
- Inference: delta ordering, completion usage, cancellation, fallback on
  retryable server errors, no fallback on auth errors.
- Storage: secret redaction (`sk-`, Bearer, `key=` shapes), URL userinfo
  stripping, settings round-trip, 0700 dir / 0600 file permissions.
- IPC: protocol round-trip and end-to-end server↔client over a real socket.

### Desktop app

- `cargo build --workspace` clean.
- 10-second smoke launch: window opens, IPC server binds, no panic
  (terminated by timeout, exit 124).
- Chat submit path: empty assistant placeholders are excluded from history
  and dropped when a stream fails or returns empty, so they cannot pollute
  later requests or be rejected by providers.

### Live inference (real network)

- **Pollinations.ai, anonymous, no API key**: `free-llm-cli serve` +
  `free-llm-cli chat pollinations-ai openai-fast` returned the exact
  requested text (`STREAM TEST SUCCESSFUL NOW`), exit 0, clean server log.
  This exercised the full path: catalog lookup → credential resolution →
  adapter build → HTTPS streaming request → SSE parse → CLI render.
- This is the only catalog provider verifiable without registering an
  account or key; the other 87 require user credentials or signup.

## Known gaps (stated honestly)

1. **Pi extension not exercised inside a live Pi session.** The extension
   code, socket client, and protocol were reviewed against the v1 wire
   format and the IPC e2e tests, but no real agent tool-call round-trip was
   run. Install instructions: [getting-started.md](getting-started.md).
2. **Live catalog refresh untested.** The `live` feature (refresh from
   free-llm.com endpoints) exists and parses leniently, but no live refresh
   was executed in this verification pass.
3. **88 providers, 1 live-tested.** Free-tier classifications for the rest
   are third-party reported; the app marks unverified entries accordingly
   and never presents expired or card-gated tiers as free.
4. **Data inconsistencies flagged, not silently fixed.** 13 providers carry
   `truly_free` alongside a credit-card or phone-verification signup gate
   in the upstream dataset. The dataset was left as-is (it reflects
   third-party listings); the truly-free *search filter* excludes
   card-gated providers, and a test asserts this.
5. **Upstream README claims 79 providers / 470+ models; the embedded
   snapshot has 88 / 471.** The snapshot is the newer checked-in dataset;
   the README claim is stale.
6. **Penpot redesign is a spec, not a deliverable.** The unslop-guided audit
   and per-screen spec live in `/home/shin/Projects/penpot-redesign/`; no
   Penpot file was produced (the Penpot MCP server is not configured).

## Reproducing

```sh
cargo test --workspace                 # 22 suites
cargo build --workspace --release
./target/release/free-llm              # desktop app
free-llm-cli serve &                   # headless backend
free-llm-cli chat pollinations-ai openai-fast "hello"   # live check
```