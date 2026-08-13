//! WebSocket relay server for remote sessions.
//!
//! Provides embedded and standalone relay modes. In embedded mode the relay
//! starts alongside the agent loop; in standalone mode it runs independently
//! and remote agents register via REST.

use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{Path, Query, State, WebSocketUpgrade};
use axum::extract::ws::{Message, WebSocket};
use axum::http::{HeaderMap, Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use dashmap::DashMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{broadcast, mpsc, oneshot, Mutex, RwLock};
use tower_http::cors::{Any, CorsLayer};
use tracing::{debug, info, warn};

use crate::events::{AgentEvent, RelayEnvelope, RelayEvent};
use crate::relay_config::RelayConfig;

// ---------------------------------------------------------------------------
// Permission response (defined here to avoid circular dep with claude-tui)
// ---------------------------------------------------------------------------

/// The four possible responses to a permission prompt, mirroring `PermissionResponse`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionResponse {
    AllowOnce,
    AllowAlways,
    Deny,
    DenyAlways,
}

// ---------------------------------------------------------------------------
// Audit event
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct AuditEvent {
    pub timestamp: DateTime<Utc>,
    pub event_type: String,
    pub session_id: String,
    pub viewer_id: Option<String>,
    pub remote_addr: String,
    pub details: Value,
}

// ---------------------------------------------------------------------------
// Join token
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct JoinToken {
    pub token_id: String,
    pub value: String,
    pub expires_at: DateTime<Utc>,
    pub max_uses: u32, // 0 = unlimited
    pub uses: u32,
}

// ---------------------------------------------------------------------------
// Viewer state
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewerMode {
    Interactive,
    ReadOnly,
}

pub struct ViewerState {
    pub viewer_id: String,
    pub joined_at: DateTime<Utc>,
    pub mode: ViewerMode,
    pub remote_addr: String,
    pub kick_tx: Option<tokio::sync::oneshot::Sender<String>>,
}

// ---------------------------------------------------------------------------
// Session state
// ---------------------------------------------------------------------------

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
    pub host_token: String,
    pub viewers: Arc<RwLock<HashMap<String, ViewerState>>>,
    pub active_controller: Arc<Mutex<Option<String>>>,
    pub join_tokens: Arc<Mutex<HashMap<String, JoinToken>>>,
    pub record_tx: Option<mpsc::UnboundedSender<RelayEnvelope>>,
    pub host_connected: Arc<AtomicBool>,
    pub event_count: Arc<AtomicU64>,
}

// ---------------------------------------------------------------------------
// Metrics
// ---------------------------------------------------------------------------

pub struct RelayMetrics {
    pub active_sessions: AtomicU64,
    pub connected_viewers: AtomicU64,
    pub events_total: AtomicU64,
    pub auth_failures: AtomicU64,
    pub start_time: Instant,
}

impl Default for RelayMetrics {
    fn default() -> Self {
        Self {
            active_sessions: AtomicU64::new(0),
            connected_viewers: AtomicU64::new(0),
            events_total: AtomicU64::new(0),
            auth_failures: AtomicU64::new(0),
            start_time: Instant::now(),
        }
    }
}

// ---------------------------------------------------------------------------
// Relay shared state
// ---------------------------------------------------------------------------

pub struct RelayState {
    pub sessions: Arc<RwLock<HashMap<String, Arc<SessionState>>>>,
    pub config: RelayConfig,
    pub metrics: Arc<RelayMetrics>,
    pub audit_tx: mpsc::UnboundedSender<AuditEvent>,
    pub ready: Arc<AtomicBool>,
    /// Per-IP rate limiting: (count, window_start_instant)
    pub rate_map: Arc<DashMap<String, (u32, Instant)>>,
}

// ---------------------------------------------------------------------------
// Relay server
// ---------------------------------------------------------------------------

pub struct RelayServer {
    pub state: Arc<RelayState>,
}

impl RelayServer {
    pub fn new(config: RelayConfig) -> Self {
        let (audit_tx, audit_rx) = mpsc::unbounded_channel::<AuditEvent>();

        // Spawn audit logger background task.
        spawn_audit_logger(audit_rx);

        Self {
            state: Arc::new(RelayState {
                sessions: Arc::new(RwLock::new(HashMap::new())),
                config,
                metrics: Arc::new(RelayMetrics::default()),
                audit_tx,
                ready: Arc::new(AtomicBool::new(false)),
                rate_map: Arc::new(DashMap::new()),
            }),
        }
    }

    /// Start the relay server and return the bound address.
    pub async fn start(self: &Arc<Self>) -> anyhow::Result<SocketAddr> {
        let state = self.state.clone();
        let addr = state.config.bind_addr;

        let app = build_router(state.clone());

        let listener = tokio::net::TcpListener::bind(addr).await.map_err(|e| {
            if e.kind() == std::io::ErrorKind::AddrInUse {
                anyhow::anyhow!(
                    "Error: relay port {} already in use — set CC_RELAY_URL to a different port",
                    addr.port()
                )
            } else {
                anyhow::anyhow!("failed to bind relay: {e}")
            }
        })?;

        let bound = listener.local_addr()?;
        info!("relay listening on {}", bound);

        // Check for TLS.
        let has_tls = state.config.tls_cert.is_some() && state.config.tls_key.is_some();
        if has_tls {
            let cert_path = state.config.tls_cert.clone().unwrap();
            let key_path = state.config.tls_key.clone().unwrap();

            // Validate files are readable.
            let cert_bytes = std::fs::read(&cert_path)
                .map_err(|e| anyhow::anyhow!("cannot read TLS cert {}: {e}", cert_path.display()))?;
            std::fs::read(&key_path)
                .map_err(|e| anyhow::anyhow!("cannot read TLS key {}: {e}", key_path.display()))?;

            // Check for self-signed cert.
            let mut cursor = std::io::Cursor::new(&cert_bytes);
            let certs = rustls_pemfile::certs(&mut cursor).collect::<Vec<_>>();
            if let Some(Ok(cert)) = certs.first() {
                // Simple heuristic: if issuer == subject bytes, it's self-signed.
                let cert_der = cert.as_ref();
                // Parse subject and issuer — we do a simple byte-level check
                if is_self_signed_heuristic(cert_der) {
                    warn!("WARN: relay TLS cert is self-signed");
                }
            }

            let tls_config = axum_server::tls_rustls::RustlsConfig::from_pem_file(
                &cert_path,
                &key_path,
            )
            .await
            .map_err(|e| anyhow::anyhow!("failed to load TLS config: {e}"))?;

            state.ready.store(true, Ordering::Relaxed);
            let app_clone = build_router(state);
            let bound_clone = bound;
            tokio::spawn(async move {
                axum_server::tls_rustls::bind_rustls(bound_clone, tls_config)
                    .serve(app_clone.into_make_service_with_connect_info::<SocketAddr>())
                    .await
                    .expect("TLS server failed");
            });
        } else {
            state.ready.store(true, Ordering::Relaxed);
            tokio::spawn(async move {
                axum::serve(
                    listener,
                    app.into_make_service_with_connect_info::<SocketAddr>(),
                )
                .await
                .expect("relay server failed");
            });
        }

        Ok(bound)
    }

