//! Model definitions and metadata.
//!
//! Defines known Anthropic models with their capabilities, context windows,
//! output limits, knowledge cutoffs, and pricing information.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

/// Identifier for a known model.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ModelId(pub String);

impl ModelId {
    /// Creates a new model ID from a string.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Returns the model ID as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    // ── Well-known model constructors ──────────────────────

    /// Claude Opus 4.6 (1M context).
    pub fn opus_4_6() -> Self {
        Self::new("claude-opus-4-6-20250415")
    }

    /// Claude Sonnet 4.6 (latest).
    pub fn sonnet_4_6() -> Self {
        Self::new("claude-sonnet-4-6-20250414")
    }

    /// Claude Haiku 4.5.
    pub fn haiku_4_5() -> Self {
        Self::new("claude-haiku-4-5-20250301")
    }

    /// Claude Sonnet 4.5 (previous generation).
    pub fn sonnet_4_5() -> Self {
        Self::new("claude-sonnet-4-5-20250220")
    }

    /// Claude Opus 4 (previous generation).
    pub fn opus_4() -> Self {
        Self::new("claude-opus-4-20250115")
    }

    /// Claude Sonnet 4.
    pub fn sonnet_4() -> Self {
        Self::new("claude-sonnet-4-20250514")
    }
}

impl std::fmt::Display for ModelId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl From<&str> for ModelId {
    fn from(s: &str) -> Self {
        Self::new(s)
    }
}

impl From<String> for ModelId {
    fn from(s: String) -> Self {
        Self(s)
    }
}

/// Pricing per million tokens (in USD).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Pricing {
    /// Cost per million input tokens.
    pub input_per_mtok: f64,
    /// Cost per million output tokens.
    pub output_per_mtok: f64,
    /// Cost per million cached input tokens (if supported).
    pub cache_read_per_mtok: f64,
    /// Cost per million tokens for cache creation.
    pub cache_write_per_mtok: f64,
}

/// Comprehensive metadata about a model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelInfo {
    /// The model identifier used in API requests.
    pub id: ModelId,
    /// Human-readable display name.
    pub display_name: String,
    /// Maximum context window size in tokens.
    pub context_window: u64,
    /// Default maximum output tokens.
    pub default_max_output: u32,
    /// Absolute maximum output tokens.
    pub absolute_max_output: u32,
    /// Knowledge cutoff date.
    pub knowledge_cutoff: NaiveDate,
    /// Whether the model supports extended thinking.
    pub supports_thinking: bool,
    /// Whether the model supports tool use.
    pub supports_tools: bool,
    /// Whether the model supports vision (image inputs).
    pub supports_vision: bool,
    /// Whether the model supports prompt caching.
    pub supports_caching: bool,
    /// Pricing information.
    pub pricing: Pricing,
}

impl ModelInfo {
    /// Calculates the cost for a given usage in USD.
    pub fn calculate_cost(
        &self,
        input_tokens: u64,
        output_tokens: u64,
        cache_read_tokens: u64,
        cache_creation_tokens: u64,
    ) -> f64 {
        let input_cost = (input_tokens as f64 / 1_000_000.0) * self.pricing.input_per_mtok;
        let output_cost = (output_tokens as f64 / 1_000_000.0) * self.pricing.output_per_mtok;
        let cache_read_cost =
            (cache_read_tokens as f64 / 1_000_000.0) * self.pricing.cache_read_per_mtok;
        let cache_write_cost =
            (cache_creation_tokens as f64 / 1_000_000.0) * self.pricing.cache_write_per_mtok;
        input_cost + output_cost + cache_read_cost + cache_write_cost
    }
}

