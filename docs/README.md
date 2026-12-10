# Free-LLM Native App — Documentation

This directory documents the Rust-native Free-LLM desktop application: the
provider/model catalog, the local IPC protocol, security model, and the
optional integrations (CLI, Pi extension).

| Doc | Contents |
| --- | --- |
| [getting-started.md](getting-started.md) | Build, run, CLI usage, Pi extension install |
| [architecture.md](architecture.md) | Crate layout, data flow, deliberate compatibility changes |
| [ipc-protocol.md](ipc-protocol.md) | Wire protocol: methods, events, errors, capability negotiation |
| [catalog.md](catalog.md) | Provider catalog format, free-tier honesty rules, validation |
| [security.md](security.md) | Credentials, redaction, SSRF hardening, IPC permissions |
| [development.md](development.md) | Tests, tooling, release profile |
| [REPORT.md](REPORT.md) | Final verification report (what was tested live, what is pending) |

## What this is

A native desktop app (GPUI, no browser/webview) for discovering genuinely
free LLM providers and models, configuring keys, and running real
inference with streaming — plus a headless IPC server so agents (Pi) and a
thin CLI can drive the same engine without duplicating its business logic.