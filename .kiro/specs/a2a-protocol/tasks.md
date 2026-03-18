# Tasks: A2A Protocol Support

## Agent A — Types + Core lib wiring

- [x] **T-01**: Create `crates/claude-core/src/a2a_types.rs`
  - All A2A types: AgentCard, AgentCapabilities, AgentAuthentication, AgentSkill
  - Task, TaskState, TaskStatus, A2aTask (internal)
  - Message, Role, Part, TextPart, Artifact
  - TaskStatusUpdateEvent, TaskArtifactUpdateEvent
  - JsonRpcRequest, JsonRpcResponse, JsonRpcError + error code constants
  - Full serde derives with rename_all = "camelCase" where needed
  - Satisfies: US-2 (agent card), US-3 (task obj), US-4 (SSE events), US-7 (error codes)

- [x] **T-02**: Update `crates/claude-core/src/lib.rs`
  - Add `pub mod a2a;` and `pub mod a2a_types;`
  - Satisfies: build wiring

- [x] **T-03**: Add `axum`, `tokio-stream`, `dashmap`, `uuid` to `crates/claude-core/Cargo.toml`
  - These are already in workspace; just add feature flags if missing
  - Satisfies: A2a server dependencies

## Agent B — A2A Server (main implementation)

- [x] **T-04**: Create `crates/claude-core/src/a2a.rs` — A2aConfig + loading
  - `A2aConfig` struct with bind_addr, auth_token, max_tasks, agent_name, agent_description, model
  - `A2aConfig::load()` reads `~/.claude/a2a.toml` then applies env-var overrides
  - Env vars: CC_A2A_PORT, CC_A2A_HOST, CC_A2A_AUTH_TOKEN, CC_A2A_MAX_TASKS, CC_A2A_MODEL
  - Satisfies: US-9

- [x] **T-05**: Add `A2aServer`, `A2aState` structs to `a2a.rs`
  - `A2aState`: config, tasks: DashMap<String, Arc<Mutex<A2aTask>>>, sessions: DashMap<...>, ready: AtomicBool
  - `A2aTask` internal struct: id, session_id, state, artifacts, abort: Arc<AtomicBool>, created_at, updated_at
  - `A2aServer::new()` and `A2aServer::start() -> Result<SocketAddr>`
  - Satisfies: US-1, US-5, US-6

- [x] **T-06**: Implement axum router with all routes
  - `GET /.well-known/agent.json` → agent_card_handler (no auth)
  - `GET /health` → health_handler (no auth)
  - `POST /` → jsonrpc_dispatch (auth middleware)
  - Auth middleware: checks Bearer token if CC_A2A_AUTH_TOKEN set → 401 if mismatch
  - Satisfies: US-2, US-7, US-10

- [x] **T-07**: Implement `agent_card_handler`
  - Returns AgentCard JSON with name, description, url (bound address), version, capabilities
  - capabilities.streaming = true, pushNotifications = false, stateTransitionHistory = false
  - Lists one skill: code-assistance
  - authentication.schemes = ["bearer"] if token configured, else []
  - Satisfies: AC-2.1..2.7

- [x] **T-08**: Implement `health_handler`
  - Returns `{"status":"ok","tasks":N}` where N = active (non-completed) task count
  - HTTP 200
  - Satisfies: AC-10.1, AC-10.2

- [x] **T-09**: Implement `tasks/send` handler (blocking)
  - Parse TaskSendParams (id, sessionId?, message)
  - Create A2aTask {state: Submitted}, store in tasks map
  - Create Conversation, push user message
  - Run AgentLoop synchronously (block until Completed/Error)
  - Build final Task response with artifacts
  - Return JsonRpcResponse<Task>
  - Satisfies: US-3, AC-3.1..3.7

- [x] **T-10**: Implement `tasks/sendSubscribe` handler (SSE streaming)
  - Create (sse_tx, sse_rx) unbounded channel
  - Emit TaskStatusUpdateEvent {state: Working}
  - Spawn agent task: AgentLoop → bridge AgentEvent → sse_tx
  - Return Sse(UnboundedReceiverStream(sse_rx)) with Content-Type: text/event-stream
  - AgentEvent mapping: StreamingText → TaskArtifactUpdateEvent (append: true)
  - Completed → TaskStatusUpdateEvent {state: Completed, final: true} then close
  - Error → TaskStatusUpdateEvent {state: Failed, final: true} then close
  - Satisfies: US-4, AC-4.1..4.7

- [x] **T-11**: Implement `tasks/get` handler
  - Look up task by id in tasks map
  - Return Task or JsonRpcError(-32001, "task not found")
  - Satisfies: US-5, AC-5.1..5.3

- [x] **T-12**: Implement `tasks/cancel` handler
  - Look up task; set abort flag; update state to Canceled
  - Already-completed task: return unchanged (idempotent)
  - Unknown id: -32001 error
  - Satisfies: US-6, AC-6.1..6.3

- [x] **T-13**: Implement multi-turn session support
  - tasks/send with existing sessionId: fetch/create Conversation from sessions map
  - Append new user message to existing conversation
  - Satisfies: US-8, AC-8.1..8.3

- [x] **T-14**: Add integration tests `crates/claude-core/tests/a2a_integration.rs`
  - Test: GET /.well-known/agent.json returns valid AgentCard
  - Test: GET /health returns {status:ok}
  - Test: POST tasks/get with unknown id → -32001
  - Test: auth 401 on missing token, 200 on correct token
  - Test: JSON-RPC parse error → -32700
  - Test: missing params → -32602
  - Use port 0 for each test to avoid port conflicts
  - Satisfies: Testing strategy from design.md

## Agent C — CLI wiring

- [x] **T-15**: Create `crates/claude-cli/src/commands/a2a.rs`
  - `pub async fn run(port: Option<u16>, host: Option<String>, config_path: Option<PathBuf>) -> Result<()>`
  - Load A2aConfig (apply port/host CLI overrides on top)
  - Start A2aServer, print `A2A agent listening on http://HOST:PORT` to stderr
  - Wait for SIGINT/SIGTERM with tokio::signal
  - Satisfies: US-1, AC-1.1..1.6

- [x] **T-16**: Update `crates/claude-cli/src/commands/mod.rs`
  - Add `pub mod a2a;`
  - Satisfies: build wiring

- [x] **T-17**: Update `crates/claude-cli/src/cli.rs`
  - Add `A2a` subcommand to Commands enum with --port, --host, --config flags
  - Wire in match arm calling `commands::a2a::run()`
  - Satisfies: US-1, AC-1.1..1.3

- [x] **T-18**: Update `crates/claude-cli/Cargo.toml`
  - Add `claude-core` dependency if not already present (for A2aServer, A2aConfig)
  - Satisfies: build wiring
