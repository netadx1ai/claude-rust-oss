//! A2A (Agent-to-Agent) HTTP server.
//!
//! Implements the Google A2A JSON-RPC protocol over HTTP with optional SSE
//! streaming for real-time task progress. Serves:
//!
//! - `GET  /.well-known/agent.json` — agent card (capability advertisement)
//! - `GET  /health`                 — health check
//! - `POST /`                       — JSON-RPC 2.0 endpoint
//!
//! Supported methods:
//! - `tasks/send`          — run a task, return final result synchronously
//! - `tasks/sendSubscribe` — run a task with SSE streaming of progress
//! - `tasks/get`           — poll task status
//! - `tasks/cancel`        — cancel an in-progress task

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, Sse};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::Router;
use chrono::Utc;
use dashmap::DashMap;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::Mutex;
use tokio_stream::wrappers::UnboundedReceiverStream;

use crate::a2a_types::*;
use crate::agent_loop::{AgentLoop, AgentLoopConfig};
use crate::conversation::Conversation;
use crate::events::AgentEvent;
use claude_api::AnthropicClient;
use claude_config::dirs;
use claude_permissions::PermissionChecker;
use claude_skills::hooks::HookRunner;
use claude_tools::ToolRegistry;

// ── Config ────────────────────────────────────────────────────────────────────

/// Configuration for the A2A server.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct A2aConfig {
    /// Host to bind to. Default: `127.0.0.1`.
    #[serde(default = "default_host")]
    pub host: String,
    /// Port to bind to. Default: `8080`. Use `0` to let the OS pick a free port.
    #[serde(default = "default_port")]
    pub port: u16,
    /// Optional Bearer token for auth. If `None`, auth is disabled.
    pub auth_token: Option<String>,
    /// Maximum concurrent tasks. Default: `10`.
    #[serde(default = "default_max_tasks")]
    pub max_tasks: usize,
    /// Agent display name. Default: `"claude-rust"`.
    #[serde(default = "default_agent_name")]
    pub agent_name: String,
    /// Agent description. Default: generic description.
    #[serde(default = "default_agent_description")]
    pub agent_description: String,
    /// Model to use for the agent loop. Default: `"claude-opus-4-6"`.
    #[serde(default)]
    pub model: Option<String>,
}

fn default_host() -> String {
    "127.0.0.1".to_string()
}
fn default_port() -> u16 {
    8080
}
fn default_max_tasks() -> usize {
    10
}
fn default_agent_name() -> String {
    "claude-rust".to_string()
}
fn default_agent_description() -> String {
    "Claude AI coding assistant (claude-rust)".to_string()
}

impl Default for A2aConfig {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: default_port(),
            auth_token: None,
            max_tasks: default_max_tasks(),
            agent_name: default_agent_name(),
            agent_description: default_agent_description(),
            model: None,
        }
    }
}

impl A2aConfig {
    /// Load configuration from a TOML file, then apply environment variable overrides.
    pub fn load(config_path: Option<PathBuf>) -> Self {
        let path = config_path.unwrap_or_else(|| {
            claude_config::dirs::claude_dir().join("a2a.toml")
        });

        let mut cfg: A2aConfig = match std::fs::read_to_string(&path) {
            Ok(content) => toml::from_str(&content).unwrap_or_default(),
            Err(_) => A2aConfig::default(),
        };

        // Environment variable overrides.
        if let Ok(v) = std::env::var("CC_A2A_HOST") {
            cfg.host = v;
        }
        if let Ok(v) = std::env::var("CC_A2A_PORT") {
            if let Ok(p) = v.parse::<u16>() {
                cfg.port = p;
            }
        }
        if let Ok(v) = std::env::var("CC_A2A_AUTH_TOKEN") {
            cfg.auth_token = Some(v);
        }
        if let Ok(v) = std::env::var("CC_A2A_MAX_TASKS") {
            if let Ok(n) = v.parse::<usize>() {
                cfg.max_tasks = n;
            }
        }
        if let Ok(v) = std::env::var("CC_A2A_MODEL") {
            cfg.model = Some(v);
        }

        cfg
    }
}

