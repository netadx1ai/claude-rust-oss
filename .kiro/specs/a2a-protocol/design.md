# Design: A2A Protocol Support

## Architecture Overview

```
┌─────────────────────────────────────────────────────────────────┐
│  External Orchestrator (LangGraph, Google ADK, etc.)           │
│   POST / {"method":"tasks/sendSubscribe",...}                  │
│   GET  /.well-known/agent.json                                 │
└────────────────────┬────────────────────────────────────────────┘
                     │ HTTP/JSON-RPC 2.0
                     ▼
┌─────────────────────────────────────────────────────────────────┐
│  A2aServer  (axum, port 8080)                                  │
│  ┌──────────────────────────────────────────────────────────┐  │
│  │  Router                                                  │  │
│  │  GET  /.well-known/agent.json  → agent_card_handler      │  │
│  │  GET  /health                  → health_handler          │  │
│  │  POST /                        → jsonrpc_handler         │  │
│  │    tasks/send          → blocking task run               │  │
│  │    tasks/sendSubscribe → SSE streaming task run          │  │
│  │    tasks/get           → task lookup                     │  │
│  │    tasks/cancel        → abort + state update            │  │
│  └──────────────────────────────────────────────────────────┘  │
│  Middleware: auth (Bearer), request-ID                         │
│                                                                │
│  TaskStore: DashMap<task_id, Arc<A2aTask>>                     │
│  SessionStore: DashMap<session_id, Conversation>               │
└──────────────┬─────────────────────────────────────────────────┘
               │ mpsc channels (same as repl.rs)
               ▼
┌─────────────────────────────────────────────────────────────────┐
│  AgentLoop  (claude-core, same as REPL mode)                   │
│  Produces: AgentEvent stream                                   │
│  Consumes: user messages, permission responses                 │
└─────────────────────────────────────────────────────────────────┘
```

## New Files

### 1. `crates/claude-core/src/a2a_types.rs`
All A2A protocol types (serde-ready). Based on A2A spec v0.2.

```rust
// Agent Card
pub struct AgentCard {
    pub name: String,
    pub description: String,
    pub url: String,
    pub version: String,
    pub capabilities: AgentCapabilities,
    pub authentication: AgentAuthentication,
    pub skills: Vec<AgentSkill>,
}
pub struct AgentCapabilities {
    pub streaming: bool,
    pub push_notifications: bool,
    pub state_transition_history: bool,
}

// Task
pub enum TaskState { Submitted, Working, Completed, Failed, Canceled }

pub struct Task {
    pub id: String,
    pub session_id: Option<String>,
    pub status: TaskStatus,
    pub artifacts: Vec<Artifact>,
    pub history: Option<Vec<Message>>,
    pub metadata: Option<Value>,
}
pub struct TaskStatus {
    pub state: TaskState,
    pub message: Option<Message>,
    pub timestamp: DateTime<Utc>,
}

// Message / Parts
pub struct Message {
    pub role: Role,   // "user" | "agent"
    pub parts: Vec<Part>,
}
pub enum Part {
    Text(TextPart),
    // FilePart and DataPart deferred
}
pub struct TextPart { pub text: String }

// Artifact
pub struct Artifact {
    pub name: Option<String>,
    pub description: Option<String>,
    pub parts: Vec<Part>,
    pub index: u32,
    pub append: Option<bool>,
    pub last_chunk: Option<bool>,
}

// SSE events
pub struct TaskStatusUpdateEvent {
    pub id: String,
    pub status: TaskStatus,
    pub final_: bool,
}
pub struct TaskArtifactUpdateEvent {
    pub id: String,
    pub artifact: Artifact,
}

// JSON-RPC 2.0
pub struct JsonRpcRequest {
    pub jsonrpc: String,   // "2.0"
    pub id: Option<Value>,
    pub method: String,
    pub params: Option<Value>,
}
pub struct JsonRpcResponse<T> {
    pub jsonrpc: String,
    pub id: Option<Value>,
    pub result: Option<T>,
    pub error: Option<JsonRpcError>,
}
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
    pub data: Option<Value>,
}

// Error codes
pub const ERR_PARSE:       i32 = -32700;
pub const ERR_INVALID_REQ: i32 = -32600;
pub const ERR_METHOD:      i32 = -32601;
pub const ERR_PARAMS:      i32 = -32602;
pub const ERR_TASK_NOT_FOUND:  i32 = -32001;
pub const ERR_UNAUTHORIZED:    i32 = -32002;
pub const ERR_TASK_FAILED:     i32 = -32003;
```

### 2. `crates/claude-core/src/a2a.rs`
The A2A server. Reuses axum (already in deps) and AgentLoop (from agent_loop.rs).

