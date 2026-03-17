//! Prompt caching strategy.
//!
//! Assigns cache scopes to prompt blocks so that the API can cache
//! portions of the system prompt across requests.

use serde::{Deserialize, Serialize};

/// Cache scope for a prompt block.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum CacheScope {
    /// Cached globally across all sessions and users.
    Global,
    /// Cached per organization.
    Org,
    /// Not cached.
    None,
}

impl CacheScope {
    /// Convert to the API string, or None for no caching.
    pub fn as_api_str(&self) -> Option<&str> {
        match self {
            Self::Global => Some("ephemeral"),
            Self::Org => Some("ephemeral"),
            Self::None => None,
        }
    }
}

/// Cache control metadata attached to an API content block.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheControl {
    /// The cache type string for the API (e.g., "ephemeral").
    #[serde(rename = "type")]
    pub type_: String,
}

impl CacheControl {
    /// Create an ephemeral cache control.
    pub fn ephemeral() -> Self {
        Self {
            type_: "ephemeral".to_string(),
        }
    }
}

/// Get the cache control for a given scope.
///
/// Returns `None` if the scope does not require caching.
pub fn cache_control_for_scope(scope: &CacheScope) -> Option<CacheControl> {
    match scope {
        CacheScope::Global | CacheScope::Org => Some(CacheControl::ephemeral()),
        CacheScope::None => None,
    }
}

/// Determine the cache scope for a prompt block based on its content type.
///
/// - Identity, security, coding instructions: Global (same for all users)
/// - Org-specific settings: Org
/// - Dynamic content (tools, git status, etc.): None
pub fn assign_cache_scope(block_label: &str) -> CacheScope {
    match block_label {
        "identity" | "security" | "system" | "coding" | "care" | "tone" | "efficiency" => {
            CacheScope::Global
        }
        "org_settings" | "enterprise" => CacheScope::Org,
        _ => CacheScope::None,
    }
}

/// Apply cache control annotations to a sequence of prompt blocks.
///
/// This marks blocks with appropriate cache_control based on their
/// position and scope. Only the last block of each contiguous cache
/// scope group gets the cache breakpoint.
pub fn apply_cache_breakpoints(blocks: &mut [CacheableBlock]) {
    if blocks.is_empty() {
        return;
    }

    // Find the last global-scoped block and mark it
    let last_global = blocks
        .iter()
        .rposition(|b| b.scope == CacheScope::Global);

    if let Some(idx) = last_global {
        blocks[idx].cache_control = Some(CacheControl::ephemeral());
    }

    // Find the last org-scoped block and mark it
    let last_org = blocks.iter().rposition(|b| b.scope == CacheScope::Org);

    if let Some(idx) = last_org {
        blocks[idx].cache_control = Some(CacheControl::ephemeral());
    }
}

/// A prompt block with cache metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheableBlock {
    /// The text content.
    pub text: String,
    /// The cache scope.
    pub scope: CacheScope,
    /// Cache control to send in the API request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_control: Option<CacheControl>,
}

impl CacheableBlock {
    /// Create a new cacheable block.
    pub fn new(text: impl Into<String>, scope: CacheScope) -> Self {
        Self {
            text: text.into(),
            scope,
            cache_control: None,
        }
    }
}
