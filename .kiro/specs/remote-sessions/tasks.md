# Tasks: Remote Sessions

> Generated from [requirements.md](./requirements.md) and [design.md](./design.md).

## Task List

### Phase 1: Dependencies & Data Types

- [x] **Task 1:** Add `axum`, `axum-server`, `rustls-pemfile`, `dashmap` to workspace `Cargo.toml`; add `axum`, `axum-server` to `claude-core/Cargo.toml`; add `tokio-tungstenite` to `claude-cli/Cargo.toml`
  - File(s): `Cargo.toml`, `crates/claude-core/Cargo.toml`, `crates/claude-cli/Cargo.toml`
  - Satisfies: build prerequisite
  - Dependencies: None

- [x] **Task 2:** Add `RelayEnvelope`, `RelayEvent` (SessionEnding, ControlRequest, ControlGranted, ControlRevoked, ViewerKicked) to `events.rs`; derive `Serialize + Deserialize`
  - File(s): `crates/claude-core/src/events.rs`
  - Satisfies: AC-5.3, AC-13.1, AC-6.2
  - Dependencies: None

- [x] **Task 3:** Write `relay_config.rs` — `RelayConfig` struct with all fields, `load()` reads `~/.claude/relay.toml` (toml), then overrides from env vars; `--config` path support
  - File(s): `crates/claude-core/src/relay_config.rs`
  - Satisfies: AC-19.1, AC-19.2, AC-19.3, AC-19.4, AC-1.1, AC-1.4, AC-1.5
  - Dependencies: Task 1

### Phase 2: Relay Server Core

- [x] **Task 4:** Write `relay.rs` — `SessionState`, `ViewerState`, `RelayState`, `RelayMetrics`, `JoinToken` structs; ring buffer logic; `RelayServer::new()`, `register_session()`, `broadcast_event()`, `shutdown()`
  - File(s): `crates/claude-core/src/relay.rs`
  - Satisfies: AC-5.1, AC-5.2, AC-5.3, AC-14.3
  - Dependencies: Task 2, Task 3

- [x] **Task 5:** Add axum Router to `relay.rs` — all 17 routes; middleware stack: CORS layer, per-IP rate limit (`DashMap`), auth bearer/token layer, request-ID injection; consistent JSON error format `{"error","code","request_id"}`
  - File(s): `crates/claude-core/src/relay.rs`
  - Satisfies: AC-8.1–8.4, AC-10.1–10.4, AC-11.1–11.4, AC-23.1–23.3, AC-22.1–22.3
  - Dependencies: Task 4

- [x] **Task 6:** Implement WebSocket stream handler — broadcast receiver, `?since=N` replay from ring buffer, Ping/Pong heartbeat (30s/10s), kick channel via `oneshot`, viewer capacity check
  - File(s): `crates/claude-core/src/relay.rs`
  - Satisfies: AC-5.2, AC-5.4, AC-12.1–12.4, AC-14.3, AC-3.2, AC-21.1–21.3
  - Dependencies: Task 5

- [x] **Task 7:** Implement input, perm, control endpoints — `POST /input` (check controller), `POST /perm`, `POST /request-control` (broadcast ControlRequest), `POST /grant-control`, `POST /revoke-control`; `DELETE /viewers/:vid` kick; `GET /sessions` rich list; `GET /sessions/:id/viewers`
  - File(s): `crates/claude-core/src/relay.rs`
  - Satisfies: AC-6.1–6.5, AC-4.1–4.3, AC-7.1–7.3, AC-3.1–3.3
  - Dependencies: Task 6

- [x] **Task 8:** Implement join token endpoints — `POST /tokens` (generate, TTL, max_uses), `GET /tokens` list, `DELETE /tokens/:tid` revoke; token validation in auth middleware
  - File(s): `crates/claude-core/src/relay.rs`
  - Satisfies: AC-9.1–9.5, AC-2.6
  - Dependencies: Task 7

- [x] **Task 9:** Implement standalone relay endpoints — `POST /v1/register` (returns host_token), `POST /v1/session/:id/events` (JSONL body → broadcast); port-in-use error handling at bind time
  - File(s): `crates/claude-core/src/relay.rs`
  - Satisfies: AC-18.1–18.5, AC-1.5
  - Dependencies: Task 8

### Phase 3: Observability

- [x] **Task 10:** Implement audit logger — `AuditEvent` struct, background mpsc task appending JSONL to `~/.claude/logs/relay-audit.jsonl`; instrument all 11 audit event types; non-fatal on write failure
  - File(s): `crates/claude-core/src/relay.rs`
  - Satisfies: AC-15.1–15.5
  - Dependencies: Task 9

- [x] **Task 11:** Implement Prometheus metrics — `RelayMetrics` atomics; `GET /metrics` handler emitting text exposition format; 7 metric types from AC-16.2
  - File(s): `crates/claude-core/src/relay.rs`
  - Satisfies: AC-16.1–16.3
  - Dependencies: Task 10

- [x] **Task 12:** Implement session recording — when `config.record`, spawn recorder task writing `RelayEnvelope` JSONL to `~/.claude/sessions/<id>/remote-events.jsonl`; flush+close on session end
  - File(s): `crates/claude-core/src/relay.rs`
  - Satisfies: AC-17.1, AC-17.2
  - Dependencies: Task 11

- [x] **Task 13:** Implement session lifecycle timers — idle timeout watcher (tokio interval, check `last_event_at`), max duration watcher; both broadcast `SessionEnding` then close; log to audit
  - File(s): `crates/claude-core/src/relay.rs`
  - Satisfies: AC-14.1, AC-14.2, AC-14.4
  - Dependencies: Task 12

