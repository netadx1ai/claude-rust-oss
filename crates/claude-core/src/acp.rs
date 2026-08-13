//! ACP (Agent Client Protocol) HTTP + WebSocket server.
//!
//! Implements the ACP JSON-RPC 2.0 protocol over HTTP (SSE streaming) and
//! WebSocket (bidirectional). Designed for SaaS deployment (Lovable-style
//! code generation platform) with JWT auth and multi-tenant workspace isolation.
//!
//! Endpoints:
//! - `POST /acp`        — JSON-RPC 2.0 endpoint (all methods)
//! - `POST /acp/stream` — JSON-RPC for session/prompt, returns SSE stream
//! - `GET  /acp/ws`     — WebSocket for bidirectional JSON-RPC
//! - `GET  /health`     — health check
//!
//! Authentication:
//! - Bearer token (simple) — `CC_ACP_AUTH_TOKEN`
//! - JWT HMAC-SHA256       — `CC_ACP_JWT_SECRET` (extracts tenant_id from claims)
//!
//! SaaS features:
//! - Per-tenant workspace isolation: `{workspace_root}/{tenant_id}/{session_id}/`
//! - Per-tenant session quotas: `CC_ACP_MAX_SESSIONS_PER_TENANT`
//! - Auto-approve permissions in bypass mode
//!
//! Supported methods:
//! - `initialize`                 — negotiate protocol version, exchange capabilities
//! - `session/new`                — create a new session
//! - `session/prompt`             — send a prompt (sync, SSE, or WebSocket streaming)
//! - `session/cancel`             — cancel an in-progress prompt
//! - `session/load`               — resume a persisted session
//! - `session/list`               — list sessions with pagination
//! - `session/set_mode`           — switch ask/architect/code mode
//! - `session/set_config_option`  — update model, thought level, etc.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, Sse};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::Router;
use chrono::Utc;
use dashmap::DashMap;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Sha256, Digest};
use tokio::sync::Mutex;
use tokio_stream::wrappers::UnboundedReceiverStream;

use crate::acp_types::*;
use crate::agent_loop::{AgentLoop, AgentLoopConfig, ExitReason};
use crate::conversation::Conversation;
use crate::events;

use claude_api::request::SystemPrompt;
use claude_api::{AnyClient, AnthropicClient, RetryConfig, ToolDefinition};
use claude_api::client::ClientConfig;
use claude_api::openai_client::{OpenAIClient, OpenAIClientConfig};
use claude_permissions::PermissionChecker;
use claude_skills::hooks::HookRunner;
use claude_tools::{ToolPromptContext, ToolRegistry};

// ── Config ────────────────────────────────────────────────────────────────────

/// Configuration for the ACP server.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct AcpConfig {
    /// Host to bind to. Default: `0.0.0.0` (SaaS-oriented).
    #[serde(default = "default_host")]
    pub host: String,
    /// Port to bind to. Default: `8082`.
    #[serde(default = "default_port")]
    pub port: u16,
    /// Optional Bearer token for auth. If `None`, auth is disabled.
    pub auth_token: Option<String>,
    /// Maximum concurrent sessions. Default: `100`.
    #[serde(default = "default_max_sessions")]
    pub max_sessions: usize,
    /// Agent display name. Default: `"clauderust"`.
    #[serde(default = "default_agent_name")]
    pub agent_name: String,
    /// Model to use for the agent loop.
    #[serde(default)]
    pub model: Option<String>,
    /// Permission mode: "bypass", "auto", or "ask". Default: "bypass".
    #[serde(default = "default_permission_mode")]
    pub permission_mode: String,
    /// SaaS mode: sandbox workspaces, auto-approve permissions. Default: false.
    #[serde(default)]
    pub saas_mode: bool,
    /// Root directory for SaaS workspaces. Default: `/tmp/acp-workspaces`.
    #[serde(default)]
    pub workspace_root: Option<PathBuf>,
    /// JWT HMAC-SHA256 secret for SaaS authentication. If set, enables JWT validation.
    #[serde(default)]
    pub jwt_secret: Option<String>,
    /// Maximum sessions per tenant. Default: `20`.
    #[serde(default = "default_max_sessions_per_tenant")]
    pub max_sessions_per_tenant: usize,
    // ── OpenAI-compatible provider ─────────────────────────────────────────
    /// Provider type: "anthropic" (default) or "openai".
    #[serde(default)]
    pub provider: Option<String>,
    /// Full OpenAI chat completions endpoint URL.
    /// Example: `https://ai-models-123.services.ai.azure.com/openai/v1/chat/completions`
    #[serde(default)]
    pub openai_endpoint: Option<String>,
    /// API key for the OpenAI-compatible provider.
    #[serde(default)]
    pub openai_api_key: Option<String>,
    /// If true, use Azure-style `api-key` header instead of `Authorization: Bearer`.
    #[serde(default)]
    pub openai_azure_auth: Option<bool>,
}

fn default_host() -> String {
    "0.0.0.0".to_string()
}
fn default_port() -> u16 {
    8082
}
fn default_max_sessions() -> usize {
    100
}
fn default_agent_name() -> String {
    "clauderust".to_string()
}
fn default_permission_mode() -> String {
    "bypass".to_string()
}
fn default_max_sessions_per_tenant() -> usize {
    20
}

impl Default for AcpConfig {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: default_port(),
            auth_token: None,
            max_sessions: default_max_sessions(),
            agent_name: default_agent_name(),
            model: None,
            permission_mode: default_permission_mode(),
            provider: None,
            openai_endpoint: None,
            openai_api_key: None,
            openai_azure_auth: None,
            saas_mode: false,
            workspace_root: None,
            jwt_secret: None,
            max_sessions_per_tenant: default_max_sessions_per_tenant(),
        }
    }
}

impl AcpConfig {
    /// Load configuration from a TOML file, then apply environment variable overrides.
    pub fn load(config_path: Option<PathBuf>) -> Self {
        let path = config_path.unwrap_or_else(|| {
            claude_config::dirs::claude_dir().join("acp.toml")
        });

        let mut cfg: AcpConfig = match std::fs::read_to_string(&path) {
            Ok(content) => toml::from_str(&content).unwrap_or_default(),
            Err(_) => AcpConfig::default(),
        };

        // Environment variable overrides.
        if let Ok(v) = std::env::var("CC_ACP_HOST") {
            cfg.host = v;
        }
        if let Ok(v) = std::env::var("CC_ACP_PORT") {
            if let Ok(p) = v.parse::<u16>() {
                cfg.port = p;
            }
        }
        if let Ok(v) = std::env::var("CC_ACP_AUTH_TOKEN") {
            cfg.auth_token = Some(v);
        }
        if let Ok(v) = std::env::var("CC_ACP_MAX_SESSIONS") {
            if let Ok(n) = v.parse::<usize>() {
                cfg.max_sessions = n;
            }
        }
        if let Ok(v) = std::env::var("CC_ACP_MODEL") {
            cfg.model = Some(v);
        }
        if let Ok(v) = std::env::var("CC_ACP_PERMISSION_MODE") {
            cfg.permission_mode = v;
        }
        if let Ok(v) = std::env::var("CC_ACP_SAAS_MODE") {
            cfg.saas_mode = v == "true" || v == "1";
        }
        if let Ok(v) = std::env::var("CC_ACP_WORKSPACE_ROOT") {
            cfg.workspace_root = Some(PathBuf::from(v));
        }
        if let Ok(v) = std::env::var("CC_ACP_JWT_SECRET") {
            cfg.jwt_secret = Some(v);
        }
        if let Ok(v) = std::env::var("CC_ACP_MAX_SESSIONS_PER_TENANT") {
            if let Ok(n) = v.parse::<usize>() {
                cfg.max_sessions_per_tenant = n;
            }
        }
        // OpenAI-compatible provider overrides
        if let Ok(v) = std::env::var("CC_ACP_PROVIDER") {
            cfg.provider = Some(v);
        }
        if let Ok(v) = std::env::var("CC_ACP_OPENAI_ENDPOINT") {
            cfg.openai_endpoint = Some(v);
        }
        if let Ok(v) = std::env::var("CC_ACP_OPENAI_API_KEY") {
            cfg.openai_api_key = Some(v);
        }
        if let Ok(v) = std::env::var("CC_ACP_OPENAI_AZURE_AUTH") {
            cfg.openai_azure_auth = Some(v == "true" || v == "1");
        }

        cfg
    }
}

// ── Session state ────────────────────────────────────────────────────────────