// ── Internal task state ───────────────────────────────────────────────────────

/// Internal representation of a task.
pub struct A2aTask {
    pub id: String,
    pub session_id: Option<String>,
    pub state: TaskState,
    pub artifacts: Vec<Artifact>,
    pub abort: Arc<AtomicBool>,
    pub created_at: chrono::DateTime<Utc>,
    pub updated_at: chrono::DateTime<Utc>,
}

impl A2aTask {
    fn new(id: String, session_id: Option<String>) -> Self {
        let now = Utc::now();
        Self {
            id,
            session_id,
            state: TaskState::Submitted,
            artifacts: vec![],
            abort: Arc::new(AtomicBool::new(false)),
            created_at: now,
            updated_at: now,
        }
    }

    fn to_task(&self) -> Task {
        Task {
            id: self.id.clone(),
            session_id: self.session_id.clone(),
            status: TaskStatus {
                state: self.state.clone(),
                message: None,
                timestamp: self.updated_at,
            },
            artifacts: self.artifacts.clone(),
            history: None,
            metadata: None,
        }
    }
}

// ── Server state ──────────────────────────────────────────────────────────────

/// Shared state for the A2A server.
pub struct A2aState {
    pub config: A2aConfig,
    pub tasks: DashMap<String, Arc<Mutex<A2aTask>>>,
    pub sessions: DashMap<String, Arc<Mutex<Conversation>>>,
    pub bound_addr: Mutex<Option<SocketAddr>>,
}

/// The A2A HTTP server.
pub struct A2aServer {
    pub state: Arc<A2aState>,
}

impl A2aServer {
    /// Create a new server with the given config.
    pub fn new(config: A2aConfig) -> Self {
        Self {
            state: Arc::new(A2aState {
                config,
                tasks: DashMap::new(),
                sessions: DashMap::new(),
                bound_addr: Mutex::new(None),
            }),
        }
    }

    /// Bind and start serving. Returns the actual bound address (useful when port 0 is used).
    pub async fn start(self: &Arc<Self>) -> anyhow::Result<SocketAddr> {
        let state = self.state.clone();
        let addr_str = format!("{}:{}", state.config.host, state.config.port);
        let listener = tokio::net::TcpListener::bind(&addr_str)
            .await
            .map_err(|e| anyhow::anyhow!("Failed to bind {}: {}", addr_str, e))?;
        let addr = listener.local_addr()?;
        *state.bound_addr.lock().await = Some(addr);

        let app = Router::new()
            .route("/.well-known/agent.json", get(agent_card_handler))
            .route("/health", get(health_handler))
            .route("/", post(jsonrpc_handler))
            .with_state(state);

        tokio::spawn(async move {
            axum::serve(listener, app).await.ok();
        });

        Ok(addr)
    }
}

// ── Auth helper ───────────────────────────────────────────────────────────────

fn check_auth(state: &A2aState, headers: &HeaderMap) -> bool {
    match &state.config.auth_token {
        None => true,
        Some(token) => headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.strip_prefix("Bearer ").map(|t| t == token).unwrap_or(false))
            .unwrap_or(false),
    }
}

fn auth_error() -> (StatusCode, axum::Json<serde_json::Value>) {
    (
        StatusCode::UNAUTHORIZED,
        axum::Json(serde_json::json!({"error": "unauthorized"})),
    )
}

// ── Handlers ──────────────────────────────────────────────────────────────────