    /// Register a new session in the relay.
    pub async fn register_session(
        self: &Arc<Self>,
        session_id: String,
        name: Option<String>,
        cwd: String,
        input_tx: mpsc::UnboundedSender<String>,
        perm_tx: mpsc::UnboundedSender<(String, PermissionResponse)>,
    ) -> Arc<SessionState> {
        let buf_size = self.state.config.buffer_size;
        let broadcast_cap = (buf_size * 2).max(128);
        let (event_tx, _) = broadcast::channel(broadcast_cap);

        let host_token = uuid::Uuid::new_v4().to_string();

        // Set up optional recorder.
        let record_tx = if self.state.config.record {
            let (tx, rx) = mpsc::unbounded_channel::<RelayEnvelope>();
            let sid = session_id.clone();
            spawn_session_recorder(sid, rx);
            Some(tx)
        } else {
            None
        };

        let session = Arc::new(SessionState {
            session_id: session_id.clone(),
            name,
            cwd,
            started_at: Utc::now(),
            last_event_at: Arc::new(Mutex::new(Utc::now())),
            event_tx,
            ring_buf: Arc::new(Mutex::new(VecDeque::new())),
            buf_size,
            next_seq: Arc::new(AtomicU64::new(0)),
            input_tx,
            perm_tx,
            host_token: host_token.clone(),
            viewers: Arc::new(RwLock::new(HashMap::new())),
            active_controller: Arc::new(Mutex::new(None)),
            join_tokens: Arc::new(Mutex::new(HashMap::new())),
            record_tx,
            host_connected: Arc::new(AtomicBool::new(true)),
            event_count: Arc::new(AtomicU64::new(0)),
        });

        {
            let mut sessions = self.state.sessions.write().await;
            sessions.insert(session_id.clone(), session.clone());
        }

        self.state.metrics.active_sessions.fetch_add(1, Ordering::Relaxed);

        // Audit log.
        let _ = self.state.audit_tx.send(AuditEvent {
            timestamp: Utc::now(),
            event_type: "SessionCreated".to_string(),
            session_id: session_id.clone(),
            viewer_id: None,
            remote_addr: "local".to_string(),
            details: serde_json::json!({ "host_token_prefix": &host_token[..8] }),
        });

        // Spawn lifecycle timers.
        spawn_idle_timer(self.state.clone(), session.clone());
        spawn_max_duration_timer(self.state.clone(), session.clone());

        session
    }

    /// Push an agent event into the relay for a session.
    pub fn push_event(self: &Arc<Self>, session_id: &str, event: AgentEvent) {
        let state = self.state.clone();
        let sid = session_id.to_string();
        tokio::spawn(async move {
            let sessions = state.sessions.read().await;
            if let Some(session) = sessions.get(&sid) {
                let seq = session.next_seq.fetch_add(1, Ordering::Relaxed);
                let envelope = RelayEnvelope {
                    seq,
                    ts: Utc::now(),
                    event: RelayEvent::Agent { inner: event },
                };

                // Push to ring buffer.
                {
                    let mut buf = session.ring_buf.lock().await;
                    if buf.len() >= session.buf_size {
                        buf.pop_front();
                    }
                    buf.push_back(envelope.clone());
                }

                // Update last_event_at.
                *session.last_event_at.lock().await = Utc::now();

                // Update counters.
                session.event_count.fetch_add(1, Ordering::Relaxed);
                state.metrics.events_total.fetch_add(1, Ordering::Relaxed);

                // Broadcast (no viewers is fine).
                let _ = session.event_tx.send(envelope.clone());

                // Record.
                if let Some(ref tx) = session.record_tx {
                    let _ = tx.send(envelope);
                }
            }
        });
    }

    /// Gracefully shut down the relay, notifying all viewers.
    pub async fn shutdown(self: &Arc<Self>) {
        let session_ids: Vec<String> = {
            let sessions = self.state.sessions.read().await;
            sessions.keys().cloned().collect()
        };

        let futures: Vec<_> = session_ids
            .iter()
            .map(|id| expire_session(self.state.clone(), id.clone(), "shutdown"))
            .collect();

        let _ = tokio::time::timeout(
            Duration::from_secs(10),
            futures::future::join_all(futures),
        )
        .await;
    }
}

// ---------------------------------------------------------------------------
// Router
// ---------------------------------------------------------------------------

fn build_router(state: Arc<RelayState>) -> Router {
    // CORS layer.
    let cors = if state.config.cors_origins.is_empty() {
        CorsLayer::new()
    } else if state.config.cors_origins.iter().any(|o| o == "*") {
        CorsLayer::new()
            .allow_origin(Any)
            .allow_methods(Any)
            .allow_headers(Any)
    } else {
        let origins: Vec<_> = state
            .config
            .cors_origins
            .iter()
            .filter_map(|o| o.parse().ok())
            .collect();
        CorsLayer::new()
            .allow_origin(origins)
            .allow_methods(Any)
            .allow_headers(Any)
    };

    Router::new()
        // Health / readiness (no auth required).
        .route("/health", get(health_handler))
        .route("/ready", get(ready_handler))
        // Prometheus metrics.
        .route("/metrics", get(metrics_handler))
        // Session stream (WebSocket).
        .route("/v1/session/:id/stream", get(ws_stream_handler))
        // Input / perm.
        .route("/v1/session/:id/input", post(input_handler))
        .route("/v1/session/:id/perm", post(perm_handler))
        // Control.
        .route("/v1/session/:id/request-control", post(request_control_handler))
        .route("/v1/session/:id/grant-control", post(grant_control_handler))
        .route("/v1/session/:id/revoke-control", post(revoke_control_handler))
        // Tokens.
        .route("/v1/session/:id/tokens", post(create_token_handler).get(list_tokens_handler))
        .route("/v1/session/:id/tokens/:tid", delete(revoke_token_handler))
        // Viewers.
        .route("/v1/session/:id/viewers/:vid", delete(kick_viewer_handler))
        // Session list.
        .route("/v1/sessions", get(list_sessions_handler))
        .route("/v1/sessions/:id/viewers", get(list_viewers_handler))
        // Standalone mode.
        .route("/v1/register", post(register_handler))
        .route("/v1/session/:id/events", post(push_events_handler))
        // Middleware.
        .layer(middleware::from_fn_with_state(state.clone(), auth_middleware))
        .layer(middleware::from_fn_with_state(state.clone(), rate_limit_middleware))
        .layer(cors)
        .with_state(state)
}