/// Internal session state.
pub struct AcpSession {
    pub session_id: String,
    pub tenant_id: Option<String>,
    pub mode: String,
    pub conversation: Conversation,
    pub abort: Arc<AtomicBool>,
    pub cwd: PathBuf,
    pub project_dir: PathBuf,
    pub created_at: chrono::DateTime<Utc>,
    pub updated_at: chrono::DateTime<Utc>,
    pub title: Option<String>,
    pub config_options: HashMap<String, String>,
    /// Whether a prompt is currently running.
    pub busy: bool,
    /// Number of messages already persisted to disk.
    pub persisted_count: usize,
    /// Glob patterns for paths the agent must not access.
    pub denied_paths: Vec<String>,
}

impl AcpSession {
    fn new(session_id: String, cwd: PathBuf, project_dir: PathBuf) -> Self {
        let now = Utc::now();
        Self {
            session_id: session_id.clone(),
            tenant_id: None,
            mode: "code".to_string(),
            conversation: Conversation::new(session_id),
            abort: Arc::new(AtomicBool::new(false)),
            cwd,
            project_dir,
            created_at: now,
            updated_at: now,
            title: None,
            config_options: HashMap::new(),
            busy: false,
            persisted_count: 0,
            denied_paths: Vec::new(),
        }
    }

    fn to_session_info(&self) -> SessionInfo {
        SessionInfo::new(
            SessionId::new(self.session_id.clone()),
            self.cwd.clone(),
        )
        .title(self.title.clone())
        .updated_at(self.updated_at.to_rfc3339())
    }
}

// ── Server state ──────────────────────────────────────────────────────────────

/// Shared state for the ACP server.
pub struct AcpState {
    pub config: AcpConfig,
    pub sessions: DashMap<String, Arc<Mutex<AcpSession>>>,
    pub bound_addr: Mutex<Option<SocketAddr>>,
    pub initialized: AtomicBool,
    // Agent infrastructure (shared across sessions)
    pub api_client: Arc<AnyClient>,
    pub tool_registry: Arc<ToolRegistry>,
    pub tool_definitions: Vec<ToolDefinition>,
    pub permission_checker: Arc<PermissionChecker>,
    pub hook_runner: Arc<HookRunner>,
    pub system_prompt: String,
    pub default_cwd: PathBuf,
    pub project_dir: PathBuf,
    pub os: String,
    pub shell: String,
}

/// The ACP HTTP server.
pub struct AcpServer {
    pub state: Arc<AcpState>,
}

impl AcpServer {
    /// Create a new server with the given config.
    pub async fn new(config: AcpConfig) -> anyhow::Result<Self> {
        // Build the API client — either OpenAI-compatible or Anthropic.
        let api_client: Arc<AnyClient> = if config.provider.as_deref() == Some("openai") {
            let endpoint = config.openai_endpoint.clone()
                .ok_or_else(|| anyhow::anyhow!("provider=openai requires openai_endpoint in acp.toml"))?;
            let api_key = config.openai_api_key.clone()
                .ok_or_else(|| anyhow::anyhow!("provider=openai requires openai_api_key in acp.toml"))?;
            let azure_auth = config.openai_azure_auth.unwrap_or(
                // Auto-detect Azure by checking for known Azure domain patterns
                endpoint.contains(".azure.com") || endpoint.contains(".services.ai."),
            );
            tracing::info!(
                "ACP: using OpenAI-compatible provider — endpoint={} azure_auth={}",
                endpoint,
                azure_auth
            );
            Arc::new(AnyClient::OpenAI(OpenAIClient::new(OpenAIClientConfig {
                endpoint,
                api_key,
                azure_auth,
            })))
        } else {
            // Default: Anthropic
            let auth = claude_config::auth::resolve_auth().await
                .map_err(|e| anyhow::anyhow!("no auth credentials: {}. Set CC_API_KEY or run `clauderust login`.", e))?;

            let auth_method = match auth.method {
                claude_config::auth::AuthMethod::ApiKey => claude_api::ClientAuthMethod::ApiKey,
                _ => claude_api::ClientAuthMethod::Bearer,
            };

            let base_url = claude_config::env::EnvVars::api_base_url()
                .unwrap_or_else(|| "https://api.anthropic.com".to_string());

            Arc::new(AnyClient::Anthropic(AnthropicClient::new(ClientConfig {
                api_key: auth.token.clone(),
                auth_method,
                base_url,
                ..ClientConfig::default()
            })))
        };

        // Tool registry
        let tool_registry = Arc::new(claude_tools::register_builtin_tools());
        let default_cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/tmp"));

        // Load settings for workspace_local support.
        let workspace_local = claude_config::settings::SettingsManager::load(&default_cwd)
            .ok()
            .map(|sm| sm.merged.workspace_local.unwrap_or(false))
            .unwrap_or(false);
        let project_dir = claude_config::dirs::resolve_project_dir(&default_cwd, workspace_local);
        claude_config::dirs::ensure_project_dirs(&project_dir).ok();
        let os = std::env::consts::OS.to_string();
        let shell = std::env::var("SHELL")
            .unwrap_or_else(|_| "/bin/sh".to_string())
            .rsplit('/')
            .next()
            .unwrap_or("sh")
            .to_string();

        let prompt_ctx = ToolPromptContext {
            cwd: default_cwd.clone(),
            os: os.clone(),
            shell: shell.clone(),
            has_mcp_tools: false,
        };

        let cwd_str = default_cwd.display().to_string();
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

        // Permission checker — bypass for server-side execution.
        let perm_mode = match config.permission_mode.as_str() {
            "ask" => claude_permissions::PermissionMode::Default,
            _ => claude_permissions::PermissionMode::BypassPermissions,
        };
        let permission_checker = Arc::new(PermissionChecker::new(perm_mode, vec![]));
        let hook_runner = Arc::new(HookRunner::empty());

        // Build system prompt.
        let system_prompt = format!(
            "You are Claude Code, Anthropic's official CLI for Claude.\n\n\
             You are running as an ACP agent via claude-rust.\n\
             The current working directory is: {}\n\
             Platform: {}, Shell: {}\n\n\
             You have access to tools for reading/writing files, running commands, and searching code. \
             Use them when helpful. Be concise.",
            cwd_str, os, shell,
        );

        eprintln!(
            "ACP agent initialized: model={}, tools={}, cwd={}, saas={}",
            config.model.as_deref().unwrap_or("(default)"),
            tool_definitions.len(),
            cwd_str,
            config.saas_mode,
        );

        Ok(Self {
            state: Arc::new(AcpState {
                config,
                sessions: DashMap::new(),
                bound_addr: Mutex::new(None),
                initialized: AtomicBool::new(false),
                api_client,
                tool_registry,
                tool_definitions,
                permission_checker,
                hook_runner,
                system_prompt,
                default_cwd,
                project_dir,
                os,
                shell,
            }),
        })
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

        let cors = tower_http::cors::CorsLayer::permissive();

        let app = Router::new()
            .route("/acp", post(jsonrpc_handler))
            .route("/acp/stream", post(stream_handler))
            .route("/acp/ws", get(ws_handler))
            .route("/health", get(health_handler))
            .with_state(state)
            .layer(cors);

        tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, app).await {
                tracing::error!("ACP server exited with error: {e}");
            }
        });

        // Spawn idle session reaper (every 5 minutes, evict sessions idle >30 min).
        let reaper_state = self.state.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(300));
            loop {
                interval.tick().await;
                let idle_threshold = chrono::Duration::minutes(30);
                let now = Utc::now();
                let mut evicted = Vec::new();
                for entry in reaper_state.sessions.iter() {
                    if let Ok(session) = entry.value().try_lock() {
                        if !session.busy && (now - session.updated_at) > idle_threshold {
                            evicted.push(entry.key().clone());
                        }
                    }
                }
                for sid in &evicted {
                    reaper_state.sessions.remove(sid);
                }
                if !evicted.is_empty() {
                    eprintln!("[ACP] reaped {} idle sessions", evicted.len());
                }
            }
        });

        Ok(addr)
    }
}

// ── JWT types ─────────────────────────────────────────────────────────────────

/// JWT claims extracted from a validated token.
#[derive(Debug, Clone, Deserialize)]
pub struct JwtClaims {
    /// Subject — typically the tenant/user ID.
    pub sub: Option<String>,
    /// Tenant ID (custom claim).
    pub tenant_id: Option<String>,
    /// Expiration time (Unix timestamp).
    pub exp: Option<u64>,
    /// Issued at (Unix timestamp).
    pub iat: Option<u64>,
}

