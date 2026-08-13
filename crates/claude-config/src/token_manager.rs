//! Thread-safe OAuth token lifecycle manager.
//!
//! Handles proactive token refresh (before expiry) and reactive refresh (on 401).
//! Coordinates with the macOS Keychain so multiple processes don't race.

use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{debug, info};

use crate::auth::{
    AuthCredential, AuthMethod, OAuthConfig,
};

/// Grace period in seconds — refresh proactively if token expires within this window.
const PROACTIVE_GRACE_SECS: i64 = 300; // 5 minutes

/// Inner mutable state protected by RwLock.
struct Inner {
    /// Current access token.
    access_token: String,
    /// Auth method (OAuth, SessionToken, etc.).
    method: AuthMethod,
    /// When the token expires (if known).
    expires_at: Option<chrono::DateTime<chrono::Utc>>,
    /// Refresh token for the `refresh_token` grant.
    refresh_token: Option<String>,
}

/// Thread-safe manager for OAuth token lifecycle.
///
/// Shared via `Arc<TokenManager>` across the API client, retry wrapper,
/// and agent loop. Handles:
/// - Proactive refresh before expiry (5-minute grace window)
/// - Reactive refresh on HTTP 401
/// - Keychain re-read (another process may have refreshed)
pub struct TokenManager {
    inner: RwLock<Inner>,
    /// OAuth config for the refresh endpoint.
    oauth_config: OAuthConfig,
    /// Mutex to serialize refresh attempts (prevent thundering herd).
    refresh_lock: tokio::sync::Mutex<()>,
}

impl TokenManager {
    /// Create a new TokenManager from an initial credential.
    pub fn new(cred: AuthCredential, oauth_config: OAuthConfig) -> Arc<Self> {
        Arc::new(Self {
            inner: RwLock::new(Inner {
                access_token: cred.token,
                method: cred.method,
                expires_at: cred.expires_at,
                refresh_token: cred.refresh_token,
            }),
            oauth_config,
            refresh_lock: tokio::sync::Mutex::new(()),
        })
    }

    /// Returns whether this manager handles a refreshable token type.
    pub async fn is_refreshable(&self) -> bool {
        let inner = self.inner.read().await;
        matches!(inner.method, AuthMethod::OAuth) && inner.refresh_token.is_some()
    }

    /// Get a valid access token, proactively refreshing if near expiry.
    ///
    /// This is the hot path — called before every API request.
    pub async fn get_valid_token(&self) -> anyhow::Result<String> {
        // Fast path: token is still valid.
        {
            let inner = self.inner.read().await;
            if !is_expired(&inner.expires_at, PROACTIVE_GRACE_SECS) {
                return Ok(inner.access_token.clone());
            }
            // Token is expired or near-expiry — fall through to refresh.
        }

        // Slow path: refresh needed.
        self.do_refresh("proactive").await
    }

    /// Handle a 401 authentication error by refreshing the token.
    ///
    /// Called by the retry wrapper when the API returns 401.
    /// Returns the new access token on success.
    pub async fn handle_401(&self) -> anyhow::Result<String> {
        self.do_refresh("reactive (401)").await
    }

    /// Core refresh logic — serialized via refresh_lock to prevent races.
    async fn do_refresh(&self, reason: &str) -> anyhow::Result<String> {
        // Acquire the refresh lock — only one refresh at a time.
        let _guard = self.refresh_lock.lock().await;

        // Double-check: another task may have refreshed while we waited.
        {
            let inner = self.inner.read().await;
            if !is_expired(&inner.expires_at, PROACTIVE_GRACE_SECS) {
                debug!("token already refreshed by another task");
                return Ok(inner.access_token.clone());
            }
        }

        // Strategy 1: Re-read keychain — another process may have refreshed.
        if let Some(new_token) = self.try_keychain_recovery().await? {
            return Ok(new_token);
        }

        // Strategy 2: Use refresh_token grant.
        let refresh_tok = {
            let inner = self.inner.read().await;
            inner.refresh_token.clone()
        };

        match refresh_tok {
            Some(ref tok) => {
                info!("refreshing OAuth token ({reason})");
                let new_cred = crate::auth::refresh_token(tok, &self.oauth_config).await?;

                let new_token = new_cred.token.clone();
                let mut inner = self.inner.write().await;
                inner.access_token = new_cred.token;
                inner.expires_at = new_cred.expires_at;
                // Update refresh_token if the server returned a new one.
                if new_cred.refresh_token.is_some() {
                    inner.refresh_token = new_cred.refresh_token;
                }
                info!("OAuth token refreshed successfully");
                Ok(new_token)
            }
            None => {
                anyhow::bail!(
                    "OAuth token expired and no refresh token available. Run `clauderust login` to re-authenticate."
                );
            }
        }
    }

    /// Try to recover a valid token from the macOS Keychain.
    ///
    /// Another process (e.g., JS Claude Code) may have already refreshed
    /// the token and stored it in the keychain.
    async fn try_keychain_recovery(&self) -> anyhow::Result<Option<String>> {
        // Read keychain in a blocking task since it shells out to `security`.
        let result = tokio::task::spawn_blocking(|| {
            crate::auth::read_keychain_credentials_public()
        })
        .await
        .map_err(|e| anyhow::anyhow!("keychain read task panicked: {e}"))??;

        if let Some(cred) = result {
            // Check if the keychain token is actually newer/valid.
            if !cred.is_expired(PROACTIVE_GRACE_SECS) && cred.token != self.inner.read().await.access_token {
                debug!("recovered valid token from keychain (refreshed by another process)");
                let new_token = cred.token.clone();
                let mut inner = self.inner.write().await;
                inner.access_token = cred.token;
                inner.expires_at = cred.expires_at;
                if cred.refresh_token.is_some() {
                    inner.refresh_token = cred.refresh_token;
                }
                return Ok(Some(new_token));
            }
        }

        Ok(None)
    }
}

/// Check if an optional expiry time has passed (with grace period).
fn is_expired(expires_at: &Option<chrono::DateTime<chrono::Utc>>, grace_secs: i64) -> bool {
    match expires_at {
        Some(exp) => {
            let now = chrono::Utc::now();
            let grace = chrono::Duration::seconds(grace_secs);
            now + grace >= *exp
        }
        // No expiry info — assume it could be expired (be conservative for OAuth).
        None => false,
    }
}