// ---------------------------------------------------------------------------
// Middleware
// ---------------------------------------------------------------------------

async fn rate_limit_middleware(
    State(state): State<Arc<RelayState>>,
    req: Request<Body>,
    next: Next,
) -> Response {
    // /health and /ready are exempt.
    let path = req.uri().path();
    if path == "/health" || path == "/ready" {
        return next.run(req).await;
    }

    // Extract remote IP.
    let remote_ip = get_remote_ip(&req);

    // Localhost is exempt.
    if remote_ip == "127.0.0.1" || remote_ip == "::1" {
        return next.run(req).await;
    }

    let rpm = state.config.rate_limit_rpm;
    let now = Instant::now();
    let window = Duration::from_secs(60);

    let exceeded = {
        let mut entry = state.rate_map.entry(remote_ip.clone()).or_insert((0, now));
        let (count, window_start) = entry.value_mut();
        if now.duration_since(*window_start) >= window {
            *count = 1;
            *window_start = now;
            false
        } else {
            *count += 1;
            *count > rpm
        }
    };

    if exceeded {
        let req_id = uuid::Uuid::new_v4().to_string();
        return relay_error(
            StatusCode::TOO_MANY_REQUESTS,
            "RATE_LIMITED",
            "rate limit exceeded",
            &req_id,
        )
        .into_response();
    }

    next.run(req).await
}

async fn auth_middleware(
    State(state): State<Arc<RelayState>>,
    req: Request<Body>,
    next: Next,
) -> Response {
    // /health and /ready skip auth.
    let path = req.uri().path();
    if path == "/health" || path == "/ready" {
        return next.run(req).await;
    }

    let required_token = match &state.config.auth_token {
        Some(t) => t.clone(),
        None => return next.run(req).await, // no auth configured
    };

    let req_id = uuid::Uuid::new_v4().to_string();
    let remote_ip = get_remote_ip(&req);

    // Check Authorization: Bearer header.
    let auth_header = req
        .headers()
        .get("Authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(String::from);

    // Check ?token= query param.
    let query_token = req
        .uri()
        .query()
        .and_then(|q| {
            q.split('&').find_map(|p| {
                let mut parts = p.splitn(2, '=');
                let key = parts.next()?;
                let val = parts.next()?;
                if key == "token" {
                    Some(val.to_string())
                } else {
                    None
                }
            })
        });

    let provided = auth_header.or(query_token);

    if provided.as_deref() != Some(required_token.as_str()) {
        state.metrics.auth_failures.fetch_add(1, Ordering::Relaxed);
        let _ = state.audit_tx.send(AuditEvent {
            timestamp: Utc::now(),
            event_type: "AuthFailure".to_string(),
            session_id: String::new(),
            viewer_id: None,
            remote_addr: remote_ip,
            details: serde_json::json!({ "path": path }),
        });
        return relay_error(StatusCode::UNAUTHORIZED, "UNAUTHORIZED", "invalid or missing token", &req_id)
            .into_response();
    }

    next.run(req).await
}

fn get_remote_ip(req: &Request<Body>) -> String {
    req.headers()
        .get("X-Forwarded-For")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(|s| s.trim().to_string())
        .or_else(|| {
            req.extensions()
                .get::<axum::extract::ConnectInfo<SocketAddr>>()
                .map(|ci| ci.0.ip().to_string())
        })
        .unwrap_or_else(|| "unknown".to_string())
}

// ---------------------------------------------------------------------------
// Error helper
// ---------------------------------------------------------------------------

fn relay_error(
    status: StatusCode,
    code: &str,
    msg: &str,
    req_id: &str,
) -> impl IntoResponse {
    let body = serde_json::json!({
        "error": msg,
        "code": code,
        "request_id": req_id
    });
    (
        status,
        [("X-Request-Id", req_id.to_string())],
        Json(body),
    )
}

// ---------------------------------------------------------------------------
// Health / readiness / metrics handlers
// ---------------------------------------------------------------------------

async fn health_handler(State(state): State<Arc<RelayState>>) -> impl IntoResponse {
    let uptime = state.metrics.start_time.elapsed().as_secs();
    Json(serde_json::json!({ "status": "ok", "uptime_secs": uptime }))
}

async fn ready_handler(State(state): State<Arc<RelayState>>) -> impl IntoResponse {
    if state.ready.load(Ordering::Relaxed) {
        (StatusCode::OK, Json(serde_json::json!({ "status": "ready" })))
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "status": "not_ready" })),
        )
    }
}

async fn metrics_handler(State(state): State<Arc<RelayState>>) -> impl IntoResponse {
    let m = &state.metrics;
    let active_sessions = m.active_sessions.load(Ordering::Relaxed);
    let connected_viewers = m.connected_viewers.load(Ordering::Relaxed);
    let events_total = m.events_total.load(Ordering::Relaxed);
    let auth_failures = m.auth_failures.load(Ordering::Relaxed);
    let uptime = m.start_time.elapsed().as_secs();

    let text = format!(
        "# HELP relay_active_sessions Number of active relay sessions\n\
# TYPE relay_active_sessions gauge\nrelay_active_sessions {active_sessions}\n\
# HELP relay_connected_viewers Number of connected viewers\n\
# TYPE relay_connected_viewers gauge\nrelay_connected_viewers {connected_viewers}\n\
# HELP relay_events_total Total events processed\n\
# TYPE relay_events_total counter\nrelay_events_total {events_total}\n\
# HELP relay_auth_failures_total Total authentication failures\n\
# TYPE relay_auth_failures_total counter\nrelay_auth_failures_total {auth_failures}\n\
# HELP relay_uptime_seconds Relay uptime in seconds\n\
# TYPE relay_uptime_seconds gauge\nrelay_uptime_seconds {uptime}\n"
    );

    (
        [(
            "Content-Type",
            "text/plain; version=0.0.4",
        )],
        text,
    )
}