async fn agent_card_handler(
    State(state): State<Arc<A2aState>>,
) -> axum::Json<AgentCard> {
    let addr = state
        .bound_addr
        .lock()
        .await
        .map(|a| format!("http://{}", a))
        .unwrap_or_else(|| format!("http://{}:{}", state.config.host, state.config.port));

    let schemes = if state.config.auth_token.is_some() {
        vec!["bearer".to_string()]
    } else {
        vec![]
    };

    axum::Json(AgentCard {
        name: state.config.agent_name.clone(),
        description: state.config.agent_description.clone(),
        url: addr,
        version: env!("CARGO_PKG_VERSION").to_string(),
        capabilities: AgentCapabilities {
            streaming: true,
            push_notifications: false,
            state_transition_history: false,
        },
        authentication: AgentAuthentication { schemes },
        skills: vec![AgentSkill {
            id: "code-assistance".to_string(),
            name: "Code Assistance".to_string(),
            description: "General-purpose AI coding assistant powered by Claude".to_string(),
        }],
    })
}

async fn health_handler(
    State(state): State<Arc<A2aState>>,
) -> axum::Json<serde_json::Value> {
    let active = state
        .tasks
        .iter()
        .filter(|e| {
            e.value()
                .try_lock()
                .map(|t| {
                    !matches!(
                        t.state,
                        TaskState::Completed | TaskState::Failed | TaskState::Canceled
                    )
                })
                .unwrap_or(true) // conservative: assume active if locked
        })
        .count();
    axum::Json(serde_json::json!({"status": "ok", "tasks": active}))
}

async fn jsonrpc_handler(
    State(state): State<Arc<A2aState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> axum::response::Response {
    if !check_auth(&state, &headers) {
        return auth_error().into_response();
    }

    let req: JsonRpcRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(_) => {
            let resp = JsonRpcResponse::<Value>::err(
                None,
                JsonRpcError::new(ERR_PARSE, "Parse error"),
            );
            return axum::Json(resp).into_response();
        }
    };

    let id = req.id.clone();

    match req.method.as_str() {
        "tasks/send" => handle_tasks_send(state, id, req.params).await.into_response(),
        "tasks/sendSubscribe" => {
            handle_tasks_send_subscribe(state, id, req.params)
                .await
                .into_response()
        }
        "tasks/get" => handle_tasks_get(state, id, req.params).await.into_response(),
        "tasks/cancel" => handle_tasks_cancel(state, id, req.params).await.into_response(),
        _ => {
            let resp = JsonRpcResponse::<Value>::err(
                id,
                JsonRpcError::new(ERR_METHOD, format!("Method not found: {}", req.method)),
            );
            axum::Json(resp).into_response()
        }
    }
}

// ── tasks/send ────────────────────────────────────────────────────────────────

async fn handle_tasks_send(
    state: Arc<A2aState>,
    id: Option<Value>,
    params: Option<Value>,
) -> impl IntoResponse {
    let params: TaskSendParams = match parse_params(params) {
        Ok(p) => p,
        Err(e) => return axum::Json(JsonRpcResponse::<Task>::err(id, e)).into_response(),
    };

    let task_id = params.id.clone();
    let session_id = params.session_id.clone();

    let conv_arc = get_or_create_session(&state, session_id.as_deref(), &task_id);
    {
        let mut conv = conv_arc.lock().await;
        append_message_to_conversation(&mut conv, &params.message);
    }

    let a2a_task = Arc::new(Mutex::new(A2aTask::new(task_id.clone(), session_id)));
    state.tasks.insert(task_id.clone(), a2a_task.clone());

    let result = run_agent(state.clone(), conv_arc, a2a_task.clone()).await;

    let mut task = a2a_task.lock().await;
    match result {
        Ok(response_text) => {
            task.state = TaskState::Completed;
            task.updated_at = Utc::now();
            task.artifacts = vec![Artifact {
                name: None,
                description: None,
                parts: vec![Part::Text(TextPart {
                    text: response_text,
                })],
                index: 0,
                append: None,
                last_chunk: Some(true),
            }];
            axum::Json(JsonRpcResponse::ok(id, task.to_task())).into_response()
        }
        Err(e) => {
            task.state = TaskState::Failed;
            task.updated_at = Utc::now();
            axum::Json(JsonRpcResponse::<Task>::err(
                id,
                JsonRpcError::new(ERR_TASK_FAILED, e),
            ))
            .into_response()
        }
    }
}

