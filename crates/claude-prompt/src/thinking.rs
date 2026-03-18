//! Thinking/effort configuration for Claude models.
//!
//! Manages extended thinking settings, including adaptive mode,
//! explicit enable/disable, and effort level resolution.

use serde::{Deserialize, Serialize};

use claude_config::{ModelId, Settings};

/// Configuration for the model's thinking behavior.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThinkingConfig {
    /// The thinking mode.
    pub mode: ThinkingMode,
    /// Budget tokens for thinking (when enabled).
    pub budget_tokens: Option<u64>,
}

/// The thinking mode for the model.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ThinkingMode {
    /// Thinking is disabled.
    Disabled,
    /// Thinking is explicitly enabled with a fixed budget.
    Enabled,
    /// Adaptive thinking (the model decides when to think).
    Adaptive,
}

/// The reasoning effort level.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum EffortLevel {
    /// Low effort — quick responses.
    Low,
    /// Medium effort — balanced.
    Medium,
    /// High effort — thorough reasoning.
    High,
}

impl EffortLevel {
    /// Convert to the API string representation.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    /// Parse from a string.
    pub fn from_str(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "low" => Some(Self::Low),
            "medium" | "med" => Some(Self::Medium),
            "high" => Some(Self::High),
            _ => None,
        }
    }

    /// Get the recommended budget tokens for this effort level.
    pub fn budget_tokens(&self) -> u64 {
        match self {
            Self::Low => 1024,
            Self::Medium => 4096,
            Self::High => 16384,
        }
    }
}

/// Resolve the thinking configuration for the given model and settings.
///
/// Logic:
/// 1. If the model doesn't support thinking, return Disabled.
/// 2. If settings explicitly set a thinking mode, use that.
/// 3. Otherwise, default to Adaptive for supported models.
pub fn resolve_thinking_config(model: &ModelId, _settings: &Settings) -> ThinkingConfig {
    let supports_thinking = model_supports_thinking(model);

    if !supports_thinking {
        return ThinkingConfig {
            mode: ThinkingMode::Disabled,
            budget_tokens: None,
        };
    }

    // Default to Adaptive for models that support thinking
    ThinkingConfig {
        mode: ThinkingMode::Adaptive,
        budget_tokens: Some(EffortLevel::Medium.budget_tokens()),
    }
}

/// Resolve the effort level for the given model and settings.
///
/// Returns `None` if the model doesn't support configurable effort.
pub fn resolve_effort(model: &ModelId, _settings: &Settings) -> Option<String> {
    if !model_supports_thinking(model) {
        return None;
    }

    // Default to medium effort
    Some(EffortLevel::Medium.as_str().to_string())
}

/// Check if a model supports extended thinking.
fn model_supports_thinking(model: &ModelId) -> bool {
    let id = model.as_str();

    // Claude 3.5 Sonnet and newer models support thinking
    id.contains("claude-sonnet-4")
        || id.contains("claude-opus-4")
        || id.contains("claude-3-5-sonnet")
        || id.contains("claude-3-5-opus")
        || id.contains("claude-3-7")
}

/// Create a ThinkingConfig with explicit settings.
pub fn thinking_enabled(budget: u64) -> ThinkingConfig {
    ThinkingConfig {
        mode: ThinkingMode::Enabled,
        budget_tokens: Some(budget),
    }
}

/// Create a disabled ThinkingConfig.
pub fn thinking_disabled() -> ThinkingConfig {
    ThinkingConfig {
        mode: ThinkingMode::Disabled,
        budget_tokens: None,
    }
}