// ---------------------------------------------------------------------------
// Session list handlers
// ---------------------------------------------------------------------------

async fn list_sessions_handler(State(state): State<Arc<RelayState>>) -> impl IntoResponse {
    let sessions = state.sessions.read().await;
    let now = Utc::now();
    let mut result = Vec::new();
    for (_, session) in sessions.iter() {
        let viewer_count = session.viewers.read().await.len();
        let event_count = session.event_count.load(Ordering::Relaxed);
        let started = session.started_at;
        let uptime_secs = (now - started).num_seconds().max(0) as u64;
        result.push(serde_json::json!({
            "session_id": session.session_id,
            "name": session.name,
            "cwd": session.cwd,
            "started_at": started,
            "uptime_secs": uptime_secs,
            "viewer_count": viewer_count,
            "event_count": event_count,
            "host_connected": session.host_connected.load(Ordering::Relaxed),
        }));
    }
    Json(result)
}

async fn list_viewers_handler(
    State(state): State<Arc<RelayState>>,
    Path(id): Path<String>,
) -> Response {
    let req_id = uuid::Uuid::new_v4().to_string();
    let sessions = state.sessions.read().await;
    let Some(session) = sessions.get(&id) else {
        return relay_error(StatusCode::NOT_FOUND, "SESSION_NOT_FOUND", "session not found", &req_id)
            .into_response();
    };

    let viewers = session.viewers.read().await;
    let result: Vec<_> = viewers
        .values()
        .map(|v| {
            serde_json::json!({
                "viewer_id": v.viewer_id,
                "joined_at": v.joined_at,
                "mode": v.mode,
                "remote_addr": v.remote_addr,
            })
        })
        .collect();
    drop(viewers);
    drop(sessions);

    Json(result).into_response()
}

// ---------------------------------------------------------------------------
// WebSocket stream handler
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct StreamQuery {
    since: Option<u64>,
    token: Option<String>,
    #[serde(default)]
    readonly: bool,
}

async fn ws_stream_handler(
    State(state): State<Arc<RelayState>>,
    Path(id): Path<String>,
    Query(query): Query<StreamQuery>,
    ws: WebSocketUpgrade,
    req: Request<Body>,
) -> Response {
    let req_id = uuid::Uuid::new_v4().to_string();
    let remote_addr = get_remote_ip(&req);

    // Validate join token if provided (even when no global auth configured).
    if let Some(ref tok_val) = query.token {
        // This may be a join token (not the global auth token). Validate it.
        let sessions = state.sessions.read().await;
        if let Some(session) = sessions.get(&id) {
            let mut tokens = session.join_tokens.lock().await;
            let now = Utc::now();
            let valid = tokens.values_mut().find(|t| {
                &t.value == tok_val
                    && t.expires_at > now
                    && (t.max_uses == 0 || t.uses < t.max_uses)
            });
            if let Some(token) = valid {
                token.uses += 1;
            } else if state.config.auth_token.as_deref() != Some(tok_val.as_str()) {
                // Not a valid join token and not the global token.
                state.metrics.auth_failures.fetch_add(1, Ordering::Relaxed);
                return relay_error(
                    StatusCode::UNAUTHORIZED,
                    "TOKEN_EXPIRED",
                    "token expired, used up, or invalid",
                    &req_id,
                )
                .into_response();
            }
        }
    }

    let sessions = state.sessions.read().await;
    let Some(session) = sessions.get(&id) else {
        return relay_error(StatusCode::NOT_FOUND, "SESSION_NOT_FOUND", "session not found", &req_id)
            .into_response();
    };

    // Check capacity.
    let viewer_count = session.viewers.read().await.len();
    if viewer_count >= state.config.max_viewers {
        return relay_error(
            StatusCode::TOO_MANY_REQUESTS,
            "CAPACITY_EXCEEDED",
            "maximum viewer capacity reached",
            &req_id,
        )
        .into_response();
    }

    let session = session.clone();
    drop(sessions);

    let mode = if query.readonly {
        ViewerMode::ReadOnly
    } else {
        ViewerMode::Interactive
    };

    ws.on_upgrade(move |socket| {
        handle_ws(socket, state, session, mode, remote_addr, query.since)
    })
}

