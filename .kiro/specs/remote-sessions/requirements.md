# Requirements: Remote Sessions

## Overview

Remote sessions allow a `clauderust` agent loop running on one machine to be
observed and driven from any number of authenticated clients on reachable hosts.
A WebSocket relay server (embeddable or standalone) bridges the agent's event
stream to viewers with full access control, observability, and reliability
guarantees suitable for enterprise deployment. No external cloud infrastructure
is required.

---

## User Stories

---

### US-1: Start a hosted remote session

**As a** developer,
**I want** to run `clauderust --remote` and have the agent loop start with a
WebSocket relay bound to a configurable address,
**So that** I can share the session URL with teammates.

**Acceptance Criteria:**
- [ ] AC-1.1: `clauderust --remote` starts the relay on the bind address from `CC_RELAY_URL` (default `127.0.0.1:9000`).
- [ ] AC-1.2: After binding, the host prints `Remote session: ws://<host>:<port>/session/<ID>` to stderr.
- [ ] AC-1.3: The agent loop runs normally; all `AgentEvent`s are forwarded to the relay broadcast.
- [ ] AC-1.4: `CC_RELAY_URL=http://0.0.0.0:9000 clauderust --remote` binds on all interfaces.
- [ ] AC-1.5: If the relay port is already in use, the process exits with a clear human-readable error: `Error: relay port <N> already in use — set CC_RELAY_URL to a different port`.
- [ ] AC-1.6: `clauderust --remote --session-name "auth-debug"` stores the human-readable name; it appears in `/v1/sessions`.

---

### US-2: Join a remote session as an interactive viewer

**As a** developer (or teammate),
**I want** to run `clauderust --teleport ws://host:9000/session/ID` and get a
live TUI connected to the remote agent,
**So that** I can co-pilot the session without SSH.

**Acceptance Criteria:**
- [ ] AC-2.1: `--teleport ws://...` (URL prefix `ws://` or `wss://`) launches the remote viewer path instead of a local agent loop.
- [ ] AC-2.2: The viewer TUI renders all `AgentEvent`s from the relay in real time, identical to a local session.
- [ ] AC-2.3: When the viewer has active control, input is forwarded to the host via `POST /v1/session/:id/input`.
- [ ] AC-2.4: Permission prompts are broadcast to all viewers; only the active controller's `POST /v1/session/:id/perm` response is accepted.
- [ ] AC-2.5: When the host session ends, the relay broadcasts a `SessionEnding` event and the viewer TUI displays "Remote session ended" then exits cleanly after 3 s.
- [ ] AC-2.6: `--teleport ws://...?token=TOKEN` authenticates using the join token.

---

### US-3: Read-only viewer mode

**As a** observer (demo attendee, junior developer, auditor),
**I want** to join a session with `--teleport ws://... --readonly`,
**So that** I can watch without any risk of accidentally sending input or responding to prompts.

**Acceptance Criteria:**
- [ ] AC-3.1: `--readonly` flag suppresses the input box in the TUI; keypresses are discarded.
- [ ] AC-3.2: The relay rejects `POST /v1/session/:id/input` and `/perm` requests from read-only viewers with `403 Forbidden`.
- [ ] AC-3.3: The `/v1/sessions/:id/viewers` list marks each viewer as `mode: "interactive"` or `mode: "readonly"`.

---

### US-4: List active sessions

**As a** viewer or operator,
**I want** `GET /v1/sessions` to return rich metadata about live sessions,
**So that** I can discover sessions and monitor relay health without out-of-band communication.

**Acceptance Criteria:**
- [ ] AC-4.1: Response is a JSON array; each entry includes: `session_id`, `name`, `cwd`, `started_at`, `uptime_secs`, `viewer_count`, `event_count`, `host_connected`.
- [ ] AC-4.2: Sessions are removed from the list within 5 s of the host disconnecting (after drain).
- [ ] AC-4.3: `GET /v1/sessions/:id/viewers` returns `[{viewer_id, joined_at, mode, remote_addr}]`.

