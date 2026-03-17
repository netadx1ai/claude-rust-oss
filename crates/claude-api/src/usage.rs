//! Token usage tracking and cost calculation.
//!
//! Provides:
//! - [`UsageAccumulator`] for merging `message_start` and `message_delta` usage.
//! - [`ModelUsageStats`] for per-model statistics across a session.
//! - Cost calculation using a built-in pricing table for known models.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::types::Usage;

// ---------------------------------------------------------------------------
// ModelPricing
// ---------------------------------------------------------------------------

/// Pricing information for a model (costs per million tokens in USD).
#[derive(Debug, Clone, Copy)]
pub struct ModelPricing {
    /// Cost per million input tokens.
    pub input_per_mtok: f64,
    /// Cost per million output tokens.
    pub output_per_mtok: f64,
    /// Cost per million cached input tokens (read).
    pub cache_read_per_mtok: f64,
    /// Cost per million cached input tokens (creation).
    pub cache_creation_per_mtok: f64,
}

/// Returns the pricing for a known model, or `None` for unknown models.
pub fn model_pricing(model: &str) -> Option<ModelPricing> {
    // Normalize the model name for matching (strip date suffixes, etc.).
    let normalized = model.to_lowercase();

    // Match on known model families.
    if normalized.contains("claude-opus-4") || normalized.contains("claude-4-opus") {
        Some(ModelPricing {
            input_per_mtok: 15.0,
            output_per_mtok: 75.0,
            cache_read_per_mtok: 1.5,
            cache_creation_per_mtok: 18.75,
        })
    } else if normalized.contains("claude-sonnet-4") || normalized.contains("claude-4-sonnet") {
        Some(ModelPricing {
            input_per_mtok: 3.0,
            output_per_mtok: 15.0,
            cache_read_per_mtok: 0.3,
            cache_creation_per_mtok: 3.75,
        })
    } else if normalized.contains("claude-haiku-3.5") || normalized.contains("claude-3-5-haiku") {
        Some(ModelPricing {
            input_per_mtok: 0.80,
            output_per_mtok: 4.0,
            cache_read_per_mtok: 0.08,
            cache_creation_per_mtok: 1.0,
        })
    } else if normalized.contains("claude-sonnet-3.5") || normalized.contains("claude-3-5-sonnet") {
        Some(ModelPricing {
            input_per_mtok: 3.0,
            output_per_mtok: 15.0,
            cache_read_per_mtok: 0.3,
            cache_creation_per_mtok: 3.75,
        })
    } else if normalized.contains("claude-3-opus") {
        Some(ModelPricing {
            input_per_mtok: 15.0,
            output_per_mtok: 75.0,
            cache_read_per_mtok: 1.5,
            cache_creation_per_mtok: 18.75,
        })
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// UsageAccumulator
// ---------------------------------------------------------------------------

/// Accumulates usage information across `message_start` and `message_delta` events.
///
/// The Anthropic streaming API splits usage across two events:
/// - `message_start` contains `input_tokens`, `cache_read_input_tokens`, and
///   `cache_creation_input_tokens`.
/// - `message_delta` contains the final `output_tokens`.
///
/// This accumulator merges them into a single [`Usage`] value.
#[derive(Debug, Clone, Default)]
pub struct UsageAccumulator {
    /// The current accumulated usage.
    usage: Usage,
}

impl UsageAccumulator {
    /// Create a new, empty accumulator.
    pub fn new() -> Self {
        Self {
            usage: Usage::default(),
        }
    }

    /// Set the initial usage from a `message_start` event.
    pub fn set_initial(&mut self, usage: &Usage) {
        self.usage.input_tokens = usage.input_tokens;
        self.usage.cache_read_input_tokens = usage.cache_read_input_tokens;
        self.usage.cache_creation_input_tokens = usage.cache_creation_input_tokens;
        self.usage.server_tool_use = usage.server_tool_use.clone();
        self.usage.service_tier = usage.service_tier.clone();

        // Output tokens from message_start are usually 0 but we set them
        // anyway in case the API sends a non-zero value.
        if usage.output_tokens > 0 {
            self.usage.output_tokens = usage.output_tokens;
        }
    }

    /// Update the accumulated usage from a `message_delta` event.
    ///
    /// The `output_tokens` in the delta is the cumulative total, not a delta.
    pub fn update_from_delta(&mut self, usage: &Usage) {
        self.usage.output_tokens = usage.output_tokens;

        // Merge any other fields that might be present in the delta.
        if usage.server_tool_use.is_some() {
            self.usage.server_tool_use = usage.server_tool_use.clone();
        }
        if usage.service_tier.is_some() {
            self.usage.service_tier = usage.service_tier.clone();
        }
    }

    /// Returns a reference to the current accumulated usage.
    pub fn usage(&self) -> &Usage {
        &self.usage
    }

    /// Consumes the accumulator and returns the final usage.
    pub fn into_usage(self) -> Usage {
        self.usage
    }

    /// Calculate the cost for the accumulated usage using the given model.
    ///
    /// Returns `None` if the model pricing is not known.
    pub fn cost(&self, model: &str) -> Option<f64> {
        calculate_cost(&self.usage, model)
    }
}

/// Merges two [`Usage`] values, taking the maximum of token counts and
/// combining optional fields.
///
/// This is useful when you need to merge the final usage from a streamed
/// response (message_start + message_delta) into one value.
pub fn merge_usage(base: &Usage, delta: &Usage) -> Usage {
    Usage {
        input_tokens: base.input_tokens.max(delta.input_tokens),
        output_tokens: base.output_tokens.max(delta.output_tokens),
        cache_read_input_tokens: match (
            base.cache_read_input_tokens,
            delta.cache_read_input_tokens,
        ) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        },
        cache_creation_input_tokens: match (
            base.cache_creation_input_tokens,
            delta.cache_creation_input_tokens,
        ) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        },
        server_tool_use: delta
            .server_tool_use
            .clone()
            .or_else(|| base.server_tool_use.clone()),
        service_tier: delta
            .service_tier
            .clone()
            .or_else(|| base.service_tier.clone()),
    }
}

