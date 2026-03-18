# Design: Remote Sessions

## Overview

The relay is an `axum` HTTP/WebSocket server embedded in the `claude-core` crate.
In **embedded mode** it starts in the same process as the agent loop (`--remote`);
in **standalone mode** it runs independently (`clauderust relay`) and remote agents
register via a REST endpoint.  Viewers connect over WebSocket, receive a
sequenced `AgentEvent` stream, and forward input/perm responses back through
HTTP endpoints.  Authentication, rate limiting, audit logging, Prometheus
metrics, recording, and TLS are all first-class features.

---

## Architecture

### Component Diagram

```
  ┌───────────────────────────────────────────────────────────────────┐
  │  Host process  (clauderust --remote)                              │
  │                                                                   │
  │  ┌──────────────┐   AgentEvent    ┌────────────────────────────┐  │
  │  │  agent_loop  │ ─────────────► │  RelayBridge (remote.rs)   │  │
  │  │  (mpsc tx)   │                │  bridges mpsc → broadcast  │  │
  │  └──────────────┘                └──────────┬─────────────────┘  │
  │                                             │ broadcast::Sender   │
  │  ┌──────────────────────────────────────────▼─────────────────┐  │
  │  │  RelayServer  (relay.rs)                                    │  │
  │  │                                                             │  │
  │  │  GET  /v1/session/:id/stream  ──► WS fan-out to viewers    │  │
  │  │  POST /v1/session/:id/input   ──► mpsc → agent user_rx     │  │
  │  │  POST /v1/session/:id/perm    ──► mpsc → agent perm_rx     │  │
  │  │  POST /v1/session/:id/request-control                      │  │
  │  │  POST /v1/session/:id/grant-control                        │  │
  │  │  POST /v1/session/:id/revoke-control                       │  │
  │  │  POST /v1/session/:id/tokens   ──► issue join tokens       │  │
  │  │  DELETE /v1/session/:id/viewers/:vid ──► kick viewer       │  │
  │  │  GET  /v1/sessions             ──► list sessions           │  │
  │  │  GET  /v1/sessions/:id/viewers ──► list viewers            │  │
  │  │  POST /v1/register             ──► standalone host reg.    │  │
  │  │  POST /v1/session/:id/events   ──► standalone event push   │  │
  │  │  GET  /health                  ──► liveness probe          │  │
  │  │  GET  /ready                   ──► readiness probe         │  │
  │  │  GET  /metrics                 ──► Prometheus              │  │
  │  └──────────────────────────────────────────────────────────┘  │
  └───────────────────────────────────────────────────────────────────┘
              ▲  WebSocket (wss?://host:9000/v1/session/:id/stream)
              │
  ┌───────────┴───────────────────────────────┐
  │  Viewer process  (clauderust --teleport ws://...)               │
  │                                                                 │
  │  ┌──────────────────────────────────────┐                       │
  │  │  RemoteViewer  (remote_viewer.rs)    │                       │
  │  │  - WS client (tokio-tungstenite)     │                       │
  │  │  - deserialize RelayEnvelope         │                       │
  │  │  - feed AgentEvent → TUI channel     │                       │
  │  │  - forward input → POST /input       │                       │
  │  │  - auto-reconnect w/ backoff         │                       │
  │  └──────────────────────────────────────┘                       │
  │  ┌──────────────────────────────────────┐                       │
  │  │  TUI (repl.rs, app.rs)               │  ← unchanged          │
  │  └──────────────────────────────────────┘                       │
  └─────────────────────────────────────────────────────────────────┘
```

### Data Flow — host event to viewer screen

1. `agent_loop` emits `AgentEvent` via `mpsc::UnboundedSender`.
2. `RelayBridge::run()` receives from mpsc, assigns monotonic `seq`, pushes into ring buffer (`VecDeque<(u64, AgentEvent)>`), and broadcasts `RelayEnvelope{seq, event}` via `broadcast::Sender`.
3. Each viewer WebSocket handler receives from `broadcast::Receiver`, serialises `RelayEnvelope` to JSON, sends as `Message::Text`.
4. Viewer `RemoteViewer` deserialises envelope, extracts `AgentEvent`, sends to TUI `tui_tx` channel.
5. TUI renders event identically to local mode.

### Data Flow — viewer input to agent

1. Viewer TUI produces user text via `user_tx` channel.
2. `RemoteViewer` intercepts text, issues `POST /v1/session/:id/input` with `Authorization: Bearer TOKEN`.
3. Relay validates auth + control ownership, forwards to agent's `user_rx` channel.
4. Agent loop processes as normal user input.

---

## New Dependencies

Add to **workspace `Cargo.toml`**:

```toml
axum          = { version = "0.7", features = ["ws", "macros"] }
axum-server   = { version = "0.6", features = ["tls-rustls"] }
rustls-pemfile = "2"
dashmap       = "6"
```

