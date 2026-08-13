//! Authentication credential resolution.
//!
//! Claude Code (Rust) supports multiple authentication methods:
//! - API key via env vars: `CC_API_KEY`, `ANTHROPIC_API_KEY`, `CLAUDE_API_KEY`
//! - API key via config file: `~/.claude/config.json` (`"apiKey"` field)
//! - Session token via `CC_SESSION_TOKEN` or `CLAUDE_CODE_SESSION_ACCESS_TOKEN`
//! - OAuth token via macOS Keychain (`security` CLI)
//!
//! The [`resolve_auth`] function tries each method in order and returns
//! the first valid credential found.

use anyhow::{bail, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use rand::Rng;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tracing::{debug, info};

/// The method used to authenticate with the Anthropic API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMethod {
    /// Direct API key (`sk-ant-*`).
    ApiKey,
    /// OAuth 2.0 token (from Keychain or browser flow).
    OAuth,
    /// Session access token (for managed environments).
    SessionToken,
    /// Qwen OAuth 2.0 token (Alibaba Cloud).
    QwenOAuth,
}

/// A resolved authentication credential ready for use in API requests.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthCredential {
    /// How the credential was obtained.
    pub method: AuthMethod,
    /// The bearer token or API key value.
    pub token: String,
    /// Optional expiry time (for OAuth tokens).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
    /// Optional refresh token for OAuth token renewal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
}

impl AuthCredential {
    /// Returns the value to use in the `x-api-key` or `Authorization` header.
    pub fn header_value(&self) -> String {
        match self.method {
            AuthMethod::ApiKey => self.token.clone(),
            AuthMethod::OAuth | AuthMethod::SessionToken | AuthMethod::QwenOAuth => {
                format!("Bearer {}", self.token)
            }
        }
    }

    /// Returns true if this credential has expired (or will expire within
    /// the given grace period in seconds).
    pub fn is_expired(&self, grace_seconds: i64) -> bool {
        match self.expires_at {
            Some(exp) => {
                let now = chrono::Utc::now();
                let grace = chrono::Duration::seconds(grace_seconds);
                now + grace >= exp
            }
            None => false,
        }
    }
}

/// Resolves authentication by trying methods in priority order:
///
/// 1. API key env vars: `CC_API_KEY` -> `ANTHROPIC_API_KEY` -> `CLAUDE_API_KEY`
/// 2. Session token env vars: `CC_SESSION_TOKEN` -> `CLAUDE_CODE_SESSION_ACCESS_TOKEN`
/// 3. Config file: `~/.claude/config.json` (`"apiKey"` field)
/// 4. macOS Keychain — managed API key from Claude Code's `/login` flow
/// 5. macOS Keychain — Claude Code's OAuth token from `Claude Code-credentials`
/// 6. CLIProxyAPI auth files (`~/.cli-proxy-api/claude-*.json`) — OAuth token
///
/// For OAuth tokens (steps 5-6), the client sends requests directly to
/// `api.anthropic.com` using Bearer auth with the same headers and body
/// construction as CLIProxyAPI (thinking injection, beta flags, etc.).
///
/// Returns an error if no valid credential is found.
pub async fn resolve_auth() -> Result<AuthCredential> {
    // 1. API key from environment variables (CC_API_KEY / ANTHROPIC_API_KEY / CLAUDE_API_KEY).
    if let Some(key) = crate::env::EnvVars::api_key() {
        debug!("resolved auth via API key env var (CC_API_KEY / ANTHROPIC_API_KEY / CLAUDE_API_KEY)");
        return Ok(AuthCredential {
            method: AuthMethod::ApiKey,
            token: key,
            expires_at: None,
            refresh_token: None,
        });
    }

    // 2. Session token from env var (CC_SESSION_TOKEN / CLAUDE_CODE_SESSION_ACCESS_TOKEN).
    if let Some(token) = crate::env::EnvVars::session_access_token() {
        debug!("resolved auth via session token env var");
        return Ok(AuthCredential {
            method: AuthMethod::SessionToken,
            token,
            expires_at: None,
            refresh_token: None,
        });
    }

    // 3. API key from config file (~/.claude/config.json -> "apiKey").
    if let Some(key) = read_config_file_api_key()? {
        debug!("resolved auth via config file (~/.claude/config.json)");
        return Ok(AuthCredential {
            method: AuthMethod::ApiKey,
            token: key,
            expires_at: None,
            refresh_token: None,
        });
    }

    // 4. macOS Keychain: Claude Code's managed API key (from org:create_api_key flow).
    if let Some(cred) = read_keychain_managed_api_key()? {
        debug!("resolved auth via Claude Code managed API key");
        return Ok(cred);
    }

    // 5. macOS Keychain: Claude Code's OAuth token (most reliable source).
    if let Some(cred) = read_keychain_claude_code_credentials()? {
        debug!("resolved auth via Claude Code keychain OAuth token");
        return Ok(cred);
    }

    // 6. CLIProxyAPI auth files — fallback OAuth token.
    if let Some(token) = read_cliproxy_claude_auth()? {
        debug!("resolved auth via CLIProxyAPI Claude auth file (OAuth Bearer)");
        return Ok(AuthCredential {
            method: AuthMethod::OAuth,
            token,
            expires_at: None,
            refresh_token: None,
        });
    }

    // 7. Qwen DashScope API key (Alibaba Cloud).
    if let Ok(key) = std::env::var("DASHSCOPE_API_KEY") {
        if !key.is_empty() {
            debug!("resolved auth via DASHSCOPE_API_KEY env var (Qwen)");
            return Ok(AuthCredential {
                method: AuthMethod::QwenOAuth,
                token: key,
                expires_at: None,
                refresh_token: None,
            });
        }
    }

    bail!(
        "no authentication credentials found.\n\
         \n\
         Options:\n\
         1. Set an API key:     export ANTHROPIC_API_KEY=sk-ant-...\n\
         2. Run:                clauderust login\n\
         3. Log in via Claude Code first, then retry.\n\
         \n\
         Accepted env vars: ANTHROPIC_API_KEY, CC_API_KEY, CLAUDE_API_KEY, DASHSCOPE_API_KEY"
    )
}