// ── tasks/sendSubscribe ───────────────────────────────────────────────────────

async fn handle_tasks_send_subscribe(
    state: Arc<A2aState>,
    id: Option<Value>,
    params: Option<Value>,
) -> impl IntoResponse {
    let params: TaskSendParams = match parse_params(params) {
        Ok(p) => p,
        Err(e) => {
            return axum::Json(JsonRpcResponse::<Value>::err(id, e)).into_response();
        }
    };

    let task_id = params.id.clone();
    let session_id = params.session_id.clone();

    let conv_arc = get_or_create_session(&state, session_id.as_deref(), &task_id);
    {
        let mut conv = conv_arc.lock().await;
        append_message_to_conversation(&mut conv, &params.message);
    }

    let a2a_task = Arc::new(Mutex::new(A2aTask::new(task_id.clone(), session_id)));
    state.tasks.insert(task_id.clone(), a2a_task.clone());

    let (sse_tx, sse_rx) = tokio::sync::mpsc::unbounded_channel::<Result<Event, std::convert::Infallible>>();

    // Emit initial "working" status.
    {
        let mut task = a2a_task.lock().await;
        task.state = TaskState::Working;
        task.updated_at = Utc::now();
    }
    send_status_event(&sse_tx, &task_id, TaskState::Working, None, false);

    // Spawn background agent task.
    let state_clone = state.clone();
    let task_id_clone = task_id.clone();
    let sse_tx_clone = sse_tx.clone();
    let a2a_task_clone = a2a_task.clone();

    tokio::spawn(async move {
        let result = run_agent_streaming(
            state_clone,
            conv_arc,
            a2a_task_clone.clone(),
            task_id_clone.clone(),
            sse_tx_clone.clone(),
        )
        .await;

        let (final_state, error_text) = match result {
            Ok(_) => (TaskState::Completed, None),
            Err(e) => (TaskState::Failed, Some(e)),
        };

        {
            let mut task = a2a_task_clone.lock().await;
            task.state = final_state.clone();
            task.updated_at = Utc::now();
        }

        let error_msg = error_text.map(|text| Message {
            role: Role::Agent,
            parts: vec![Part::Text(TextPart { text })],
        });
        send_status_event(&sse_tx_clone, &task_id_clone, final_state, error_msg, true);
    });

    let stream = UnboundedReceiverStream::new(sse_rx);
    Sse::new(stream)
        .keep_alive(
            axum::response::sse::KeepAlive::new().interval(Duration::from_secs(15)),
        )
        .into_response()
}

// ── tasks/get ─────────────────────────────────────────────────────────────────

async fn handle_tasks_get(
    state: Arc<A2aState>,
    id: Option<Value>,
    params: Option<Value>,
) -> impl IntoResponse {
    let params: TaskGetParams = match parse_params(params) {
        Ok(p) => p,
        Err(e) => return axum::Json(JsonRpcResponse::<Task>::err(id, e)).into_response(),
    };

    match state.tasks.get(&params.id) {
        Some(task_arc) => {
            let task = task_arc.lock().await;
            axum::Json(JsonRpcResponse::ok(id, task.to_task())).into_response()
        }
        None => axum::Json(JsonRpcResponse::<Task>::err(
            id,
            JsonRpcError::new(ERR_TASK_NOT_FOUND, "Task not found"),
        ))
        .into_response(),
    }
}

// ── tasks/cancel ──────────────────────────────────────────────────────────────