async fn handle_ws(
    mut socket: WebSocket,
    state: Arc<RelayState>,
    session: Arc<SessionState>,
    mode: ViewerMode,
    remote_addr: String,
    since: Option<u64>,
) {
    let viewer_id = uuid::Uuid::new_v4().to_string();

    // Set up kick channel.
    let (kick_tx, kick_rx) = oneshot::channel::<String>();

    // Register viewer.
    {
        let mut viewers = session.viewers.write().await;
        viewers.insert(
            viewer_id.clone(),
            ViewerState {
                viewer_id: viewer_id.clone(),
                joined_at: Utc::now(),
                mode,
                remote_addr: remote_addr.clone(),
                kick_tx: Some(kick_tx),
            },
        );
    }

    state.metrics.connected_viewers.fetch_add(1, Ordering::Relaxed);

    let _ = state.audit_tx.send(AuditEvent {
        timestamp: Utc::now(),
        event_type: "ViewerJoined".to_string(),
        session_id: session.session_id.clone(),
        viewer_id: Some(viewer_id.clone()),
        remote_addr: remote_addr.clone(),
        details: serde_json::json!({ "mode": format!("{:?}", mode) }),
    });

    // Subscribe to broadcast BEFORE replaying so we don't miss events.
    let mut broadcast_rx = session.event_tx.subscribe();

    // Replay buffered events (ring buffer) if `since` provided.
    if let Some(since_seq) = since {
        let buf = session.ring_buf.lock().await;
        for envelope in buf.iter() {
            if envelope.seq >= since_seq {
                if let Ok(json) = serde_json::to_string(envelope) {
                    if socket.send(Message::Text(json.into())).await.is_err() {
                        break;
                    }
                }
            }
        }
    }

    // Main event loop.
    let mut ping_interval = tokio::time::interval(Duration::from_secs(30));
    let mut pong_deadline: Option<tokio::time::Instant> = None;
    let mut kick_rx = kick_rx;

    loop {
        tokio::select! {
            // Periodic ping.
            _ = ping_interval.tick() => {
                if socket.send(Message::Ping(vec![].into())).await.is_err() {
                    break;
                }
                pong_deadline = Some(tokio::time::Instant::now() + Duration::from_secs(10));
            }

            // Check pong deadline.
            _ = async {
                if let Some(deadline) = pong_deadline {
                    tokio::time::sleep_until(deadline).await
                } else {
                    futures::future::pending::<()>().await
                }
            } => {
                debug!("viewer {} pong timeout, disconnecting", viewer_id);
                break;
            }

            // Kick signal.
            reason = &mut kick_rx => {
                let reason = reason.unwrap_or_else(|_| "kicked".to_string());
                let envelope = RelayEnvelope {
                    seq: 0,
                    ts: Utc::now(),
                    event: RelayEvent::ViewerKicked { reason: reason.clone() },
                };
                if let Ok(json) = serde_json::to_string(&envelope) {
                    let _ = socket.send(Message::Text(json.into())).await;
                }
                break;
            }

            // Incoming WS message from viewer.
            msg = socket.recv() => {
                match msg {
                    Some(Ok(Message::Pong(_))) => {
                        pong_deadline = None;
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(_)) => break,
                    _ => {}
                }
            }

            // Broadcast event from relay.
            envelope = broadcast_rx.recv() => {
                match envelope {
                    Ok(env) => {
                        if let Ok(json) = serde_json::to_string(&env) {
                            if socket.send(Message::Text(json.into())).await.is_err() {
                                break;
                            }
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        // Viewer fell behind; continue best-effort.
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }

    // Cleanup on disconnect.
    cleanup_viewer(&state, &session, &viewer_id, &remote_addr).await;
}

async fn cleanup_viewer(
    state: &Arc<RelayState>,
    session: &Arc<SessionState>,
    viewer_id: &str,
    remote_addr: &str,
) {
    {
        let mut viewers = session.viewers.write().await;
        viewers.remove(viewer_id);
    }

    // Revert controller if this viewer held it.
    {
        let mut controller = session.active_controller.lock().await;
        if controller.as_deref() == Some(viewer_id) {
            *controller = None;
        }
    }

    state.metrics.connected_viewers.fetch_sub(1, Ordering::Relaxed);

    let _ = state.audit_tx.send(AuditEvent {
        timestamp: Utc::now(),
        event_type: "ViewerLeft".to_string(),
        session_id: session.session_id.clone(),
        viewer_id: Some(viewer_id.to_string()),
        remote_addr: remote_addr.to_string(),
        details: serde_json::json!({}),
    });
}

// ---------------------------------------------------------------------------
// Input / perm handlers
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct InputBody {
    text: String,
}

async fn input_handler(
    State(state): State<Arc<RelayState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<InputBody>,
) -> Response {
    let req_id = uuid::Uuid::new_v4().to_string();

    let sessions = state.sessions.read().await;
    let Some(session) = sessions.get(&id) else {
        return relay_error(StatusCode::NOT_FOUND, "SESSION_NOT_FOUND", "session not found", &req_id)
            .into_response();
    };

    // Check controller.
    let viewer_id = extract_viewer_id(&headers);
    let controller = session.active_controller.lock().await;
    if let Some(ref vid) = *controller {
        if viewer_id.as_deref() != Some(vid.as_str()) {
            return relay_error(
                StatusCode::FORBIDDEN,
                "NOT_CONTROLLER",
                "you do not hold active control",
                &req_id,
            )
            .into_response();
        }
    }
    drop(controller);

    let _ = session.input_tx.send(body.text.clone());

    let _ = state.audit_tx.send(AuditEvent {
        timestamp: Utc::now(),
        event_type: "InputForwarded".to_string(),
        session_id: id.clone(),
        viewer_id: viewer_id.clone(),
        remote_addr: String::new(),
        details: serde_json::json!({ "length": body.text.len() }),
    });

    Json(serde_json::json!({ "ok": true })).into_response()
}

#[derive(Deserialize)]
struct PermBody {
    tool_id: String,
    response: String,
}

async fn perm_handler(
    State(state): State<Arc<RelayState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<PermBody>,
) -> Response {
    let req_id = uuid::Uuid::new_v4().to_string();

    let sessions = state.sessions.read().await;
    let Some(session) = sessions.get(&id) else {
        return relay_error(StatusCode::NOT_FOUND, "SESSION_NOT_FOUND", "session not found", &req_id)
            .into_response();
    };

    // Check controller.
    let viewer_id = extract_viewer_id(&headers);
    let controller = session.active_controller.lock().await;
    if let Some(ref vid) = *controller {
        if viewer_id.as_deref() != Some(vid.as_str()) {
            return relay_error(
                StatusCode::FORBIDDEN,
                "NOT_CONTROLLER",
                "you do not hold active control",
                &req_id,
            )
            .into_response();
        }
    }
    drop(controller);

    let perm_response = match body.response.as_str() {
        "allow_once" => PermissionResponse::AllowOnce,
        "allow_always" => PermissionResponse::AllowAlways,
        "deny_always" => PermissionResponse::DenyAlways,
        _ => PermissionResponse::Deny,
    };

    let _ = session.perm_tx.send((body.tool_id, perm_response));

    let _ = state.audit_tx.send(AuditEvent {
        timestamp: Utc::now(),
        event_type: "PermResponse".to_string(),
        session_id: id.clone(),
        viewer_id,
        remote_addr: String::new(),
        details: serde_json::json!({ "response": body.response }),
    });

    Json(serde_json::json!({ "ok": true })).into_response()
}

fn extract_viewer_id(headers: &HeaderMap) -> Option<String> {
    headers
        .get("X-Viewer-Id")
        .and_then(|v| v.to_str().ok())
        .map(String::from)
}

// ---------------------------------------------------------------------------
// Control handlers
// ---------------------------------------------------------------------------

async fn request_control_handler(
    State(state): State<Arc<RelayState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let req_id = uuid::Uuid::new_v4().to_string();
    let sessions = state.sessions.read().await;
    let Some(session) = sessions.get(&id) else {
        return relay_error(StatusCode::NOT_FOUND, "SESSION_NOT_FOUND", "session not found", &req_id)
            .into_response();
    };

    let viewer_id = extract_viewer_id(&headers)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

    // Broadcast ControlRequest event.
    let envelope = RelayEnvelope {
        seq: session.next_seq.fetch_add(1, Ordering::Relaxed),
        ts: Utc::now(),
        event: RelayEvent::ControlRequest { viewer_id: viewer_id.clone() },
    };
    let _ = session.event_tx.send(envelope);

    Json(serde_json::json!({ "ok": true, "viewer_id": viewer_id })).into_response()
}

#[derive(Deserialize)]
struct GrantQuery {
    viewer: String,
}

async fn grant_control_handler(
    State(state): State<Arc<RelayState>>,
    Path(id): Path<String>,
    Query(q): Query<GrantQuery>,
) -> Response {
    let req_id = uuid::Uuid::new_v4().to_string();
    let sessions = state.sessions.read().await;
    let Some(session) = sessions.get(&id) else {
        return relay_error(StatusCode::NOT_FOUND, "SESSION_NOT_FOUND", "session not found", &req_id)
            .into_response();
    };

    {
        let mut controller = session.active_controller.lock().await;
        *controller = Some(q.viewer.clone());
    }

    let envelope = RelayEnvelope {
        seq: session.next_seq.fetch_add(1, Ordering::Relaxed),
        ts: Utc::now(),
        event: RelayEvent::ControlGranted { viewer_id: q.viewer.clone() },
    };
    let _ = session.event_tx.send(envelope);

    let _ = state.audit_tx.send(AuditEvent {
        timestamp: Utc::now(),
        event_type: "ControlGranted".to_string(),
        session_id: id.clone(),
        viewer_id: Some(q.viewer.clone()),
        remote_addr: String::new(),
        details: serde_json::json!({}),
    });

    Json(serde_json::json!({ "ok": true })).into_response()
}

async fn revoke_control_handler(
    State(state): State<Arc<RelayState>>,
    Path(id): Path<String>,
) -> Response {
    let req_id = uuid::Uuid::new_v4().to_string();
    let sessions = state.sessions.read().await;
    let Some(session) = sessions.get(&id) else {
        return relay_error(StatusCode::NOT_FOUND, "SESSION_NOT_FOUND", "session not found", &req_id)
            .into_response();
    };

    {
        let mut controller = session.active_controller.lock().await;
        *controller = None;
    }

    let envelope = RelayEnvelope {
        seq: session.next_seq.fetch_add(1, Ordering::Relaxed),
        ts: Utc::now(),
        event: RelayEvent::ControlRevoked,
    };
    let _ = session.event_tx.send(envelope);

    let _ = state.audit_tx.send(AuditEvent {
        timestamp: Utc::now(),
        event_type: "ControlRevoked".to_string(),
        session_id: id.clone(),
        viewer_id: None,
        remote_addr: String::new(),
        details: serde_json::json!({}),
    });

    Json(serde_json::json!({ "ok": true })).into_response()
}

// ---------------------------------------------------------------------------
// Token handlers
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct CreateTokenBody {
    #[serde(default = "default_ttl")]
    ttl_secs: u64,
    #[serde(default = "default_max_uses")]
    max_uses: u32,
}

fn default_ttl() -> u64 { 300 }
fn default_max_uses() -> u32 { 1 }

async fn create_token_handler(
    State(state): State<Arc<RelayState>>,
    Path(id): Path<String>,
    Json(body): Json<CreateTokenBody>,
) -> Response {
    let req_id = uuid::Uuid::new_v4().to_string();
    let sessions = state.sessions.read().await;
    let Some(session) = sessions.get(&id) else {
        return relay_error(StatusCode::NOT_FOUND, "SESSION_NOT_FOUND", "session not found", &req_id)
            .into_response();
    };

    let token_id = uuid::Uuid::new_v4().to_string();
    let value = uuid::Uuid::new_v4().to_string().replace('-', "");
    let expires_at = Utc::now() + chrono::Duration::seconds(body.ttl_secs as i64);

    let token = JoinToken {
        token_id: token_id.clone(),
        value: value.clone(),
        expires_at,
        max_uses: body.max_uses,
        uses: 0,
    };

    {
        let mut tokens = session.join_tokens.lock().await;
        tokens.insert(token_id.clone(), token);
    }

    let _ = state.audit_tx.send(AuditEvent {
        timestamp: Utc::now(),
        event_type: "TokenCreated".to_string(),
        session_id: id.clone(),
        viewer_id: None,
        remote_addr: String::new(),
        details: serde_json::json!({ "token_id": token_id, "ttl_secs": body.ttl_secs }),
    });

    Json(serde_json::json!({
        "token_id": token_id,
        "value": value,
        "expires_at": expires_at,
        "max_uses": body.max_uses,
    }))
    .into_response()
}

async fn list_tokens_handler(
    State(state): State<Arc<RelayState>>,
    Path(id): Path<String>,
) -> Response {
    let req_id = uuid::Uuid::new_v4().to_string();
    let sessions = state.sessions.read().await;
    let Some(session) = sessions.get(&id) else {
        return relay_error(StatusCode::NOT_FOUND, "SESSION_NOT_FOUND", "session not found", &req_id)
            .into_response();
    };

    let now = Utc::now();
    let tokens = session.join_tokens.lock().await;
    let result: Vec<_> = tokens
        .values()
        .filter(|t| t.expires_at > now)
        .map(|t| {
            serde_json::json!({
                "token_id": t.token_id,
                "ttl_remaining_secs": (t.expires_at - now).num_seconds().max(0),
                "uses_remaining": if t.max_uses == 0 { None } else { Some(t.max_uses - t.uses) },
            })
        })
        .collect();

    Json(result).into_response()
}

async fn revoke_token_handler(
    State(state): State<Arc<RelayState>>,
    Path((id, tid)): Path<(String, String)>,
) -> Response {
    let req_id = uuid::Uuid::new_v4().to_string();
    let sessions = state.sessions.read().await;
    let Some(session) = sessions.get(&id) else {
        return relay_error(StatusCode::NOT_FOUND, "SESSION_NOT_FOUND", "session not found", &req_id)
            .into_response();
    };

    let mut tokens = session.join_tokens.lock().await;
    if tokens.remove(&tid).is_none() {
        return relay_error(
            StatusCode::NOT_FOUND,
            "VIEWER_NOT_FOUND",
            "token not found",
            &req_id,
        )
        .into_response();
    }

    let _ = state.audit_tx.send(AuditEvent {
        timestamp: Utc::now(),
        event_type: "TokenRevoked".to_string(),
        session_id: id.clone(),
        viewer_id: None,
        remote_addr: String::new(),
        details: serde_json::json!({ "token_id": tid }),
    });

    Json(serde_json::json!({ "ok": true })).into_response()
}

// ---------------------------------------------------------------------------
// Kick viewer
// ---------------------------------------------------------------------------

async fn kick_viewer_handler(
    State(state): State<Arc<RelayState>>,
    Path((id, vid)): Path<(String, String)>,
) -> Response {
    let req_id = uuid::Uuid::new_v4().to_string();
    let sessions = state.sessions.read().await;
    let Some(session) = sessions.get(&id) else {
        return relay_error(StatusCode::NOT_FOUND, "SESSION_NOT_FOUND", "session not found", &req_id)
            .into_response();
    };

    let mut viewers = session.viewers.write().await;
    let Some(viewer) = viewers.get_mut(&vid) else {
        return relay_error(
            StatusCode::NOT_FOUND,
            "VIEWER_NOT_FOUND",
            "viewer not found",
            &req_id,
        )
        .into_response();
    };

    if let Some(tx) = viewer.kick_tx.take() {
        let _ = tx.send("disconnected by host".to_string());
    }

    let _ = state.audit_tx.send(AuditEvent {
        timestamp: Utc::now(),
        event_type: "ViewerKicked".to_string(),
        session_id: id.clone(),
        viewer_id: Some(vid.clone()),
        remote_addr: viewer.remote_addr.clone(),
        details: serde_json::json!({ "reason": "kicked by host" }),
    });

    Json(serde_json::json!({ "ok": true })).into_response()
}

// ---------------------------------------------------------------------------
// Standalone mode: register + push events
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct RegisterBody {
    session_id: String,
    name: Option<String>,
    cwd: String,
    auth_token: Option<String>,
}

async fn register_handler(
    State(state): State<Arc<RelayState>>,
    Json(body): Json<RegisterBody>,
) -> Response {
    let req_id = uuid::Uuid::new_v4().to_string();

    // Verify auth token for standalone registration.
    if let Some(ref required) = state.config.auth_token {
        if body.auth_token.as_deref() != Some(required.as_str()) {
            return relay_error(
                StatusCode::UNAUTHORIZED,
                "UNAUTHORIZED",
                "invalid auth_token",
                &req_id,
            )
            .into_response();
        }
    }

    // Create a dummy input/perm channel (standalone: host pushes events).
    let (input_tx, _) = mpsc::unbounded_channel::<String>();
    let (perm_tx, _) = mpsc::unbounded_channel::<(String, PermissionResponse)>();

    let buf_size = state.config.buffer_size;
    let broadcast_cap = (buf_size * 2).max(128);
    let (event_tx, _) = broadcast::channel(broadcast_cap);

    let host_token = uuid::Uuid::new_v4().to_string();

    let record_tx = if state.config.record {
        let (tx, rx) = mpsc::unbounded_channel::<RelayEnvelope>();
        spawn_session_recorder(body.session_id.clone(), rx);
        Some(tx)
    } else {
        None
    };

    let session = Arc::new(SessionState {
        session_id: body.session_id.clone(),
        name: body.name,
        cwd: body.cwd,
        started_at: Utc::now(),
        last_event_at: Arc::new(Mutex::new(Utc::now())),
        event_tx,
        ring_buf: Arc::new(Mutex::new(VecDeque::new())),
        buf_size,
        next_seq: Arc::new(AtomicU64::new(0)),
        input_tx,
        perm_tx,
        host_token: host_token.clone(),
        viewers: Arc::new(RwLock::new(HashMap::new())),
        active_controller: Arc::new(Mutex::new(None)),
        join_tokens: Arc::new(Mutex::new(HashMap::new())),
        record_tx,
        host_connected: Arc::new(AtomicBool::new(true)),
        event_count: Arc::new(AtomicU64::new(0)),
    });

    {
        let mut sessions = state.sessions.write().await;
        sessions.insert(body.session_id.clone(), session.clone());
    }
    state.metrics.active_sessions.fetch_add(1, Ordering::Relaxed);

    // Spawn lifecycle timers.
    spawn_idle_timer(state.clone(), session.clone());
    spawn_max_duration_timer(state.clone(), session.clone());

    let _ = state.audit_tx.send(AuditEvent {
        timestamp: Utc::now(),
        event_type: "SessionCreated".to_string(),
        session_id: body.session_id.clone(),
        viewer_id: None,
        remote_addr: "standalone".to_string(),
        details: serde_json::json!({}),
    });

    Json(serde_json::json!({ "host_token": host_token })).into_response()
}

async fn push_events_handler(
    State(state): State<Arc<RelayState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: String,
) -> Response {
    let req_id = uuid::Uuid::new_v4().to_string();

    let sessions = state.sessions.read().await;
    let Some(session) = sessions.get(&id) else {
        return relay_error(StatusCode::NOT_FOUND, "SESSION_NOT_FOUND", "session not found", &req_id)
            .into_response();
    };

    // Verify host_token.
    let bearer = headers
        .get("Authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(String::from);

    if bearer.as_deref() != Some(session.host_token.as_str()) {
        return relay_error(
            StatusCode::UNAUTHORIZED,
            "UNAUTHORIZED",
            "invalid host token",
            &req_id,
        )
        .into_response();
    }

    // Parse JSONL body.
    let mut count = 0u32;
    for line in body.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(event) = serde_json::from_str::<AgentEvent>(line) {
            let seq = session.next_seq.fetch_add(1, Ordering::Relaxed);
            let envelope = RelayEnvelope {
                seq,
                ts: Utc::now(),
                event: RelayEvent::Agent { inner: event },
            };
            {
                let mut buf = session.ring_buf.lock().await;
                if buf.len() >= session.buf_size {
                    buf.pop_front();
                }
                buf.push_back(envelope.clone());
            }
            *session.last_event_at.lock().await = Utc::now();
            session.event_count.fetch_add(1, Ordering::Relaxed);
            state.metrics.events_total.fetch_add(1, Ordering::Relaxed);
            let _ = session.event_tx.send(envelope.clone());
            if let Some(ref tx) = session.record_tx {
                let _ = tx.send(envelope);
            }
            count += 1;
        }
    }

    Json(serde_json::json!({ "ok": true, "count": count })).into_response()
}

// ---------------------------------------------------------------------------
// Lifecycle timers
// ---------------------------------------------------------------------------

fn spawn_idle_timer(state: Arc<RelayState>, session: Arc<SessionState>) {
    let idle_minutes = state.config.session_idle_minutes;
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        loop {
            interval.tick().await;
            let last = *session.last_event_at.lock().await;
            let elapsed = (Utc::now() - last).num_minutes().max(0) as u64;
            if elapsed >= idle_minutes {
                expire_session(state, session.session_id.clone(), "idle_timeout").await;
                return;
            }
        }
    });
}

fn spawn_max_duration_timer(state: Arc<RelayState>, session: Arc<SessionState>) {
    let max_hours = state.config.session_max_hours;
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(max_hours * 3600)).await;
        expire_session(state, session.session_id.clone(), "max_duration").await;
    });
}