/// Read an API key from the config file at `~/.claude/config.json`.
///
/// Claude Code (JS) allows storing an API key in the config file under the
/// `"apiKey"` key. This function reads that file and extracts the key.
///
/// Returns `Ok(None)` if the file does not exist or contains no `apiKey` field.
fn read_config_file_api_key() -> Result<Option<String>> {
    let config_path = crate::dirs::claude_dir().join("config.json");
    if !config_path.exists() {
        return Ok(None);
    }

    let content = match std::fs::read_to_string(&config_path) {
        Ok(c) => c,
        Err(_) => return Ok(None),
    };

    let parsed: serde_json::Value = match serde_json::from_str(&content) {
        Ok(v) => v,
        Err(_) => return Ok(None),
    };

    let api_key = parsed
        .get("apiKey")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    match api_key {
        Some(key) if !key.is_empty() => {
            debug!("found API key in {}", config_path.display());
            Ok(Some(key))
        }
        _ => Ok(None),
    }
}

/// Read Claude OAuth token from CLIProxyAPI auth files (`~/.cli-proxy-api/claude-*.json`).
fn read_cliproxy_claude_auth() -> Result<Option<String>> {
    let auth_dir = directories::BaseDirs::new()
        .map(|d| d.home_dir().join(".cli-proxy-api"))
        .unwrap_or_default();

    if !auth_dir.is_dir() {
        return Ok(None);
    }

    for entry in std::fs::read_dir(&auth_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("claude-") && name.ends_with(".json") {
            if let Ok(content) = std::fs::read_to_string(entry.path()) {
                if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&content) {
                    if let Some(token) = parsed.get("access_token").and_then(|v| v.as_str()) {
                        if !token.is_empty() {
                            debug!("found Claude auth in {:?}", entry.path());
                            return Ok(Some(token.to_string()));
                        }
                    }
                }
            }
        }
    }
    Ok(None)
}

/// Detect CLIProxyAPI's API key from its config file.
#[allow(dead_code)]
fn detect_cliproxy_api_key() -> Result<Option<String>> {
    let auth_dir = directories::BaseDirs::new()
        .map(|d| d.home_dir().join(".cli-proxy-api"))
        .unwrap_or_default();

    // Check for config.yaml in the parent project or common locations.
    let config_paths = [
        auth_dir.join("../CLIProxyAPI/config.yaml"),
        std::path::PathBuf::from("/Volumes/T7Shield/Work2026/CLIProxyAPI/config.yaml"),
        auth_dir.join("config.yaml"),
    ];

    for path in &config_paths {
        if let Ok(content) = std::fs::read_to_string(path) {
            // Simple YAML parse — look for first api-key value.
            let mut in_api_keys = false;
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("api-keys:") {
                    in_api_keys = true;
                    continue;
                }
                if in_api_keys && trimmed.starts_with("- ") {
                    let key = trimmed
                        .trim_start_matches("- ")
                        .trim_matches('"')
                        .trim_matches('\'');
                    if !key.is_empty() && !key.starts_with('#') {
                        debug!("found CLIProxyAPI key from {:?}", path);
                        return Ok(Some(key.to_string()));
                    }
                }
                if in_api_keys && !trimmed.starts_with("- ") && !trimmed.is_empty() {
                    in_api_keys = false;
                }
            }
        }
    }

    Ok(None)
}

