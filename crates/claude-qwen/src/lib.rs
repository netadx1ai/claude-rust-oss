//! Qwen OAuth 2.0 Device Flow implementation.
//!
//! Implements RFC 8628 (OAuth 2.0 Device Authorization Grant) with PKCE (RFC 7636).
//! Reference: JS qwen-code/packages/core/src/qwen/qwenOAuth2.ts

pub mod dashscope;

use anyhow::{Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::{DateTime, Utc};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{debug, info, warn};

/// Qwen OAuth endpoints
const QWEN_OAUTH_BASE_URL: &str = "https://chat.qwen.ai";
const QWEN_OAUTH_DEVICE_CODE_ENDPOINT: &str = "/api/v1/oauth2/device/code";
const QWEN_OAUTH_TOKEN_ENDPOINT: &str = "/api/v1/oauth2/token";

/// OAuth client configuration
const QWEN_OAUTH_CLIENT_ID: &str = "f0304373b74a44d2b584a3fb70ca9e56";
const QWEN_OAUTH_SCOPE: &str = "openid profile email model.completion";
const QWEN_OAUTH_GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// File system configuration
const QWEN_DIR: &str = ".qwen";
const QWEN_CREDENTIAL_FILENAME: &str = "oauth_creds.json";

/// Qwen OAuth credentials
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QwenCredentials {
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub id_token: Option<String>,
    pub expiry_date: Option<i64>,
    pub token_type: Option<String>,
    pub resource_url: Option<String>,
}

impl QwenCredentials {
    /// Check if credentials are expired
    pub fn is_expired(&self) -> bool {
        self.expiry_date
            .map(|exp| Utc::now().timestamp_millis() >= exp)
            .unwrap_or(true)
    }

    /// Check if credentials are valid
    pub fn is_valid(&self) -> bool {
        self.access_token.is_some() && !self.is_expired()
    }
}

/// Device authorization response
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceAuthorizationResponse {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: String,
    pub expires_in: i64,
    pub interval: Option<i64>,
}

/// Device token response
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DeviceTokenResponse {
    Success {
        access_token: String,
        refresh_token: Option<String>,
        token_type: String,
        expires_in: i64,
        scope: Option<String>,
        resource_url: Option<String>,
    },
    Pending {
        error: String,
        error_description: Option<String>,
    },
    Error {
        error: String,
        error_description: Option<String>,
    },
}

impl DeviceTokenResponse {
    pub fn is_pending(&self) -> bool {
        matches!(self, DeviceTokenResponse::Pending { .. })
    }

    pub fn is_error(&self) -> bool {
        matches!(self, DeviceTokenResponse::Error { .. })
    }

    pub fn is_success(&self) -> bool {
        matches!(self, DeviceTokenResponse::Success { .. })
    }
}

/// PKCE (Proof Key for Code Exchange) utilities
pub struct PkceUtils;

impl PkceUtils {
    /// Generate a random code verifier for PKCE (43-128 chars)
    pub fn generate_code_verifier() -> String {
        let mut bytes = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut bytes);
        URL_SAFE_NO_PAD.encode(&bytes)
    }

    /// Generate code challenge from verifier using SHA-256
    pub fn generate_code_challenge(code_verifier: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(code_verifier.as_bytes());
        let result = hasher.finalize();
        URL_SAFE_NO_PAD.encode(&result)
    }

    /// Generate PKCE pair (verifier, challenge)
    pub fn generate_pkce_pair() -> (String, String) {
        let verifier = Self::generate_code_verifier();
        let challenge = Self::generate_code_challenge(&verifier);
        (verifier, challenge)
    }
}

/// Qwen OAuth 2.0 client
pub struct QwenOAuth2Client {
    credentials: Arc<RwLock<Option<QwenCredentials>>>,
    http_client: reqwest::Client,
}

impl QwenOAuth2Client {
    pub fn new() -> Self {
        Self {
            credentials: Arc::new(RwLock::new(None)),
            http_client: reqwest::Client::new(),
        }
    }

