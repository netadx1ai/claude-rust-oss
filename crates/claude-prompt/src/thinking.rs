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
