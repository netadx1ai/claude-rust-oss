//! Relay server configuration.
//!
//! Loaded from `~/.claude/relay.toml` (if present) with env-var overrides.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use anyhow::Result;
use serde::Deserialize;

/// Configuration for the relay server.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct RelayConfig {
    /// Address to bind the relay server on. Default: `127.0.0.1:9000`.
    /// Overridden by `CC_RELAY_URL`.
    pub bind_addr: SocketAddr,

    /// Bearer token for authentication. If `None`, relay runs unauthenticated.
    /// Overridden by `CC_RELAY_AUTH_TOKEN`.
    pub auth_token: Option<String>,

    /// CORS allowed origins. Empty = no CORS headers.
    /// Overridden by `CC_RELAY_CORS_ORIGINS` (comma-separated).
    pub cors_origins: Vec<String>,

    /// Max requests per minute per IP. Default: 60.
    /// Overridden by `CC_RELAY_RATE_LIMIT`.
    pub rate_limit_rpm: u32,

    /// Max simultaneous viewers per session. Default: 10.
    /// Overridden by `CC_MAX_VIEWERS`.
    pub max_viewers: usize,

    /// Hard max session duration in hours. Default: 8.
    /// Overridden by `CC_SESSION_MAX_HOURS`.
    pub session_max_hours: u64,

    /// Idle timeout in minutes. Default: 30.
    /// Overridden by `CC_SESSION_IDLE_MINUTES`.
    pub session_idle_minutes: u64,

    /// Ring buffer size (events per session). Default: 500.
    /// Overridden by `CC_RELAY_BUFFER_SIZE`.
    pub buffer_size: usize,

    /// Enable session recording. Default: false.
    /// Overridden by `CC_RELAY_RECORD=1`.
    pub record: bool,

    /// Path to TLS certificate (PEM). If both `tls_cert` and `tls_key` are set, TLS is enabled.
    /// Overridden by `CC_RELAY_TLS_CERT`.
    pub tls_cert: Option<PathBuf>,

    /// Path to TLS private key (PEM).
    /// Overridden by `CC_RELAY_TLS_KEY`.
    pub tls_key: Option<PathBuf>,
}

impl Default for RelayConfig {
    fn default() -> Self {
        Self {
            bind_addr: "127.0.0.1:9000".parse().expect("valid default addr"),
            auth_token: None,
            cors_origins: Vec::new(),
            rate_limit_rpm: 60,
            max_viewers: 10,
            session_max_hours: 8,
            session_idle_minutes: 30,
            buffer_size: 500,
            record: false,
            tls_cert: None,
            tls_key: None,
        }
    }
}

impl RelayConfig {
    /// Load configuration from `~/.claude/relay.toml`, then apply env-var overrides.
    pub fn load() -> Result<Self> {
        let path = claude_config::dirs::claude_dir().join("relay.toml");
        Self::load_from_path_opt(Some(&path).filter(|p| p.exists()).map(|p| p.as_path()))
    }

    /// Load from a specific file path.
    pub fn load_from_file(path: &Path) -> Result<Self> {
        let contents = std::fs::read_to_string(path)
            .map_err(|e| anyhow::anyhow!("failed to read relay config {}: {e}", path.display()))?;
        let mut config: RelayConfig = toml::from_str(&contents)
            .map_err(|e| anyhow::anyhow!("invalid TOML in {}: {e}", path.display()))?;
        config.apply_env_overrides();
        Ok(config)
    }

    fn load_from_path_opt(path: Option<&Path>) -> Result<Self> {
        let mut config = if let Some(p) = path {
            let contents = std::fs::read_to_string(p)
                .map_err(|e| anyhow::anyhow!("failed to read relay config {}: {e}", p.display()))?;
            toml::from_str(&contents)
                .map_err(|e| anyhow::anyhow!("invalid TOML in {}: {e}", p.display()))?
        } else {
            RelayConfig::default()
        };
        config.apply_env_overrides();
        Ok(config)
    }