    /// Get credential file path
    fn get_credential_path() -> PathBuf {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home).join(QWEN_DIR).join(QWEN_CREDENTIAL_FILENAME)
    }

    /// Load cached credentials from disk
    pub async fn load_cached_credentials() -> Result<Option<QwenCredentials>> {
        let path = Self::get_credential_path();
        if !path.exists() {
            return Ok(None);
        }

        let content = tokio::fs::read_to_string(&path)
            .await
            .context("Failed to read credential file")?;

        let creds: QwenCredentials = serde_json::from_str(&content)
            .context("Failed to parse credential JSON")?;

        Ok(Some(creds))
    }

    /// Save credentials to disk
    pub async fn save_credentials(credentials: &QwenCredentials) -> Result<()> {
        let path = Self::get_credential_path();
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .context("Failed to create credential directory")?;
        }

        let content = serde_json::to_string_pretty(credentials)
            .context("Failed to serialize credentials")?;

        tokio::fs::write(&path, content)
            .await
            .context("Failed to write credential file")?;

        Ok(())
    }

    /// Clear cached credentials
    pub async fn clear_credentials() -> Result<()> {
        let path = Self::get_credential_path();
        if path.exists() {
            tokio::fs::remove_file(&path)
                .await
                .context("Failed to remove credential file")?;
        }
        Ok(())
    }

    /// Set credentials in memory
    pub async fn set_credentials(&self, credentials: QwenCredentials) {
        *self.credentials.write().await = Some(credentials);
    }

    /// Get current credentials
    pub async fn get_credentials(&self) -> Option<QwenCredentials> {
        self.credentials.read().await.clone()
    }

    /// Request device authorization code
    pub async fn request_device_code(
        &self,
        code_challenge: &str,
    ) -> Result<DeviceAuthorizationResponse> {
        let url = format!("{}{}", QWEN_OAUTH_BASE_URL, QWEN_OAUTH_DEVICE_CODE_ENDPOINT);

        let params = [
            ("client_id", QWEN_OAUTH_CLIENT_ID),
            ("scope", QWEN_OAUTH_SCOPE),
            ("code_challenge", code_challenge),
            ("code_challenge_method", "S256"),
        ];

        let response = self
            .http_client
            .post(&url)
            .form(&params)
            .send()
            .await
            .context("Failed to request device code")?;

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            anyhow::bail!("Device code request failed: {} - {}", status, text);
        }

        let device_auth: DeviceAuthorizationResponse = response
            .json()
            .await
            .context("Failed to parse device authorization response")?;

        Ok(device_auth)
    }

    /// Poll for access token
    pub async fn poll_token(
        &self,
        device_code: &str,
        code_verifier: &str,
    ) -> Result<DeviceTokenResponse> {
        let url = format!("{}{}", QWEN_OAUTH_BASE_URL, QWEN_OAUTH_TOKEN_ENDPOINT);

        let params = [
            ("grant_type", QWEN_OAUTH_GRANT_TYPE),
            ("client_id", QWEN_OAUTH_CLIENT_ID),
            ("device_code", device_code),
            ("code_verifier", code_verifier),
        ];

        let response = self
            .http_client
            .post(&url)
            .form(&params)
            .send()
            .await
            .context("Failed to poll for token")?;

        let text = response.text().await.context("Failed to read response")?;
        debug!("Token response: {}", text);

        // Try to parse as success response first
        if let Ok(success) = serde_json::from_str::<DeviceTokenResponse>(&text) {
            return Ok(success);
        }

        // Try to parse as error response
        #[derive(Deserialize)]
        struct ErrorResponse {
            error: String,
            error_description: Option<String>,
        }

        if let Ok(error) = serde_json::from_str::<ErrorResponse>(&text) {
            if error.error == "authorization_pending" || error.error == "slow_down" {
                return Ok(DeviceTokenResponse::Pending {
                    error: error.error,
                    error_description: error.error_description,
                });
            }
            return Ok(DeviceTokenResponse::Error {
                error: error.error,
                error_description: error.error_description,
            });
        }

        anyhow::bail!("Failed to parse token response: {}", text);
    }

    /// Refresh access token
    pub async fn refresh_token(&self, refresh_token: &str) -> Result<QwenCredentials> {
        let url = format!("{}{}", QWEN_OAUTH_BASE_URL, QWEN_OAUTH_TOKEN_ENDPOINT);

        let params = [
            ("grant_type", "refresh_token"),
            ("client_id", QWEN_OAUTH_CLIENT_ID),
            ("refresh_token", refresh_token),
        ];

        let response = self
            .http_client
            .post(&url)
            .form(&params)
            .send()
            .await
            .context("Failed to refresh token")?;

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            anyhow::bail!("Token refresh failed: {} - {}", status, text);
        }

        #[derive(Deserialize)]
        struct RefreshResponse {
            access_token: String,
            refresh_token: Option<String>,
            token_type: String,
            expires_in: i64,
            resource_url: Option<String>,
        }

        let refresh: RefreshResponse = response
            .json()
            .await
            .context("Failed to parse refresh response")?;

        let credentials = QwenCredentials {
            access_token: Some(refresh.access_token),
            refresh_token: refresh.refresh_token,
            id_token: None,
            expiry_date: Some(
                Utc::now().timestamp_millis() + refresh.expires_in * 1000,
            ),
            token_type: Some(refresh.token_type),
            resource_url: refresh.resource_url,
        };

        Ok(credentials)
    }

    /// Get valid access token (refresh if needed)
    pub async fn get_valid_token(&self) -> Result<String> {
        // Check in-memory cache first
        if let Some(creds) = self.get_credentials().await {
            if creds.is_valid() {
                return Ok(creds.access_token.unwrap());
            }

            // Try to refresh if we have a refresh token
            if let Some(refresh_token) = creds.refresh_token {
                match self.refresh_token(&refresh_token).await {
                    Ok(new_creds) => {
                        self.set_credentials(new_creds.clone()).await;
                        Self::save_credentials(&new_creds).await?;
                        return Ok(new_creds.access_token.unwrap());
                    }
                    Err(e) => {
                        warn!("Token refresh failed: {}", e);
                    }
                }
            }
        }

        // Try to load from disk
        if let Some(creds) = Self::load_cached_credentials().await? {
            if creds.is_valid() {
                self.set_credentials(creds.clone()).await;
                return Ok(creds.access_token.unwrap());
            }

            // Try to refresh
            if let Some(refresh_token) = creds.refresh_token {
                match self.refresh_token(&refresh_token).await {
                    Ok(new_creds) => {
                        self.set_credentials(new_creds.clone()).await;
                        Self::save_credentials(&new_creds).await?;
                        return Ok(new_creds.access_token.unwrap());
                    }
                    Err(e) => {
                        warn!("Token refresh failed: {}", e);
                    }
                }
            }
        }

        anyhow::bail!("No valid access token available")
    }

    /// Get resource URL for API endpoint
    pub async fn get_resource_url(&self) -> Result<String> {
        if let Some(creds) = self.get_credentials().await {
            if let Some(url) = creds.resource_url {
                return Ok(url);
            }
        }

        if let Some(creds) = Self::load_cached_credentials().await? {
            if let Some(url) = creds.resource_url {
                return Ok(url);
            }
        }

        anyhow::bail!("No resource URL available")
    }
}