/// Create an adaptive ThinkingConfig.
pub fn thinking_adaptive(budget: u64) -> ThinkingConfig {
    ThinkingConfig {
        mode: ThinkingMode::Adaptive,
        budget_tokens: Some(budget),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // --- EffortLevel ---

    #[test]
    fn effort_level_as_str_values() {
        assert_eq!(EffortLevel::Low.as_str(), "low");
        assert_eq!(EffortLevel::Medium.as_str(), "medium");
        assert_eq!(EffortLevel::High.as_str(), "high");
    }

    #[test]
    fn effort_level_from_str_roundtrip() {
        assert_eq!(EffortLevel::from_str("low"), Some(EffortLevel::Low));
        assert_eq!(EffortLevel::from_str("medium"), Some(EffortLevel::Medium));
        assert_eq!(EffortLevel::from_str("med"), Some(EffortLevel::Medium));
        assert_eq!(EffortLevel::from_str("high"), Some(EffortLevel::High));
    }

    #[test]
    fn effort_level_from_str_is_case_insensitive() {
        assert_eq!(EffortLevel::from_str("LOW"), Some(EffortLevel::Low));
        assert_eq!(EffortLevel::from_str("MEDIUM"), Some(EffortLevel::Medium));
        assert_eq!(EffortLevel::from_str("HIGH"), Some(EffortLevel::High));
    }

    #[test]
    fn effort_level_from_str_unknown_returns_none() {
        assert_eq!(EffortLevel::from_str("extreme"), None);
        assert_eq!(EffortLevel::from_str(""), None);
        assert_eq!(EffortLevel::from_str("max"), None);
    }

    #[test]
    fn effort_level_budget_tokens_are_ordered() {
        // Low < Medium < High in budget tokens
        assert!(EffortLevel::Low.budget_tokens() < EffortLevel::Medium.budget_tokens());
        assert!(EffortLevel::Medium.budget_tokens() < EffortLevel::High.budget_tokens());
    }

    #[test]
    fn effort_level_budget_tokens_low_is_1024() {
        assert_eq!(EffortLevel::Low.budget_tokens(), 1024);
    }

    #[test]
    fn effort_level_budget_tokens_medium_is_4096() {
        assert_eq!(EffortLevel::Medium.budget_tokens(), 4096);
    }

    #[test]
    fn effort_level_budget_tokens_high_is_16384() {
        assert_eq!(EffortLevel::High.budget_tokens(), 16384);
    }

    // --- ThinkingMode ---

    #[test]
    fn thinking_mode_equality() {
        assert_eq!(ThinkingMode::Disabled, ThinkingMode::Disabled);
        assert_eq!(ThinkingMode::Enabled, ThinkingMode::Enabled);
        assert_eq!(ThinkingMode::Adaptive, ThinkingMode::Adaptive);
        assert_ne!(ThinkingMode::Disabled, ThinkingMode::Enabled);
    }

    // --- thinking_enabled / thinking_disabled / thinking_adaptive ---

    #[test]
    fn thinking_enabled_creates_enabled_config() {
        let config = thinking_enabled(8192);
        assert_eq!(config.mode, ThinkingMode::Enabled);
        assert_eq!(config.budget_tokens, Some(8192));
    }

    #[test]
    fn thinking_disabled_creates_disabled_config() {
        let config = thinking_disabled();
        assert_eq!(config.mode, ThinkingMode::Disabled);
        assert!(config.budget_tokens.is_none());
    }

    #[test]
    fn thinking_adaptive_creates_adaptive_config() {
        let config = thinking_adaptive(4096);
        assert_eq!(config.mode, ThinkingMode::Adaptive);
        assert_eq!(config.budget_tokens, Some(4096));
    }

    // --- resolve_thinking_config ---

    #[test]
    fn resolve_thinking_config_disabled_for_unsupported_model() {
        let model = ModelId::new("claude-2-1");
        let config = resolve_thinking_config(&model, &Settings::default());
        assert_eq!(config.mode, ThinkingMode::Disabled);
        assert!(config.budget_tokens.is_none());
    }

    #[test]
    fn resolve_thinking_config_adaptive_for_opus_4() {
        let model = ModelId::new("claude-opus-4-6");
        let config = resolve_thinking_config(&model, &Settings::default());
        assert_eq!(config.mode, ThinkingMode::Adaptive);
        assert!(config.budget_tokens.is_some());
    }

    #[test]
    fn resolve_thinking_config_adaptive_for_sonnet_4() {
        let model = ModelId::new("claude-sonnet-4-6");
        let config = resolve_thinking_config(&model, &Settings::default());
        assert_eq!(config.mode, ThinkingMode::Adaptive, "Sonnet 4 should support adaptive thinking");
    }

    // --- resolve_effort ---

    #[test]
    fn resolve_effort_returns_none_for_unsupported_model() {
        let model = ModelId::new("claude-2-1");
        let result = resolve_effort(&model, &Settings::default());
        assert!(result.is_none(), "unsupported model should return None for effort");
    }

    #[test]
    fn resolve_effort_returns_some_for_supported_model() {
        let model = ModelId::new("claude-opus-4-6");
        let result = resolve_effort(&model, &Settings::default());
        assert!(result.is_some(), "supported model should return Some for effort");
        assert_eq!(result.unwrap(), "medium", "default effort should be medium");
    }
}