/// Read the managed API key from Claude Code's keychain entry.
///
/// Claude Code stores a real API key (created via `org:create_api_key` OAuth scope)
/// in the macOS Keychain under service `"Claude Code"` with the current user as
/// the account. The password is hex-encoded.
fn read_keychain_managed_api_key() -> Result<Option<AuthCredential>> {
    if !cfg!(target_os = "macos") {
        return Ok(None);
    }

    let output = std::process::Command::new("security")
        .args(["find-generic-password", "-s", "Claude Code", "-a", &whoami(), "-w"])
        .output()
        .context("failed to invoke `security` CLI")?;

    if !output.status.success() {
        return Ok(None);
    }

    let hex_str = String::from_utf8(output.stdout)
        .context("keychain value is not valid UTF-8")?
        .trim()
        .to_string();

    if hex_str.is_empty() {
        return Ok(None);
    }

    // Claude Code stores the API key hex-encoded.
    let api_key = match hex::decode(&hex_str) {
        Ok(bytes) => String::from_utf8(bytes)
            .context("hex-decoded keychain value is not valid UTF-8")?,
        Err(_) => {
            // Might be stored as plain text in some versions.
            hex_str
        }
    };

    if api_key.is_empty() {
        return Ok(None);
    }

    debug!("found managed API key in Claude Code keychain");
    Ok(Some(AuthCredential {
        method: AuthMethod::ApiKey,
        token: api_key,
        expires_at: None,
        refresh_token: None,
    }))
}

/// Returns the current OS username.
fn whoami() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "unknown".to_string())
}

/// Attempts to retrieve an OAuth token from macOS Keychain using the
/// `security` command-line tool.
///
/// Tries two keychain entries in order:
/// 1. `claude-code` — clauderust's own OAuth entry (plain token)
/// 2. `Claude Code-credentials` — the official Claude Code (Node.js) entry
///    which stores a JSON blob like `{"claudeAiOauth":{"accessToken":"..."}}`
///
/// Returns `Ok(None)` on non-macOS platforms or if no token is stored.
#[allow(dead_code)]
fn try_keychain_oauth() -> Result<Option<AuthCredential>> {
    if !cfg!(target_os = "macos") {
        return Ok(None);
    }

    // 1. Try clauderust's own keychain entry first.
    if let Some(cred) = read_keychain_plain("claude-code")? {
        return Ok(Some(cred));
    }

    // 2. Fallback: read from official Claude Code's keychain entry.
    if let Some(cred) = read_keychain_claude_code_credentials()? {
        debug!("resolved auth via Claude Code keychain credentials");
        return Ok(Some(cred));
    }

    Ok(None)
}

/// Read a plain token from a macOS Keychain generic-password entry.
#[allow(dead_code)]
fn read_keychain_plain(service: &str) -> Result<Option<AuthCredential>> {
    let output = std::process::Command::new("security")
        .args(["find-generic-password", "-s", service, "-w"])
        .output()
        .context("failed to invoke `security` CLI")?;

    if !output.status.success() {
        return Ok(None);
    }

    let token = String::from_utf8(output.stdout)
        .context("keychain token is not valid UTF-8")?
        .trim()
        .to_string();

    if token.is_empty() {
        return Ok(None);
    }

    Ok(Some(AuthCredential {
        method: AuthMethod::OAuth,
        token,
        expires_at: None,
        refresh_token: None,
    }))
}