impl Default for QwenOAuth2Client {
    fn default() -> Self {
        Self::new()
    }
}

/// Authentication result
#[derive(Debug, Clone)]
pub enum AuthResult {
    Success,
    Timeout { message: String },
    Cancelled { message: String },
    Error { message: String },
    RateLimit { message: String },
}

/// Run device authorization flow
pub async fn run_device_flow(
    client: &QwenOAuth2Client,
    suppress_browser: bool,
) -> Result<AuthResult> {
    use tokio::time::{Duration, sleep};

    // Generate PKCE pair
    let (code_verifier, code_challenge) = PkceUtils::generate_pkce_pair();

    // Request device code
    info!("Requesting device authorization code...");
    let device_auth = client.request_device_code(&code_challenge).await?;

    info!(
        "User code: {} - Visit: {}",
        device_auth.user_code, device_auth.verification_uri_complete
    );

    // Show authorization URL to user
    println!("\n╔══════════════════════════════════════════════════════════╗");
    println!("║       Qwen OAuth Device Authorization                    ║");
    println!("╠══════════════════════════════════════════════════════════╣");
    println!("║ Please visit the following URL in your browser:          ║");
    println!("║                                                          ║");
    println!("║ {}  ║", pad_url(&device_auth.verification_uri_complete, 56));
    println!("║                                                          ║");
    println!("║ User Code: {}                                           ║", device_auth.user_code);
    println!("║                                                          ║");
    println!("║ Waiting for authorization...                             ║");
    println!("╚══════════════════════════════════════════════════════════╝\n");

    // Open browser if not suppressed
    if !suppress_browser {
        if let Err(e) = open::that(&device_auth.verification_uri_complete) {
            warn!("Failed to open browser: {}", e);
        }
    }

    // Poll for token
    let poll_interval = Duration::from_secs(device_auth.interval.unwrap_or(5) as u64);
    let max_duration = Duration::from_secs(device_auth.expires_in as u64);
    let start = std::time::Instant::now();

    loop {
        if start.elapsed() > max_duration {
            return Ok(AuthResult::Timeout {
                message: "Authorization timed out".to_string(),
            });
        }

        sleep(poll_interval).await;

        let response = client.poll_token(&device_auth.device_code, &code_verifier).await?;

        match response {
            DeviceTokenResponse::Success {
                access_token,
                refresh_token,
                token_type,
                expires_in,
                resource_url,
                ..
            } => {
                let credentials = QwenCredentials {
                    access_token: Some(access_token),
                    refresh_token,
                    id_token: None,
                    expiry_date: Some(Utc::now().timestamp_millis() + expires_in * 1000),
                    token_type: Some(token_type),
                    resource_url,
                };

                client.set_credentials(credentials.clone()).await;
                QwenOAuth2Client::save_credentials(&credentials).await?;

                info!("Authentication successful!");
                return Ok(AuthResult::Success);
            }
            DeviceTokenResponse::Pending { error, .. } => {
                if error == "slow_down" {
                    // Increase poll interval
                    sleep(Duration::from_secs(5)).await;
                }
                debug!("Authorization pending...");
            }
            DeviceTokenResponse::Error {
                error,
                error_description,
            } => {
                return Ok(AuthResult::Error {
                    message: format!("{}: {:?}", error, error_description),
                });
            }
        }
    }
}

