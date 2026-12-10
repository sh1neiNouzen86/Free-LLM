# Security model

## Credentials

- API keys are stored in the **OS credential store** when one is available
  (macOS Keychain, Windows Credential Manager, Linux Secret Service via
  `keyring`). The application never writes keys to plaintext config.
- If no OS store exists, a **restricted file fallback** is used: state
  directory mode 0700, key file mode 0600.
- Keys are never accepted in command-line arguments (the CLI reads them from
  stdin) and never appear in process environment dumps or logs.
- `keys.has` answers from the store **or** a catalog `anonymous_key`; the
  key value itself is never returned to any client.

## Secret redaction

Every string that could carry a secret — provider error messages, request
dumps, IPC error responses, log lines — passes through
`free_llm_storage::redact::redact` before surfacing. It masks `sk-…` style
keys, `Bearer`/`Basic` tokens, `key=…` parameters, and long token-like runs.
`redact_url` strips `user:pass@` userinfo from URLs. The redaction is
covered by unit and integration tests.

## Local IPC

- Unix domain socket only; **no network listener exists**.
- Socket lives in the per-user runtime directory (`$XDG_RUNTIME_DIR`, mode
  0700) with socket mode 0600; fallback state dir is private. Stale sockets
  are removed only when nothing answers on them.
- Protocol v1 is enforced; unknown methods, bad params, and unknown providers
  are rejected with structured errors instead of being dispatched.
- Capability negotiation in `hello` lets clients discover what the server
  supports before using it.

## Network hardening

- **Base-URL validation** (`validate_base_url`): https required for all
  non-loopback endpoints; URLs with embedded credentials rejected. This
  blocks the common SSRF/downgrade patterns for user-supplied overrides.
- **Timeouts**: 10 s connect, 300 s read per request; whole-chat hard
  timeout in the inference engine; `provider.test` capped at 25 s; catalog
  `list_models` capped at 20 s.
- **Response-size limits**: 2 MB per response body, 16 MB stream buffer cap
  before the connection is torn down.
- **Consent gate**: Settings can require confirmation the first time
  conversation content is sent to a provider in a session.

## Untrusted catalog

The catalog JSON is third-party data. It is parsed leniently and validated
conservatively; endpoints from it still pass `validate_base_url`. No
catalog-driven code is ever executed — there is no plugin/script mechanism
in the catalog path.

## Out of scope / known limits

- The file-based credential fallback protects against other users, not
  against local root.
- Rate-limit and quota figures in the catalog are third-party reported and
  may be stale; the app never bypasses provider rate limits, auth, or free
  tier restrictions — it only uses officially available free access.