---

### US-5: Event replay on reconnect

**As a** viewer whose connection was interrupted,
**I want** reconnections to replay missed events,
**So that** a momentary network drop doesn't lose context.

**Acceptance Criteria:**
- [ ] AC-5.1: The relay maintains a ring buffer of the last 500 `AgentEvent`s per session (configurable via `CC_RELAY_BUFFER_SIZE`).
- [ ] AC-5.2: A viewer that reconnects with `?since=N` receives all buffered events with sequence ≥ N before resuming the live stream.
- [ ] AC-5.3: Each event envelope includes a monotonic `seq` integer field.
- [ ] AC-5.4: The viewer client automatically reconnects with exponential backoff: 1 s → 2 s → 4 s → … → max 30 s, up to 10 attempts.

---

### US-6: Input control ownership

**As a** host or active viewer,
**I want** explicit control over which viewer is the active input controller,
**So that** multiple connected viewers don't race to send input simultaneously.

**Acceptance Criteria:**
- [ ] AC-6.1: At any time, at most one viewer holds "active controller" status per session. The host is the default controller when no viewer has claimed it.
- [ ] AC-6.2: A viewer sends `POST /v1/session/:id/request-control`; the host receives a `ControlRequest` event and can approve (`POST /v1/session/:id/grant-control?viewer=ID`) or deny.
- [ ] AC-6.3: The relay rejects input/perm posts from a viewer that does not hold active control with `403 Forbidden {"code":"NOT_CONTROLLER"}`.
- [ ] AC-6.4: The TUI status bar shows `[CTRL]` when the viewer holds control, `[VIEW]` otherwise.
- [ ] AC-6.5: The host can revoke control at any time: `POST /v1/session/:id/revoke-control`.

---

### US-7: Viewer disconnect is non-destructive

**As a** host,
**I want** a viewer closing their TUI to not affect my running agent,
**So that** I don't lose work when a teammate disconnects.

**Acceptance Criteria:**
- [ ] AC-7.1: Ctrl+C / Ctrl+D in a viewer TUI sends a WebSocket close frame and exits; the host agent loop continues unaffected.
- [ ] AC-7.2: If the disconnecting viewer held active control, control reverts to the host automatically.
- [ ] AC-7.3: The relay logs the disconnect in the audit log.

---

### US-8: Authentication

**As a** relay operator,
**I want** all relay endpoints to require a bearer token,
**So that** anonymous processes on the same network cannot join or observe sessions.

**Acceptance Criteria:**
- [ ] AC-8.1: `CC_RELAY_AUTH_TOKEN=secret` enables auth; all requests without `Authorization: Bearer secret` receive `401 Unauthorized`.
- [ ] AC-8.2: WebSocket upgrades with `?token=TOKEN` query parameter are accepted as equivalent to the `Authorization` header.
- [ ] AC-8.3: When `CC_RELAY_AUTH_TOKEN` is unset, the relay starts but logs a prominent warning: `WARN: relay is running without authentication`.
- [ ] AC-8.4: The host process authenticates to its own relay automatically using the same token.

---

### US-9: One-time join tokens

**As a** host,
**I want** to generate a short-lived join token for a specific session,
**So that** I can share a URL that expires after first use or after N minutes.

**Acceptance Criteria:**
- [ ] AC-9.1: `POST /v1/session/:id/tokens` generates a join token with configurable TTL (`ttl_secs`, default 300) and optional `max_uses` (default 1).
- [ ] AC-9.2: A viewer connecting with `?token=JOIN_TOKEN` is admitted if the token is valid, not expired, and has remaining uses.
- [ ] AC-9.3: Used-up or expired tokens return `401 {"code":"TOKEN_EXPIRED"}`.
- [ ] AC-9.4: `GET /v1/session/:id/tokens` lists active tokens (id, ttl remaining, uses_remaining).
- [ ] AC-9.5: `DELETE /v1/session/:id/tokens/:token_id` revokes a token immediately.