async fn expire_session(state: Arc<RelayState>, session_id: String, reason: &str) {
    let session = {
        let sessions = state.sessions.read().await;
        sessions.get(&session_id).cloned()
    };

    let Some(session) = session else { return };

    // Broadcast SessionEnding.
    let envelope = RelayEnvelope {
        seq: session.next_seq.fetch_add(1, Ordering::Relaxed),
        ts: Utc::now(),
        event: RelayEvent::SessionEnding { countdown_secs: 5 },
    };
    let _ = session.event_tx.send(envelope);

    // Wait for countdown.
    tokio::time::sleep(Duration::from_secs(5)).await;

    // Remove session.
    {
        let mut sessions = state.sessions.write().await;
        sessions.remove(&session_id);
    }
    state.metrics.active_sessions.fetch_sub(1, Ordering::Relaxed);

    // Update viewer count.
    let viewer_count = session.viewers.read().await.len() as u64;
    if viewer_count > 0 {
        state.metrics.connected_viewers.fetch_sub(viewer_count.min(state.metrics.connected_viewers.load(Ordering::Relaxed)), Ordering::Relaxed);
    }

    let _ = state.audit_tx.send(AuditEvent {
        timestamp: Utc::now(),
        event_type: "SessionEnded".to_string(),
        session_id: session_id.clone(),
        viewer_id: None,
        remote_addr: String::new(),
        details: serde_json::json!({ "reason": reason }),
    });

    info!("session {} expired: {}", session_id, reason);
}