`tokio-tungstenite = "0.24"` already present in workspace (viewer client).

---

## Components and Interfaces

### 1. RelayConfig  (`crates/claude-core/src/relay_config.rs`)

Loaded from `~/.claude/relay.toml` (if present) and overridden by env vars.

```rust
#[derive(Debug, Clone, Deserialize)]
pub struct RelayConfig {
    pub bind_addr: SocketAddr,        // CC_RELAY_URL, default 127.0.0.1:9000
    pub auth_token: Option<String>,   // CC_RELAY_AUTH_TOKEN
    pub cors_origins: Vec<String>,    // CC_RELAY_CORS_ORIGINS (comma-sep)
    pub rate_limit_rpm: u32,          // CC_RELAY_RATE_LIMIT, default 60
    pub max_viewers: usize,           // CC_MAX_VIEWERS, default 10
    pub session_max_hours: u64,       // CC_SESSION_MAX_HOURS, default 8
    pub session_idle_minutes: u64,    // CC_SESSION_IDLE_MINUTES, default 30
    pub buffer_size: usize,           // CC_RELAY_BUFFER_SIZE, default 500
    pub record: bool,                 // CC_RELAY_RECORD, default false
    pub tls_cert: Option<PathBuf>,    // CC_RELAY_TLS_CERT
    pub tls_key: Option<PathBuf>,     // CC_RELAY_TLS_KEY
}

impl RelayConfig {
    pub fn load() -> Result<Self>;    // loads toml then env overrides
}
```

### 2. Relay event types (additions to `crates/claude-core/src/events.rs`)

```rust
/// Envelope wrapping every event sent over the wire.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayEnvelope {
    pub seq: u64,
    pub ts: DateTime<Utc>,
    #[serde(flatten)]
    pub event: RelayEvent,
}

/// All event types that flow over the relay WebSocket.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RelayEvent {
    /// Wraps a normal agent event.
    Agent(AgentEvent),
    /// Relay is shutting down.
    SessionEnding { countdown_secs: u64 },
    /// A viewer requests input control.
    ControlRequest { viewer_id: String },
    /// Control was granted to a viewer.
    ControlGranted { viewer_id: String },
    /// Control was revoked.
    ControlRevoked,
    /// Viewer was kicked by the host.
    ViewerKicked { reason: String },
}
```

### 3. RelayServer  (`crates/claude-core/src/relay.rs`)

Core shared state:

```rust
pub struct SessionState {
    pub session_id: String,
    pub name: Option<String>,
    pub cwd: String,
    pub started_at: DateTime<Utc>,
    pub last_event_at: Arc<Mutex<DateTime<Utc>>>,
    pub event_tx: broadcast::Sender<RelayEnvelope>,
    pub ring_buf: Arc<Mutex<VecDeque<RelayEnvelope>>>,
    pub buf_size: usize,
    pub next_seq: Arc<AtomicU64>,
    pub input_tx: mpsc::UnboundedSender<String>,
    pub perm_tx: mpsc::UnboundedSender<(String, PermissionResponse)>,
    pub host_token: String,           // secret for standalone mode event push
    pub viewers: Arc<RwLock<HashMap<String, ViewerState>>>,
    pub active_controller: Arc<Mutex<Option<String>>>,  // viewer_id or None (= host)
    pub join_tokens: Arc<Mutex<HashMap<String, JoinToken>>>,
    pub record_tx: Option<mpsc::UnboundedSender<RelayEnvelope>>, // for recording
}

pub struct ViewerState {
    pub viewer_id: String,
    pub joined_at: DateTime<Utc>,
    pub mode: ViewerMode,  // Interactive | ReadOnly
    pub remote_addr: SocketAddr,
    pub kick_tx: oneshot::Sender<String>,  // send reason to kick
}

pub struct RelayState {
    pub sessions: Arc<RwLock<HashMap<String, Arc<SessionState>>>>,
    pub config: RelayConfig,
    pub start_time: Instant,
    pub metrics: Arc<RelayMetrics>,
    pub audit_tx: mpsc::UnboundedSender<AuditEvent>,
}

pub struct RelayServer {
    state: Arc<RelayState>,
}

impl RelayServer {
    pub fn new(config: RelayConfig) -> Self;
    pub async fn start(self) -> Result<SocketAddr>;  // returns bound addr
    pub async fn register_session(
        &self,
        session_id: String,
        name: Option<String>,
        cwd: String,
        input_tx: mpsc::UnboundedSender<String>,
        perm_tx: mpsc::UnboundedSender<(String, PermissionResponse)>,
    ) -> Arc<SessionState>;
    pub fn broadcast_event(&self, session_id: &str, event: AgentEvent);
    pub async fn shutdown(&self);  // drains then closes
}
```