/// Read OAuth credentials from the official Claude Code (Node.js) keychain
/// entry (`Claude Code-credentials`), which stores a JSON blob:
///
/// ```json
/// {"claudeAiOauth":{"accessToken":"sk-ant-oat01-...","refreshToken":"..."}}
/// ```
pub(crate) fn read_keychain_claude_code_credentials() -> Result<Option<AuthCredential>> {
    let output = std::process::Command::new("security")
        .args(["find-generic-password", "-s", "Claude Code-credentials", "-w"])
        .output()
        .context("failed to invoke `security` CLI")?;

    if !output.status.success() {
        return Ok(None);
    }

    let raw = String::from_utf8(output.stdout)
        .context("keychain token is not valid UTF-8")?
        .trim()
        .to_string();

    if raw.is_empty() {
        return Ok(None);
    }

    // Parse the JSON blob to extract the OAuth access token and refresh token.
    let parsed: serde_json::Value = serde_json::from_str(&raw)
        .context("Claude Code keychain entry is not valid JSON")?;

    let oauth_obj = parsed.get("claudeAiOauth");

    let access_token = oauth_obj
        .and_then(|v| v.get("accessToken"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let refresh_tok = oauth_obj
        .and_then(|v| v.get("refreshToken"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    // expiryDate is stored as epoch milliseconds in the JS keychain blob.
    let expires_at = oauth_obj
        .and_then(|v| v.get("expiryDate"))
        .and_then(|v| v.as_i64())
        .and_then(|ms| chrono::DateTime::from_timestamp(ms / 1000, ((ms % 1000) * 1_000_000) as u32));

    match access_token {
        Some(token) if !token.is_empty() => Ok(Some(AuthCredential {
            method: AuthMethod::OAuth,
            token,
            expires_at,
            refresh_token: refresh_tok,
        })),
        _ => Ok(None),
    }
}

/// Public wrapper for keychain credential re-read.
///
/// Used by [`TokenManager`](crate::token_manager::TokenManager) to check
/// if another process has already refreshed the token in the keychain.
pub fn read_keychain_credentials_public() -> Result<Option<AuthCredential>> {
    read_keychain_claude_code_credentials()
}

/// Stores an OAuth token in the macOS Keychain.
///
/// This is a no-op on non-macOS platforms.
pub fn store_oauth_token(token: &str) -> Result<()> {
    if !cfg!(target_os = "macos") {
        bail!("Keychain storage is only supported on macOS");
    }

    // Delete existing entry first (ignore errors if it doesn't exist).
    let _ = std::process::Command::new("security")
        .args(["delete-generic-password", "-s", "claude-code"])
        .output();

    let status = std::process::Command::new("security")
        .args([
            "add-generic-password",
            "-s",
            "claude-code",
            "-a",
            "oauth-token",
            "-w",
            token,
        ])
        .status()
        .context("failed to invoke `security` CLI")?;

    if !status.success() {
        bail!("failed to store token in macOS Keychain");
    }

    debug!("stored OAuth token in macOS Keychain");
    Ok(())
}

// ---------------------------------------------------------------------------
// OAuth PKCE browser flow
// ---------------------------------------------------------------------------

/// OAuth PKCE configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuthConfig {
    /// The OAuth client ID.
    pub client_id: String,
    /// The authorization endpoint URL.
    pub auth_url: String,
    /// The token exchange endpoint URL.
    pub token_url: String,
    /// The create-API-key endpoint URL (for `org:create_api_key` scope).
    pub api_key_url: String,
    /// OAuth scopes to request.
    pub scopes: Vec<String>,
    /// Inclusive port range used to bind the local callback server.
    pub redirect_port_range: (u16, u16),
}

impl OAuthConfig {
    /// Production config for Claude.ai subscribers (Max/Pro).
    /// Uses `claude.ai/oauth/authorize` and requests all Claude Code scopes
    /// including `org:create_api_key` for API key creation.
    pub fn claude_ai() -> Self {
        Self {
            client_id: "9d1c250a-e61b-44d9-88ed-5944d1962f5e".to_string(),
            auth_url: "https://claude.ai/oauth/authorize".to_string(),
            token_url: "https://platform.claude.com/v1/oauth/token".to_string(),
            api_key_url: "https://api.anthropic.com/api/oauth/claude_cli/create_api_key"
                .to_string(),
            scopes: vec![
                "org:create_api_key".to_string(),
                "user:profile".to_string(),
                "user:inference".to_string(),
                "user:sessions:claude_code".to_string(),
                "user:mcp_servers".to_string(),
                "user:file_upload".to_string(),
            ],
            redirect_port_range: (54545, 54554),
        }
    }

    /// Production config for Anthropic API/Console users.
    /// Uses `platform.claude.com/oauth/authorize`.
    pub fn console() -> Self {
        Self {
            auth_url: "https://platform.claude.com/oauth/authorize".to_string(),
            ..Self::claude_ai()
        }
    }
}

impl Default for OAuthConfig {
    fn default() -> Self {
        Self::claude_ai()
    }
}

/// Response from the create-API-key endpoint.
#[derive(Debug, Deserialize)]
struct CreateApiKeyResponse {
    #[serde(default)]
    raw_key: Option<String>,
}

/// Use an OAuth access token to create a real API key via the
/// `org:create_api_key` endpoint.
///
/// Returns `Ok(None)` if the server accepted the request but didn't return a key.
pub async fn create_api_key(oauth_token: &str, api_key_url: &str) -> Result<Option<String>> {
    let client = reqwest::Client::new();
    let resp = client
        .post(api_key_url)
        .header("Authorization", format!("Bearer {}", oauth_token))
        .send()
        .await
        .context("create_api_key request failed")?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        bail!("create_api_key failed (HTTP {status}): {body}");
    }

    let resp_body: CreateApiKeyResponse =
        resp.json().await.context("invalid create_api_key response")?;
    Ok(resp_body.raw_key)
}

/// Store a managed API key in the macOS Keychain under service `"Claude Code"`.
///
/// The key is hex-encoded before storage (matching Claude Code's format).
pub fn store_managed_api_key(api_key: &str) -> Result<()> {
    if !cfg!(target_os = "macos") {
        bail!("Keychain storage is only supported on macOS");
    }

    let service = "Claude Code";
    let account = whoami();
    let hex_key = hex::encode(api_key.as_bytes());

    // Use `security -i` with stdin to avoid shell escaping issues.
    let stdin_cmd = format!(
        "add-generic-password -U -a \"{account}\" -s \"{service}\" -X \"{hex_key}\"\n"
    );

    let status = std::process::Command::new("security")
        .arg("-i")
        .stdin(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            if let Some(ref mut stdin) = child.stdin {
                stdin.write_all(stdin_cmd.as_bytes())?;
            }
            child.wait()
        })
        .context("failed to store API key in macOS Keychain")?;

    if !status.success() {
        bail!("security command failed when storing API key");
    }

    debug!("stored managed API key in macOS Keychain");
    Ok(())
}

/// PKCE code verifier / challenge pair.
#[derive(Debug, Clone)]
struct PkcePair {
    verifier: String,
    challenge: String,
}

/// Token response from the authorization server.
#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    token_type: Option<String>,
}

