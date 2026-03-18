//! AG-UI HTTP server.
//!
//! Implements the AG-UI protocol over HTTP with SSE streaming. Serves:
//!
//! - `GET  /ag-ui/info`                 — server info (no auth)
//! - `GET  /ag-ui/sessions`             — list active sessions
//! - `POST /ag-ui/run`                  — start/continue a run, returns SSE stream
//! - `POST /ag-ui/session/:id/input`    — send text input to a running session
//! - `POST /ag-ui/session/:id/perm`     — approve/deny a tool permission request

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, Sse};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::Router;
use chrono::Utc;
use tower_http::cors::{Any, CorsLayer};
use dashmap::DashMap;
use serde::Deserialize;
use tokio::sync::{mpsc, Mutex};
use tokio_stream::wrappers::UnboundedReceiverStream;

use crate::ag_ui_types::*;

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
}

fn default_host() -> String {
    "127.0.0.1".to_string()
}
fn default_port() -> u16 {
    8081
}
fn default_max_sessions() -> usize {
    20
}
fn default_agent_name() -> String {
    "claude-rust".to_string()
}

impl Default for AgUiConfig {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: default_port(),
            auth_token: None,
            max_sessions: default_max_sessions(),
            agent_name: default_agent_name(),
            model: None,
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

        // Environment variable overrides.
        if let Ok(v) = std::env::var("CC_AG_UI_HOST") {
            cfg.host = v;
        }
        if let Ok(v) = std::env::var("CC_AG_UI_PORT") {
            if let Ok(p) = v.parse::<u16>() {
                cfg.port = p;
            }
        }
        if let Ok(v) = std::env::var("CC_AG_UI_AUTH_TOKEN") {
            cfg.auth_token = Some(v);
        }
        if let Ok(v) = std::env::var("CC_AG_UI_MAX_SESSIONS") {
            if let Ok(n) = v.parse::<usize>() {
                cfg.max_sessions = n;
            }
        }
        if let Ok(v) = std::env::var("CC_AG_UI_MODEL") {
            cfg.model = Some(v);
        }

        cfg
    }
}

// ── Session state ─────────────────────────────────────────────────────────────

/// State of an AG-UI session.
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

/// An AG-UI session.
pub struct AgUiSession {
    pub thread_id: String,
    pub run_id: String,
    pub session_state: AgUiSessionState,
    pub input_tx: Option<mpsc::UnboundedSender<String>>,
    pub perm_tx: Option<mpsc::UnboundedSender<bool>>,
    pub created_at: chrono::DateTime<Utc>,
    pub updated_at: chrono::DateTime<Utc>,
}

