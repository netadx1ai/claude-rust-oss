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
use crate::agent_loop::{AgentLoop, AgentLoopConfig, ExitReason};
use crate::conversation::Conversation;
use crate::events;

use claude_api::request::SystemPrompt;
use claude_api::{AnyClient, AnthropicClient, RetryConfig, ToolDefinition};
use claude_api::client::ClientConfig;
use claude_permissions::PermissionChecker;
use claude_skills::hooks::HookRunner;
use claude_tools::{ToolPromptContext, ToolRegistry};

// ── Per-task overrides ───────────────────────────────────────────────────────

/// Per-task overrides extracted from optional metadata JSON.
struct TaskOverrides {
    cwd: Option<PathBuf>,
    system_prompt: Option<String>,
    max_turns: Option<u32>,
    #[allow(dead_code)]
    project_id: Option<String>,
    session_id: Option<String>,
}

fn extract_task_overrides(metadata: &Option<Value>) -> TaskOverrides {
    let meta = match metadata {
        Some(Value::Object(m)) => m,
        _ => {
            return TaskOverrides {
                cwd: None,
                system_prompt: None,
                max_turns: None,
                project_id: None,
                session_id: None,
            }
        }
    };
    TaskOverrides {
        cwd: meta.get("cwd").and_then(|v| v.as_str()).map(PathBuf::from),
        system_prompt: meta
            .get("system_prompt")
            .and_then(|v| v.as_str())
            .map(String::from),
        max_turns: meta
            .get("max_turns")
            .and_then(|v| v.as_u64())
            .map(|n| n as u32),
        project_id: meta
            .get("project_id")
            .and_then(|v| v.as_str())
            .map(String::from),
        session_id: meta
            .get("session_id")
            .and_then(|v| v.as_str())
            .map(String::from),
    }
}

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

/// Shared state for the A2A server — includes real agent infrastructure.
pub struct A2aState {
    pub config: A2aConfig,
    pub tasks: DashMap<String, Arc<Mutex<A2aTask>>>,
    pub sessions: DashMap<String, Arc<Mutex<Conversation>>>,
    pub bound_addr: Mutex<Option<SocketAddr>>,
    // Agent infrastructure (shared across tasks)
    pub api_client: Arc<AnyClient>,
    pub tool_registry: Arc<ToolRegistry>,
    pub tool_definitions: Vec<ToolDefinition>,
    pub permission_checker: Arc<PermissionChecker>,
    pub hook_runner: Arc<HookRunner>,
    pub system_prompt: String,
    pub cwd: PathBuf,
    pub project_dir: PathBuf,
    pub os: String,
    pub shell: String,
}

/// The A2A HTTP server.
pub struct A2aServer {
    pub state: Arc<A2aState>,
}

impl A2aServer {
    /// Create a new server with the given config, resolving auth and building agent infrastructure.
    pub async fn new(config: A2aConfig) -> anyhow::Result<Self> {
        // Resolve authentication
        let auth = claude_config::auth::resolve_auth().await
            .map_err(|e| anyhow::anyhow!("no auth credentials: {}. Set CC_API_KEY or run `clauderust login`.", e))?;

        let auth_method = match auth.method {
            claude_config::auth::AuthMethod::ApiKey => claude_api::ClientAuthMethod::ApiKey,
            _ => claude_api::ClientAuthMethod::Bearer,
        };

        let base_url = claude_config::env::EnvVars::api_base_url()
            .unwrap_or_else(|| "https://api.anthropic.com".to_string());

        let api_client = Arc::new(AnyClient::Anthropic(AnthropicClient::new(ClientConfig {
            api_key: auth.token.clone(),
            auth_method,
            base_url,
            ..ClientConfig::default()
        })));

        // Tool registry
        let tool_registry = Arc::new(claude_tools::register_builtin_tools());
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/tmp"));

        // Load settings for workspace_local support.
        let workspace_local = claude_config::settings::SettingsManager::load(&cwd)
            .ok()
            .map(|sm| sm.merged.workspace_local.unwrap_or(false))
            .unwrap_or(false);
        let project_dir = claude_config::dirs::resolve_project_dir(&cwd, workspace_local);
        claude_config::dirs::ensure_project_dirs(&project_dir).ok();
        let os = std::env::consts::OS.to_string();
        let shell = std::env::var("SHELL")
            .unwrap_or_else(|_| "/bin/sh".to_string())
            .rsplit('/')
            .next()
            .unwrap_or("sh")
            .to_string();

        let prompt_ctx = ToolPromptContext {
            cwd: cwd.clone(),
            os: os.clone(),
            shell: shell.clone(),
            has_mcp_tools: false,
        };

        let cwd_str = cwd.display().to_string();
        let tool_definitions: Vec<ToolDefinition> = tool_registry
            .iter()
            .filter(|t| t.is_enabled() && !t.should_defer())
            .map(|t| {
                let base_description = t.prompt(&prompt_ctx);
                let enriched = claude_prompt::builder::enrich_tool_description(
                    t.name(), &base_description, &cwd_str,
                );
                ToolDefinition {
                    name: t.name().to_string(),
                    description: Some(enriched),
                    input_schema: t.input_schema(),
                    cache_control: None,
                }
            })
            .collect();

        // Permission checker — bypass for A2A (server-side execution).
        let permission_checker = Arc::new(PermissionChecker::new(
            claude_permissions::PermissionMode::BypassPermissions,
            vec![],
        ));

        let hook_runner = Arc::new(HookRunner::empty());

        // Build system prompt.
        let system_prompt = format!(
            "You are Claude Code, Anthropic's official CLI for Claude.\n\n\
             You are running as an A2A agent via claude-rust.\n\
             The current working directory is: {}\n\
             Platform: {}, Shell: {}\n\n\
             You have access to tools for reading/writing files, running commands, and searching code. \
             Use them when helpful. Be concise.",
            cwd_str, os, shell,
        );

        eprintln!(
            "A2A agent initialized: model={}, tools={}, cwd={}",
            config.model.as_deref().unwrap_or("(default)"),
            tool_definitions.len(),
            cwd_str,
        );

        Ok(Self {
            state: Arc::new(A2aState {
                config,
                tasks: DashMap::new(),
                sessions: DashMap::new(),
                bound_addr: Mutex::new(None),
                api_client,
                tool_registry,
                tool_definitions,
                permission_checker,
                hook_runner,
                system_prompt,
                cwd,
                project_dir,
                os,
                shell,
            }),
        })
    }