- [x] **Task 14:** Implement graceful shutdown — on `broadcast_shutdown()`: broadcast `SessionEnding{countdown_secs:5}`, sleep 5 s, close all WS with code 1001; total 10 s hard limit via `tokio::time::timeout`
  - File(s): `crates/claude-core/src/relay.rs`
  - Satisfies: AC-13.1–13.4
  - Dependencies: Task 13

- [x] **Task 15:** Implement TLS — when `config.tls_cert` + `config.tls_key` set, load PEM via `rustls_pemfile`, build `rustls::ServerConfig`, wrap axum listener with `axum_server::tls_rustls`; validate files readable at startup; log self-signed cert warning
  - File(s): `crates/claude-core/src/relay.rs`
  - Satisfies: AC-20.1–AC-20.4
  - Dependencies: Task 14

### Phase 4: Host Bridge & Viewer

- [x] **Task 16:** Write `remote.rs` — `RelayBridge::run()` (mpsc recv → seq → ring_buf → broadcast → record); `start_remote_host()` function wiring everything together; print session URL to stderr after bind
  - File(s): `crates/claude-core/src/remote.rs`
  - Satisfies: AC-1.2, AC-1.3
  - Dependencies: Task 15

- [x] **Task 17:** Update `crates/claude-core/src/lib.rs` — add `pub mod relay_config; pub mod relay; pub mod remote;`; re-export key types
  - File(s): `crates/claude-core/src/lib.rs`
  - Satisfies: compile
  - Dependencies: Task 16

- [x] **Task 18:** Write `remote_viewer.rs` — `RemoteViewerConfig`; `run()`: build TUI same as `repl.rs`, spawn WS receiver task, input forwarder task, perm forwarder task; auto-reconnect with exp backoff (1s→2s→4s→max 30s, 10 attempts); `?since=last_seq` on reconnect; `--readonly` disables input box; `SessionEnding` countdown display
  - File(s): `crates/claude-cli/src/remote_viewer.rs`
  - Satisfies: AC-2.1–2.6, AC-3.1–3.3, AC-5.4, AC-13.3
  - Dependencies: Task 17

- [x] **Task 19:** Write `crates/claude-cli/src/commands/relay.rs` — `run()`: load config, start `RelayServer`, print address, wait for SIGINT/SIGTERM, call `shutdown()`; add `relay` subcommand to `McpAction` or new `Subcommand::Relay`; update `commands/mod.rs`
  - File(s): `crates/claude-cli/src/commands/relay.rs`, `crates/claude-cli/src/commands/mod.rs`, `crates/claude-cli/src/cli.rs`
  - Satisfies: AC-18.1
  - Dependencies: Task 18

- [x] **Task 20:** Write session replay — `commands/replay.rs` `run(session_id, speed)`: read `remote-events.jsonl`, feed `AgentEvent` into TUI at `(timestamp_delta / speed)` pace; add `Subcommand::Replay { session_id, speed }`; `--readonly` TUI
  - File(s): `crates/claude-cli/src/commands/replay.rs`, `crates/claude-cli/src/cli.rs`
  - Satisfies: AC-17.3, AC-17.4
  - Dependencies: Task 19

### Phase 5: CLI Wiring

- [x] **Task 21:** Wire `--remote` in `cli.rs` / `repl.rs` — detect `cli.remote` flag; after channels setup in `repl.rs`, call `start_remote_host()` with `session_name` from `--session-name`; pass relay `Arc` to agent task for shutdown on Ctrl+C; print URL
  - File(s): `crates/claude-cli/src/cli.rs`, `crates/claude-cli/src/repl.rs`
  - Satisfies: AC-1.1–1.6
  - Dependencies: Task 20

- [x] **Task 22:** Wire `--teleport ws://...` in `cli.rs` — detect `ws://` / `wss://` prefix in teleport value; parse URL into `RemoteViewerConfig`; call `remote_viewer::run()` instead of `repl::run()`; pass `--readonly` flag through; extract `?token=` from URL
  - File(s): `crates/claude-cli/src/cli.rs`
  - Satisfies: AC-2.1, AC-2.6, AC-3.1
  - Dependencies: Task 21

### Phase 6: Tests

- [x] **Task 23:** Write unit tests — ring buffer, rate limiter, join token expiry/max_uses, control ownership 403, relay config env override, RelayEnvelope serde round-trip, Prometheus format
  - File(s): `crates/claude-core/src/relay.rs` (tests module)
  - Satisfies: design testing strategy
  - Dependencies: Task 22

- [x] **Task 24:** Write integration tests — full flow (relay + mock agent + viewer), reconnect replay, graceful shutdown, standalone register+push
  - File(s): `crates/claude-core/tests/relay_integration.rs`
  - Satisfies: design integration testing
  - Dependencies: Task 23

---

## Progress Summary

| Phase | Total | Done | Remaining |
|-------|-------|------|-----------|
| Phase 1: Dependencies & Types | 3 | 3 | 0 |
| Phase 2: Relay Server Core | 6 | 6 | 0 |
| Phase 3: Observability | 6 | 6 | 0 |
| Phase 4: Host Bridge & Viewer | 5 | 5 | 0 |
| Phase 5: CLI Wiring | 2 | 2 | 0 |
| Phase 6: Tests | 2 | 2 | 0 |
| **Total** | **24** | **24** | **0** |

---

## Notes

- `tokio-tungstenite = "0.24"` already in workspace — viewer WS client uses it directly.
- `axum::extract::ws` (server side) does NOT depend on `tokio-tungstenite`; no version conflict.
- `broadcast::channel` capacity should be `config.buffer_size * 2` to avoid lag on slow viewers.
- Relay middleware order matters: CORS → RateLimit → Auth → RequestId.
- `/health` and `/ready` must be excluded from auth middleware.
- `--session-name` is a new CLI flag to add to `Cli` struct.