async fn handle_tasks_cancel(
    state: Arc<A2aState>,
    id: Option<Value>,
    params: Option<Value>,
) -> impl IntoResponse {
    let params: TaskCancelParams = match parse_params(params) {
        Ok(p) => p,
        Err(e) => return axum::Json(JsonRpcResponse::<Task>::err(id, e)).into_response(),
    };

    match state.tasks.get(&params.id) {
        Some(task_arc) => {
            let mut task = task_arc.lock().await;
            if !matches!(
                task.state,
                TaskState::Completed | TaskState::Failed | TaskState::Canceled
            ) {
                task.abort.store(true, Ordering::Relaxed);
                task.state = TaskState::Canceled;
                task.updated_at = Utc::now();
            }
            axum::Json(JsonRpcResponse::ok(id, task.to_task())).into_response()
        }
        None => axum::Json(JsonRpcResponse::<Task>::err(
            id,
            JsonRpcError::new(ERR_TASK_NOT_FOUND, "Task not found"),
        ))
        .into_response(),
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn parse_params<T: for<'de> Deserialize<'de>>(params: Option<Value>) -> Result<T, JsonRpcError> {
    let p = params.ok_or_else(|| JsonRpcError::new(ERR_PARAMS, "Missing params"))?;
    serde_json::from_value(p)
        .map_err(|e| JsonRpcError::new(ERR_PARAMS, format!("Invalid params: {}", e)))
}

fn get_or_create_session(
    state: &A2aState,
    session_id: Option<&str>,
    task_id: &str,
) -> Arc<Mutex<Conversation>> {
    let key = session_id.unwrap_or(task_id).to_string();
    state
        .sessions
        .entry(key.clone())
        .or_insert_with(|| Arc::new(Mutex::new(Conversation::new(key))))
        .clone()
}

fn append_message_to_conversation(conv: &mut Conversation, message: &Message) {
    let text = message
        .parts
        .iter()
        .filter_map(|p| match p {
            Part::Text(t) => Some(t.text.as_str()),
        })
        .collect::<Vec<_>>()
        .join("\n");
    conv.push_user(text);
}

fn send_status_event(
    tx: &tokio::sync::mpsc::UnboundedSender<Result<Event, std::convert::Infallible>>,
    task_id: &str,
    state: TaskState,
    message: Option<Message>,
    final_: bool,
) {
    let event = TaskStatusUpdateEvent {
        id: task_id.to_string(),
        status: TaskStatus {
            state,
            message,
            timestamp: Utc::now(),
        },
        final_,
    };
    let _ = tx.send(Ok(Event::default()
        .event("TaskStatusUpdateEvent")
        .data(serde_json::to_string(&event).unwrap_or_default())));
}

fn send_artifact_event(
    tx: &tokio::sync::mpsc::UnboundedSender<Result<Event, std::convert::Infallible>>,
    task_id: &str,
    text: &str,
    index: u32,
    last_chunk: bool,
) {
    let event = TaskArtifactUpdateEvent {
        id: task_id.to_string(),
        artifact: Artifact {
            name: None,
            description: None,
            parts: vec![Part::Text(TextPart {
                text: text.to_string(),
            })],
            index,
            append: Some(true),
            last_chunk: Some(last_chunk),
        },
    };
    let _ = tx.send(Ok(Event::default()
        .event("TaskArtifactUpdateEvent")
        .data(serde_json::to_string(&event).unwrap_or_default())));
}

// ── Agent execution ───────────────────────────────────────────────────────────

/// Run the agent synchronously (for `tasks/send`).
///
/// Creates a real AgentLoop instance and runs it to process the user's request.
async fn run_agent(
    state: Arc<A2aState>,
    conv_arc: Arc<Mutex<Conversation>>,
    a2a_task: Arc<Mutex<A2aTask>>,
) -> Result<String, String> {
    let abort = {
        let task = a2a_task.lock().await;
        task.abort.clone()
    };

    if abort.load(Ordering::Relaxed) {
        return Err("Task was canceled before execution".to_string());
    }

    // Extract the last user message from the conversation.
    let user_text = {
        let conv = conv_arc.lock().await;
        extract_last_user_text(&conv)
    };

    if user_text.trim().is_empty() {
        return Err("No user message found in conversation".to_string());
    }

    // Build the agent loop configuration.
    let model = state
        .config
        .model
        .clone()
        .unwrap_or_else(|| "claude-opus-4-6".to_string());

    let cwd = std::env::current_dir().map_err(|e| format!("Failed to get cwd: {}", e))?;
    
    let config = AgentLoopConfig {
        model: model.clone(),
        max_turns: 10, // Limit turns for A2A tasks
        system_prompt: claude_api::request::SystemPrompt::Text(String::new()),
        tool_definitions: vec![], // Use default tools
        compaction: crate::compaction::CompactionConfig::default(),
        max_output_tokens: 4096,
        cwd,
        os: std::env::consts::OS.to_string(),
        shell: std::env::var("SHELL").unwrap_or_else(|_| "bash".to_string()),
        session_id: format!("a2a-{}", Utc::now().timestamp()),
        effort_level: None,
    };

    // Create API client (using default auth from config).
    let api_config = claude_api::ClientConfig::default();
    let client = Arc::new(AnthropicClient::new(api_config));
    
    // Create permission checker that allows all operations.
    let permission_checker = Arc::new(PermissionChecker::new(
        claude_permissions::PermissionMode::BypassPermissions,
        vec![],
    ));
    
    // Create hook runner with no hooks.
    let hook_runner = Arc::new(HookRunner::empty());
    
    // Create event channel for agent events (we'll collect them but not stream).
    let (event_tx, mut event_rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
    
    // Create tool registry with builtin tools.
    let tool_registry = Arc::new(claude_tools::register_builtin_tools());

    // Create the agent loop.
    let agent_loop = AgentLoop::new(
        config,
        client,
        claude_api::RetryConfig::default(),
        permission_checker,
        hook_runner,
        abort.clone(),
        event_tx,
        tool_registry,
    );

    // Run the agent loop with the conversation.
    let mut conv = conv_arc.lock().await;
    let _result = agent_loop.run(&mut conv).await;
    
    // Drop the lock so we can read the conversation.
    drop(conv);

    // Check if the loop was aborted.
    if abort.load(Ordering::Relaxed) {
        return Err("Task was canceled during execution".to_string());
    }

    // Extract the assistant's response from the conversation.
    let response = {
        let conv = conv_arc.lock().await;
        extract_last_assistant_text(&conv)
    };

    Ok(response.unwrap_or_else(|| format!("[Agent completed with model {}]", model)))
}

/// Run the agent with SSE streaming (for `tasks/sendSubscribe`).
///
/// Emits `TaskArtifactUpdateEvent` SSE events for each chunk of output, and
/// `TaskStatusUpdateEvent` for tool-use progress. The final status event is
/// emitted by the caller after this function returns.
async fn run_agent_streaming(
    state: Arc<A2aState>,
    conv_arc: Arc<Mutex<Conversation>>,
    a2a_task: Arc<Mutex<A2aTask>>,
    task_id: String,
    sse_tx: tokio::sync::mpsc::UnboundedSender<Result<Event, std::convert::Infallible>>,
) -> Result<String, String> {
    let abort = {
        let task = a2a_task.lock().await;
        task.abort.clone()
    };

    if abort.load(Ordering::Relaxed) {
        return Err("Task was canceled before execution".to_string());
    }

    let user_text = {
        let conv = conv_arc.lock().await;
        extract_last_user_text(&conv)
    };

    if user_text.trim().is_empty() {
        return Err("No user message found in conversation".to_string());
    }

    // Build the agent loop configuration.
    let model = state
        .config
        .model
        .clone()
        .unwrap_or_else(|| "claude-opus-4-6".to_string());

    let cwd = std::env::current_dir().map_err(|e| format!("Failed to get cwd: {}", e))?;
    
    let config = AgentLoopConfig {
        model: model.clone(),
        max_turns: 10,
        system_prompt: claude_api::request::SystemPrompt::Text(String::new()),
        tool_definitions: vec![],
        compaction: crate::compaction::CompactionConfig::default(),
        max_output_tokens: 4096,
        cwd,
        os: std::env::consts::OS.to_string(),
        shell: std::env::var("SHELL").unwrap_or_else(|_| "bash".to_string()),
        session_id: format!("a2a-{}", Utc::now().timestamp()),
        effort_level: None,
    };

    let api_config = claude_api::ClientConfig::default();
    let client = Arc::new(AnthropicClient::new(api_config));
    let permission_checker = Arc::new(PermissionChecker::new(
        claude_permissions::PermissionMode::BypassPermissions,
        vec![],
    ));
    let hook_runner = Arc::new(HookRunner::empty());
    let tool_registry = Arc::new(claude_tools::register_builtin_tools());

    // Create event channel for agent events - forward to SSE.
    let (event_tx, mut event_rx) = tokio::sync::mpsc::unbounded_channel::<AgentEvent>();
    
    let agent_loop = AgentLoop::new(
        config,
        client,
        claude_api::RetryConfig::default(),
        permission_checker,
        hook_runner,
        abort.clone(),
        event_tx,
        tool_registry,
    );

    // Spawn a task to forward agent events to SSE.
    let sse_tx_clone = sse_tx.clone();
    let task_id_clone = task_id.clone();
    let forward_handle = tokio::spawn(async move {
        let mut artifact_index: u32 = 0;
        while let Some(event) = event_rx.recv().await {
            match event {
                AgentEvent::StreamingText { text, .. } => {
                    // Send text chunks as artifacts.
                    send_artifact_event(&sse_tx_clone, &task_id_clone, &text, artifact_index, false);
                    artifact_index += 1;
                }
                AgentEvent::ToolUseStarted { name, input, .. } => {
                    // Send tool use as status update.
                    let msg = Message {
                        role: Role::Agent,
                        parts: vec![Part::Text(TextPart { text: format!("Using tool: {} with input: {}", name, input) })],
                    };
                    send_status_event(&sse_tx_clone, &task_id_clone, TaskState::Working, Some(msg), false);
                }
                _ => {} // Ignore other events for now
            }
        }
    });

    // Run the agent loop.
    let mut conv = conv_arc.lock().await;
    let _result = agent_loop.run(&mut conv).await;
    drop(conv);

    // Wait for event forwarding to complete.
    let _ = forward_handle.await;

    if abort.load(Ordering::Relaxed) {
        return Err("Task was canceled during execution".to_string());
    }

    // Extract the assistant's response.
    let response = {
        let conv = conv_arc.lock().await;
        extract_last_assistant_text(&conv)
    };

    Ok(response.unwrap_or_else(|| format!("[Agent completed with model {}]", model)))
}

/// Extract the text of the last user message from a conversation.
fn extract_last_user_text(conv: &Conversation) -> String {
    use claude_api::types::Role as ApiRole;

    conv.api_messages()
        .iter()
        .rev()
        .find(|m| m.role == ApiRole::User)
        .map(|m| {
            m.content
                .iter()
                .filter_map(|b| {
                    if let claude_api::types::ContentBlock::Text(t) = b {
                        Some(t.text.as_str())
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_else(|| "(empty)".to_string())
}

/// Extract the text of the last assistant message from a conversation.
fn extract_last_assistant_text(conv: &Conversation) -> Option<String> {
    use claude_api::types::Role as ApiRole;

    conv.api_messages()
        .iter()
        .rev()
        .find(|m| m.role == ApiRole::Assistant)
        .map(|m| {
            m.content
                .iter()
                .filter_map(|b| {
                    if let claude_api::types::ContentBlock::Text(t) = b {
                        Some(t.text.as_str())
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
}
