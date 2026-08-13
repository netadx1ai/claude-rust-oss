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

#[cfg(test)]
mod tests {
    use super::*;

    // --- CacheScope ---

    #[test]
    fn cache_scope_global_as_api_str_is_ephemeral() {
        assert_eq!(CacheScope::Global.as_api_str(), Some("ephemeral"));
    }

    #[test]
    fn cache_scope_org_as_api_str_is_ephemeral() {
        assert_eq!(CacheScope::Org.as_api_str(), Some("ephemeral"));
    }

    #[test]
    fn cache_scope_none_as_api_str_is_none() {
        assert_eq!(CacheScope::None.as_api_str(), None);
    }

    #[test]
    fn cache_scope_equality() {
        assert_eq!(CacheScope::Global, CacheScope::Global);
        assert_eq!(CacheScope::Org, CacheScope::Org);
        assert_eq!(CacheScope::None, CacheScope::None);
        assert_ne!(CacheScope::Global, CacheScope::None);
        assert_ne!(CacheScope::Org, CacheScope::None);
    }

    // --- CacheControl ---

    #[test]
    fn cache_control_ephemeral_type_is_ephemeral() {
        let cc = CacheControl::ephemeral();
        assert_eq!(cc.type_, "ephemeral");
    }

    // --- cache_control_for_scope ---

    #[test]
    fn cache_control_for_scope_global_returns_some() {
        let cc = cache_control_for_scope(&CacheScope::Global);
        assert!(cc.is_some());
        assert_eq!(cc.unwrap().type_, "ephemeral");
    }

    #[test]
    fn cache_control_for_scope_org_returns_some() {
        let cc = cache_control_for_scope(&CacheScope::Org);
        assert!(cc.is_some());
    }

    #[test]
    fn cache_control_for_scope_none_returns_none() {
        assert!(cache_control_for_scope(&CacheScope::None).is_none());
    }

    // --- assign_cache_scope ---

    #[test]
    fn assign_cache_scope_identity_is_global() {
        assert_eq!(assign_cache_scope("identity"), CacheScope::Global);
    }

    #[test]
    fn assign_cache_scope_security_is_global() {
        assert_eq!(assign_cache_scope("security"), CacheScope::Global);
    }

    #[test]
    fn assign_cache_scope_coding_is_global() {
        assert_eq!(assign_cache_scope("coding"), CacheScope::Global);
    }

    #[test]
    fn assign_cache_scope_org_settings_is_org() {
        assert_eq!(assign_cache_scope("org_settings"), CacheScope::Org);
    }

    #[test]
    fn assign_cache_scope_dynamic_content_is_none() {
        assert_eq!(assign_cache_scope("tool_results"), CacheScope::None);
        assert_eq!(assign_cache_scope("git_status"), CacheScope::None);
        assert_eq!(assign_cache_scope("unknown_block"), CacheScope::None);
    }

    // --- apply_cache_breakpoints ---

    #[test]
    fn apply_cache_breakpoints_empty_slice_does_not_panic() {
        let mut blocks: Vec<CacheableBlock> = vec![];
        apply_cache_breakpoints(&mut blocks); // Should not panic
    }

    #[test]
    fn apply_cache_breakpoints_marks_last_global_block() {
        let mut blocks = vec![
            CacheableBlock::new("block1", CacheScope::Global),
            CacheableBlock::new("block2", CacheScope::Global),
            CacheableBlock::new("block3", CacheScope::None),
        ];
        apply_cache_breakpoints(&mut blocks);
        // block2 is the last Global block; it should get cache_control
        assert!(blocks[1].cache_control.is_some(), "last Global block should have cache_control");
        // block1 should NOT get cache_control (not the last global)
        assert!(blocks[0].cache_control.is_none(), "non-last Global block should not have cache_control");
        // block3 (None scope) should not get cache_control
        assert!(blocks[2].cache_control.is_none(), "None-scoped block should not get cache_control");
    }

    #[test]
    fn apply_cache_breakpoints_marks_last_org_block() {
        let mut blocks = vec![
            CacheableBlock::new("global", CacheScope::Global),
            CacheableBlock::new("org1", CacheScope::Org),
            CacheableBlock::new("org2", CacheScope::Org),
        ];
        apply_cache_breakpoints(&mut blocks);
        assert!(blocks[2].cache_control.is_some(), "last Org block should have cache_control");
        assert!(blocks[1].cache_control.is_none(), "non-last Org block should not have cache_control");
    }

    // --- CacheableBlock ---

    #[test]
    fn cacheable_block_new_has_no_cache_control() {
        let block = CacheableBlock::new("text", CacheScope::Global);
        assert!(block.cache_control.is_none());
        assert_eq!(block.scope, CacheScope::Global);
        assert_eq!(block.text, "text");
    }
}