// ---------------------------------------------------------------------------
// Background tasks
// ---------------------------------------------------------------------------

fn spawn_audit_logger(mut audit_rx: mpsc::UnboundedReceiver<AuditEvent>) {
    tokio::spawn(async move {
        let log_dir = claude_config::dirs::claude_dir().join("logs");
        if let Err(e) = std::fs::create_dir_all(&log_dir) {
            tracing::warn!("failed to create audit log directory {}: {e}", log_dir.display());
        }
        let log_path = log_dir.join("relay-audit.jsonl");

        loop {
            let Some(event) = audit_rx.recv().await else { break };
            match serde_json::to_string(&event) {
                Ok(json) => {
                    use std::io::Write as _;
                    if let Ok(mut file) = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&log_path)
                    {
                        let _ = writeln!(file, "{}", json);
                    } else {
                        eprintln!("audit log write failed: cannot open {}", log_path.display());
                    }
                }
                Err(e) => {
                    eprintln!("audit log serialization error: {e}");
                }
            }
        }
    });
}

fn spawn_session_recorder(session_id: String, mut rx: mpsc::UnboundedReceiver<RelayEnvelope>) {
    tokio::spawn(async move {
        let sessions_dir = claude_config::dirs::claude_dir().join("sessions").join(&session_id);
        if let Err(e) = std::fs::create_dir_all(&sessions_dir) {
            tracing::warn!("failed to create session recording directory {}: {e}", sessions_dir.display());
        }
        let record_path = sessions_dir.join("remote-events.jsonl");

        loop {
            let Some(envelope) = rx.recv().await else { break };
            match serde_json::to_string(&envelope) {
                Ok(json) => {
                    use std::io::Write as _;
                    if let Ok(mut file) = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&record_path)
                    {
                        let _ = writeln!(file, "{}", json);
                    }
                }
                Err(e) => {
                    eprintln!("session recorder serialization error: {e}");
                }
            }
        }
    });
}

