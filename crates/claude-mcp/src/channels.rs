//! MCP Channels: server-to-client push notifications.
//!
//! Allows MCP servers to push inbound notifications to Claude Code sessions
//! without polling. An experimental MCP capability under `claude/channel`.
//!
//! JS parity: v2.1.81 modules/27-channels.js

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

/// MCP notification method for channel messages.
pub const CHANNEL_NOTIFICATION: &str = "notifications/claude/channel";
/// MCP notification method for channel permission requests (client -> server).
pub const CHANNEL_PERMISSION_REQUEST: &str = "notifications/claude/channel/permission_request";
/// MCP notification method for channel permission responses (server -> client).
pub const CHANNEL_PERMISSION: &str = "notifications/claude/channel/permission";

/// MCP experimental capability key.
pub const CHANNEL_CAPABILITY: &str = "claude/channel";
/// MCP experimental capability key for permission flow.
pub const CHANNEL_PERMISSION_CAPABILITY: &str = "claude/channel/permission";

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// A channel message pushed from an MCP server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelMessage {
    /// The message content.
    pub content: String,
    /// Optional key-value metadata.
    #[serde(default)]
    pub meta: std::collections::HashMap<String, String>,
}

/// A permission request sent to an MCP server via channel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelPermissionRequest {
    /// Unique request ID (FNV-1a hash, 5 chars).
    pub request_id: String,
    /// The tool requesting permission.
    pub tool_name: String,
    /// Human-readable description of what the tool wants.
    pub description: String,
    /// Serialized + truncated input preview (max 200 chars).
    pub input_preview: String,
}

/// A permission response from an MCP server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelPermissionResponse {
    /// Matches the original request ID.
    pub request_id: String,
    /// Server's decision.
    pub behavior: PermissionBehavior,
}

/// Permission decision from a channel server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PermissionBehavior {
    Allow,
    Deny,
}

/// Registration state for a channel server.
#[derive(Debug, Clone)]
pub struct ChannelRegistration {
    /// MCP server name.
    pub server_name: String,
    /// Whether the server supports the permission flow.
    pub supports_permissions: bool,
    /// Whether this server was loaded via --dangerously-load-development-channels.
    pub is_development: bool,
}

// ---------------------------------------------------------------------------
// Gating
// ---------------------------------------------------------------------------

/// Five-layer gating check for channel eligibility.
///
/// All layers must pass for a server to register as a channel source.
#[derive(Debug)]
pub struct ChannelGating {
    /// Feature flag: tengu_harbor.
    pub feature_flag_enabled: bool,
    /// Auth check: user is authenticated.
    pub user_authenticated: bool,
    /// Org policy: channelsEnabled = true.
    pub org_channels_enabled: bool,
    /// CLI flag: --channels lists this server.
    pub cli_channels: Vec<String>,
    /// CLI flag: --dangerously-load-development-channels lists this server.
    pub dev_channels: Vec<String>,
    /// Harbor ledger: approved server names.
    pub approved_servers: Vec<String>,
}

impl ChannelGating {
    /// Check if a server passes all 5 gating layers.
    pub fn is_eligible(&self, server_name: &str) -> bool {
        // Layer 1: Feature flag.
        if !self.feature_flag_enabled {
            return false;
        }
        // Layer 2: Auth.
        if !self.user_authenticated {
            return false;
        }
        // Layer 3: Org policy.
        if !self.org_channels_enabled {
            return false;
        }
        // Layer 4: CLI flag.
        let in_cli = self.cli_channels.iter().any(|s| s == server_name);
        let in_dev = self.dev_channels.iter().any(|s| s == server_name);
        if !in_cli && !in_dev {
            return false;
        }
        // Layer 5: Harbor ledger (dev channels bypass this).
        if !in_dev && !self.approved_servers.iter().any(|s| s == server_name) {
            return false;
        }
        true
    }

    /// Check if a server is a development channel (bypasses ledger).
    pub fn is_development(&self, server_name: &str) -> bool {
        self.dev_channels.iter().any(|s| s == server_name)
    }
}

// ---------------------------------------------------------------------------
// XML wrapping
// ---------------------------------------------------------------------------

/// Wrap channel content in XML tags for injection into the input queue.
///
/// Format: `<channel source="server-name">content</channel>`
pub fn wrap_channel_message(server_name: &str, content: &str) -> String {
    format!(
        "<channel source=\"{}\">{}</channel>",
        xml_escape(server_name),
        content
    )
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

// ---------------------------------------------------------------------------
// Notification handler
// ---------------------------------------------------------------------------

/// Check if a notification method is a channel-related notification.
pub fn is_channel_notification(method: &str) -> bool {
    method.starts_with("notifications/claude/channel")
}

/// Check if a server's capabilities include channel support.
pub fn has_channel_capability(capabilities: &serde_json::Value) -> bool {
    capabilities
        .get("experimental")
        .and_then(|e| e.get(CHANNEL_CAPABILITY))
        .is_some()
}

/// Check if a server's capabilities include channel permission support.
pub fn has_channel_permission_capability(capabilities: &serde_json::Value) -> bool {
    capabilities
        .get("experimental")
        .and_then(|e| e.get(CHANNEL_PERMISSION_CAPABILITY))
        .is_some()
}

// ---------------------------------------------------------------------------
// FNV-1a hash for request IDs
// ---------------------------------------------------------------------------

/// Generate a 5-character FNV-1a hash for permission request IDs.
pub fn fnv1a_request_id(input: &str) -> String {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in input.as_bytes() {
        hash ^= *byte as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    format!("{:05x}", hash & 0xFFFFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gating_all_layers() {
        let gating = ChannelGating {
            feature_flag_enabled: true,
            user_authenticated: true,
            org_channels_enabled: true,
            cli_channels: vec!["my-server".to_string()],
            dev_channels: vec![],
            approved_servers: vec!["my-server".to_string()],
        };
        assert!(gating.is_eligible("my-server"));
        assert!(!gating.is_eligible("other-server"));
    }

    #[test]
    fn gating_dev_bypasses_ledger() {
        let gating = ChannelGating {
            feature_flag_enabled: true,
            user_authenticated: true,
            org_channels_enabled: true,
            cli_channels: vec![],
            dev_channels: vec!["dev-server".to_string()],
            approved_servers: vec![], // Not in ledger.
        };
        assert!(gating.is_eligible("dev-server"));
    }

    #[test]
    fn gating_fails_without_feature_flag() {
        let gating = ChannelGating {
            feature_flag_enabled: false,
            user_authenticated: true,
            org_channels_enabled: true,
            cli_channels: vec!["my-server".to_string()],
            dev_channels: vec![],
            approved_servers: vec!["my-server".to_string()],
        };
        assert!(!gating.is_eligible("my-server"));
    }

    #[test]
    fn wrap_channel_message_xml() {
        let msg = wrap_channel_message("test-server", "hello world");
        assert_eq!(msg, "<channel source=\"test-server\">hello world</channel>");
    }

    #[test]
    fn wrap_channel_message_escapes() {
        let msg = wrap_channel_message("s&s", "content");
        assert_eq!(msg, "<channel source=\"s&amp;s\">content</channel>");
    }

    #[test]
    fn fnv1a_deterministic() {
        let id1 = fnv1a_request_id("test-input");
        let id2 = fnv1a_request_id("test-input");
        assert_eq!(id1, id2);
        assert_eq!(id1.len(), 5);
    }
}
