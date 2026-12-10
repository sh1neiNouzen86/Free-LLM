# IPC protocol (v1)

Transport: newline-delimited JSON over a per-user Unix domain socket
(`$XDG_RUNTIME_DIR/free-llm-ipc.sock`, fallback
`$XDG_STATE_HOME/free-llm/free-llm-ipc.sock`, mode 0600, parent 0700).
Only the owning user can connect; there is no network listener.

Every line is one of three message types, discriminated by `type`:

```jsonc
// request (client → server)
{ "type": "request", "v": 1, "id": "c1", "method": "catalog.search", "params": { … } }

// response (server → client), matched to a request by `id`
{ "type": "response", "v": 1, "id": "c1", "ok": true, "result": { … } }
{ "type": "response", "v": 1, "id": "c1", "ok": false, "error": { "code": "…", "message": "…" } }

// stream event (server → client), tagged with the originating chat stream id
{ "type": "event", "v": 1, "stream": "s1", "kind": "delta", "payload": { "text": "…" } }
```

A client that sends a `v` other than 1 is rejected before dispatch.

## Capability negotiation

`hello` is the first request on every connection:

```json
{ "type": "request", "v": 1, "id": "c0", "method": "hello", "params": { "client": "cli" } }
→ { "result": { "protocol": 1,
               "capabilities": ["chat", "catalog", "keys", "settings"],
               "os_store": true } }
```

`os_store` tells the client whether credentials go to the OS keyring or the
restricted file fallback.

## Methods

| Method | Params | Result |
| --- | --- | --- |
| `hello` | `{ client? }` | `{ protocol, capabilities, os_store }` |
| `catalog.providers` | — | `{ providers: [Provider…] }` |
| `catalog.models` | `{ provider }` | `{ models: [Model…] }` |
| `catalog.search` | `{ query, free_only? }` | `{ results: [ModelEntry…] }` |
| `settings.get` | — | settings object |
| `settings.set` | settings fields (partial) | `{ stored: true }` |
| `keys.set` | `{ provider, key }` | `{ stored: true, os_store }` |
| `keys.has` | `{ provider }` | `{ has_key }` (stored key **or** usable anonymous key) |
| `keys.delete` | `{ provider }` | `{ deleted: true }` |
| `provider.test` | `{ provider }` | `{ ok: true, message }` or `provider_error`; 25 s timeout |
| `chat.start` | `{ provider, model, messages, stream }` | ack `{ streaming: true }`; events follow |

`chat.start` returns an acknowledgment first; the actual generation is pushed
as `event` lines for the requested `stream` id until one of:

- `kind: "delta"`, `payload: { "text": "…" }` — incremental assistant text
- `kind: "done"`, `payload: { used_fallback, fallback_reason, input_tokens, output_tokens, elapsed_ms }`
- `kind: "error"`, `payload: { code, message }` — provider failure, redacted

## Error codes

`invalid_params`, `unknown_method`, `unknown_provider`, `provider_error`,
`not_found`, `internal`. Error messages are run through secret redaction
before they reach the wire.

## Clients

- `crates/cli` — typed Rust client (used by `free-llm-cli` and `serve`)
- `crates/ipc/src/client.rs` — library client for in-process use
- `extensions/pi/socket.ts` — TypeScript client for the Pi extension

All three speak the same wire format; the protocol is the only contract.