/// Returns metadata for all known models.
pub fn known_models() -> Vec<ModelInfo> {
    vec![
        ModelInfo {
            id: ModelId::opus_4_6(),
            display_name: "Claude Opus 4.6".into(),
            context_window: 1_000_000,
            default_max_output: 16_000,
            absolute_max_output: 32_000,
            knowledge_cutoff: NaiveDate::from_ymd_opt(2025, 5, 1).unwrap(),
            supports_thinking: true,
            supports_tools: true,
            supports_vision: true,
            supports_caching: true,
            pricing: Pricing {
                input_per_mtok: 15.0,
                output_per_mtok: 75.0,
                cache_read_per_mtok: 1.5,
                cache_write_per_mtok: 18.75,
            },
        },
        ModelInfo {
            id: ModelId::sonnet_4_6(),
            display_name: "Claude Sonnet 4.6".into(),
            context_window: 200_000,
            default_max_output: 16_000,
            absolute_max_output: 64_000,
            knowledge_cutoff: NaiveDate::from_ymd_opt(2025, 5, 1).unwrap(),
            supports_thinking: true,
            supports_tools: true,
            supports_vision: true,
            supports_caching: true,
            pricing: Pricing {
                input_per_mtok: 3.0,
                output_per_mtok: 15.0,
                cache_read_per_mtok: 0.3,
                cache_write_per_mtok: 3.75,
            },
        },
        ModelInfo {
            id: ModelId::sonnet_4(),
            display_name: "Claude Sonnet 4".into(),
            context_window: 200_000,
            default_max_output: 16_000,
            absolute_max_output: 64_000,
            knowledge_cutoff: NaiveDate::from_ymd_opt(2025, 3, 1).unwrap(),
            supports_thinking: true,
            supports_tools: true,
            supports_vision: true,
            supports_caching: true,
            pricing: Pricing {
                input_per_mtok: 3.0,
                output_per_mtok: 15.0,
                cache_read_per_mtok: 0.3,
                cache_write_per_mtok: 3.75,
            },
        },
        ModelInfo {
            id: ModelId::haiku_4_5(),
            display_name: "Claude Haiku 4.5".into(),
            context_window: 200_000,
            default_max_output: 8_192,
            absolute_max_output: 16_384,
            knowledge_cutoff: NaiveDate::from_ymd_opt(2025, 3, 1).unwrap(),
            supports_thinking: false,
            supports_tools: true,
            supports_vision: true,
            supports_caching: true,
            pricing: Pricing {
                input_per_mtok: 0.80,
                output_per_mtok: 4.0,
                cache_read_per_mtok: 0.08,
                cache_write_per_mtok: 1.0,
            },
        },
        ModelInfo {
            id: ModelId::sonnet_4_5(),
            display_name: "Claude Sonnet 4.5".into(),
            context_window: 200_000,
            default_max_output: 16_000,
            absolute_max_output: 64_000,
            knowledge_cutoff: NaiveDate::from_ymd_opt(2025, 3, 1).unwrap(),
            supports_thinking: true,
            supports_tools: true,
            supports_vision: true,
            supports_caching: true,
            pricing: Pricing {
                input_per_mtok: 3.0,
                output_per_mtok: 15.0,
                cache_read_per_mtok: 0.3,
                cache_write_per_mtok: 3.75,
            },
        },
        ModelInfo {
            id: ModelId::opus_4(),
            display_name: "Claude Opus 4".into(),
            context_window: 200_000,
            default_max_output: 16_000,
            absolute_max_output: 32_000,
            knowledge_cutoff: NaiveDate::from_ymd_opt(2025, 3, 1).unwrap(),
            supports_thinking: true,
            supports_tools: true,
            supports_vision: true,
            supports_caching: true,
            pricing: Pricing {
                input_per_mtok: 15.0,
                output_per_mtok: 75.0,
                cache_read_per_mtok: 1.5,
                cache_write_per_mtok: 18.75,
            },
        },
    ]
}

/// Looks up model metadata by ID string. Supports partial matching
/// (e.g. "opus-4-6" matches "claude-opus-4-6-20250415").
pub fn lookup_model(id: &str) -> Option<ModelInfo> {
    let models = known_models();

    // Exact match first.
    if let Some(m) = models.iter().find(|m| m.id.as_str() == id) {
        return Some(m.clone());
    }

    // Partial / contains match.
    models.into_iter().find(|m| m.id.as_str().contains(id) || id.contains(m.id.as_str()))
}

/// Returns the default model for Claude Code conversations.
pub fn default_model() -> ModelId {
    ModelId::sonnet_4_6()
}

/// Returns the default small/fast model.
pub fn default_small_model() -> ModelId {
    ModelId::haiku_4_5()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_id_display() {
        let id = ModelId::opus_4_6();
        assert!(id.to_string().contains("opus"));
    }

    #[test]
    fn known_models_not_empty() {
        assert!(!known_models().is_empty());
    }

    #[test]
    fn lookup_exact() {
        let m = lookup_model("claude-opus-4-6-20250415");
        assert!(m.is_some());
        assert_eq!(m.unwrap().display_name, "Claude Opus 4.6");
    }

    #[test]
    fn lookup_partial() {
        let m = lookup_model("opus-4-6");
        assert!(m.is_some());
    }

    #[test]
    fn cost_calculation() {
        let m = lookup_model("opus-4-6").unwrap();
        let cost = m.calculate_cost(1_000_000, 1_000_000, 0, 0);
        assert!((cost - 90.0).abs() < 0.01); // $15 input + $75 output
    }
}