**HTTP routes** (axum Router):
| Method | Path | Handler |
|--------|------|---------|
| GET | `/v1/session/:id/stream` | `ws_stream_handler` — upgrades to WS |
| POST | `/v1/session/:id/input` | `input_handler` |
| POST | `/v1/session/:id/perm` | `perm_handler` |
| POST | `/v1/session/:id/request-control` | `request_control_handler` |
| POST | `/v1/session/:id/grant-control` | `grant_control_handler` |
| POST | `/v1/session/:id/revoke-control` | `revoke_control_handler` |
| POST | `/v1/session/:id/tokens` | `create_token_handler` |
| GET | `/v1/session/:id/tokens` | `list_tokens_handler` |
| DELETE | `/v1/session/:id/tokens/:tid` | `revoke_token_handler` |
| DELETE | `/v1/session/:id/viewers/:vid` | `kick_viewer_handler` |
| GET | `/v1/sessions` | `list_sessions_handler` |
| GET | `/v1/sessions/:id/viewers` | `list_viewers_handler` |
| POST | `/v1/register` | `register_handler` (standalone) |
| POST | `/v1/session/:id/events` | `push_events_handler` (standalone) |
| GET | `/health` | `health_handler` |
| GET | `/ready` | `ready_handler` |
| GET | `/metrics` | `metrics_handler` |

**Middleware stack** (tower layers):
1. `CorsLayer` — from `CC_RELAY_CORS_ORIGINS`
2. `RateLimitLayer` — per-IP, backed by `DashMap<IpAddr, RateBucket>`
3. `AuthLayer` — checks `Authorization: Bearer` or `?token=` (skip for `/health`, `/ready`)
4. `RequestIdLayer` — injects `X-Request-Id: uuid`

### 4. RelayBridge  (`crates/claude-core/src/remote.rs`)

Bridges the local `mpsc` agent event channel to the relay's `broadcast` channel.

```rust
pub struct RelayBridge {
    session: Arc<SessionState>,
    event_rx: AgentEventReceiver,
}

impl RelayBridge {
    pub fn new(session: Arc<SessionState>, event_rx: AgentEventReceiver) -> Self;
    pub async fn run(self);  // loop: recv event → assign seq → ring_buf → broadcast → record
}

/// Start the relay server + bridge for embedded (--remote) mode.
pub async fn start_remote_host(
    session_id: String,
    session_name: Option<String>,
    config: RelayConfig,
    event_rx: AgentEventReceiver,
    input_tx: mpsc::UnboundedSender<String>,
    perm_tx: mpsc::UnboundedSender<(String, PermissionResponse)>,
    cwd: String,
) -> Result<Arc<RelayServer>>;
```

### 5. RemoteViewer  (`crates/claude-cli/src/remote_viewer.rs`)

```rust
pub struct RemoteViewerConfig {
    pub ws_url: String,          // ws://host:9000/v1/session/ID/stream
    pub http_base: String,       // http://host:9000
    pub session_id: String,
    pub token: Option<String>,
    pub readonly: bool,
    pub since: Option<u64>,      // for reconnect
}

pub async fn run(
    config: RemoteViewerConfig,
    permission_mode: claude_permissions::PermissionMode,
    cli: &Cli,
) -> Result<()>;
// - sets up TUI (same as repl.rs)
// - spawns ws_receiver task: WS → deserialize → tui_tx
// - spawns input_forwarder task: user_tx → POST /input
// - spawns perm_forwarder task: perm_rx → POST /perm
// - runs TUI event loop
// - auto-reconnect: on WS close, exponential backoff, reconnect with ?since=last_seq
```

### 6. Standalone relay command  (`crates/claude-cli/src/commands/relay.rs`)

```rust
pub async fn run() -> Result<()>;
// - loads RelayConfig
// - starts RelayServer
// - prints bound address
// - waits for SIGINT/SIGTERM → graceful shutdown
```

### 7. CLI wiring  (`crates/claude-cli/src/cli.rs` + `repl.rs`)

`cli.rs` changes:
- `--remote` flag: after normal repl setup, call `start_remote_host()`, print session URL
- `--teleport ws://...`: detect `ws://` / `wss://` prefix → call `remote_viewer::run()` instead of local repl

`repl.rs` changes:
- Extract channel setup into `build_channels()` helper
- In remote path: pass channels to `start_remote_host()`

### 8. Observability sub-components

**Audit logger** (within relay.rs):
```rust
struct AuditEvent { timestamp, event_type, session_id, viewer_id, remote_addr, details }
// background task: mpsc::UnboundedReceiver<AuditEvent> → append to ~/.claude/logs/relay-audit.jsonl
```