impl AgUiSession {
    fn new(thread_id: String, run_id: String) -> Self {
        let now = Utc::now();
        Self {
            thread_id,
            run_id,
            session_state: AgUiSessionState::Running,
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

/// Shared state for the AG-UI server.
pub struct AgUiState {
    pub config: AgUiConfig,
    pub sessions: DashMap<String, Arc<Mutex<AgUiSession>>>,
    pub bound_addr: Mutex<Option<SocketAddr>>,
}

/// The AG-UI HTTP server.
pub struct AgUiServer {
    pub state: Arc<AgUiState>,
}

impl AgUiServer {
    /// Create a new server with the given config.
    pub fn new(config: AgUiConfig) -> Self {
        Self {
            state: Arc::new(AgUiState {
                config,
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
            .layer(cors)
            .with_state(state);

        tokio::spawn(async move {
            axum::serve(listener, app).await.ok();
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
    (
        StatusCode::UNAUTHORIZED,
        axum::Json(serde_json::json!({"error": "unauthorized"})),
    )
}

fn not_found_error() -> (StatusCode, axum::Json<serde_json::Value>) {
    (
        StatusCode::NOT_FOUND,
        axum::Json(serde_json::json!({"error": "session not found"})),
    )
}

/// Parse a JSON body, returning an error response on failure.
fn parse_body<T: serde::de::DeserializeOwned>(
    body: &axum::body::Bytes,
) -> Result<T, axum::response::Response> {
    serde_json::from_slice(body).map_err(|e| {
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            axum::Json(serde_json::json!({"error": format!("Invalid request: {}", e)})),
        )
            .into_response()
    })
}

// ── Handlers ──────────────────────────────────────────────────────────────────

/// GET /ag-ui/info — public, no auth required.
async fn info_handler(
    State(state): State<Arc<AgUiState>>,
) -> axum::Json<InfoResponse> {
    axum::Json(InfoResponse {
        name: state.config.agent_name.clone(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        sessions_count: state.sessions.len(),
        capabilities: Capabilities {
            streaming: true,
            multi_session: true,
        },
    })
}

/// GET /ag-ui/sessions — list active sessions.
async fn sessions_handler(
    State(state): State<Arc<AgUiState>>,
    headers: HeaderMap,
) -> axum::response::Response {
    if !check_auth(&state, &headers) {
        return auth_error().into_response();
    }

    // Collect arcs first to release DashMap shard locks before awaiting session locks.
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
    if !check_auth(&state, &headers) {
        return auth_error().into_response();
    }

    let req: RunRequest = match parse_body(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };

    // Enforce max_sessions (only count threads not already known).
    if !state.sessions.contains_key(&req.thread_id)
        && state.sessions.len() >= state.config.max_sessions
    {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            axum::Json(serde_json::json!({"error": "max sessions reached"})),
        )
            .into_response();
    }

    let thread_id = req.thread_id.clone();
    let run_id = req
        .run_id
        .clone()
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

    // Get or create session.
    let session_arc = state
        .sessions
        .entry(thread_id.clone())
        .or_insert_with(|| {
            Arc::new(Mutex::new(AgUiSession::new(
                thread_id.clone(),
                run_id.clone(),
            )))
        })
        .clone();

    // Update run_id on existing session.
    {
        let mut session = session_arc.lock().await;
        session.run_id = run_id.clone();
        session.session_state = AgUiSessionState::Running;
        session.updated_at = Utc::now();
    }

    // Extract the last user message text.
    let user_text = req
        .messages
        .iter()
        .rev()
        .find(|m| m.role == MessageRole::User)
        .map(|m| m.content.clone())
        .unwrap_or_default();

    let model = state
        .config
        .model
        .clone()
        .unwrap_or_else(|| "claude-opus-4-6".to_string());

    // Create SSE channel.
    let (sse_tx, sse_rx) =
        tokio::sync::mpsc::unbounded_channel::<Result<Event, std::convert::Infallible>>();

    // Spawn agent task.
    let thread_id_clone = thread_id.clone();
    let run_id_clone = run_id.clone();
    let sse_tx_clone = sse_tx.clone();
    let session_arc_clone = session_arc.clone();

    tokio::spawn(async move {
        // Emit RunStarted.
        send_run_event(
            &sse_tx_clone,
            &RunEvent::RunStarted {
                thread_id: thread_id_clone.clone(),
                run_id: run_id_clone.clone(),
            },
        );

        // Run the stub agent (echoes user message with streaming).
        let result = run_agent_stub(
            &user_text,
            &model,
            &thread_id_clone,
            &run_id_clone,
            &sse_tx_clone,
        )
        .await;

        // Update session state.
        {
            let mut session = session_arc_clone.lock().await;
            session.session_state = AgUiSessionState::Idle;
            session.updated_at = Utc::now();
        }

        // Emit RunFinished or RunError.
        match result {
            Ok(()) => {
                send_run_event(
                    &sse_tx_clone,
                    &RunEvent::RunFinished {
                        thread_id: thread_id_clone,
                        run_id: run_id_clone,
                    },
                );
            }
            Err(e) => {
                send_run_event(
                    &sse_tx_clone,
                    &RunEvent::RunError {
                        message: e,
                        code: None,
                    },
                );
            }
        }
    });

    let stream = UnboundedReceiverStream::new(sse_rx);
    Sse::new(stream)
        .keep_alive(
            axum::response::sse::KeepAlive::new().interval(Duration::from_secs(15)),
        )
        .into_response()
}

/// POST /ag-ui/session/:id/input — send text input to a running session.
async fn input_handler(
    State(state): State<Arc<AgUiState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> axum::response::Response {
    if !check_auth(&state, &headers) {
        return auth_error().into_response();
    }

    let req: InputRequest = match parse_body(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };

    match state.sessions.get(&id) {
        Some(session_arc) => {
            let session = session_arc.lock().await;
            if let Some(ref tx) = session.input_tx {
                let _ = tx.send(req.text);
                axum::Json(serde_json::json!({"ok": true})).into_response()
            } else {
                axum::Json(serde_json::json!({"ok": false, "reason": "no input channel"}))
                    .into_response()
            }
        }
        None => not_found_error().into_response(),
    }
}

/// POST /ag-ui/session/:id/perm — approve/deny a tool permission request.
async fn perm_handler(
    State(state): State<Arc<AgUiState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> axum::response::Response {
    if !check_auth(&state, &headers) {
        return auth_error().into_response();
    }

    let req: PermRequest = match parse_body(&body) {
        Ok(r) => r,
        Err(resp) => return resp,
    };

    match state.sessions.get(&id) {
        Some(session_arc) => {
            let session = session_arc.lock().await;
            if let Some(ref tx) = session.perm_tx {
                let _ = tx.send(req.approved);
                axum::Json(serde_json::json!({"ok": true})).into_response()
            } else {
                axum::Json(serde_json::json!({"ok": false, "reason": "no perm channel"}))
                    .into_response()
            }
        }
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

// ── Agent execution stub ──────────────────────────────────────────────────────

/// Stub agent that echoes the user message with AG-UI events.
///
/// Emits: StepStarted → TextMessageStart → TextMessageChunk(s) → TextMessageEnd → StepFinished.
/// The surrounding RunStarted and RunFinished are emitted by the caller.
async fn run_agent_stub(
    user_text: &str,
    model: &str,
    _thread_id: &str,
    _run_id: &str,
    sse_tx: &tokio::sync::mpsc::UnboundedSender<Result<Event, std::convert::Infallible>>,
) -> Result<(), String> {
    let turn: u32 = 1;
    let step_name = format!("turn-{}", turn);
    let message_id = uuid::Uuid::new_v4().to_string();

    // StepStarted
    send_run_event(sse_tx, &RunEvent::StepStarted { step_name: step_name.clone() });

    // TextMessageStart
    send_run_event(
        sse_tx,
        &RunEvent::TextMessageStart {
            message_id: message_id.clone(),
            role: MessageRole::Assistant,
        },
    );

    // Build response text and stream it in chunks.
    let full_response = format!(
        "[AG-UI stub response from {}]\n\nYou said: {}",
        model, user_text
    );

    let words: Vec<&str> = full_response.split_whitespace().collect();
    let chunk_size = 5usize;

    for (i, chunk) in words.chunks(chunk_size).enumerate() {
        let delta = if i == 0 {
            chunk.join(" ")
        } else {
            format!(" {}", chunk.join(" "))
        };
        send_run_event(
            sse_tx,
            &RunEvent::TextMessageChunk {
                message_id: message_id.clone(),
                delta,
            },
        );
    }

    // TextMessageEnd
    send_run_event(sse_tx, &RunEvent::TextMessageEnd { message_id });

    // StepFinished
    send_run_event(sse_tx, &RunEvent::StepFinished { step_name });

    Ok(())
}

/// Map an [`crate::events::AgentEvent`] stream to AG-UI [`RunEvent`]s and emit them over SSE.
///
/// This function is the real integration point — call it instead of `run_agent_stub`
/// when you have a live `AgentEventReceiver`.
#[allow(dead_code)]
async fn map_agent_events_to_run_events(
    mut rx: crate::events::AgentEventReceiver,
    thread_id: &str,
    run_id: &str,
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
                    // Start a new text message for this turn.
                    let mid = uuid::Uuid::new_v4().to_string();
                    send_run_event(
                        sse_tx,
                        &RunEvent::TextMessageStart {
                            message_id: mid.clone(),
                            role: MessageRole::Assistant,
                        },
                    );
                    current_message_id = Some(mid.clone());
                    first_text_in_turn = false;

                    send_run_event(
                        sse_tx,
                        &RunEvent::TextMessageChunk {
                            message_id: mid,
                            delta: text,
                        },
                    );
                } else if let Some(ref mid) = current_message_id {
                    send_run_event(
                        sse_tx,
                        &RunEvent::TextMessageChunk {
                            message_id: mid.clone(),
                            delta: text,
                        },
                    );
                }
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
                let parent_message_id = current_message_id
                    .clone()
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                send_run_event(
                    sse_tx,
                    &RunEvent::ToolCallStart {
                        tool_call_id: id.clone(),
                        tool_call_name: name.clone(),
                        parent_message_id: parent_message_id.clone(),
                    },
                );
                let delta = serde_json::to_string(&input).unwrap_or_default();
                send_run_event(
                    sse_tx,
                    &RunEvent::ToolCallChunk {
                        tool_call_id: id,
                        delta,
                    },
                );
            }

            AgentEvent::ToolUseCompleted { id, .. } => {
                send_run_event(sse_tx, &RunEvent::ToolCallEnd { tool_call_id: id });
            }

            AgentEvent::ToolUsePermissionNeeded { id, name, input } => {
                send_run_event(
                    sse_tx,
                    &RunEvent::Custom {
                        name: "permission_required".to_string(),
                        value: serde_json::json!({
                            "tool_call_id": id,
                            "tool_name": name,
                            "input": input,
                        }),
                    },
                );
            }

            AgentEvent::Completed { .. } => {
                send_run_event(
                    sse_tx,
                    &RunEvent::RunFinished {
                        thread_id: thread_id.to_string(),
                        run_id: run_id.to_string(),
                    },
                );
                break;
            }

            AgentEvent::Error { message } => {
                send_run_event(
                    sse_tx,
                    &RunEvent::RunError {
                        message,
                        code: None,
                    },
                );
                break;
            }

            // Ignored events: streaming thinking, compaction, usage updates.
            _ => {}
        }
    }
}
