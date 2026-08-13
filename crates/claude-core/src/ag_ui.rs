//! AG-UI HTTP server.
//!
//! Implements the AG-UI protocol over HTTP with SSE streaming. Serves:
//!
//! - `GET  /ag-ui/info`                 — server info (no auth)
//! - `GET  /ag-ui/sessions`             — list active sessions
//! - `POST /ag-ui/run`                  — start/continue a run, returns SSE stream
//! - `POST /ag-ui/session/:id/input`    — send text input to a running session
//! - `POST /ag-ui/session/:id/perm`     — approve/deny a tool permission request
//! - `POST /ag-ui/session/:id/abort`    — abort a running session
//! - `DELETE /ag-ui/session/:id`        — delete a session

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, Sse};
use axum::response::IntoResponse;
use axum::routing::{delete, get, post};
use axum::Router;
use chrono::Utc;
use tower_http::cors::{Any, CorsLayer};
use dashmap::DashMap;
use serde::Deserialize;
use tokio::sync::{mpsc, Mutex};
use tokio_stream::wrappers::UnboundedReceiverStream;

use crate::ag_ui_types::*;
use crate::agent_loop::{AgentLoop, AgentLoopConfig};
use crate::compaction::CompactionConfig;
use crate::conversation::Conversation;
use crate::events;

use claude_api::request::SystemPrompt;
use claude_api::{AnyClient, AnthropicClient, RetryConfig, ToolDefinition};
use claude_api::client::ClientConfig;
use claude_permissions::PermissionChecker;
use claude_skills::hooks::HookRunner;
use claude_tools::{ToolPromptContext, ToolRegistry};

// ── Config ────────────────────────────────────────────────────────────────────

/// Configuration for the AG-UI server.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct AgUiConfig {
    /// Host to bind to. Default: `127.0.0.1`.
    #[serde(default = "default_host")]
    pub host: String,
    /// Port to bind to. Default: `8081`. Use `0` to let the OS pick a free port.
    #[serde(default = "default_port")]
    pub port: u16,
    /// Optional Bearer token for auth. If `None`, auth is disabled.
    pub auth_token: Option<String>,
    /// Maximum concurrent sessions. Default: `20`.
    #[serde(default = "default_max_sessions")]
    pub max_sessions: usize,
    /// Agent display name. Default: `"claude-rust"`.
    #[serde(default = "default_agent_name")]
    pub agent_name: String,
    /// Model to use for the agent loop. Default: `None` (use system default).
    #[serde(default)]
    pub model: Option<String>,
    /// Permission mode. Default: `"auto"` (auto-approve safe tools).
    #[serde(default = "default_permission_mode")]
    pub permission_mode: String,
}

fn default_host() -> String { "127.0.0.1".to_string() }
fn default_port() -> u16 { 8081 }
fn default_max_sessions() -> usize { 20 }
fn default_agent_name() -> String { "claude-rust".to_string() }
fn default_permission_mode() -> String { "auto".to_string() }

impl Default for AgUiConfig {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: default_port(),
            auth_token: None,
            max_sessions: default_max_sessions(),
            agent_name: default_agent_name(),
            model: None,
            permission_mode: default_permission_mode(),
        }
    }
}

impl AgUiConfig {
    /// Load configuration from a TOML file, then apply environment variable overrides.
    pub fn load(config_path: Option<PathBuf>) -> Self {
        let path = config_path.unwrap_or_else(|| {
            claude_config::dirs::claude_dir().join("ag_ui.toml")
        });

        let mut cfg: AgUiConfig = match std::fs::read_to_string(&path) {
            Ok(content) => toml::from_str(&content).unwrap_or_default(),
            Err(_) => AgUiConfig::default(),
        };

        if let Ok(v) = std::env::var("CC_AG_UI_HOST") { cfg.host = v; }
        if let Ok(v) = std::env::var("CC_AG_UI_PORT")
            && let Ok(p) = v.parse::<u16>() { cfg.port = p; }
        if let Ok(v) = std::env::var("CC_AG_UI_AUTH_TOKEN") { cfg.auth_token = Some(v); }
        if let Ok(v) = std::env::var("CC_AG_UI_MAX_SESSIONS")
            && let Ok(n) = v.parse::<usize>() { cfg.max_sessions = n; }
        if let Ok(v) = std::env::var("CC_AG_UI_MODEL") { cfg.model = Some(v); }

        cfg
    }
}