---

### US-10: Rate limiting

**As a** relay operator,
**I want** per-IP request rate limits on all relay HTTP endpoints,
**So that** a misbehaving client cannot DoS the relay.

**Acceptance Criteria:**
- [ ] AC-10.1: Default limit: 60 requests/minute per IP. Configurable via `CC_RELAY_RATE_LIMIT`.
- [ ] AC-10.2: Requests exceeding the limit return `429 Too Many Requests` with a `Retry-After` header.
- [ ] AC-10.3: WebSocket connections count as 1 request for rate-limiting purposes (the upgrade only).
- [ ] AC-10.4: The relay operator's own localhost address (`127.0.0.1`, `::1`) is exempt from rate limiting.

---

### US-11: CORS support

**As a** web UI or VS Code extension developer,
**I want** the relay to send correct CORS headers,
**So that** browser-based viewers can connect without proxy workarounds.

**Acceptance Criteria:**
- [ ] AC-11.1: `CC_RELAY_CORS_ORIGINS=https://app.example.com,https://vscode.dev` sets allowed origins.
- [ ] AC-11.2: `CC_RELAY_CORS_ORIGINS=*` allows all origins (for development).
- [ ] AC-11.3: When unset, CORS headers are omitted (same-origin only).
- [ ] AC-11.4: Preflight `OPTIONS` requests receive `204 No Content` with correct `Access-Control-Allow-*` headers.

---

### US-12: Heartbeat and dead connection detection

**As a** relay operator,
**I want** dead WebSocket connections to be detected and cleaned up,
**So that** ghost viewers don't consume broadcast slots and memory.

**Acceptance Criteria:**
- [ ] AC-12.1: The relay sends a WebSocket `Ping` frame every 30 s to each viewer.
- [ ] AC-12.2: A viewer that does not respond with `Pong` within 10 s is disconnected and removed from the viewer list.
- [ ] AC-12.3: The viewer client responds to `Ping` frames automatically (handled by `tokio-tungstenite`).
- [ ] AC-12.4: Dead connection cleanup is logged at `DEBUG` level.

---

### US-13: Graceful relay shutdown

**As a** host,
**I want** Ctrl+C on the host to notify viewers before the relay closes,
**So that** viewers see a clean "session ended" message rather than an abrupt drop.

**Acceptance Criteria:**
- [ ] AC-13.1: On SIGINT/SIGTERM, the relay broadcasts `{"type":"SessionEnding","countdown_secs":5}` to all viewers.
- [ ] AC-13.2: After 5 s, the relay closes all WebSocket connections with close code `1001 Going Away`.
- [ ] AC-13.3: The viewer TUI displays a "Remote session ending in Ns…" countdown, then exits.
- [ ] AC-13.4: Graceful shutdown completes within 10 s total; if not, the process force-exits.

---

### US-14: Session lifecycle limits

**As a** relay operator,
**I want** sessions to auto-expire based on duration and inactivity,
**So that** long-running or abandoned sessions don't leak memory indefinitely.

**Acceptance Criteria:**
- [ ] AC-14.1: `CC_SESSION_MAX_HOURS` (default `8`) sets the hard maximum session duration; the session is terminated and viewers notified when exceeded.
- [ ] AC-14.2: `CC_SESSION_IDLE_MINUTES` (default `30`) sets the idle timeout; a session with no `AgentEvent`s for this period is closed.
- [ ] AC-14.3: `CC_MAX_VIEWERS` (default `10`) sets the maximum simultaneous viewers per session; additional connection attempts return `429 {"code":"CAPACITY_EXCEEDED"}`.
- [ ] AC-14.4: Expiry events are recorded in the audit log with reason (`max_duration` | `idle_timeout`).

---

### US-15: Audit logging

**As an** enterprise operator,
**I want** a tamper-evident append-only log of all relay activity,
**So that** I can satisfy compliance requirements (SOC 2, access review).