/// Generate a PKCE code-verifier (43-128 URL-safe characters) and the
/// corresponding S256 code-challenge.
fn generate_pkce_pair() -> PkcePair {
    let mut rng = rand::rng();
    let len: usize = rng.random_range(43..=128);
    const CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
    let verifier: String = (0..len)
        .map(|_| {
            let idx = rng.random_range(0..CHARSET.len());
            CHARSET[idx] as char
        })
        .collect();

    let digest = Sha256::digest(verifier.as_bytes());
    let challenge = URL_SAFE_NO_PAD.encode(digest);

    PkcePair {
        verifier,
        challenge,
    }
}

/// Performs the full OAuth PKCE browser flow:
///
/// 1. Generate a PKCE code-verifier / code-challenge pair.
/// 2. Bind a local TCP listener on a random port (within the configured range)
///    to receive the authorization callback.
/// 3. Open the user's default browser to the authorization URL.
/// 4. Wait for the callback containing the authorization `code`.
/// 5. Exchange the code + code-verifier for access/refresh tokens.
/// 6. If the token has `org:create_api_key` scope, create a real API key.
/// 7. Store the API key (or OAuth token) in the macOS Keychain.
/// 8. Return the resulting [`AuthCredential`].
pub async fn oauth_browser_flow(config: &OAuthConfig) -> Result<AuthCredential> {
    let pkce = generate_pkce_pair();

    // 1. Bind a local callback server on a random port within the range.
    let listener = bind_callback_listener(config.redirect_port_range).await?;
    let local_addr = listener.local_addr()?;
    let redirect_uri = format!("http://localhost:{}/callback", local_addr.port());

    debug!(port = local_addr.port(), "callback server listening");

    // 2. Build the authorization URL and open the browser.
    let scopes = config.scopes.join(" ");
    let state = uuid::Uuid::new_v4().to_string();
    let mut auth_url = reqwest::Url::parse(&config.auth_url)
        .context("invalid auth_url in OAuthConfig")?;
    auth_url.query_pairs_mut()
        .append_pair("code", "true")
        .append_pair("client_id", &config.client_id)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("code_challenge", &pkce.challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("scope", &scopes)
        .append_pair("state", &state);
    let auth_url = auth_url.to_string();

    info!("opening browser for OAuth authorization");
    open::that(&auth_url).context("failed to open browser")?;

    // 3. Wait for the callback to arrive.
    let code = wait_for_callback(listener).await?;

    // 4. Exchange the authorization code for tokens.
    let oauth_cred = exchange_code(&code, &state, &pkce.verifier, &redirect_uri, config).await?;

    // 5. Try to create a real API key via org:create_api_key.
    if config.scopes.iter().any(|s| s == "org:create_api_key") {
        info!("creating API key via org:create_api_key …");
        match create_api_key(&oauth_cred.token, &config.api_key_url).await {
            Ok(Some(api_key)) => {
                info!("API key created successfully");
                // Store in keychain for future use.
                if let Err(e) = store_managed_api_key(&api_key) {
                    debug!("failed to store managed API key in keychain: {e}");
                }
                return Ok(AuthCredential {
                    method: AuthMethod::ApiKey,
                    token: api_key,
                    expires_at: None,
                    refresh_token: None,
                });
            }
            Ok(None) => {
                info!("server did not return an API key; falling back to OAuth token");
            }
            Err(e) => {
                info!("create_api_key failed ({e}); falling back to OAuth token");
            }
        }
    }

    // 6. Fallback: store the OAuth token directly.
    if let Err(e) = store_oauth_token(&oauth_cred.token) {
        debug!("failed to store token in keychain: {e}");
    }

    Ok(oauth_cred)
}

/// Refresh an expired OAuth token using the refresh-token grant.
pub async fn refresh_token(refresh_tok: &str, config: &OAuthConfig) -> Result<AuthCredential> {
    let client = reqwest::Client::new();
    let resp = client
        .post(&config.token_url)
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", &config.client_id),
            ("refresh_token", refresh_tok),
        ])
        .send()
        .await
        .context("refresh token request failed")?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        bail!("token refresh failed (HTTP {status}): {body}");
    }

    let token_resp: TokenResponse = resp.json().await.context("invalid token response JSON")?;
    let expires_at = token_resp
        .expires_in
        .map(|secs| chrono::Utc::now() + chrono::Duration::seconds(secs as i64));

    // Store refreshed token.
    if let Err(e) = store_oauth_token(&token_resp.access_token) {
        debug!("failed to store refreshed token in keychain: {e}");
    }

    Ok(AuthCredential {
        method: AuthMethod::OAuth,
        token: token_resp.access_token,
        expires_at,
        refresh_token: token_resp.refresh_token,
    })
}