/// Calculate the cost in USD for the given usage and model.
///
/// Returns `None` if the model pricing is not known.
pub fn calculate_cost(usage: &Usage, model: &str) -> Option<f64> {
    let pricing = model_pricing(model)?;

    let input_cost = (usage.input_tokens as f64 / 1_000_000.0) * pricing.input_per_mtok;
    let output_cost = (usage.output_tokens as f64 / 1_000_000.0) * pricing.output_per_mtok;

    let cache_read_cost = usage
        .cache_read_input_tokens
        .map(|t| (t as f64 / 1_000_000.0) * pricing.cache_read_per_mtok)
        .unwrap_or(0.0);

    let cache_creation_cost = usage
        .cache_creation_input_tokens
        .map(|t| (t as f64 / 1_000_000.0) * pricing.cache_creation_per_mtok)
        .unwrap_or(0.0);

    Some(input_cost + output_cost + cache_read_cost + cache_creation_cost)
}

// ---------------------------------------------------------------------------
// ModelUsageStats
// ---------------------------------------------------------------------------

/// Cumulative usage statistics for a single model across multiple requests.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelUsageStats {
    /// Total input tokens consumed.
    pub total_input_tokens: u64,
    /// Total output tokens generated.
    pub total_output_tokens: u64,
    /// Total cache-read input tokens.
    pub total_cache_read_tokens: u64,
    /// Total cache-creation input tokens.
    pub total_cache_creation_tokens: u64,
    /// Total estimated cost in USD.
    pub total_cost_usd: f64,
    /// Number of API requests made.
    pub request_count: u64,
}

impl ModelUsageStats {
    /// Add a single request's usage to the cumulative stats.
    pub fn add_usage(&mut self, usage: &Usage, model: &str) {
        self.total_input_tokens += usage.input_tokens;
        self.total_output_tokens += usage.output_tokens;
        self.total_cache_read_tokens += usage.cache_read_input_tokens.unwrap_or(0);
        self.total_cache_creation_tokens += usage.cache_creation_input_tokens.unwrap_or(0);
        self.request_count += 1;

        if let Some(cost) = calculate_cost(usage, model) {
            self.total_cost_usd += cost;
        }
    }