**Acceptance Criteria:**
- [ ] AC-15.1: Audit events are appended as JSONL to `~/.claude/logs/relay-audit.jsonl`.
- [ ] AC-15.2: Each entry includes: `timestamp` (RFC 3339), `event_type`, `session_id`, `viewer_id` (if applicable), `remote_addr`, `details`.
- [ ] AC-15.3: Logged event types: `SessionCreated`, `SessionEnded`, `ViewerJoined`, `ViewerLeft`, `InputForwarded`, `PermResponse`, `ControlGranted`, `ControlRevoked`, `AuthFailure`, `TokenCreated`, `TokenRevoked`.
- [ ] AC-15.4: The log file is opened in append-only mode; the relay never truncates it.
- [ ] AC-15.5: Audit logging failures (disk full, permission denied) are reported to stderr but do not crash the relay.

---

### US-16: Prometheus metrics

**As an** ops engineer,
**I want** `GET /metrics` to return Prometheus-format metrics,
**So that** I can monitor relay health in Grafana / Datadog.

**Acceptance Criteria:**
- [ ] AC-16.1: `GET /metrics` returns `text/plain; version=0.0.4` Prometheus exposition format.
- [ ] AC-16.2: Exposed metrics include: `relay_active_sessions`, `relay_connected_viewers`, `relay_events_total` (counter), `relay_events_per_session` (gauge), `relay_request_duration_seconds` (histogram), `relay_auth_failures_total`, `relay_uptime_seconds`.
- [ ] AC-16.3: The `/metrics` endpoint is exempt from rate limiting but requires the same bearer token as other endpoints (when auth is enabled).

---

### US-17: Session recording

**As a** developer,
**I want** the full `AgentEvent` stream for a remote session saved to disk,
**So that** I can replay, audit, or debug the session after it ends.

**Acceptance Criteria:**
- [ ] AC-17.1: When `CC_RELAY_RECORD=1`, each event is appended (as JSONL with `seq` + `timestamp`) to `~/.claude/sessions/<id>/remote-events.jsonl`.
- [ ] AC-17.2: The recording is flushed and closed cleanly on session end (both normal and graceful shutdown paths).
- [ ] AC-17.3: `clauderust --replay <session-id>` reads `remote-events.jsonl` and plays events into the TUI at recorded timestamps (1× speed; `--replay-speed 2` for 2×).
- [ ] AC-17.4: Replay mode is read-only; input is disabled.

---

### US-18: Standalone relay mode

**As a** platform engineer,
**I want** to run `clauderust relay` as a standalone process that multiple remote agents can register with,
**So that** I can deploy one relay per team rather than one per agent.

**Acceptance Criteria:**
- [ ] AC-18.1: `clauderust relay` starts the relay server without starting an agent loop.
- [ ] AC-18.2: Agent hosts register via `POST /v1/register` with `{session_id, name, cwd, auth_token}`; the relay creates a session entry and returns a `host_token` for subsequent event pushes.
- [ ] AC-18.3: Agent hosts push events via `POST /v1/session/:id/events` (JSONL body, streamed or batched) authenticated with `host_token`.
- [ ] AC-18.4: All viewer and session management endpoints work identically to embedded-relay mode.
- [ ] AC-18.5: `clauderust --remote --relay ws://relay-host:9000` connects to an external relay instead of starting one embedded.

---

### US-19: Relay configuration file

**As a** relay operator,
**I want** relay settings in `~/.claude/relay.toml`,
**So that** I don't have to pass a dozen env vars on every invocation.

**Acceptance Criteria:**
- [ ] AC-19.1: `~/.claude/relay.toml` is loaded at startup if present; env vars override file values.
- [ ] AC-19.2: Supported keys: `bind_addr`, `auth_token`, `cors_origins`, `rate_limit_rpm`, `max_viewers`, `session_max_hours`, `session_idle_minutes`, `buffer_size`, `record`, `tls_cert`, `tls_key`.
- [ ] AC-19.3: `clauderust relay --config /path/to/relay.toml` loads an explicit config file.
- [ ] AC-19.4: Invalid TOML or unknown keys produce a clear error at startup, not a silent ignore.