// ── Session state ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgUiSessionState {
    Running,
    Idle,
    WaitingPermission,
}

impl AgUiSessionState {
    fn as_str(&self) -> &'static str {
        match self {
            AgUiSessionState::Running => "running",
            AgUiSessionState::Idle => "idle",
            AgUiSessionState::WaitingPermission => "waiting_permission",
        }
    }
}

pub struct AgUiSession {
    pub thread_id: String,
    pub run_id: String,
    pub session_state: AgUiSessionState,
    pub conversation: Conversation,
    pub abort: Arc<AtomicBool>,
    pub input_tx: Option<mpsc::UnboundedSender<String>>,
    pub perm_tx: Option<mpsc::UnboundedSender<bool>>,
    pub created_at: chrono::DateTime<Utc>,
    pub updated_at: chrono::DateTime<Utc>,
}

impl AgUiSession {
    fn new(thread_id: String, run_id: String) -> Self {
        let now = Utc::now();
        Self {
            thread_id: thread_id.clone(),
            run_id,
            session_state: AgUiSessionState::Running,
            conversation: Conversation::new(thread_id),
            abort: Arc::new(AtomicBool::new(false)),
            input_tx: None,
            perm_tx: None,
            created_at: now,
            updated_at: now,
        }
    }

    fn to_info(&self) -> SessionInfo {
        SessionInfo {
            thread_id: self.thread_id.clone(),
            run_id: self.run_id.clone(),
            state: self.session_state.as_str().to_string(),
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

// ── Server state ──────────────────────────────────────────────────────────────

/// Shared state for the AG-UI server — includes real agent infrastructure.
pub struct AgUiState {
    pub config: AgUiConfig,
    pub sessions: DashMap<String, Arc<Mutex<AgUiSession>>>,
    pub bound_addr: Mutex<Option<SocketAddr>>,
    // Agent infrastructure (shared across sessions)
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

/// The AG-UI HTTP server.
pub struct AgUiServer {
    pub state: Arc<AgUiState>,
}

impl AgUiServer {
    /// Create a new server with the given config, resolving auth and building agent infrastructure.
    pub async fn new(config: AgUiConfig) -> anyhow::Result<Self> {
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

        // Permission checker — auto-approve for AG-UI (tools run server-side)
        let perm_mode = match config.permission_mode.as_str() {
            "auto" => claude_permissions::PermissionMode::DontAsk,
            "ask" => claude_permissions::PermissionMode::Default,
            _ => claude_permissions::PermissionMode::DontAsk,
        };
        let permission_checker = Arc::new(PermissionChecker::new(perm_mode, Vec::new()));

        let hook_runner = Arc::new(HookRunner::empty());

        // Build system prompt — MUST start with Claude Code prefix for OAuth tokens.
        let system_prompt = format!(
            "You are Claude Code, Anthropic's official CLI for Claude.\n\n\
             You are running as an AG-UI agent via claude-rust.\n\
             The current working directory is: {}\n\
             Platform: {}, Shell: {}\n\n\
             You have access to tools for reading/writing files, running commands, and searching code. \
             Use them when helpful. Be concise.",
            cwd_str, os, shell,
        );

        eprintln!(
            "AG-UI agent initialized: model={}, tools={}, cwd={}",
            config.model.as_deref().unwrap_or("(default)"),
            tool_definitions.len(),
            cwd_str,
        );

        Ok(Self {
            state: Arc::new(AgUiState {
                config,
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
    pub fn new_stub(config: AgUiConfig) -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/tmp"));
        let os = std::env::consts::OS.to_string();
        let shell = "sh".to_string();
        let tool_registry = Arc::new(claude_tools::register_builtin_tools());

        Self {
            state: Arc::new(AgUiState {
                config,
                sessions: DashMap::new(),
                bound_addr: Mutex::new(None),
                api_client: Arc::new(AnyClient::Anthropic(AnthropicClient::new(ClientConfig {
                    api_key: "test-key".to_string(),
                    ..ClientConfig::default()
                }))),
                tool_registry,
                tool_definitions: Vec::new(),
                permission_checker: Arc::new(PermissionChecker::new(
                    claude_permissions::PermissionMode::DontAsk, Vec::new(),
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

    /// Bind and start serving. Returns the actual bound address.
    pub async fn start(self: &Arc<Self>) -> anyhow::Result<SocketAddr> {
        let state = self.state.clone();
        let addr_str = format!("{}:{}", state.config.host, state.config.port);
        let listener = tokio::net::TcpListener::bind(&addr_str)
            .await
            .map_err(|e| anyhow::anyhow!("Failed to bind {}: {}", addr_str, e))?;
        let addr = listener.local_addr()?;
        *state.bound_addr.lock().await = Some(addr);

        let cors = CorsLayer::new()
            .allow_origin(Any)
            .allow_methods(Any)
            .allow_headers(Any);

        let app = Router::new()
            .route("/ag-ui/info", get(info_handler))
            .route("/ag-ui/sessions", get(sessions_handler))
            .route("/ag-ui/run", post(run_handler))
            .route("/ag-ui/session/:id/input", post(input_handler))
            .route("/ag-ui/session/:id/perm", post(perm_handler))
            .route("/ag-ui/session/:id/abort", post(abort_handler))
            .route("/ag-ui/session/:id", delete(delete_handler))
            .layer(cors)
            .with_state(state);

        tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, app).await {
                tracing::error!("AG-UI server exited with error: {e}");
            }
        });

        Ok(addr)
    }
}

// ── Auth helper ───────────────────────────────────────────────────────────────

fn check_auth(state: &AgUiState, headers: &HeaderMap) -> bool {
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
    (StatusCode::UNAUTHORIZED, axum::Json(serde_json::json!({"error": "unauthorized"})))
}

fn not_found_error() -> (StatusCode, axum::Json<serde_json::Value>) {
    (StatusCode::NOT_FOUND, axum::Json(serde_json::json!({"error": "session not found"})))
}

fn parse_body<T: serde::de::DeserializeOwned>(
    body: &axum::body::Bytes,
) -> Result<T, axum::response::Response> {
    serde_json::from_slice(body).map_err(|e| {
        (StatusCode::UNPROCESSABLE_ENTITY,
         axum::Json(serde_json::json!({"error": format!("Invalid request: {}", e)})))
            .into_response()
    })
}

// ── Handlers ──────────────────────────────────────────────────────────────────

async fn info_handler(State(state): State<Arc<AgUiState>>) -> axum::Json<InfoResponse> {
    axum::Json(InfoResponse {
        name: state.config.agent_name.clone(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        sessions_count: state.sessions.len(),
        capabilities: Capabilities { streaming: true, multi_session: true },
    })
}

async fn sessions_handler(
    State(state): State<Arc<AgUiState>>,
    headers: HeaderMap,
) -> axum::response::Response {
    if !check_auth(&state, &headers) { return auth_error().into_response(); }
    let arcs: Vec<_> = state.sessions.iter().map(|e| e.value().clone()).collect();
    let mut list = Vec::with_capacity(arcs.len());
    for arc in &arcs {
        list.push(arc.lock().await.to_info());
    }
    axum::Json(list).into_response()
}

/// POST /ag-ui/run — start or continue a run, returns SSE stream.
async fn run_handler(
    State(state): State<Arc<AgUiState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> axum::response::Response {
    if !check_auth(&state, &headers) { return auth_error().into_response(); }

    let req: RunRequest = match parse_body(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };

    if !state.sessions.contains_key(&req.thread_id)
        && state.sessions.len() >= state.config.max_sessions
    {
        return (StatusCode::TOO_MANY_REQUESTS,
                axum::Json(serde_json::json!({"error": "max sessions reached"})))
            .into_response();
    }

    let thread_id = req.thread_id.clone();
    let run_id = req.run_id.clone().unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

    // Get or create session.
    let session_arc = state.sessions
        .entry(thread_id.clone())
        .or_insert_with(|| Arc::new(Mutex::new(AgUiSession::new(thread_id.clone(), run_id.clone()))))
        .clone();

    {
        let mut session = session_arc.lock().await;
        session.run_id = run_id.clone();
        session.session_state = AgUiSessionState::Running;
        session.updated_at = Utc::now();
        session.abort.store(false, Ordering::Relaxed);
    }

    // Extract the last user message text.
    let user_text = req.messages.iter().rev()
        .find(|m| m.role == MessageRole::User)
        .map(|m| m.content.clone())
        .unwrap_or_default();

    let model = state.config.model.clone()
        .unwrap_or_else(|| "claude-sonnet-4-5-20250929".to_string());

    // Create SSE channel.
    let (sse_tx, sse_rx) =
        tokio::sync::mpsc::unbounded_channel::<Result<Event, std::convert::Infallible>>();

    // Spawn real agent task.
    let state_clone = state.clone();
    let thread_id_clone = thread_id.clone();
    let run_id_clone = run_id.clone();
    let sse_tx_clone = sse_tx.clone();
    let session_arc_clone = session_arc.clone();
    let model_clone = model.clone();

    tokio::spawn(async move {
        // Emit RunStarted.
        send_run_event(&sse_tx_clone, &RunEvent::RunStarted {
            thread_id: thread_id_clone.clone(),
            run_id: run_id_clone.clone(),
        });

        // Run the real agent loop.
        let result = run_real_agent(
            &state_clone,
            &session_arc_clone,
            &user_text,
            &model_clone,
            &thread_id_clone,
            &run_id_clone,
            &sse_tx_clone,
        ).await;

        // Update session state.
        {
            let mut session = session_arc_clone.lock().await;
            session.session_state = AgUiSessionState::Idle;
            session.updated_at = Utc::now();
        }

        // Emit RunFinished or RunError (only if map_agent_events didn't already).
        match result {
            Ok(()) => {
                send_run_event(&sse_tx_clone, &RunEvent::RunFinished {
                    thread_id: thread_id_clone,
                    run_id: run_id_clone,
                });
            }
            Err(e) => {
                send_run_event(&sse_tx_clone, &RunEvent::RunError {
                    message: e,
                    code: None,
                });
            }
        }
    });

    let stream = UnboundedReceiverStream::new(sse_rx);
    Sse::new(stream)
        .keep_alive(axum::response::sse::KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response()
}

async fn input_handler(
    State(state): State<Arc<AgUiState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> axum::response::Response {
    if !check_auth(&state, &headers) { return auth_error().into_response(); }
    let req: InputRequest = match parse_body(&body) { Ok(r) => r, Err(resp) => return resp };
    match state.sessions.get(&id) {
        Some(session_arc) => {
            let session = session_arc.lock().await;
            if let Some(ref tx) = session.input_tx {
                let _ = tx.send(req.text);
                axum::Json(serde_json::json!({"ok": true})).into_response()
            } else {
                axum::Json(serde_json::json!({"ok": false, "reason": "no input channel"})).into_response()
            }
        }
        None => not_found_error().into_response(),
    }
}

async fn perm_handler(
    State(state): State<Arc<AgUiState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> axum::response::Response {
    if !check_auth(&state, &headers) { return auth_error().into_response(); }
    let req: PermRequest = match parse_body(&body) { Ok(r) => r, Err(resp) => return resp };
    match state.sessions.get(&id) {
        Some(session_arc) => {
            let session = session_arc.lock().await;
            if let Some(ref tx) = session.perm_tx {
                let _ = tx.send(req.approved);
                axum::Json(serde_json::json!({"ok": true})).into_response()
            } else {
                axum::Json(serde_json::json!({"ok": false, "reason": "no perm channel"})).into_response()
            }
        }
        None => not_found_error().into_response(),
    }
}

/// POST /ag-ui/session/:id/abort — abort a running session.
async fn abort_handler(
    State(state): State<Arc<AgUiState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> axum::response::Response {
    if !check_auth(&state, &headers) { return auth_error().into_response(); }
    match state.sessions.get(&id) {
        Some(session_arc) => {
            let session = session_arc.lock().await;
            session.abort.store(true, Ordering::Relaxed);
            axum::Json(serde_json::json!({"ok": true})).into_response()
        }
        None => not_found_error().into_response(),
    }
}

/// DELETE /ag-ui/session/:id — remove a session.
async fn delete_handler(
    State(state): State<Arc<AgUiState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> axum::response::Response {
    if !check_auth(&state, &headers) { return auth_error().into_response(); }
    match state.sessions.remove(&id) {
        Some(_) => axum::Json(serde_json::json!({"ok": true})).into_response(),
        None => not_found_error().into_response(),
    }
}

// ── SSE helpers ───────────────────────────────────────────────────────────────

fn send_run_event(
    tx: &tokio::sync::mpsc::UnboundedSender<Result<Event, std::convert::Infallible>>,
    event: &RunEvent,
) {
    let data = serde_json::to_string(event).unwrap_or_default();
    let _ = tx.send(Ok(Event::default().data(data)));
}

// ── Real agent execution ──────────────────────────────────────────────────────

/// Run the real agent loop for an AG-UI session.
///
/// Creates an event channel, spawns the agent loop, and maps agent events to SSE.
async fn run_real_agent(
    state: &AgUiState,
    session_arc: &Arc<Mutex<AgUiSession>>,
    user_text: &str,
    model: &str,
    thread_id: &str,
    run_id: &str,
    sse_tx: &tokio::sync::mpsc::UnboundedSender<Result<Event, std::convert::Infallible>>,
) -> Result<(), String> {
    // Create agent event channel.
    let (event_tx, event_rx) = events::event_channel();

    // Get the abort signal and conversation from the session.
    let abort = {
        let session = session_arc.lock().await;
        session.abort.clone()
    };

    // Extract conversation from session, run agent, put it back.
    let mut conversation = {
        let mut session = session_arc.lock().await;
        session.conversation.push_user(user_text);
        std::mem::replace(&mut session.conversation, Conversation::new(thread_id.to_string()))
    };

    // Build agent loop config.
    let agent_config = AgentLoopConfig {
        model: model.to_string(),
        max_turns: 0, // unlimited
        system_prompt: SystemPrompt::Text(state.system_prompt.clone()),
        tool_definitions: state.tool_definitions.clone(),
        compaction: CompactionConfig::default(),
        max_output_tokens: 16_000,
        cwd: state.cwd.clone(),
        os: state.os.clone(),
        shell: state.shell.clone(),
        session_id: thread_id.to_string(),
        project_dir: state.project_dir.clone(),
        effort_level: None, // AG-UI doesn't use effort level
        max_budget_usd: None,
        json_schema: None,
        denied_path_patterns: Vec::new(),
    };

    // Create the agent loop.
    let agent_loop = AgentLoop::new(
        agent_config,
        state.api_client.clone(),
        RetryConfig::default(),
        state.permission_checker.clone(),
        state.hook_runner.clone(),
        abort,
        event_tx,
        state.tool_registry.clone(),
    );

    // Spawn the event mapper — converts AgentEvent → RunEvent → SSE.
    let thread_id_owned = thread_id.to_string();
    let run_id_owned = run_id.to_string();
    let model_owned = model.to_string();
    let sse_tx_clone = sse_tx.clone();
    let mapper_handle = tokio::spawn(async move {
        map_agent_events_to_run_events(
            event_rx,
            &thread_id_owned,
            &run_id_owned,
            &model_owned,
            &sse_tx_clone,
        ).await;
    });

    // Run the agent loop (no lock held — conversation is extracted).
    let result = agent_loop.run(&mut conversation).await;

    // Put conversation back into session.
    {
        let mut session = session_arc.lock().await;
        session.conversation = conversation;
    }

    // Wait for mapper to finish draining events.
    let _ = mapper_handle.await;

    match result.exit_reason {
        crate::agent_loop::ExitReason::Completed => Ok(()),
        crate::agent_loop::ExitReason::MaxTurns => Ok(()),
        crate::agent_loop::ExitReason::AbortedStreaming => Err("aborted".to_string()),
        crate::agent_loop::ExitReason::AbortedTools => Err("aborted".to_string()),
        crate::agent_loop::ExitReason::ModelError(e) => Err(e),
        other => Err(format!("{:?}", other)),
    }
}

/// Map AgentEvent stream to AG-UI RunEvent SSE stream.
async fn map_agent_events_to_run_events(
    mut rx: crate::events::AgentEventReceiver,
    thread_id: &str,
    run_id: &str,
    model: &str,
    sse_tx: &tokio::sync::mpsc::UnboundedSender<Result<Event, std::convert::Infallible>>,
) {
    use crate::events::AgentEvent;

    let mut current_message_id: Option<String> = None;
    let mut current_step: Option<String> = None;
    let mut first_text_in_turn = true;

    while let Some(event) = rx.recv().await {
        match event {
            AgentEvent::TurnStarted { turn } => {
                let step_name = format!("turn-{}", turn);
                send_run_event(sse_tx, &RunEvent::StepStarted { step_name: step_name.clone() });
                current_step = Some(step_name);
                first_text_in_turn = true;
            }

            AgentEvent::StreamingText { text } => {
                if first_text_in_turn {
                    let mid = uuid::Uuid::new_v4().to_string();
                    send_run_event(sse_tx, &RunEvent::TextMessageStart {
                        message_id: mid.clone(),
                        role: MessageRole::Assistant,
                    });
                    current_message_id = Some(mid.clone());
                    first_text_in_turn = false;
                    send_run_event(sse_tx, &RunEvent::TextMessageChunk {
                        message_id: mid, delta: text,
                    });
                } else if let Some(ref mid) = current_message_id {
                    send_run_event(sse_tx, &RunEvent::TextMessageChunk {
                        message_id: mid.clone(), delta: text,
                    });
                }
            }

            AgentEvent::StreamingThinking { thinking } => {
                // Forward thinking as custom event
                send_run_event(sse_tx, &RunEvent::Custom {
                    name: "thinking_delta".to_string(),
                    value: serde_json::json!({ "delta": thinking }),
                });
            }

            AgentEvent::TurnCompleted { .. } => {
                if let Some(ref mid) = current_message_id {
                    send_run_event(sse_tx, &RunEvent::TextMessageEnd { message_id: mid.clone() });
                }
                current_message_id = None;
                if let Some(ref step) = current_step {
                    send_run_event(sse_tx, &RunEvent::StepFinished { step_name: step.clone() });
                }
                current_step = None;
            }

            AgentEvent::ToolUseStarted { id, name, input } => {
                let parent_message_id = current_message_id.clone()
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                send_run_event(sse_tx, &RunEvent::ToolCallStart {
                    tool_call_id: id.clone(),
                    tool_call_name: name.clone(),
                    parent_message_id,
                });
                let delta = serde_json::to_string(&input).unwrap_or_default();
                send_run_event(sse_tx, &RunEvent::ToolCallChunk {
                    tool_call_id: id, delta,
                });
            }

            AgentEvent::ToolUseCompleted { id, result, .. } => {
                // Extract result text and error status
                let (result_text, is_error) = extract_tool_result(&result);
                send_run_event(sse_tx, &RunEvent::ToolCallEnd {
                    tool_call_id: id,
                    result: Some(result_text),
                    is_error: Some(is_error),
                });
            }

            AgentEvent::ToolUsePermissionNeeded { id, name, input } => {
                send_run_event(sse_tx, &RunEvent::Custom {
                    name: "permission_required".to_string(),
                    value: serde_json::json!({
                        "tool_call_id": id,
                        "tool_name": name,
                        "input": input,
                    }),
                });
            }

            AgentEvent::UsageUpdate { usage } => {
                send_run_event(sse_tx, &RunEvent::Custom {
                    name: "usage_update".to_string(),
                    value: serde_json::json!({
                        "input_tokens": usage.input_tokens,
                        "output_tokens": usage.output_tokens,
                        "model": model,
                    }),
                });
            }

            AgentEvent::Compacting => {
                send_run_event(sse_tx, &RunEvent::Custom {
                    name: "status".to_string(),
                    value: serde_json::json!({ "message": "Compacting context..." }),
                });
            }

            AgentEvent::CompactionDone => {
                send_run_event(sse_tx, &RunEvent::Custom {
                    name: "status".to_string(),
                    value: serde_json::json!({ "message": "Compaction complete" }),
                });
            }

            AgentEvent::Completed { .. } => {
                send_run_event(sse_tx, &RunEvent::RunFinished {
                    thread_id: thread_id.to_string(),
                    run_id: run_id.to_string(),
                });
                break;
            }

            AgentEvent::Error { message } => {
                send_run_event(sse_tx, &RunEvent::RunError { message, code: None });
                break;
            }

            _ => {}
        }
    }
}

/// Extract text result and error flag from a ToolResultBlock.
fn extract_tool_result(result: &claude_api::ToolResultBlock) -> (String, bool) {
    let is_error = result.is_error;
    let text = match &result.content {
        claude_api::ToolResultContent::Text(s) => s.clone(),
        claude_api::ToolResultContent::Blocks(blocks) => {
            blocks.iter().filter_map(|block| {
                match block {
                    claude_api::ContentBlock::Text(tb) => Some(tb.text.as_str()),
                    _ => None,
                }
            }).collect::<Vec<_>>().join("\n")
        }
    };

    // Truncate very long results to avoid overwhelming the UI
    let truncated = if text.len() > 10_000 {
        format!("{}...\n\n[truncated: {} chars total]", &text[..10_000], text.len())
    } else {
        text
    };

    (truncated, is_error)
}