**Prometheus metrics** (within relay.rs):
```rust
struct RelayMetrics {
    active_sessions: AtomicU64,
    connected_viewers: AtomicU64,
    events_total: AtomicU64,
    auth_failures: AtomicU64,
    start_time: Instant,
}
// GET /metrics: manual Prometheus text format, no extra crate needed
```

**Session recorder** (within relay.rs):
```rust
// When config.record == true:
// spawn task: mpsc::UnboundedReceiver<RelayEnvelope>
//   → append JSON lines to ~/.claude/sessions/<id>/remote-events.jsonl
```

**Replay** (`crates/claude-cli/src/commands/relay.rs` or new `replay.rs`):
```rust
pub async fn replay(session_id: String, speed: f32) -> Result<()>;
// reads ~/.claude/sessions/<id>/remote-events.jsonl
// feeds events into TUI at original timing * (1/speed)
```

---

## Data Models

### RelayEnvelope (wire format)
| Field | Type | Description |
|-------|------|-------------|
| `seq` | `u64` | Monotonic sequence number per session |
| `ts` | `DateTime<Utc>` | Server timestamp |
| `type` | `string` | Discriminator (from `RelayEvent` serde tag) |
| `...` | varied | Flattened event fields |

### JoinToken
| Field | Type | Description |
|-------|------|-------------|
| `token_id` | `String` | UUID |
| `value` | `String` | Random 32-byte hex |
| `expires_at` | `DateTime<Utc>` | Creation + ttl_secs |
| `max_uses` | `u32` | 0 = unlimited |
| `uses` | `u32` | Current use count |

### API error body
```json
{"error": "human message", "code": "SCREAMING_SNAKE", "request_id": "uuid"}
```

---

## Error Handling

| Scenario | Handling |
|----------|----------|
| Port already in use | `bind()` error caught → `eprintln!("Error: relay port N already in use — set CC_RELAY_URL")` + `process::exit(1)` |
| Auth token missing on request | `401 {"code":"UNAUTHORIZED"}` |
| Join token expired/used | `401 {"code":"TOKEN_EXPIRED"}` |
| Not active controller | `403 {"code":"NOT_CONTROLLER"}` |
| Session not found | `404 {"code":"SESSION_NOT_FOUND"}` |
| Viewer capacity exceeded | `429 {"code":"CAPACITY_EXCEEDED"}` |
| Rate limit exceeded | `429 {"code":"RATE_LIMITED", "Retry-After": N}` |
| Audit log write failure | Log to stderr, continue (non-fatal) |
| Viewer WebSocket drop | Detected by ping timeout (30s+10s); remove from viewer map; revert control if held |
| TLS cert unreadable | Error at startup before bind |
| Session idle timeout | Broadcast `SessionEnding`, close all WS connections, remove session |
| Session max duration | Same as idle timeout, reason = `max_duration` |

---

## Testing Strategy

### Unit Tests

1. `test_pkce_ring_buffer` — push 600 events into buffer of 500; verify only last 500 remain, seq is monotonic.
2. `test_rate_limit_bucket` — simulate 61 requests/min from same IP; verify 61st returns 429.
3. `test_join_token_expiry` — create token with TTL=1s; sleep 2s; verify token rejected.
4. `test_join_token_max_uses` — create token with max_uses=1; use once (OK); use again (401).
5. `test_relay_config_env_override` — set env vars; verify they beat toml values.
6. `test_control_ownership` — two viewers; second viewer posts input without control → 403.
7. `test_relay_envelope_serde` — round-trip `RelayEnvelope` containing each `AgentEvent` variant.
8. `test_prometheus_format` — `metrics_text()` output parses as valid Prometheus exposition.

### Integration Tests

1. `test_embedded_relay_full_flow` — start relay + mock agent, connect viewer, send events, verify viewer receives them in order with correct seq.
2. `test_reconnect_replay` — connect viewer, receive 100 events, disconnect, reconnect with `?since=50`, verify receives events 50–100.
3. `test_graceful_shutdown` — send SIGINT to relay, verify `SessionEnding` broadcast before close.
4. `test_standalone_register_and_push` — start standalone relay, register agent, push events, verify viewer receives them.

---

## Scope Boundaries

### In Scope
- All 23 user stories from requirements.md
- Embedded relay mode (`--remote`)
- Standalone relay mode (`clauderust relay`)
- Viewer mode (`--teleport ws://...`)
- Session replay (`clauderust replay <id>`)
- Auth, join tokens, rate limiting, CORS, TLS
- Heartbeat, graceful shutdown, lifecycle limits
- Audit log, Prometheus metrics, session recording
- Config file (`relay.toml`)

### Out of Scope (Deferred)
- Browser/web TUI viewer
- Relay clustering / HA
- Session migration between relays
- E2E payload encryption
- Voice/push-to-talk