/// Helper to pad URL for display
fn pad_url(url: &str, max_len: usize) -> String {
    if url.len() > max_len {
        format!("{:.width$}...", url, width = max_len - 3)
    } else {
        format!("{:width$}", url, width = max_len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pkce_generation() {
        let (verifier, challenge) = PkceUtils::generate_pkce_pair();
        assert!(verifier.len() >= 43);
        assert!(verifier.len() <= 128);
        assert!(!challenge.is_empty());
    }

    #[test]
    fn test_code_challenge_deterministic() {
        let verifier = "test_verifier_12345678901234567890123";
        let challenge1 = PkceUtils::generate_code_challenge(verifier);
        let challenge2 = PkceUtils::generate_code_challenge(verifier);
        assert_eq!(challenge1, challenge2);
    }

    #[tokio::test]
    async fn test_credentials_serialization() {
        let creds = QwenCredentials {
            access_token: Some("test_token".to_string()),
            refresh_token: Some("test_refresh".to_string()),
            id_token: None,
            expiry_date: Some(Utc::now().timestamp_millis() + 3600000),
            token_type: Some("Bearer".to_string()),
            resource_url: Some("https://api.qwen.ai".to_string()),
        };

        let json = serde_json::to_string(&creds).unwrap();
        let parsed: QwenCredentials = serde_json::from_str(&json).unwrap();

        assert_eq!(creds.access_token, parsed.access_token);
        assert_eq!(creds.refresh_token, parsed.refresh_token);
    }

    #[tokio::test]
    async fn test_credentials_expired() {
        let creds = QwenCredentials {
            access_token: Some("test_token".to_string()),
            refresh_token: None,
            id_token: None,
            expiry_date: Some(0), // Expired
            token_type: Some("Bearer".to_string()),
            resource_url: None,
        };

        assert!(creds.is_expired());
        assert!(!creds.is_valid());
    }
}