impl JwtClaims {
    /// Get the effective tenant ID (tenant_id claim, falling back to sub).
    pub fn effective_tenant_id(&self) -> Option<String> {
        self.tenant_id.clone().or_else(|| self.sub.clone())
    }
}

/// Result of authentication — either no auth, Bearer token, or JWT claims.
#[derive(Debug, Clone)]
pub enum AuthResult {
    /// No authentication configured — allow all.
    NoAuth,
    /// Bearer token matched.
    BearerToken,
    /// JWT validated — contains claims.
    Jwt(JwtClaims),
}

impl AuthResult {
    /// Extract tenant_id if present.
    pub fn tenant_id(&self) -> Option<String> {
        match self {
            AuthResult::Jwt(claims) => claims.effective_tenant_id(),
            _ => None,
        }
    }
}

// ── Auth helper ───────────────────────────────────────────────────────────────

/// Authenticate a request. Returns AuthResult on success, None on failure.
fn check_auth(state: &AcpState, headers: &HeaderMap) -> Option<AuthResult> {
    // If JWT secret is configured, try JWT first.
    if let Some(ref secret) = state.config.jwt_secret {
        let token = extract_bearer_token(headers)?;
        let claims = validate_jwt(token, secret)?;
        return Some(AuthResult::Jwt(claims));
    }

    // Fall back to simple Bearer token check.
    match &state.config.auth_token {
        None => Some(AuthResult::NoAuth),
        Some(expected) => {
            let token = extract_bearer_token(headers)?;
            if token == expected {
                Some(AuthResult::BearerToken)
            } else {
                None
            }
        }
    }
}

fn extract_bearer_token<'a>(headers: &'a HeaderMap) -> Option<&'a str> {
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
}

fn auth_error() -> (StatusCode, axum::Json<serde_json::Value>) {
    (
        StatusCode::UNAUTHORIZED,
        axum::Json(serde_json::json!({"error": "unauthorized"})),
    )
}

// ── JWT validation (HMAC-SHA256) ──────────────────────────────────────────────

/// Validate a JWT token using HMAC-SHA256.
/// Returns decoded claims on success, None on failure.
fn validate_jwt(token: &str, secret: &str) -> Option<JwtClaims> {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return None;
    }

    let header_b64 = parts[0];
    let payload_b64 = parts[1];
    let signature_b64 = parts[2];

    // Verify HMAC-SHA256 signature (constant-time comparison).
    let signing_input = format!("{}.{}", header_b64, payload_b64);
    let expected_sig = hmac_sha256(secret.as_bytes(), signing_input.as_bytes());
    let actual_sig = match base64_url_decode(signature_b64) {
        Some(s) if s.len() == 32 => s,
        _ => return None,
    };

    if !constant_time_eq(&expected_sig, &actual_sig) {
        return None;
    }

    let payload_bytes = base64_url_decode(payload_b64)?;
    let claims: JwtClaims = serde_json::from_slice(&payload_bytes).ok()?;

    if let Some(exp) = claims.exp {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        if now > exp {
            return None; // Token expired.
        }
    }

    Some(claims)
}

/// HMAC-SHA256 using sha2 crate (no additional deps).
fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;

    // If key is longer than block size, hash it.
    let key = if key.len() > BLOCK_SIZE {
        let mut hasher = Sha256::new();
        hasher.update(key);
        let result = hasher.finalize();
        let mut padded = [0u8; BLOCK_SIZE];
        padded[..32].copy_from_slice(&result);
        padded
    } else {
        let mut padded = [0u8; BLOCK_SIZE];
        padded[..key.len()].copy_from_slice(key);
        padded
    };

    // Inner and outer pads.
    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key[i];
        opad[i] ^= key[i];
    }

    // Inner hash: H(ipad || message)
    let mut inner = Sha256::new();
    inner.update(&ipad);
    inner.update(message);
    let inner_result = inner.finalize();

    // Outer hash: H(opad || inner_result)
    let mut outer = Sha256::new();
    outer.update(&opad);
    outer.update(&inner_result);
    let result = outer.finalize();

    let mut out = [0u8; 32];
    out.copy_from_slice(&result);
    out
}

fn base64_url_encode(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
}

fn base64_url_decode(input: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(input)
        .ok()
}

/// Constant-time byte comparison to prevent timing side-channels.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

// ── Health ────────────────────────────────────────────────────────────────────

async fn health_handler(
    State(state): State<Arc<AcpState>>,
) -> axum::Json<serde_json::Value> {
    let active = state.sessions.len();
    axum::Json(serde_json::json!({
        "status": "ok",
        "protocol": "acp",
        "version": env!("CARGO_PKG_VERSION"),
        "sessions": active,
    }))
}

// ── JSON-RPC handler (non-streaming) ──────────────────────────────────────────

async fn jsonrpc_handler(
    State(state): State<Arc<AcpState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> axum::response::Response {
    let auth = match check_auth(&state, &headers) {
        Some(a) => a,
        None => return auth_error().into_response(),
    };

    let req: AcpJsonRpcRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(_) => {
            let resp = AcpJsonRpcResponse::<Value>::err(
                None,
                AcpJsonRpcError::new(ERR_PARSE, "Parse error"),
            );
            return axum::Json(resp).into_response();
        }
    };

    let id = req.id.clone();

    match req.method.as_str() {
        "initialize" => handle_initialize(state, id, req.params).await.into_response(),
        "authenticate" => handle_authenticate(state, id, req.params).await.into_response(),
        "session/new" => handle_session_new(state, id, req.params).await.into_response(),
        "session/prompt" => handle_session_prompt_sync(state, id, req.params).await.into_response(),
        "session/cancel" => handle_session_cancel(state, id, req.params).await.into_response(),
        "session/load" => handle_session_load(state, id, req.params).await.into_response(),
        "session/list" => handle_session_list(state, id, req.params).await.into_response(),
        "session/set_mode" => handle_session_set_mode(state, id, req.params).await.into_response(),
        "session/set_config_option" => handle_session_set_config(state, id, req.params).await.into_response(),
        "_clauderust/scaffold" => handle_scaffold(state, id, req.params).await.into_response(),
        "_clauderust/session_info" => handle_session_info(state, id, req.params).await.into_response(),
        _ => {
            let resp = AcpJsonRpcResponse::<Value>::err(
                id,
                AcpJsonRpcError::new(ERR_METHOD, format!("Method not found: {}", req.method)),
            );
            axum::Json(resp).into_response()
        }
    }
}

// ── SSE streaming handler ────────────────────────────────────────────────────

async fn stream_handler(
    State(state): State<Arc<AcpState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> axum::response::Response {
    let auth = match check_auth(&state, &headers) {
        Some(a) => a,
        None => return auth_error().into_response(),
    };

    let req: AcpJsonRpcRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(_) => {
            let resp = AcpJsonRpcResponse::<Value>::err(
                None,
                AcpJsonRpcError::new(ERR_PARSE, "Parse error"),
            );
            return axum::Json(resp).into_response();
        }
    };

    let id = req.id.clone();

    if req.method != "session/prompt" {
        let resp = AcpJsonRpcResponse::<Value>::err(
            id,
            AcpJsonRpcError::new(ERR_METHOD, "Stream endpoint only supports session/prompt"),
        );
        return axum::Json(resp).into_response();
    }

    handle_session_prompt_stream(state, id, req.params).await.into_response()
}

// ── WebSocket handler ─────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct WsQuery {
    /// Bearer token for auth (alternative to header).
    token: Option<String>,
}

async fn ws_handler(
    State(state): State<Arc<AcpState>>,
    headers: HeaderMap,
    Query(query): Query<WsQuery>,
    ws: WebSocketUpgrade,
) -> axum::response::Response {
    // Auth: check header first, then query param.
    let auth_ok = check_auth(&state, &headers).is_some()
        || query.token.as_ref().map_or(false, |t| {
            // Check against bearer token or JWT.
            if let Some(ref secret) = state.config.jwt_secret {
                validate_jwt(t, secret).is_some()
            } else if let Some(ref expected) = state.config.auth_token {
                t == expected
            } else {
                true // No auth configured.
            }
        });

    if !auth_ok {
        return auth_error().into_response();
    }

    ws.on_upgrade(move |socket| handle_ws_connection(socket, state))
}