    /// Apply environment variable overrides (env always wins over file).
    fn apply_env_overrides(&mut self) {
        // CC_RELAY_URL → parse host:port from URL (strip http:// prefix)
        if let Ok(url) = std::env::var("CC_RELAY_URL") {
            let addr_str = url
                .trim_start_matches("http://")
                .trim_start_matches("https://")
                .trim_start_matches("ws://")
                .trim_start_matches("wss://");
            if let Ok(addr) = SocketAddr::from_str(addr_str) {
                self.bind_addr = addr;
            }
        }

        // CC_RELAY_AUTH_TOKEN → auth_token
        if let Ok(token) = std::env::var("CC_RELAY_AUTH_TOKEN") {
            if !token.is_empty() {
                self.auth_token = Some(token);
            }
        }

        // CC_RELAY_CORS_ORIGINS → comma-split → cors_origins
        if let Ok(origins) = std::env::var("CC_RELAY_CORS_ORIGINS") {
            self.cors_origins = origins
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }

        // CC_RELAY_RATE_LIMIT → rate_limit_rpm
        if let Ok(val) = std::env::var("CC_RELAY_RATE_LIMIT") {
            if let Ok(n) = val.parse::<u32>() {
                self.rate_limit_rpm = n;
            }
        }

        // CC_MAX_VIEWERS → max_viewers
        if let Ok(val) = std::env::var("CC_MAX_VIEWERS") {
            if let Ok(n) = val.parse::<usize>() {
                self.max_viewers = n;
            }
        }

        // CC_SESSION_MAX_HOURS → session_max_hours
        if let Ok(val) = std::env::var("CC_SESSION_MAX_HOURS") {
            if let Ok(n) = val.parse::<u64>() {
                self.session_max_hours = n;
            }
        }

        // CC_SESSION_IDLE_MINUTES → session_idle_minutes
        if let Ok(val) = std::env::var("CC_SESSION_IDLE_MINUTES") {
            if let Ok(n) = val.parse::<u64>() {
                self.session_idle_minutes = n;
            }
        }

        // CC_RELAY_BUFFER_SIZE → buffer_size
        if let Ok(val) = std::env::var("CC_RELAY_BUFFER_SIZE") {
            if let Ok(n) = val.parse::<usize>() {
                self.buffer_size = n;
            }
        }

        // CC_RELAY_RECORD → "1" → record=true
        if std::env::var("CC_RELAY_RECORD").as_deref() == Ok("1") {
            self.record = true;
        }

        // CC_RELAY_TLS_CERT → tls_cert
        if let Ok(val) = std::env::var("CC_RELAY_TLS_CERT") {
            self.tls_cert = Some(PathBuf::from(val));
        }

        // CC_RELAY_TLS_KEY → tls_key
        if let Ok(val) = std::env::var("CC_RELAY_TLS_KEY") {
            self.tls_key = Some(PathBuf::from(val));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_relay_config_defaults() {
        let config = RelayConfig::default();
        assert_eq!(config.bind_addr.to_string(), "127.0.0.1:9000");
        assert_eq!(config.rate_limit_rpm, 60);
        assert_eq!(config.max_viewers, 10);
        assert_eq!(config.session_max_hours, 8);
        assert_eq!(config.session_idle_minutes, 30);
        assert_eq!(config.buffer_size, 500);
        assert!(!config.record);
        assert!(config.auth_token.is_none());
    }

    #[test]
    fn test_relay_config_env_override() {
        // Set env vars for this test.
        // SAFETY: single-threaded test binary; no concurrent env access.
        unsafe {
            std::env::set_var("CC_RELAY_AUTH_TOKEN", "test-secret");
            std::env::set_var("CC_RELAY_RATE_LIMIT", "120");
            std::env::set_var("CC_MAX_VIEWERS", "5");
        }

        let mut config = RelayConfig::default();
        config.apply_env_overrides();

        assert_eq!(config.auth_token.as_deref(), Some("test-secret"));
        assert_eq!(config.rate_limit_rpm, 120);
        assert_eq!(config.max_viewers, 5);

        // Cleanup.
        unsafe {
            std::env::remove_var("CC_RELAY_AUTH_TOKEN");
            std::env::remove_var("CC_RELAY_RATE_LIMIT");
            std::env::remove_var("CC_MAX_VIEWERS");
        }
    }
}