/// Try ports in the given range until one binds successfully.
async fn bind_callback_listener(
    port_range: (u16, u16),
) -> Result<tokio::net::TcpListener> {
    let (lo, hi) = port_range;
    for port in lo..=hi {
        match tokio::net::TcpListener::bind(("127.0.0.1", port)).await {
            Ok(listener) => return Ok(listener),
            Err(_) => continue,
        }
    }
    bail!("could not bind callback listener on any port in {lo}..={hi}");
}

/// Accept a single HTTP request on the listener, extract the `code` query
/// parameter, and return a success page to the browser.
async fn wait_for_callback(listener: tokio::net::TcpListener) -> Result<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (mut stream, _addr) = listener
        .accept()
        .await
        .context("failed to accept callback connection")?;

    let mut buf = vec![0u8; 4096];
    let n = stream
        .read(&mut buf)
        .await
        .context("failed to read callback request")?;
    let request = String::from_utf8_lossy(&buf[..n]);

    // Parse the first line: GET /callback?code=...&state=... HTTP/1.1
    let first_line = request.lines().next().unwrap_or_default();
    let path = first_line.split_whitespace().nth(1).unwrap_or_default();

    let code = extract_query_param(path, "code")
        .context("authorization callback did not contain a 'code' parameter")?;

    // Send a minimal success response.
    let response = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n\
        <html><body><h1>Authentication successful!</h1>\
        <p>You can close this tab and return to the terminal.</p></body></html>";
    if let Err(e) = stream.write_all(response.as_bytes()).await {
        tracing::warn!("failed to send auth callback response: {e}");
    }
    if let Err(e) = stream.shutdown().await {
        tracing::warn!("failed to shutdown auth callback stream: {e}");
    }

    Ok(code)
}

/// Simple query-string parameter extractor.
fn extract_query_param(path: &str, key: &str) -> Option<String> {
    let query = path.split('?').nth(1)?;
    for pair in query.split('&') {
        let mut parts = pair.splitn(2, '=');
        if let (Some(k), Some(v)) = (parts.next(), parts.next()) {
            if k == key {
                // Minimal percent-decode (the code is usually URL-safe already).
                return Some(v.replace("%20", " "));
            }
        }
    }
    None
}