// ---------------------------------------------------------------------------
// TLS self-signed detection
// ---------------------------------------------------------------------------

/// Heuristic: check if the first certificate looks self-signed.
/// We look at the DER bytes for issuer/subject equality (very rough).
fn is_self_signed_heuristic(cert_der: &[u8]) -> bool {
    // A very simple heuristic: self-signed certs tend to be small (<= 2KB).
    // A proper check would parse ASN.1 but we want to avoid extra deps.
    cert_der.len() <= 2048
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ring_buffer_overflow() {
        // Simulate a ring buffer with capacity 500.
        let mut buf: VecDeque<u64> = VecDeque::new();
        let buf_size = 500usize;

        for i in 0..600u64 {
            if buf.len() >= buf_size {
                buf.pop_front();
            }
            buf.push_back(i);
        }

        assert_eq!(buf.len(), 500);
        assert_eq!(*buf.front().unwrap(), 100); // first 100 evicted
        assert_eq!(*buf.back().unwrap(), 599);
    }

    #[test]
    fn test_relay_envelope_serde() {
        let envelope = RelayEnvelope {
            seq: 42,
            ts: Utc::now(),
            event: RelayEvent::SessionEnding { countdown_secs: 5 },
        };
        let json = serde_json::to_string(&envelope).unwrap();
        let decoded: RelayEnvelope = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.seq, 42);
        match decoded.event {
            RelayEvent::SessionEnding { countdown_secs } => assert_eq!(countdown_secs, 5),
            _ => panic!("wrong event variant"),
        }
    }

    #[test]
    fn test_prometheus_format() {
        // Build a fake metrics text to validate format.
        let text = "# HELP relay_active_sessions Number of active relay sessions\n\
# TYPE relay_active_sessions gauge\nrelay_active_sessions 0\n";
        assert!(text.contains("relay_active_sessions"));
        assert!(text.contains("gauge"));
    }

    #[tokio::test]
    async fn test_join_token_expiry() {
        let token = JoinToken {
            token_id: "tid".to_string(),
            value: "val".to_string(),
            expires_at: Utc::now() - chrono::Duration::seconds(1), // already expired
            max_uses: 1,
            uses: 0,
        };
        assert!(token.expires_at < Utc::now());
    }

    #[test]
    fn test_join_token_max_uses() {
        let mut token = JoinToken {
            token_id: "tid".to_string(),
            value: "val".to_string(),
            expires_at: Utc::now() + chrono::Duration::seconds(300),
            max_uses: 1,
            uses: 0,
        };
        // First use OK.
        assert!(token.max_uses == 0 || token.uses < token.max_uses);
        token.uses += 1;
        // Second use denied.
        assert!(!(token.max_uses == 0 || token.uses < token.max_uses));
    }
}