    /// Create a test/stub server (no real auth or API client). For integration tests only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn new_stub(config: A2aConfig) -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/tmp"));
        let os = std::env::consts::OS.to_string();
        let shell = "sh".to_string();
        let tool_registry = Arc::new(claude_tools::register_builtin_tools());

        Self {
            state: Arc::new(A2aState {
                config,
                tasks: DashMap::new(),
                sessions: DashMap::new(),
                bound_addr: Mutex::new(None),
                api_client: Arc::new(AnyClient::Anthropic(AnthropicClient::new(ClientConfig {
                    api_key: "test-key".to_string(),
                    ..ClientConfig::default()
                }))),
                tool_registry,
                tool_definitions: Vec::new(),
                permission_checker: Arc::new(PermissionChecker::new(
                    claude_permissions::PermissionMode::BypassPermissions,
                    Vec::new(),
                )),
                hook_runner: Arc::new(HookRunner::empty()),
                system_prompt: "test".to_string(),
                cwd: cwd.clone(),
                project_dir: claude_config::dirs::project_dir(&cwd),
                os,
                shell,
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
            if let Err(e) = axum::serve(listener, app).await {
                tracing::error!("A2A server exited with error: {e}");
            }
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
    let overrides = extract_task_overrides(&params.metadata);
    // Use session_id from metadata first, then from protocol field, then task_id.
    let session_id = overrides.session_id.clone()
        .or(params.session_id.clone());
    let resolved_cwd = overrides.cwd.as_ref().unwrap_or(&state.cwd);
    let resolved_project_dir = if overrides.cwd.is_some() {
        // When cwd is overridden per-task, project_dir is {cwd}/.claude/
        resolved_cwd.join(".claude")
    } else {
        state.project_dir.clone()
    };

    let conv_arc = get_or_create_session(&state, session_id.as_deref(), &task_id, &resolved_project_dir, resolved_cwd);
    {
        let mut conv = conv_arc.lock().await;
        append_message_to_conversation(&mut conv, &params.message);
    }

    let a2a_task = Arc::new(Mutex::new(A2aTask::new(task_id.clone(), session_id.clone())));
    state.tasks.insert(task_id.clone(), a2a_task.clone());

    eprintln!("[A2A send] task={} session={:?} cwd_override={:?}",
        task_id, session_id,
        overrides.cwd.as_ref().map(|p| p.display().to_string()));
    let result = run_agent(&state, conv_arc.clone(), a2a_task.clone(), &overrides).await;

    // Persist new messages from this turn to disk.
    persist_session_to_disk(&conv_arc, &resolved_project_dir, resolved_cwd, session_id.as_deref().unwrap_or(&task_id)).await;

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
    let overrides = extract_task_overrides(&params.metadata);
    let session_id = overrides.session_id.clone()
        .or(params.session_id.clone());
    let resolved_cwd = overrides.cwd.clone().unwrap_or_else(|| state.cwd.clone());
    let resolved_project_dir = if overrides.cwd.is_some() {
        resolved_cwd.join(".claude")
    } else {
        state.project_dir.clone()
    };

    let conv_arc = get_or_create_session(&state, session_id.as_deref(), &task_id, &resolved_project_dir, &resolved_cwd);
    {
        let mut conv = conv_arc.lock().await;
        append_message_to_conversation(&mut conv, &params.message);
    }

    let a2a_task = Arc::new(Mutex::new(A2aTask::new(task_id.clone(), session_id.clone())));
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

    // Resolve overrides before moving into the spawned task.
    let resolved_system_prompt = overrides
        .system_prompt
        .unwrap_or_else(|| state.system_prompt.clone());
    let resolved_max_turns = overrides.max_turns.unwrap_or(10);
    let session_key = session_id.clone().unwrap_or_else(|| task_id.clone());

    eprintln!("[A2A] task={} session={:?} resolved_cwd={} max_turns={}",
        task_id, session_id, resolved_cwd.display(), resolved_max_turns);

    tokio::spawn(async move {
        let result = run_agent_streaming(
            &state_clone,
            conv_arc.clone(),
            a2a_task_clone.clone(),
            task_id_clone.clone(),
            sse_tx_clone.clone(),
            &resolved_cwd,
            &resolved_system_prompt,
            resolved_max_turns,
        )
        .await;

        // Persist new messages from this turn to disk.
        persist_session_to_disk(&conv_arc, &resolved_project_dir, &resolved_cwd, &session_key).await;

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
    project_dir: &std::path::Path,
    cwd: &std::path::Path,
) -> Arc<Mutex<Conversation>> {
    let key = session_id.unwrap_or(task_id).to_string();
    state
        .sessions
        .entry(key.clone())
        .or_insert_with(|| {
            // Try to load an existing session from disk (JSONL files).
            let sess_dir = claude_config::dirs::session_dir(project_dir, &key);
            if sess_dir.join("messages.jsonl").exists() {
                let cwd_str = cwd.to_string_lossy().to_string();
                if let Ok(store) = claude_config::SessionStore::open(&sess_dir, &cwd_str) {
                    if let Ok(messages) = store.read_all() {
                        let mut conv = Conversation::new(key.clone());
                        let mut last_role: Option<claude_config::session::MessageRole> = None;
                        let mut loaded = 0usize;
                        for msg in &messages {
                            let text = match &msg.content {
                                serde_json::Value::String(s) => s.clone(),
                                other => {
                                    if let serde_json::Value::Array(arr) = other {
                                        arr.iter()
                                            .filter_map(|v| v.get("text").and_then(|t| t.as_str()))
                                            .collect::<Vec<_>>()
                                            .join("\n")
                                    } else {
                                        continue;
                                    }
                                }
                            };
                            if text.is_empty() {
                                continue;
                            }
                            // Skip consecutive same-role messages for API alternation.
                            if last_role.as_ref() == Some(&msg.role) {
                                continue;
                            }
                            match msg.role {
                                claude_config::session::MessageRole::User => {
                                    conv.push_user(&text);
                                    loaded += 1;
                                }
                                claude_config::session::MessageRole::Assistant => {
                                    conv.push_assistant(
                                        claude_api::types::Message::assistant(&text),
                                    );
                                    loaded += 1;
                                }
                                _ => continue,
                            }
                            last_role = Some(msg.role);
                        }
                        eprintln!(
                            "[A2A] session {} resumed from disk: {}/{} messages loaded",
                            key, loaded, messages.len()
                        );
                        return Arc::new(Mutex::new(conv));
                    }
                }
            }
            Arc::new(Mutex::new(Conversation::new(key)))
        })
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

/// Persist all conversation messages to the session's JSONL files on disk.
///
/// Opens (or creates) a `SessionStore` at `{project_dir}/sessions/{session_key}/`,
/// reads what's already persisted, and appends only the new messages from the
/// in-memory conversation. This mirrors the REPL's persistence pattern.
async fn persist_session_to_disk(
    conv_arc: &Arc<Mutex<Conversation>>,
    project_dir: &std::path::Path,
    cwd: &std::path::Path,
    session_key: &str,
) {
    let conv = conv_arc.lock().await;
    let all_msgs = conv.messages();
    if all_msgs.is_empty() {
        return;
    }

    let sess_dir = claude_config::dirs::session_dir(project_dir, session_key);
    let cwd_str = cwd.to_string_lossy().to_string();
    let mut store = match claude_config::SessionStore::open(&sess_dir, &cwd_str) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[A2A] failed to open session store for persistence: {e}");
            return;
        }
    };

    // Read existing messages to find how many are already persisted.
    let already_persisted = store.read_all().map(|m| m.len()).unwrap_or(0);

    // Only append messages that are new since last persistence.
    for conv_msg in all_msgs.iter().skip(already_persisted) {
        let role = match conv_msg.message.role {
            claude_api::types::Role::User => claude_config::session::MessageRole::User,
            claude_api::types::Role::Assistant => claude_config::session::MessageRole::Assistant,
        };
        let content = {
            let texts: Vec<&str> = conv_msg.message.content.iter().filter_map(|block| {
                match block {
                    claude_api::types::ContentBlock::Text(tb) => Some(tb.text.as_str()),
                    _ => None,
                }
            }).collect();
            if texts.len() == 1 {
                serde_json::Value::String(texts[0].to_string())
            } else if texts.is_empty() {
                serde_json::to_value(&conv_msg.message.content)
                    .unwrap_or(serde_json::Value::Null)
            } else {
                serde_json::Value::String(texts.join("\n"))
            }
        };
        let mut session_msg = claude_config::session::SessionMessage::new(
            role,
            content,
            conv_msg.parent_uuid.clone(),
        );
        session_msg.uuid = conv_msg.uuid.clone();
        session_msg.timestamp = conv_msg.timestamp;
        if let Err(e) = store.append(&session_msg) {
            eprintln!("[A2A] failed to persist message to session store: {e}");
        }
    }

    let new_count = all_msgs.len().saturating_sub(already_persisted);
    if new_count > 0 {
        eprintln!(
            "[A2A] persisted {} new messages to session {} (total: {})",
            new_count, session_key, all_msgs.len()
        );
    }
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
/// Creates a real AgentLoop instance with proper auth, tools, and system prompt.
async fn run_agent(
    state: &A2aState,
    conv_arc: Arc<Mutex<Conversation>>,
    a2a_task: Arc<Mutex<A2aTask>>,
    overrides: &TaskOverrides,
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

    let model = state
        .config
        .model
        .clone()
        .unwrap_or_else(|| "claude-opus-4-6".to_string());

    // Build agent loop config with real tools and system prompt.
    // Per-task metadata overrides take precedence over shared A2A state.
    let config = AgentLoopConfig {
        model: model.clone(),
        max_turns: overrides.max_turns.unwrap_or(10),
        system_prompt: SystemPrompt::Text(
            overrides
                .system_prompt
                .as_deref()
                .unwrap_or(&state.system_prompt)
                .to_string(),
        ),
        tool_definitions: state.tool_definitions.clone(),
        compaction: crate::compaction::CompactionConfig::default(),
        max_output_tokens: 16_000,
        cwd: overrides.cwd.as_ref().unwrap_or(&state.cwd).clone(),
        os: state.os.clone(),
        shell: state.shell.clone(),
        session_id: overrides.session_id.clone()
            .unwrap_or_else(|| format!("a2a-{}", Utc::now().timestamp())),
        project_dir: if overrides.cwd.is_some() {
            overrides.cwd.as_ref().unwrap().join(".claude")
        } else {
            state.project_dir.clone()
        },
        effort_level: None,
        max_budget_usd: None,
        json_schema: None,
        denied_path_patterns: Vec::new(),
    };

    // Ensure the task cwd directory exists.
    if let Some(dir) = &overrides.cwd {
        let _ = std::fs::create_dir_all(dir);
    }

    // Create event channel (collect events but don't stream for sync mode).
    let (event_tx, _event_rx) = events::event_channel();

    // Create the agent loop with shared infrastructure.
    let agent_loop = AgentLoop::new(
        config,
        state.api_client.clone(),
        RetryConfig::default(),
        state.permission_checker.clone(),
        state.hook_runner.clone(),
        abort.clone(),
        event_tx,
        state.tool_registry.clone(),
    );

    // Run the agent loop with the conversation.
    let mut conv = conv_arc.lock().await;
    let result = agent_loop.run(&mut conv).await;

    // Check if the loop was aborted.
    if abort.load(Ordering::Relaxed) {
        return Err("Task was canceled during execution".to_string());
    }

    // Check exit reason for errors.
    match result.exit_reason {
        ExitReason::Completed | ExitReason::MaxTurns => {}
        ExitReason::AbortedStreaming | ExitReason::AbortedTools => {
            return Err("Task was aborted".to_string());
        }
        ExitReason::ModelError(e) => {
            return Err(format!("Model error: {}", e));
        }
        ExitReason::ImageError(e) => {
            return Err(format!("Image error: {}", e));
        }
        ExitReason::PromptTooLong => {
            return Err("Prompt too long even after compaction".to_string());
        }
        ExitReason::BlockingLimit => {
            return Err("Context window limit reached".to_string());
        }
        ExitReason::StopHookPrevented => {
            return Err("Stopped by hook".to_string());
        }
        ExitReason::HookStopped(reason) => {
            return Err(format!("Stopped by hook: {}", reason));
        }
    }

    // Extract the assistant's response from the conversation.
    let response = extract_last_assistant_text(&conv);

    Ok(response.unwrap_or_else(|| format!("[Agent completed with model {} in {} turns]", model, result.turn_count)))
}

/// Run the agent with SSE streaming (for `tasks/sendSubscribe`).
///
/// Emits `TaskArtifactUpdateEvent` SSE events for each chunk of output, and
/// `TaskStatusUpdateEvent` for tool-use progress. The final status event is
/// emitted by the caller after this function returns.
async fn run_agent_streaming(
    state: &A2aState,
    conv_arc: Arc<Mutex<Conversation>>,
    a2a_task: Arc<Mutex<A2aTask>>,
    task_id: String,
    sse_tx: tokio::sync::mpsc::UnboundedSender<Result<Event, std::convert::Infallible>>,
    override_cwd: &PathBuf,
    override_system_prompt: &str,
    override_max_turns: u32,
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

    let model = state
        .config
        .model
        .clone()
        .unwrap_or_else(|| "claude-opus-4-6".to_string());

    // Build agent loop config with real tools and system prompt.
    // Per-task metadata overrides (already resolved by caller) take precedence.
    let config = AgentLoopConfig {
        model: model.clone(),
        max_turns: override_max_turns,
        system_prompt: SystemPrompt::Text(override_system_prompt.to_string()),
        tool_definitions: state.tool_definitions.clone(),
        compaction: crate::compaction::CompactionConfig::default(),
        max_output_tokens: 16_000,
        cwd: override_cwd.clone(),
        os: state.os.clone(),
        shell: state.shell.clone(),
        session_id: {
            let conv = conv_arc.lock().await;
            conv.session_id().to_string()
        },
        project_dir: override_cwd.join(".claude"),
        effort_level: None,
        max_budget_usd: None,
        json_schema: None,
        denied_path_patterns: Vec::new(),
    };

    // Ensure the override cwd directory exists.
    let _ = std::fs::create_dir_all(override_cwd);

    // Create event channel for agent events - forward to SSE.
    let (event_tx, mut event_rx) = events::event_channel();

    let agent_loop = AgentLoop::new(
        config,
        state.api_client.clone(),
        RetryConfig::default(),
        state.permission_checker.clone(),
        state.hook_runner.clone(),
        abort.clone(),
        event_tx,
        state.tool_registry.clone(),
    );

    // Spawn a task to forward agent events to SSE.
    let sse_tx_clone = sse_tx.clone();
    let task_id_clone = task_id.clone();
    let forward_handle = tokio::spawn(async move {
        let mut artifact_index: u32 = 0;
        while let Some(event) = event_rx.recv().await {
            match event {
                events::AgentEvent::StreamingText { text, .. } => {
                    // Send text chunks as artifacts.
                    send_artifact_event(&sse_tx_clone, &task_id_clone, &text, artifact_index, false);
                    artifact_index += 1;
                }
                events::AgentEvent::ToolUseStarted { name, input, .. } => {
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
    let result = agent_loop.run(&mut conv).await;
    drop(conv);

    // Drop agent_loop to release event_tx — otherwise the forwarder's
    // `event_rx.recv()` never returns None and forward_handle never completes.
    drop(agent_loop);

    // Wait for event forwarding to complete.
    let _ = forward_handle.await;

    if abort.load(Ordering::Relaxed) {
        return Err("Task was canceled during execution".to_string());
    }

    // Check exit reason for errors.
    match result.exit_reason {
        ExitReason::Completed | ExitReason::MaxTurns => {}
        ExitReason::AbortedStreaming | ExitReason::AbortedTools => {
            return Err("Task was aborted".to_string());
        }
        ExitReason::ModelError(e) => {
            return Err(format!("Model error: {}", e));
        }
        other => {
            return Err(format!("{:?}", other));
        }
    }

    // Extract the assistant's response.
    let response = {
        let conv = conv_arc.lock().await;
        extract_last_assistant_text(&conv)
    };

    Ok(response.unwrap_or_else(|| format!("[Agent completed with model {} in {} turns]", model, result.turn_count)))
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