/// Exchange the authorization code for tokens via the token endpoint.
async fn exchange_code(
    code: &str,
    state: &str,
    code_verifier: &str,
    redirect_uri: &str,
    config: &OAuthConfig,
) -> Result<AuthCredential> {
    let client = reqwest::Client::new();
    let resp = client
        .post(&config.token_url)
        .json(&serde_json::json!({
            "grant_type": "authorization_code",
            "client_id": config.client_id,
            "code": code,
            "redirect_uri": redirect_uri,
            "code_verifier": code_verifier,
            "state": state,
        }))
        .send()
        .await
        .context("token exchange request failed")?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        bail!("token exchange failed (HTTP {status}): {body}");
    }

    let token_resp: TokenResponse = resp.json().await.context("invalid token response JSON")?;
    let expires_at = token_resp
        .expires_in
        .map(|secs| chrono::Utc::now() + chrono::Duration::seconds(secs as i64));

    Ok(AuthCredential {
        method: AuthMethod::OAuth,
        token: token_resp.access_token,
        expires_at,
        refresh_token: token_resp.refresh_token,
    })
}

// ---------------------------------------------------------------------------
// DPoP (Demonstrating Proof-of-Possession) support
// ---------------------------------------------------------------------------

/// DPoP key pair for Demonstrating Proof-of-Possession (RFC 9449).
///
/// Used with enterprise SSO OAuth flows to bind access tokens to a
/// client-generated P-256 ECDSA key pair.
#[derive(Clone)]
pub struct DpopKeyPair {
    signing_key: p256::ecdsa::SigningKey,
    /// JWK (JSON Web Key) representation of the public key.
    pub public_jwk: serde_json::Value,
}

impl DpopKeyPair {
    /// Generate a new P-256 DPoP key pair.
    pub fn generate() -> anyhow::Result<Self> {
        use p256::ecdsa::SigningKey;
        // Use the OsRng from the rand_core version that p256 depends on (0.6),
        // accessed through elliptic_curve's re-export, to avoid version mismatch.
        let signing_key = SigningKey::random(&mut p256::elliptic_curve::rand_core::OsRng);
        let verifying_key = p256::ecdsa::VerifyingKey::from(&signing_key);

        // Build JWK representation of the public key.
        let point = verifying_key.to_encoded_point(false);
        let x = URL_SAFE_NO_PAD.encode(point.x().ok_or_else(|| anyhow::anyhow!("missing x coordinate"))?);
        let y = URL_SAFE_NO_PAD.encode(point.y().ok_or_else(|| anyhow::anyhow!("missing y coordinate"))?);

        let public_jwk = serde_json::json!({
            "kty": "EC",
            "crv": "P-256",
            "x": x,
            "y": y
        });

        Ok(Self { signing_key, public_jwk })
    }

    /// Generate a DPoP proof JWT for a given HTTP method and URI.
    ///
    /// The returned JWT string can be sent as the value of the `DPoP` HTTP header.
    pub fn create_proof(&self, http_method: &str, http_uri: &str) -> anyhow::Result<String> {
        use p256::ecdsa::signature::Signer;

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .context("system clock before UNIX epoch")?
            .as_secs();

        let header = serde_json::json!({
            "alg": "ES256",
            "typ": "dpop+jwt",
            "jwk": self.public_jwk
        });

        let payload = serde_json::json!({
            "jti": uuid::Uuid::new_v4().to_string(),
            "htm": http_method.to_uppercase(),
            "htu": http_uri,
            "iat": now,
            "exp": now + 120
        });

        // Base64url-encode header and payload.
        let header_b64 = URL_SAFE_NO_PAD.encode(serde_json::to_string(&header)?);
        let payload_b64 = URL_SAFE_NO_PAD.encode(serde_json::to_string(&payload)?);

        let signing_input = format!("{}.{}", header_b64, payload_b64);

        // Sign with P-256 ECDSA.
        let signature: p256::ecdsa::Signature = self.signing_key.sign(signing_input.as_bytes());
        let sig_b64 = URL_SAFE_NO_PAD.encode(signature.to_bytes().as_slice());

        Ok(format!("{}.{}", signing_input, sig_b64))
    }

    /// Serialize the signing key as SEC1 PEM for persistent storage.
    pub fn to_pem(&self) -> anyhow::Result<String> {
        use p256::pkcs8::EncodePrivateKey;
        self.signing_key
            .to_pkcs8_pem(p256::pkcs8::LineEnding::LF)
            .map(|p| p.to_string())
            .map_err(|e| anyhow::anyhow!("failed to encode DPoP key as PEM: {e}"))
    }