```rust
pub struct A2aConfig {
    pub bind_addr: SocketAddr,   // default 127.0.0.1:8080
    pub auth_token: Option<String>,
    pub max_tasks: usize,        // default 10
    pub agent_name: String,
    pub agent_description: String,
    pub model: String,
}

pub struct A2aServer { pub state: Arc<A2aState> }

pub struct A2aState {
    pub config: A2aConfig,
    pub tasks: DashMap<String, Arc<Mutex<A2aTask>>>,
    pub sessions: DashMap<String, Arc<Mutex<Conversation>>>,
    pub ready: AtomicBool,
}

pub struct A2aTask {
    pub id: String,
    pub session_id: Option<String>,
    pub state: TaskState,
    pub artifacts: Vec<Artifact>,
    pub abort: Arc<AtomicBool>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl A2aServer {
    pub fn new(config: A2aConfig) -> Self
    pub async fn start(self: &Arc<Self>) -> Result<SocketAddr>
}
```

**Router:**
```
GET  /.well-known/agent.json  → agent_card_handler (no auth)
GET  /health                   → health_handler (no auth)
POST /                         → jsonrpc_dispatch (auth middleware)
```

**Task execution (shared between send and sendSubscribe):**
- Create `Conversation`, push user message
- Create `(event_tx, event_rx)` channel pair
- Build `AgentLoop` with same config as REPL
- Spawn agent task: runs `agent_loop.run(&mut conversation)`
- Bridge task: reads `AgentEvent` → updates `A2aTask`

**SSE streaming (sendSubscribe):**
- Use `axum::response::sse::Sse` with a `tokio_stream::wrappers::UnboundedReceiverStream`
- Emit `TaskStatusUpdateEvent` on state transitions
- Emit `TaskArtifactUpdateEvent` for each `StreamingText` delta
- Emit final status event with `final: true` on completion

### 3. `crates/claude-cli/src/commands/a2a.rs`
```rust
pub async fn run(port: Option<u16>, host: Option<String>, config_path: Option<PathBuf>) -> Result<()>
```
- Loads `A2aConfig` from file + env
- Starts `A2aServer`
- Waits for SIGINT/SIGTERM
- Calls server shutdown

### 4. Modified files
- `crates/claude-core/src/lib.rs` → add `pub mod a2a; pub mod a2a_types;`
- `crates/claude-cli/src/commands/mod.rs` → add `pub mod a2a;`
- `crates/claude-cli/src/cli.rs` → add `A2a` subcommand

## Data Flow: tasks/sendSubscribe

```
POST / {method: "tasks/sendSubscribe", params: {id, message}}
  │
  ├── Auth middleware checks Bearer token
  ├── Parse JSON-RPC request
  ├── Create A2aTask {state: Submitted}
  ├── Store in tasks map
  ├── Create (sse_tx, sse_rx) unbounded channel
  ├── Send TaskStatusUpdateEvent {state: Working}
  ├── Spawn agent task:
  │     AgentLoop::run() → emits AgentEvent stream
  │     Bridge: StreamingText → TaskArtifactUpdateEvent → sse_tx
  │     Bridge: Completed    → TaskStatusUpdateEvent {state: Completed, final: true} → sse_tx
  │     Bridge: Error        → TaskStatusUpdateEvent {state: Failed, final: true} → sse_tx
  └── Return Sse(UnboundedReceiverStream(sse_rx))
```

## AgentEvent → A2A mapping

| AgentEvent | A2A Event |
|-----------|-----------|
| `TurnStarted` | `TaskStatusUpdateEvent { state: Working }` |
| `StreamingText { text }` | `TaskArtifactUpdateEvent { artifact: { parts: [TextPart(text)], append: true } }` |
| `ToolUseStarted { name }` | `TaskStatusUpdateEvent` with message text `"Using tool: {name}"` |
| `TurnCompleted` | — (suppress, wait for Completed) |
| `Completed` | `TaskStatusUpdateEvent { state: Completed, final: true }` + final artifact |
| `Error { message }` | `TaskStatusUpdateEvent { state: Failed, final: true }` |

## A2aConfig loading

```
~/.claude/a2a.toml  (TOML)
  +
env vars (always override):
  CC_A2A_PORT         → bind_addr.port
  CC_A2A_HOST         → bind_addr.ip
  CC_A2A_AUTH_TOKEN   → auth_token
  CC_A2A_MAX_TASKS    → max_tasks
  CC_A2A_MODEL        → model
```

## Dependencies

All already in workspace:
- `axum = "0.7"` — HTTP server + SSE
- `tokio-stream` — `UnboundedReceiverStream` for SSE
- `dashmap = "6"` — task/session store
- `chrono` — timestamps
- `uuid` — task IDs
- `toml` — config parsing
- `serde_json` — JSON-RPC

## Testing strategy
- Unit: A2aConfig defaults + env override, A2A types serde round-trips, `map_agent_event_to_sse`
- Integration (in `crates/claude-core/tests/a2a_integration.rs`): start server on port 0, POST agent card, POST tasks/send with mock AgentLoop

## Error handling
- JSON-RPC errors returned as `{"jsonrpc":"2.0","error":{"code":N,"message":"..."},"id":...}`
- All handlers return `Json<JsonRpcResponse>` — never raw HTTP errors except auth (401)
- Auth 401: return HTTP 401 + JSON body `{"error":"unauthorized"}`