---

### US-20: TLS support

**As a** relay operator deploying on a shared or public network,
**I want** the relay to terminate TLS natively,
**So that** I don't require a separate reverse proxy for encryption in transit.

**Acceptance Criteria:**
- [ ] AC-20.1: `CC_RELAY_TLS_CERT` + `CC_RELAY_TLS_KEY` (PEM paths) enable TLS; the relay listens on `wss://`.
- [ ] AC-20.2: Clients connecting to a `wss://` relay URL use TLS automatically.
- [ ] AC-20.3: Self-signed cert warnings are surfaced to the viewer (`WARN: relay TLS cert is self-signed`).
- [ ] AC-20.4: If cert/key files are unreadable, the relay exits with a clear error before binding.

---

### US-21: Host can kick a viewer

**As a** host,
**I want** to forcibly disconnect a specific viewer,
**So that** I can revoke access without restarting the session.

**Acceptance Criteria:**
- [ ] AC-21.1: `DELETE /v1/session/:id/viewers/:viewer_id` disconnects the viewer with close code `1008 Policy Violation`.
- [ ] AC-21.2: The kicked viewer's TUI displays "You have been disconnected by the session host" and exits.
- [ ] AC-21.3: The kick is recorded in the audit log as `ViewerKicked`.

---

### US-22: Health and readiness endpoints

**As a** platform engineer,
**I want** `/health` and `/ready` endpoints,
**So that** load balancers and Kubernetes probes can determine relay status.

**Acceptance Criteria:**
- [ ] AC-22.1: `GET /health` returns `200 {"status":"ok","uptime_secs":N}` while the process is alive; no auth required.
- [ ] AC-22.2: `GET /ready` returns `200 {"status":"ready"}` once the relay is bound and accepting connections; `503` before bind completes.
- [ ] AC-22.3: Both endpoints are exempt from rate limiting.

---

### US-23: Consistent API error format

**As an** API consumer (CLI client, web UI, script),
**I want** all relay error responses to follow a consistent JSON schema,
**So that** I can handle errors programmatically without parsing free-form strings.

**Acceptance Criteria:**
- [ ] AC-23.1: All 4xx / 5xx responses return `Content-Type: application/json` with body `{"error":"<human message>","code":"<SCREAMING_SNAKE>","request_id":"<uuid>"}`.
- [ ] AC-23.2: Defined error codes include: `UNAUTHORIZED`, `TOKEN_EXPIRED`, `NOT_CONTROLLER`, `CAPACITY_EXCEEDED`, `SESSION_NOT_FOUND`, `VIEWER_NOT_FOUND`, `RATE_LIMITED`, `INVALID_REQUEST`.
- [ ] AC-23.3: All relay endpoints include a `X-Request-Id` response header matching the `request_id` in the error body.

---

## Out of Scope

- Multi-agent fan-out (one active host agent per session; standalone relay mode supports multiple sessions, not multiple hosts per session)
- Voice / push-to-talk over the relay
- End-to-end encryption of message content (TLS covers transport; payload encryption is out of scope)
- Web browser TUI (browser viewer requires a separate web client; this spec covers the `clauderust` CLI viewer only)
- Relay clustering / horizontal scaling (single relay instance per deployment)
- Session migration (moving a live session between relays)

---

## Constraints

- Must compile with the existing workspace (`cargo build` clean).
- New dependencies (`axum`, `tokio-tungstenite`, `rustls` or `native-tls`) must not conflict with existing workspace deps.
- Relay runs in the same process as the agent for embedded mode; standalone mode is a separate subcommand.
- Viewer mode reuses the existing `repl.rs` / TUI stack — only the event source and input sink change.
- All new config must be readable from both env vars and `relay.toml`; env vars always win.
- Audit log must never block the relay event loop (async write, best-effort flush).