    /// Deserialize a signing key from SEC1 PEM.
    pub fn from_pem(pem: &str) -> anyhow::Result<Self> {
        use p256::pkcs8::DecodePrivateKey;
        let signing_key = p256::ecdsa::SigningKey::from_pkcs8_pem(pem)
            .map_err(|e| anyhow::anyhow!("failed to decode DPoP PEM key: {e}"))?;
        let verifying_key = p256::ecdsa::VerifyingKey::from(&signing_key);
        let point = verifying_key.to_encoded_point(false);
        let x = URL_SAFE_NO_PAD.encode(point.x().ok_or_else(|| anyhow::anyhow!("missing x coordinate"))?);
        let y = URL_SAFE_NO_PAD.encode(point.y().ok_or_else(|| anyhow::anyhow!("missing y coordinate"))?);
        let public_jwk = serde_json::json!({
            "kty": "EC",
            "crv": "P-256",
            "x": x,
            "y": y
        });
        Ok(Self { signing_key, public_jwk })
    }
}

impl std::fmt::Debug for DpopKeyPair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DpopKeyPair")
            .field("public_jwk", &self.public_jwk)
            .finish_non_exhaustive()
    }
}

/// Authentication state that can carry an optional DPoP key pair for
/// enterprise SSO flows.
#[derive(Debug, Clone)]
pub struct AuthState {
    /// The active resolved credential.
    pub credential: AuthCredential,
    /// Optional DPoP key pair bound to this session.
    pub dpop_key: Option<DpopKeyPair>,
}

impl AuthState {
    /// Create an `AuthState` from a resolved credential, without DPoP.
    pub fn new(credential: AuthCredential) -> Self {
        Self { credential, dpop_key: None }
    }

    /// Attach a DPoP key pair to this auth state.
    pub fn with_dpop(mut self, key: DpopKeyPair) -> Self {
        self.dpop_key = Some(key);
        self
    }

    /// Generate a DPoP proof for the next outbound request, if a DPoP key is
    /// configured.
    pub fn dpop_proof(&self, http_method: &str, http_uri: &str) -> anyhow::Result<Option<String>> {
        match &self.dpop_key {
            Some(key) => key.create_proof(http_method, http_uri).map(Some),
            None => Ok(None),
        }
    }
}

// Inline minimal URL-encoding helper to avoid adding a full `url` crate.
mod urlencoding {
    #[allow(dead_code)]
    pub fn encode(input: &str) -> String {
        let mut out = String::with_capacity(input.len() * 3);
        for byte in input.bytes() {
            match byte {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    out.push(byte as char);
                }
                _ => {
                    out.push('%');
                    out.push_str(&format!("{byte:02X}"));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_value_api_key() {
        let cred = AuthCredential {
            method: AuthMethod::ApiKey,
            token: "sk-ant-test".into(),
            expires_at: None,
            refresh_token: None,
        };
        assert_eq!(cred.header_value(), "sk-ant-test");
    }

    #[test]
    fn header_value_oauth() {
        let cred = AuthCredential {
            method: AuthMethod::OAuth,
            token: "oauth-token-123".into(),
            expires_at: None,
            refresh_token: None,
        };
        assert_eq!(cred.header_value(), "Bearer oauth-token-123");
    }

    #[test]
    fn not_expired_when_no_expiry() {
        let cred = AuthCredential {
            method: AuthMethod::ApiKey,
            token: "test".into(),
            expires_at: None,
            refresh_token: None,
        };
        assert!(!cred.is_expired(60));
    }

    #[test]
    fn pkce_pair_verifier_length() {
        let pair = generate_pkce_pair();
        assert!(pair.verifier.len() >= 43 && pair.verifier.len() <= 128);
    }

    #[test]
    fn pkce_pair_challenge_is_base64url() {
        let pair = generate_pkce_pair();
        // Verify the challenge decodes as valid base64url.
        assert!(URL_SAFE_NO_PAD.decode(&pair.challenge).is_ok());
    }

    #[test]
    fn pkce_pair_challenge_matches_verifier() {
        let pair = generate_pkce_pair();
        let digest = Sha256::digest(pair.verifier.as_bytes());
        let expected = URL_SAFE_NO_PAD.encode(digest);
        assert_eq!(pair.challenge, expected);
    }

    #[test]
    fn extract_query_param_works() {
        let path = "/callback?code=abc123&state=xyz";
        assert_eq!(extract_query_param(path, "code"), Some("abc123".into()));
        assert_eq!(extract_query_param(path, "state"), Some("xyz".into()));
        assert_eq!(extract_query_param(path, "missing"), None);
    }

    #[test]
    fn urlencoding_basic() {
        assert_eq!(urlencoding::encode("hello world"), "hello%20world");
        assert_eq!(urlencoding::encode("a-b_c.d~e"), "a-b_c.d~e");
    }
}