/// Handle a WebSocket connection for bidirectional ACP JSON-RPC.
///
/// Client sends JSON-RPC requests/notifications via WebSocket text frames.
/// Server sends JSON-RPC responses and session/update notifications back.
async fn handle_ws_connection(mut socket: WebSocket, state: Arc<AcpState>) {
    let mut ping_interval = tokio::time::interval(Duration::from_secs(30));

    // Per-connection event channels for active streaming sessions.
    // When a session/prompt is running, we forward agent events here.
    let (notify_tx, mut notify_rx) = tokio::sync::mpsc::unbounded_channel::<String>();

    loop {
        tokio::select! {
            // Periodic ping to keep connection alive.
            _ = ping_interval.tick() => {
                if socket.send(WsMessage::Ping(vec![].into())).await.is_err() {
                    break;
                }
            }

            // Outgoing notifications from agent streaming.
            msg = notify_rx.recv() => {
                match msg {
                    Some(text) => {
                        if socket.send(WsMessage::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                    None => {} // Channel closed, no active stream.
                }
            }

            // Incoming WebSocket messages (JSON-RPC requests from client).
            msg = socket.recv() => {
                match msg {
                    Some(Ok(WsMessage::Text(text))) => {
                        let response = handle_ws_message(state.clone(), &text, &notify_tx).await;
                        if let Some(resp_text) = response {
                            if socket.send(WsMessage::Text(resp_text.into())).await.is_err() {
                                break;
                            }
                        }
                    }
                    Some(Ok(WsMessage::Pong(_))) => {} // Keep-alive response.
                    Some(Ok(WsMessage::Close(_))) | None => break,
                    Some(Err(_)) => break,
                    _ => {} // Binary frames ignored.
                }
            }
        }
    }
}

/// Process a single JSON-RPC message received over WebSocket.
/// Returns the JSON response string to send back, or None for notifications.
async fn handle_ws_message(
    state: Arc<AcpState>,
    text: &str,
    notify_tx: &tokio::sync::mpsc::UnboundedSender<String>,
) -> Option<String> {
    let req: AcpJsonRpcRequest = match serde_json::from_str(text) {
        Ok(r) => r,
        Err(_) => {
            let resp = AcpJsonRpcResponse::<Value>::err(
                None,
                AcpJsonRpcError::new(ERR_PARSE, "Parse error"),
            );
            return Some(serde_json::to_string(&resp).unwrap_or_default());
        }
    };

    let id = req.id.clone();
    let is_notification = id.is_none(); // JSON-RPC notifications have no id.

    // For session/cancel, it's a notification (no response expected).
    if req.method == "session/cancel" {
        if let Ok(cancel) = parse_params::<CancelNotification>(req.params) {
            let session_id = cancel.session_id.to_string();
            if let Some(entry) = state.sessions.get(&session_id) {
                let session = entry.value().lock().await;
                session.abort.store(true, Ordering::SeqCst);
                eprintln!("[ACP/ws] session/cancel: id={}", session_id);
            }
        }
        return None; // Notifications don't get responses.
    }

    // For session/prompt over WebSocket, stream updates as notifications.
    if req.method == "session/prompt" {
        let prompt_req: PromptRequest = match parse_params(req.params) {
            Ok(r) => r,
            Err(e) => {
                let resp = AcpJsonRpcResponse::<Value>::err(id, e);
                return Some(serde_json::to_string(&resp).unwrap_or_default());
            }
        };

        let session_id_str = prompt_req.session_id.to_string();
        let session_arc = match state.sessions.get(&session_id_str) {
            Some(entry) => entry.value().clone(),
            None => {
                let resp = AcpJsonRpcResponse::<Value>::err(
                    id,
                    AcpJsonRpcError::new(ERR_NOT_FOUND, format!("Session not found: {}", session_id_str)),
                );
                return Some(serde_json::to_string(&resp).unwrap_or_default());
            }
        };

        let user_text = extract_text_from_prompt(&prompt_req.prompt);
        if user_text.trim().is_empty() {
            let resp = AcpJsonRpcResponse::<Value>::err(
                id,
                AcpJsonRpcError::new(ERR_PARAMS, "Empty prompt"),
            );
            return Some(serde_json::to_string(&resp).unwrap_or_default());
        }

        // Run agent with streaming, forwarding events as WS notifications.
        let result = run_agent(
            &state,
            session_arc.clone(),
            &user_text,
            EventSink::WebSocket(notify_tx.clone()),
        ).await;

        persist_session(&session_arc).await;

        let stop_reason = match result {
            Ok(sr) => sr,
            Err(_) => StopReason::EndTurn,
        };
        let response = PromptResponse::new(stop_reason);
        let rpc_response = AcpJsonRpcResponse::ok(id, response);
        return Some(serde_json::to_string(&rpc_response).unwrap_or_default());
    }

    // Handle non-streaming methods inline (they're fast).
    let resp_value: Value = match req.method.as_str() {
        "initialize" => {
            state.initialized.store(true, Ordering::SeqCst);
            let response = InitializeResponse::new(ProtocolVersion::LATEST)
                .agent_capabilities(
                    AgentCapabilities::new()
                        .load_session(true)
                        .session_capabilities({
                            let mut caps = SessionCapabilities::default();
                            caps.list = Some(SessionListCapabilities::default());
                            caps
                        })
                )
                .agent_info(Implementation::new(
                    &state.config.agent_name,
                    env!("CARGO_PKG_VERSION"),
                ).title("Claude Code (Rust)"));
            serde_json::to_value(AcpJsonRpcResponse::ok(id, response)).unwrap_or_default()
        }
        "session/new" => {
            // Simplified: create session without full tenant flow in WS context.
            let params: NewSessionRequest = match parse_params(req.params) {
                Ok(r) => r,
                Err(e) => {
                    return Some(serde_json::to_string(&AcpJsonRpcResponse::<Value>::err(id, e)).unwrap_or_default());
                }
            };
            let session_id = uuid::Uuid::new_v4().to_string();
            let cwd = resolve_session_workspace(&state.config, &session_id, &params.cwd, None);
            let project_dir = cwd.join(".claude");
            let _ = std::fs::create_dir_all(&cwd);
            let _ = std::fs::create_dir_all(&project_dir);
            let mut session = AcpSession::new(session_id.clone(), cwd, project_dir);
            // Extract denied_paths from _meta if provided.
            session.denied_paths = params.meta
                .as_ref()
                .and_then(|m| m.get("denied_paths"))
                .and_then(|v| serde_json::from_value(v.clone()).ok())
                .unwrap_or_default();
            state.sessions.insert(session_id.clone(), Arc::new(Mutex::new(session)));
            let response = NewSessionResponse::new(SessionId::new(session_id));
            serde_json::to_value(AcpJsonRpcResponse::ok(id, response)).unwrap_or_default()
        }
        "session/list" => {
            let mut sessions = Vec::new();
            for entry in state.sessions.iter() {
                if let Ok(s) = entry.value().try_lock() {
                    sessions.push(s.to_session_info());
                }
            }
            serde_json::to_value(AcpJsonRpcResponse::ok(id, ListSessionsResponse::new(sessions))).unwrap_or_default()
        }
        _ => {
            serde_json::to_value(AcpJsonRpcResponse::<Value>::err(
                id,
                AcpJsonRpcError::new(ERR_METHOD, format!("Method not found: {}", req.method)),
            )).unwrap_or_default()
        }
    };

    if is_notification {
        None
    } else {
        Some(serde_json::to_string(&resp_value).unwrap_or_default())
    }
}

// ── initialize ────────────────────────────────────────────────────────────────

async fn handle_initialize(
    state: Arc<AcpState>,
    id: Option<Value>,
    _params: Option<Value>,
) -> impl IntoResponse {
    state.initialized.store(true, Ordering::SeqCst);

    let response = InitializeResponse::new(ProtocolVersion::LATEST)
        .agent_capabilities(
            AgentCapabilities::new()
                .load_session(true)
                .session_capabilities({
                    let mut caps = SessionCapabilities::default();
                    caps.list = Some(SessionListCapabilities::default());
                    caps
                })
        )
        .agent_info(Implementation::new(
            &state.config.agent_name,
            env!("CARGO_PKG_VERSION"),
        ).title("Claude Code (Rust)"));

    axum::Json(AcpJsonRpcResponse::ok(id, response))
}

// ── authenticate ──────────────────────────────────────────────────────────────

async fn handle_authenticate(
    _state: Arc<AcpState>,
    id: Option<Value>,
    _params: Option<Value>,
) -> impl IntoResponse {
    // Agent handles auth internally; acknowledge the request.
    axum::Json(AcpJsonRpcResponse::ok(id, AuthenticateResponse::new()))
}

// ── session/new ───────────────────────────────────────────────────────────────

async fn handle_session_new(
    state: Arc<AcpState>,
    id: Option<Value>,
    params: Option<Value>,
) -> impl IntoResponse {
    let req: NewSessionRequest = match parse_params(params) {
        Ok(r) => r,
        Err(e) => return axum::Json(AcpJsonRpcResponse::<NewSessionResponse>::err(id, e)),
    };

    // Extract tenant_id from JWT metadata override or caller context.
    let tenant_id = req.meta
        .as_ref()
        .and_then(|m| m.get("tenant_id"))
        .and_then(|v| v.as_str())
        .map(String::from);

    // Check global session limit.
    if state.sessions.len() >= state.config.max_sessions {
        return axum::Json(AcpJsonRpcResponse::<NewSessionResponse>::err(
            id,
            AcpJsonRpcError::new(ERR_NOT_FOUND, "Maximum sessions reached"),
        ));
    }

    // Check per-tenant session limit (if tenant_id is set).
    if let Some(ref tid) = tenant_id {
        let tenant_count = state.sessions.iter()
            .filter(|e| {
                e.value().try_lock()
                    .map(|s| s.tenant_id.as_deref() == Some(tid.as_str()))
                    .unwrap_or(false)
            })
            .count();
        if tenant_count >= state.config.max_sessions_per_tenant {
            return axum::Json(AcpJsonRpcResponse::<NewSessionResponse>::err(
                id,
                AcpJsonRpcError::new(-32003, format!("Tenant session limit reached ({})", state.config.max_sessions_per_tenant)),
            ));
        }
    }

    let session_id = uuid::Uuid::new_v4().to_string();

    // Resolve workspace directory (tenant-isolated in SaaS mode).
    let cwd = resolve_session_workspace(&state.config, &session_id, &req.cwd, tenant_id.as_deref());
    let project_dir = cwd.join(".claude");
    let _ = std::fs::create_dir_all(&cwd);
    let _ = std::fs::create_dir_all(&project_dir);

    let mut session = AcpSession::new(session_id.clone(), cwd.clone(), project_dir);
    session.tenant_id = tenant_id.clone();

    // Extract denied_paths from _meta if provided.
    session.denied_paths = req.meta
        .as_ref()
        .and_then(|m| m.get("denied_paths"))
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();

    state.sessions.insert(
        session_id.clone(),
        Arc::new(Mutex::new(session)),
    );

    eprintln!("[ACP] session/new: id={}, tenant={:?}, cwd={}", session_id, tenant_id, cwd.display());

    let response = NewSessionResponse::new(SessionId::new(session_id));
    axum::Json(AcpJsonRpcResponse::ok(id, response))
}

// ── session/load ──────────────────────────────────────────────────────────────

async fn handle_session_load(
    state: Arc<AcpState>,
    id: Option<Value>,
    params: Option<Value>,
) -> impl IntoResponse {
    let req: LoadSessionRequest = match parse_params(params) {
        Ok(r) => r,
        Err(e) => return axum::Json(AcpJsonRpcResponse::<LoadSessionResponse>::err(id, e)),
    };

    let session_id = req.session_id.to_string();

    // Check if session exists in memory.
    if state.sessions.contains_key(&session_id) {
        let response = LoadSessionResponse::new();
        return axum::Json(AcpJsonRpcResponse::ok(id, response));
    }

    // Try to load from disk — create a session and replay messages.
    let cwd = resolve_session_workspace(&state.config, &session_id, &req.cwd, None);
    let project_dir = cwd.join(".claude");
    let session_dir = project_dir.join("sessions").join(&session_id);

    if session_dir.exists() {
        let mut session = AcpSession::new(session_id.clone(), cwd, project_dir);
        let loaded = load_session_from_disk(&mut session);
        eprintln!("[ACP] session/load: id={}, loaded {} messages from disk", session_id, loaded);
        state.sessions.insert(session_id.clone(), Arc::new(Mutex::new(session)));

        let response = LoadSessionResponse::new();
        return axum::Json(AcpJsonRpcResponse::ok(id, response));
    }

    axum::Json(AcpJsonRpcResponse::<LoadSessionResponse>::err(
        id,
        AcpJsonRpcError::new(ERR_NOT_FOUND, format!("Session not found: {}", session_id)),
    ))
}

// ── session/list ──────────────────────────────────────────────────────────────

async fn handle_session_list(
    state: Arc<AcpState>,
    id: Option<Value>,
    _params: Option<Value>,
) -> impl IntoResponse {
    let mut sessions = Vec::new();

    for entry in state.sessions.iter() {
        if let Ok(session) = entry.value().try_lock() {
            sessions.push(session.to_session_info());
        }
    }

    let response = ListSessionsResponse::new(sessions);
    axum::Json(AcpJsonRpcResponse::ok(id, response))
}

// ── session/cancel ────────────────────────────────────────────────────────────

async fn handle_session_cancel(
    state: Arc<AcpState>,
    id: Option<Value>,
    params: Option<Value>,
) -> impl IntoResponse {
    let req: CancelNotification = match parse_params(params) {
        Ok(r) => r,
        Err(e) => return axum::Json(AcpJsonRpcResponse::<Value>::err(id, e)),
    };

    let session_id = req.session_id.to_string();

    if let Some(entry) = state.sessions.get(&session_id) {
        let session = entry.value().lock().await;
        session.abort.store(true, Ordering::SeqCst);
        eprintln!("[ACP] session/cancel: id={}", session_id);
        axum::Json(AcpJsonRpcResponse::ok(id, serde_json::json!({})))
    } else {
        axum::Json(AcpJsonRpcResponse::<Value>::err(
            id,
            AcpJsonRpcError::new(ERR_NOT_FOUND, format!("Session not found: {}", session_id)),
        ))
    }
}

// ── session/set_mode ──────────────────────────────────────────────────────────

async fn handle_session_set_mode(
    state: Arc<AcpState>,
    id: Option<Value>,
    params: Option<Value>,
) -> impl IntoResponse {
    let req: SetSessionModeRequest = match parse_params(params) {
        Ok(r) => r,
        Err(e) => return axum::Json(AcpJsonRpcResponse::<SetSessionModeResponse>::err(id, e)),
    };

    let session_id = req.session_id.to_string();
    let mode_id = req.mode_id.to_string();

    if let Some(entry) = state.sessions.get(&session_id) {
        let mut session = entry.value().lock().await;
        session.mode = mode_id.clone();
        session.updated_at = Utc::now();
        eprintln!("[ACP] session/set_mode: id={}, mode={}", session_id, mode_id);

        let response = SetSessionModeResponse::new();
        axum::Json(AcpJsonRpcResponse::ok(id, response))
    } else {
        axum::Json(AcpJsonRpcResponse::<SetSessionModeResponse>::err(
            id,
            AcpJsonRpcError::new(ERR_NOT_FOUND, format!("Session not found: {}", session_id)),
        ))
    }
}

// ── session/set_config_option ─────────────────────────────────────────────────

async fn handle_session_set_config(
    state: Arc<AcpState>,
    id: Option<Value>,
    params: Option<Value>,
) -> impl IntoResponse {
    let req: SetSessionConfigOptionRequest = match parse_params(params) {
        Ok(r) => r,
        Err(e) => return axum::Json(AcpJsonRpcResponse::<SetSessionConfigOptionResponse>::err(id, e)),
    };

    let session_id = req.session_id.to_string();

    if let Some(entry) = state.sessions.get(&session_id) {
        let mut session = entry.value().lock().await;
        session.config_options.insert(
            req.config_id.to_string(),
            req.value.to_string(),
        );
        session.updated_at = Utc::now();
        eprintln!("[ACP] session/set_config_option: id={}, {}={}", session_id, req.config_id, req.value);

        let response = SetSessionConfigOptionResponse::new(vec![]);
        axum::Json(AcpJsonRpcResponse::ok(id, response))
    } else {
        axum::Json(AcpJsonRpcResponse::<SetSessionConfigOptionResponse>::err(
            id,
            AcpJsonRpcError::new(ERR_NOT_FOUND, format!("Session not found: {}", session_id)),
        ))
    }
}

// ── session/prompt (sync) ────────────────────────────────────────────────────

async fn handle_session_prompt_sync(
    state: Arc<AcpState>,
    id: Option<Value>,
    params: Option<Value>,
) -> impl IntoResponse {
    let req: PromptRequest = match parse_params(params) {
        Ok(r) => r,
        Err(e) => return axum::Json(AcpJsonRpcResponse::<PromptResponse>::err(id, e)).into_response(),
    };

    let session_id = req.session_id.to_string();

    let session_arc = match state.sessions.get(&session_id) {
        Some(entry) => entry.value().clone(),
        None => {
            return axum::Json(AcpJsonRpcResponse::<PromptResponse>::err(
                id,
                AcpJsonRpcError::new(ERR_NOT_FOUND, format!("Session not found: {}", session_id)),
            )).into_response();
        }
    };

    // Extract text from prompt content blocks.
    let user_text = extract_text_from_prompt(&req.prompt);
    if user_text.trim().is_empty() {
        return axum::Json(AcpJsonRpcResponse::<PromptResponse>::err(
            id,
            AcpJsonRpcError::new(ERR_PARAMS, "Empty prompt"),
        )).into_response();
    }

    let result = run_agent(&state, session_arc.clone(), &user_text, EventSink::Discard).await;

    // Persist session to disk after each turn.
    persist_session(&session_arc).await;

    match result {
        Ok(stop_reason) => {
            let response = PromptResponse::new(stop_reason);
            axum::Json(AcpJsonRpcResponse::ok(id, response)).into_response()
        }
        Err(e) => {
            axum::Json(AcpJsonRpcResponse::<PromptResponse>::err(
                id,
                AcpJsonRpcError::new(-32000, e),
            )).into_response()
        }
    }
}

// ── session/prompt (SSE stream) ──────────────────────────────────────────────

async fn handle_session_prompt_stream(
    state: Arc<AcpState>,
    id: Option<Value>,
    params: Option<Value>,
) -> impl IntoResponse {
    let req: PromptRequest = match parse_params(params) {
        Ok(r) => r,
        Err(e) => {
            let resp = AcpJsonRpcResponse::<Value>::err(id, e);
            return axum::Json(resp).into_response();
        }
    };

    let session_id_str = req.session_id.to_string();

    let session_arc = match state.sessions.get(&session_id_str) {
        Some(entry) => entry.value().clone(),
        None => {
            let resp = AcpJsonRpcResponse::<Value>::err(
                id,
                AcpJsonRpcError::new(ERR_NOT_FOUND, format!("Session not found: {}", session_id_str)),
            );
            return axum::Json(resp).into_response();
        }
    };

    let user_text = extract_text_from_prompt(&req.prompt);
    if user_text.trim().is_empty() {
        let resp = AcpJsonRpcResponse::<Value>::err(
            id,
            AcpJsonRpcError::new(ERR_PARAMS, "Empty prompt"),
        );
        return axum::Json(resp).into_response();
    }

    // Create SSE channel.
    let (sse_tx, sse_rx) = tokio::sync::mpsc::unbounded_channel::<Result<Event, std::convert::Infallible>>();

    let state_clone = state.clone();
    let id_clone = id.clone();

    // Spawn the agent execution in a background task.
    tokio::spawn(async move {
        let result = run_agent(
            &state_clone,
            session_arc.clone(),
            &user_text,
            EventSink::Sse(sse_tx.clone()),
        ).await;

        // Persist session to disk after each turn.
        persist_session(&session_arc).await;

        // Send the final PromptResponse as the last SSE event.
        let stop_reason = match result {
            Ok(sr) => sr,
            Err(_) => StopReason::EndTurn,
        };
        let response = PromptResponse::new(stop_reason);
        let rpc_response = AcpJsonRpcResponse::ok(id_clone, response);
        let _ = sse_tx.send(Ok(Event::default()
            .event("result")
            .data(serde_json::to_string(&rpc_response).unwrap_or_default())));
    });

    // Return SSE stream.
    let stream = UnboundedReceiverStream::new(sse_rx);
    Sse::new(stream)
        .keep_alive(
            axum::response::sse::KeepAlive::new()
                .interval(Duration::from_secs(15))
                .text(""),
        )
        .into_response()
}

// ── Agent execution (unified) ─────────────────────────────────────────────────

/// Event sink for agent execution — determines how streaming events are delivered.
enum EventSink {
    /// Discard events (sync mode).
    Discard,
    /// Forward as SSE events.
    Sse(tokio::sync::mpsc::UnboundedSender<Result<Event, std::convert::Infallible>>),
    /// Forward as WebSocket JSON text.
    WebSocket(tokio::sync::mpsc::UnboundedSender<String>),
}

/// Run the agent loop for a session prompt. Unified across sync, SSE, and WebSocket paths.
async fn run_agent(
    state: &AcpState,
    session_arc: Arc<Mutex<AcpSession>>,
    user_text: &str,
    sink: EventSink,
) -> Result<StopReason, String> {
    let (abort, cwd, project_dir, session_id, mode, denied_paths) = {
        let mut session = session_arc.lock().await;
        if session.busy {
            return Err("Session is busy with another prompt".to_string());
        }
        session.busy = true;
        session.abort.store(false, Ordering::SeqCst);
        session.conversation.push_user(user_text);
        (
            session.abort.clone(),
            session.cwd.clone(),
            session.project_dir.clone(),
            session.session_id.clone(),
            session.mode.clone(),
            session.denied_paths.clone(),
        )
    };

    let model = state.config.model.clone()
        .unwrap_or_else(|| "claude-opus-4-6".to_string());
    let config = build_agent_config(state, &model, &cwd, &project_dir, &session_id, &mode, &denied_paths);

    let (event_tx, event_rx) = events::event_channel();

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

    // Spawn event forwarder based on sink type.
    let forward_handle = spawn_event_forwarder(event_rx, &session_id, sink);

    // Run the agent loop.
    let result = {
        let mut session = session_arc.lock().await;
        let r = agent_loop.run(&mut session.conversation).await;
        session.busy = false;
        session.updated_at = Utc::now();
        r
    };

    // Drop agent_loop to release event_tx, then wait for forwarder to drain.
    drop(agent_loop);
    let _ = forward_handle.await;

    if abort.load(Ordering::Relaxed) {
        return Ok(StopReason::Cancelled);
    }

    Ok(exit_reason_to_stop_reason(&result.exit_reason))
}

/// Spawn the event forwarding task. Returns immediately; the returned handle
/// resolves when the event channel closes (agent loop dropped).
fn spawn_event_forwarder(
    mut event_rx: events::AgentEventReceiver,
    session_id: &str,
    sink: EventSink,
) -> tokio::task::JoinHandle<()> {
    let sid = SessionId::new(session_id.to_string());
    tokio::spawn(async move {
        match sink {
            EventSink::Discard => {
                // Drain events to avoid backpressure.
                while event_rx.recv().await.is_some() {}
            }
            EventSink::Sse(tx) => {
                while let Some(event) = event_rx.recv().await {
                    if let Some(update) = agent_event_to_session_update(&event) {
                        let notification = SessionNotification::new(sid.clone(), update);
                        let rpc_notif = AcpJsonRpcNotification::new("session/update", notification);
                        let _ = tx.send(Ok(Event::default()
                            .event("notification")
                            .data(serde_json::to_string(&rpc_notif).unwrap_or_default())));
                    }
                }
            }
            EventSink::WebSocket(tx) => {
                while let Some(event) = event_rx.recv().await {
                    if let Some(update) = agent_event_to_session_update(&event) {
                        let notification = SessionNotification::new(sid.clone(), update);
                        let rpc_notif = AcpJsonRpcNotification::new("session/update", notification);
                        if let Ok(json) = serde_json::to_string(&rpc_notif) {
                            let _ = tx.send(json);
                        }
                    }
                }
            }
        }
    })
}

// ── Extension: _clauderust/scaffold ───────────────────────────────────────────

/// Scaffold request params.
#[derive(Debug, Deserialize)]
struct ScaffoldParams {
    /// The session to scaffold into.
    #[serde(rename = "sessionId")]
    session_id: String,
    /// Template name: "react", "nextjs", "python-api", "rust-cli", "go-api", "blank".
    template: String,
    /// Project name (used for package.json name, directory name, etc.).
    #[serde(default)]
    name: Option<String>,
}

/// Scaffold response.
#[derive(Debug, serde::Serialize)]
struct ScaffoldResponse {
    /// Files created.
    files: Vec<String>,
    /// Template used.
    template: String,
}

async fn handle_scaffold(
    state: Arc<AcpState>,
    id: Option<Value>,
    params: Option<Value>,
) -> impl IntoResponse {
    let req: ScaffoldParams = match parse_params(params) {
        Ok(r) => r,
        Err(e) => return axum::Json(AcpJsonRpcResponse::<ScaffoldResponse>::err(id, e)),
    };

    let session_arc = match state.sessions.get(&req.session_id) {
        Some(entry) => entry.value().clone(),
        None => {
            return axum::Json(AcpJsonRpcResponse::<ScaffoldResponse>::err(
                id,
                AcpJsonRpcError::new(ERR_NOT_FOUND, format!("Session not found: {}", req.session_id)),
            ));
        }
    };

    let cwd = {
        let session = session_arc.lock().await;
        session.cwd.clone()
    };

    let project_name = req.name.as_deref().unwrap_or("my-app");
    let files = scaffold_project(&cwd, &req.template, project_name);

    eprintln!(
        "[ACP] scaffold: session={}, template={}, files={}",
        req.session_id, req.template, files.len()
    );

    axum::Json(AcpJsonRpcResponse::ok(id, ScaffoldResponse {
        files,
        template: req.template,
    }))
}

/// Create project files from a template.
fn scaffold_project(cwd: &std::path::Path, template: &str, name: &str) -> Vec<String> {
    let mut files = Vec::new();
    let _ = std::fs::create_dir_all(cwd);

    match template {
        "react" | "nextjs" => {
            let pkg_json = format!(
                "{{\n  \"name\": \"{}\",\n  \"version\": \"0.1.0\",\n  \"private\": true,\n  \"scripts\": {{\n    \"dev\": \"next dev\",\n    \"build\": \"next build\",\n    \"start\": \"next start\"\n  }},\n  \"dependencies\": {{\n    \"next\": \"^14.0.0\",\n    \"react\": \"^18.2.0\",\n    \"react-dom\": \"^18.2.0\"\n  }},\n  \"devDependencies\": {{\n    \"typescript\": \"^5.0.0\",\n    \"@types/react\": \"^18.2.0\",\n    \"@types/node\": \"^20.0.0\"\n  }}\n}}",
                name
            );
            write_scaffold_file(cwd, "package.json", &pkg_json, &mut files);
            write_scaffold_file(cwd, "tsconfig.json", r#"{
  "compilerOptions": {
    "target": "es5",
    "lib": ["dom", "dom.iterable", "esnext"],
    "allowJs": true,
    "skipLibCheck": true,
    "strict": true,
    "noEmit": true,
    "esModuleInterop": true,
    "module": "esnext",
    "moduleResolution": "bundler",
    "resolveJsonModule": true,
    "isolatedModules": true,
    "jsx": "preserve",
    "incremental": true,
    "plugins": [{ "name": "next" }],
    "paths": { "@/*": ["./src/*"] }
  },
  "include": ["next-env.d.ts", "**/*.ts", "**/*.tsx"],
  "exclude": ["node_modules"]
}"#, &mut files);
            let _ = std::fs::create_dir_all(cwd.join("src/app"));
            write_scaffold_file(cwd, "src/app/layout.tsx", &format!(r#"export const metadata = {{
  title: '{}',
  description: 'Generated by ACP scaffold',
}};

export default function RootLayout({{ children }}: {{ children: React.ReactNode }}) {{
  return (
    <html lang="en">
      <body>{{children}}</body>
    </html>
  );
}}"#, name), &mut files);
            write_scaffold_file(cwd, "src/app/page.tsx", &format!(r#"export default function Home() {{
  return (
    <main className="flex min-h-screen flex-col items-center justify-center p-24">
      <h1 className="text-4xl font-bold">{}</h1>
      <p className="mt-4 text-lg text-gray-600">Edit src/app/page.tsx to get started.</p>
    </main>
  );
}}"#, name), &mut files);
            write_scaffold_file(cwd, ".gitignore", "node_modules/\n.next/\nout/\n.env*.local\n", &mut files);
        }
        "python-api" => {
            write_scaffold_file(cwd, "main.py", &format!(r#"""{}  — FastAPI backend."""
from fastapi import FastAPI

app = FastAPI(title="{}")

@app.get("/")
async def root():
    return {{"message": "Hello from {}"}}

@app.get("/health")
async def health():
    return {{"status": "ok"}}
"#, name, name, name), &mut files);
            write_scaffold_file(cwd, "requirements.txt", "fastapi>=0.100.0\nuvicorn[standard]>=0.23.0\n", &mut files);
            write_scaffold_file(cwd, ".gitignore", "__pycache__/\n*.pyc\n.env\nvenv/\n", &mut files);
        }
        "rust-cli" => {
            let _ = std::fs::create_dir_all(cwd.join("src"));
            write_scaffold_file(cwd, "Cargo.toml", &format!(r#"[package]
name = "{}"
version = "0.1.0"
edition = "2021"

[dependencies]
clap = {{ version = "4", features = ["derive"] }}
anyhow = "1"
"#, name), &mut files);
            write_scaffold_file(cwd, "src/main.rs", &format!(r#"use clap::Parser;

#[derive(Parser)]
#[command(name = "{}", about = "A CLI tool")]
struct Cli {{
    /// Input to process
    input: Option<String>,
}}

fn main() -> anyhow::Result<()> {{
    let cli = Cli::parse();
    println!("Hello from {}!");
    if let Some(input) = cli.input {{
        println!("Processing: {{}}", input);
    }}
    Ok(())
}}
"#, name, name), &mut files);
            write_scaffold_file(cwd, ".gitignore", "target/\n", &mut files);
        }
        "go" | "go-api" => {
            let _ = std::fs::create_dir_all(cwd.join("cmd/server"));
            let _ = std::fs::create_dir_all(cwd.join("internal/handler"));
            write_scaffold_file(cwd, "go.mod", &format!(
                "module {}\n\ngo 1.22\n\nrequire (\n\tgithub.com/go-chi/chi/v5 v5.1.0\n)\n",
                name
            ), &mut files);
            write_scaffold_file(cwd, "cmd/server/main.go", &format!(r#"package main

import (
	"fmt"
	"log"
	"net/http"
	"os"

	"github.com/go-chi/chi/v5"
	"github.com/go-chi/chi/v5/middleware"
	"{name}/internal/handler"
)

func main() {{
	port := os.Getenv("PORT")
	if port == "" {{
		port = "8080"
	}}

	r := chi.NewRouter()
	r.Use(middleware.Logger)
	r.Use(middleware.Recoverer)

	r.Get("/", handler.Root)
	r.Get("/health", handler.Health)

	addr := fmt.Sprintf(":%s", port)
	log.Printf("{name} listening on %s", addr)
	log.Fatal(http.ListenAndServe(addr, r))
}}
"#, name = name), &mut files);
            write_scaffold_file(cwd, "internal/handler/handler.go", &format!(r#"package handler

import (
	"encoding/json"
	"net/http"
)

func Root(w http.ResponseWriter, r *http.Request) {{
	json.NewEncoder(w).Encode(map[string]string{{
		"message": "Hello from {name}",
	}})
}}

func Health(w http.ResponseWriter, r *http.Request) {{
	json.NewEncoder(w).Encode(map[string]string{{
		"status": "ok",
	}})
}}
"#, name = name), &mut files);
            write_scaffold_file(cwd, "Makefile", &format!(
                ".PHONY: run build\n\nrun:\n\tgo run ./cmd/server\n\nbuild:\n\tgo build -o bin/{name} ./cmd/server\n",
                name = name
            ), &mut files);
            write_scaffold_file(cwd, ".gitignore", "bin/\n*.exe\n", &mut files);
        }
        _ => {
            // "blank" or unknown — just create a README.
            write_scaffold_file(cwd, "README.md", &format!("# {}\n\nGenerated by ACP scaffold.\n", name), &mut files);
        }
    }

    files
}

fn write_scaffold_file(cwd: &std::path::Path, rel_path: &str, content: &str, files: &mut Vec<String>) {
    let path = cwd.join(rel_path);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::write(&path, content).is_ok() {
        files.push(rel_path.to_string());
    }
}

// ── Extension: _clauderust/session_info ──────────────────────────────────────

/// Get detailed info about a session (workspace files, mode, config).
#[derive(Debug, Deserialize)]
struct SessionInfoParams {
    #[serde(rename = "sessionId")]
    session_id: String,
}

#[derive(Debug, serde::Serialize)]
struct SessionInfoResponse {
    session_id: String,
    mode: String,
    cwd: String,
    tenant_id: Option<String>,
    message_count: usize,
    busy: bool,
    files: Vec<String>,
    created_at: String,
    updated_at: String,
}

async fn handle_session_info(
    state: Arc<AcpState>,
    id: Option<Value>,
    params: Option<Value>,
) -> impl IntoResponse {
    let req: SessionInfoParams = match parse_params(params) {
        Ok(r) => r,
        Err(e) => return axum::Json(AcpJsonRpcResponse::<SessionInfoResponse>::err(id, e)),
    };

    let session_arc = match state.sessions.get(&req.session_id) {
        Some(entry) => entry.value().clone(),
        None => {
            return axum::Json(AcpJsonRpcResponse::<SessionInfoResponse>::err(
                id,
                AcpJsonRpcError::new(ERR_NOT_FOUND, format!("Session not found: {}", req.session_id)),
            ));
        }
    };

    let session = session_arc.lock().await;

    // List workspace files (non-hidden, up to 100).
    let files = list_workspace_files(&session.cwd, 100);

    let resp = SessionInfoResponse {
        session_id: session.session_id.clone(),
        mode: session.mode.clone(),
        cwd: session.cwd.display().to_string(),
        tenant_id: session.tenant_id.clone(),
        message_count: session.conversation.len(),
        busy: session.busy,
        files,
        created_at: session.created_at.to_rfc3339(),
        updated_at: session.updated_at.to_rfc3339(),
    };

    axum::Json(AcpJsonRpcResponse::ok(id, resp))
}

fn list_workspace_files(cwd: &std::path::Path, max: usize) -> Vec<String> {
    let mut files = Vec::new();
    list_files_recursive(cwd, cwd, &mut files, max);
    files
}

fn list_files_recursive(root: &std::path::Path, dir: &std::path::Path, files: &mut Vec<String>, max: usize) {
    if files.len() >= max {
        return;
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        if files.len() >= max {
            return;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "node_modules" || name == "target" || name == "__pycache__" {
            continue;
        }
        let ft = match entry.file_type() {
            Ok(ft) => ft,
            Err(_) => continue,
        };
        let path = entry.path();
        if ft.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                files.push(rel.display().to_string());
            }
        } else if ft.is_dir() {
            list_files_recursive(root, &path, files, max);
        }
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn resolve_session_workspace(
    config: &AcpConfig,
    session_id: &str,
    requested_cwd: &std::path::Path,
    tenant_id: Option<&str>,
) -> PathBuf {
    if config.saas_mode {
        let root = config.workspace_root
            .as_deref()
            .unwrap_or(std::path::Path::new("/tmp/acp-workspaces"));
        // If the requested CWD is under the workspace root, use it directly.
        // This allows callers (DuraDX workflows) to specify a project-specific directory.
        if requested_cwd.starts_with(root) && requested_cwd != root {
            return requested_cwd.to_path_buf();
        }
        // Tenant-isolated: {root}/{tenant_id}/{session_id}/
        match tenant_id {
            Some(tid) => root.join(tid).join(session_id),
            None => root.join(session_id),
        }
    } else {
        requested_cwd.to_path_buf()
    }
}

fn build_agent_config(
    state: &AcpState,
    model: &str,
    cwd: &std::path::Path,
    project_dir: &std::path::Path,
    session_id: &str,
    mode: &str,
    denied_paths: &[String],
) -> AgentLoopConfig {
    // Build the FULL system prompt — matching print mode for instruction compliance.
    // The minimal prompt caused AI to ignore CLAUDE.md instructions.
    let params = claude_prompt::PromptBuildParams {
        tool_names: state.tool_definitions.iter().map(|t| t.name.clone()).collect(),
        model: claude_config::ModelId::new(model),
        settings: claude_config::Settings::default(),
        cwd: cwd.to_string_lossy().to_string(),
        is_git_repo: cwd.join(".git").exists(),
        platform: state.os.clone(),
        shell: state.shell.clone(),
        os_version: String::new(),
        include_git_instructions: false,
        sotto_voce: true,
        brief_mode: false,
        auto_memory: None,
        language: None,
        output_style: None,
        scratchpad: None,
        git_co_author_line: None,
        git_pr_footer: None,
        fork_context: None,
        memory_dir: String::new(),
        memory_file_exists: false,
        skill_descriptions: Vec::new(),
        memory_mode: claude_prompt::MemoryMode::File,
        mcp_instructions: Vec::new(),
    };
    let blocks = claude_prompt::build_system_prompt(&params);
    let mut base_prompt: String = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join("\n\n");

    // Append CLAUDE.md as system-reminder (matching print mode format)
    let claude_md_files = claude_config::claude_md::discover_claude_md(cwd).unwrap_or_default();
    if !claude_md_files.is_empty() {
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let reminder = claude_prompt::build_system_reminder(&claude_md_files, None, &today);
        base_prompt.push_str("\n\n");
        base_prompt.push_str(&reminder);
        tracing::info!(
            count = claude_md_files.len(),
            cwd = %cwd.display(),
            "Loaded CLAUDE.md files for ACP session"
        );
    }

    let system_prompt = match mode {
        "ask" => format!(
            "{}\n\nYou are in ASK mode. Answer questions without modifying files.",
            base_prompt
        ),
        "architect" => format!(
            "{}\n\nYou are in ARCHITECT mode. Design and plan solutions, suggest approaches, but do not write code directly.",
            base_prompt
        ),
        _ => base_prompt,
    };

    AgentLoopConfig {
        model: model.to_string(),
        max_turns: 0, // unlimited
        system_prompt: SystemPrompt::Text(system_prompt),
        tool_definitions: state.tool_definitions.clone(),
        compaction: crate::compaction::CompactionConfig::default(),
        max_output_tokens: 16_000,
        cwd: cwd.to_path_buf(),
        os: state.os.clone(),
        shell: state.shell.clone(),
        session_id: session_id.to_string(),
        project_dir: project_dir.to_path_buf(),
        effort_level: None,
        max_budget_usd: None,
        json_schema: None,
        denied_path_patterns: denied_paths.to_vec(),
    }
}

/// Persist conversation messages to disk (JSONL).
/// Only appends messages that haven't been persisted yet.
async fn persist_session(
    session_arc: &Arc<Mutex<AcpSession>>,
) {
    let mut session = session_arc.lock().await;
    let all_msgs = session.conversation.messages();
    if all_msgs.is_empty() {
        return;
    }

    let sess_dir = claude_config::dirs::session_dir(&session.project_dir, &session.session_id);
    let cwd_str = session.cwd.to_string_lossy().to_string();
    let mut store = match claude_config::SessionStore::open(&sess_dir, &cwd_str) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[ACP] failed to open session store: {e}");
            return;
        }
    };

    let already_persisted = session.persisted_count;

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
            eprintln!("[ACP] failed to persist message: {e}");
        }
    }

    let total = all_msgs.len();
    let new_count = total.saturating_sub(already_persisted);
    drop(all_msgs);
    if new_count > 0 {
        session.persisted_count = total;
        eprintln!(
            "[ACP] persisted {} new messages to session {} (total: {})",
            new_count, session.session_id, total
        );
    }
}

/// Load conversation from disk for a session.
fn load_session_from_disk(
    session: &mut AcpSession,
) -> usize {
    let sess_dir = claude_config::dirs::session_dir(&session.project_dir, &session.session_id);
    if !sess_dir.join("messages.jsonl").exists() {
        return 0;
    }

    let cwd_str = session.cwd.to_string_lossy().to_string();
    let store = match claude_config::SessionStore::open(&sess_dir, &cwd_str) {
        Ok(s) => s,
        Err(_) => return 0,
    };
    let messages = match store.read_all() {
        Ok(m) => m,
        Err(_) => return 0,
    };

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
        if last_role.as_ref() == Some(&msg.role) {
            continue;
        }
        match msg.role {
            claude_config::session::MessageRole::User => {
                session.conversation.push_user(&text);
                loaded += 1;
            }
            claude_config::session::MessageRole::Assistant => {
                session.conversation.push_assistant(
                    claude_api::types::Message::assistant(&text),
                );
                loaded += 1;
            }
            _ => continue,
        }
        last_role = Some(msg.role);
    }
    loaded
}

fn extract_text_from_prompt(prompt: &[ContentBlock]) -> String {
    prompt.iter()
        .filter_map(|block| {
            match block {
                ContentBlock::Text(t) => Some(t.text.as_str()),
                _ => None,
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