    /// Total tokens (input + output).
    pub fn total_tokens(&self) -> u64 {
        self.total_input_tokens + self.total_output_tokens
    }
}

// ---------------------------------------------------------------------------
// SessionUsageTracker
// ---------------------------------------------------------------------------

/// Tracks usage across all models in a session.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionUsageTracker {
    /// Per-model usage statistics.
    pub by_model: HashMap<String, ModelUsageStats>,
}

impl SessionUsageTracker {
    /// Create a new, empty tracker.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record usage for a request.
    pub fn record(&mut self, model: &str, usage: &Usage) {
        self.by_model
            .entry(model.to_string())
            .or_default()
            .add_usage(usage, model);
    }

    /// Total cost across all models.
    pub fn total_cost(&self) -> f64 {
        self.by_model.values().map(|s| s.total_cost_usd).sum()
    }

    /// Total input tokens across all models.
    pub fn total_input_tokens(&self) -> u64 {
        self.by_model.values().map(|s| s.total_input_tokens).sum()
    }

    /// Total output tokens across all models.
    pub fn total_output_tokens(&self) -> u64 {
        self.by_model.values().map(|s| s.total_output_tokens).sum()
    }

    /// Total requests across all models.
    pub fn total_requests(&self) -> u64 {
        self.by_model.values().map(|s| s.request_count).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_usage_takes_max() {
        let base = Usage {
            input_tokens: 100,
            output_tokens: 50,
            cache_read_input_tokens: Some(10),
            ..Default::default()
        };
        let delta = Usage {
            input_tokens: 100,
            output_tokens: 200,
            cache_read_input_tokens: Some(10),
            ..Default::default()
        };
        let merged = merge_usage(&base, &delta);
        assert_eq!(merged.input_tokens, 100);
        assert_eq!(merged.output_tokens, 200);
        assert_eq!(merged.cache_read_input_tokens, Some(10));
    }

    #[test]
    fn cost_calculation_sonnet() {
        let usage = Usage {
            input_tokens: 1_000_000,
            output_tokens: 500_000,
            cache_read_input_tokens: Some(200_000),
            ..Default::default()
        };
        let cost = calculate_cost(&usage, "claude-sonnet-4-20250514").unwrap();
        // input: 1M * $3/M = $3.00
        // output: 0.5M * $15/M = $7.50
        // cache_read: 0.2M * $0.3/M = $0.06
        let expected = 3.0 + 7.5 + 0.06;
        assert!((cost - expected).abs() < 0.001, "cost={cost}, expected={expected}");
    }

    #[test]
    fn unknown_model_returns_none() {
        assert!(model_pricing("unknown-model").is_none());
    }

    #[test]
    fn accumulator_merges_start_and_delta() {
        let mut acc = UsageAccumulator::new();
        acc.set_initial(&Usage {
            input_tokens: 1000,
            output_tokens: 0,
            cache_read_input_tokens: Some(500),
            ..Default::default()
        });
        acc.update_from_delta(&Usage {
            input_tokens: 0,
            output_tokens: 300,
            ..Default::default()
        });
        let usage = acc.into_usage();
        assert_eq!(usage.input_tokens, 1000);
        assert_eq!(usage.output_tokens, 300);
        assert_eq!(usage.cache_read_input_tokens, Some(500));
    }

    #[test]
    fn session_tracker_aggregates() {
        let mut tracker = SessionUsageTracker::new();
        tracker.record(
            "claude-sonnet-4-20250514",
            &Usage {
                input_tokens: 100,
                output_tokens: 50,
                ..Default::default()
            },
        );
        tracker.record(
            "claude-sonnet-4-20250514",
            &Usage {
                input_tokens: 200,
                output_tokens: 100,
                ..Default::default()
            },
        );
        assert_eq!(tracker.total_input_tokens(), 300);
        assert_eq!(tracker.total_output_tokens(), 150);
        assert_eq!(tracker.total_requests(), 2);
    }
}
