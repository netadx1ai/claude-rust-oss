//! Authentication credential resolution.
//!
//! Claude Code (Rust) supports multiple authentication methods:
//! - API key via `CC_API_KEY` (preferred) or `ANTHROPIC_API_KEY` (fallback)
//! - OAuth token via macOS Keychain (`security` CLI)
//! - Session token via `CLAUDE_CODE_SESSION_ACCESS_TOKEN` env var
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
}

impl AuthCredential {
    /// Returns the value to use in the `x-api-key` or `Authorization` header.
    pub fn header_value(&self) -> String {
        match self.method {
            AuthMethod::ApiKey => self.token.clone(),
            AuthMethod::OAuth | AuthMethod::SessionToken => format!("Bearer {}", self.token),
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
/// 1. `CC_API_KEY` env var (preferred) or `ANTHROPIC_API_KEY` (fallback)
/// 2. `CLAUDE_CODE_SESSION_ACCESS_TOKEN` env var
/// 3. macOS Keychain (via `security` CLI)
///
/// Returns an error if no valid credential is found.
pub fn resolve_auth() -> Result<AuthCredential> {
    // 1. API Key from CC_API_KEY.
    if let Some(key) = crate::env::EnvVars::api_key() {
        debug!("resolved auth via CC_API_KEY");
        return Ok(AuthCredential {
            method: AuthMethod::ApiKey,
            token: key,
            expires_at: None,
        });
    }

    // 2. Session token from CC_SESSION_TOKEN.
    if let Some(token) = crate::env::EnvVars::session_access_token() {
        debug!("resolved auth via CC_SESSION_TOKEN");
        return Ok(AuthCredential {
            method: AuthMethod::SessionToken,
            token,
            expires_at: None,
        });
    }

    // 3. macOS Keychain lookup.
    if let Some(cred) = try_keychain_oauth()? {
        debug!("resolved auth via macOS Keychain OAuth");
        return Ok(cred);
    }

    bail!(
        "no authentication credentials found. Set CC_API_KEY, \
         CC_SESSION_TOKEN, or authenticate via OAuth."
    )
}

/// Attempts to retrieve an OAuth token from macOS Keychain using the
/// `security` command-line tool.
///
/// Returns `Ok(None)` on non-macOS platforms or if no token is stored.
fn try_keychain_oauth() -> Result<Option<AuthCredential>> {
    if !cfg!(target_os = "macos") {
        return Ok(None);
    }

    let output = std::process::Command::new("security")
        .args(["find-generic-password", "-s", "claude-code", "-w"])
        .output()
        .context("failed to invoke `security` CLI")?;

    if !output.status.success() {
        // No keychain entry found — not an error, just absent.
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
    }))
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
    /// Inclusive port range used to bind the local callback server.
    pub redirect_port_range: (u16, u16),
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
/// 6. Store the access token in the macOS Keychain.
/// 7. Return the resulting [`AuthCredential`].
pub async fn oauth_browser_flow(config: &OAuthConfig) -> Result<AuthCredential> {
    let pkce = generate_pkce_pair();

    // 1. Bind a local callback server on a random port within the range.
    let listener = bind_callback_listener(config.redirect_port_range).await?;
    let local_addr = listener.local_addr()?;
    let redirect_uri = format!("http://127.0.0.1:{}/callback", local_addr.port());

    debug!(port = local_addr.port(), "callback server listening");

    // 2. Build the authorization URL and open the browser.
    let auth_url = format!(
        "{}?response_type=code&client_id={}&redirect_uri={}&code_challenge={}&code_challenge_method=S256&scope=openid%20profile%20email",
        config.auth_url,
        urlencoding::encode(&config.client_id),
        urlencoding::encode(&redirect_uri),
        urlencoding::encode(&pkce.challenge),
    );

    info!("opening browser for OAuth authorization");
    open::that(&auth_url).context("failed to open browser")?;

    // 3. Wait for the callback to arrive.
    let code = wait_for_callback(listener).await?;

    // 4. Exchange the authorization code for tokens.
    let credential = exchange_code(&code, &pkce.verifier, &redirect_uri, config).await?;

    // 5. Store the token in macOS Keychain.
    if let Err(e) = store_oauth_token(&credential.token) {
        debug!("failed to store token in keychain: {e}");
    }

    Ok(credential)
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
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;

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
    code_verifier: &str,
    redirect_uri: &str,
    config: &OAuthConfig,
) -> Result<AuthCredential> {
    let client = reqwest::Client::new();
    let resp = client
        .post(&config.token_url)
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", &config.client_id),
            ("code", code),
            ("redirect_uri", redirect_uri),
            ("code_verifier", code_verifier),
        ])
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
    })
}

// Inline minimal URL-encoding helper to avoid adding a full `url` crate.
mod urlencoding {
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
        };
        assert_eq!(cred.header_value(), "sk-ant-test");
    }

    #[test]
    fn header_value_oauth() {
        let cred = AuthCredential {
            method: AuthMethod::OAuth,
            token: "oauth-token-123".into(),
            expires_at: None,
        };
        assert_eq!(cred.header_value(), "Bearer oauth-token-123");
    }

    #[test]
    fn not_expired_when_no_expiry() {
        let cred = AuthCredential {
            method: AuthMethod::ApiKey,
            token: "test".into(),
            expires_at: None,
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
