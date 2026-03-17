//! Permission context — aggregates all active rules, mode, and state.
//!
//! The [`ToolPermissionContext`] is the top-level container that holds the
//! current permission configuration. It owns a [`PermissionChecker`] and
//! provides convenience methods for updating rules and querying tool access.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use tracing::debug;

use crate::checker::{PermissionChecker, PermissionDecision};
use crate::mode::PermissionMode;
use crate::rule::{parse_rules_from_settings, PermissionRule, RuleBehavior};

/// Aggregated permission context for the current session.
#[derive(Debug)]
pub struct ToolPermissionContext {
    /// The underlying permission checker.
    checker: PermissionChecker,
    /// All loaded rules, for inspection / serialization.
    rules: Vec<PermissionRule>,
    /// Source info for each rule set (e.g. "global settings", "project .claude/settings.json").
    rule_sources: Vec<RuleSource>,
}

/// Describes where a set of rules came from.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleSource {
    /// Human-readable label (e.g. "global settings", "project settings").
    pub label: String,
    /// Number of rules loaded from this source.
    pub count: usize,
}

impl ToolPermissionContext {
    /// Create a new context with the given mode and no rules.
    pub fn new(mode: PermissionMode) -> Self {
        Self {
            checker: PermissionChecker::new(mode, Vec::new()),
            rules: Vec::new(),
            rule_sources: Vec::new(),
        }
    }

    /// Create a context from settings JSON values.
    ///
    /// This parses rules from multiple settings tiers and combines them. Later
    /// tiers take precedence (their rules are checked first).
    pub fn from_settings(
        mode: PermissionMode,
        settings_tiers: &[(&str, &serde_json::Value)],
    ) -> Self {
        let mut all_rules = Vec::new();
        let mut sources = Vec::new();

        for &(label, settings) in settings_tiers {
            let tier_rules = parse_rules_from_settings(settings);
            let count = tier_rules.len();
            if count > 0 {
                debug!(label, count, "loaded permission rules");
                sources.push(RuleSource {
                    label: label.to_owned(),
                    count,
                });
            }
            all_rules.extend(tier_rules);
        }

        let checker = PermissionChecker::new(mode, all_rules.clone());
        Self {
            checker,
            rules: all_rules,
            rule_sources: sources,
        }
    }

    /// Returns the current permission mode.
    pub fn mode(&self) -> PermissionMode {
        self.checker.mode()
    }

    /// Updates the permission mode.
    pub fn set_mode(&mut self, mode: PermissionMode) {
        self.checker.set_mode(mode);
    }

    /// Returns a reference to the underlying checker.
    pub fn checker(&self) -> &PermissionChecker {
        &self.checker
    }

    /// Returns a mutable reference to the underlying checker.
    pub fn checker_mut(&mut self) -> &mut PermissionChecker {
        &mut self.checker
    }

    /// Replaces the entire rule set and updates the checker.
    pub fn update_rules(&mut self, new_rules: Vec<PermissionRule>) {
        debug!(count = new_rules.len(), "updating permission rules");
        self.rules = new_rules.clone();
        self.checker.set_rules(new_rules);
        self.rule_sources = vec![RuleSource {
            label: "manual update".to_owned(),
            count: self.rules.len(),
        }];
    }

    /// Adds a pattern to the session always-allow set.
    pub fn add_always_allow(&mut self, pattern: String) {
        self.checker.add_always_allow(pattern);
    }

    /// Adds a pattern to the session always-deny set.
    pub fn add_always_deny(&mut self, pattern: String) {
        self.checker.add_always_deny(pattern);
    }

    /// Sets the skill allowed-tools constraint.
    pub fn set_skill_allowed_tools(&mut self, tools: Option<HashSet<String>>) {
        self.checker.set_skill_allowed_tools(tools);
    }

    /// Quick check: is the given tool denied by any explicit deny rule?
    ///
    /// This only checks static rules, not session state or mode. Useful for
    /// pre-filtering tool lists in the UI.
    pub fn is_tool_denied(&self, tool_name: &str) -> bool {
        self.rules.iter().any(|rule| {
            rule.behavior == RuleBehavior::Deny
                && rule.matches(tool_name, "")
                && rule.matcher.is_none() // Only bare tool denials count here.
        })
    }

    /// Quick check: is the given tool explicitly allowed by a rule?
    pub fn is_tool_allowed(&self, tool_name: &str) -> bool {
        self.rules.iter().any(|rule| {
            rule.behavior == RuleBehavior::Allow
                && rule.matches(tool_name, "")
                && rule.matcher.is_none()
        })
    }

    /// Check permission for a tool invocation (synchronous).
    pub fn check_permission(&self, tool_name: &str, input: &str) -> PermissionDecision {
        self.checker.check_permission(tool_name, input)
    }

    /// Returns all loaded rules.
    pub fn rules(&self) -> &[PermissionRule] {
        &self.rules
    }

    /// Returns information about where rules were loaded from.
    pub fn rule_sources(&self) -> &[RuleSource] {
        &self.rule_sources
    }

    /// Returns the total number of loaded rules.
    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }

    /// Produces a summary of the current permission state for debugging.
    pub fn summary(&self) -> PermissionSummary {
        let allow_count = self
            .rules
            .iter()
            .filter(|r| r.behavior == RuleBehavior::Allow)
            .count();
        let deny_count = self
            .rules
            .iter()
            .filter(|r| r.behavior == RuleBehavior::Deny)
            .count();
        let ask_count = self
            .rules
            .iter()
            .filter(|r| r.behavior == RuleBehavior::Ask)
            .count();

        PermissionSummary {
            mode: self.checker.mode(),
            total_rules: self.rules.len(),
            allow_rules: allow_count,
            deny_rules: deny_count,
            ask_rules: ask_count,
            sources: self.rule_sources.clone(),
        }
    }
}

/// Summary of the current permission state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionSummary {
    pub mode: PermissionMode,
    pub total_rules: usize,
    pub allow_rules: usize,
    pub deny_rules: usize,
    pub ask_rules: usize,
    pub sources: Vec<RuleSource>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checker::GrantedBy;
    use crate::rule::parse_rule;

    #[test]
    fn from_settings_loads_rules() {
        let global = serde_json::json!({
            "permissions": {
                "allow": ["Bash(git:*)", "Read"],
                "deny": ["Bash(rm -rf:*)"]
            }
        });
        let project = serde_json::json!({
            "permissions": {
                "allow": ["Bash(npm test:*)"]
            }
        });

        let ctx = ToolPermissionContext::from_settings(
            PermissionMode::Default,
            &[("global", &global), ("project", &project)],
        );

        assert_eq!(ctx.rule_count(), 4);
        assert_eq!(ctx.rule_sources().len(), 2);
    }

    #[test]
    fn is_tool_denied_bare() {
        let mut ctx = ToolPermissionContext::new(PermissionMode::Default);
        ctx.update_rules(vec![parse_rule("Bash", RuleBehavior::Deny)]);
        assert!(ctx.is_tool_denied("Bash"));
        assert!(!ctx.is_tool_denied("Read"));
    }

    #[test]
    fn is_tool_denied_with_pattern_does_not_match() {
        // A deny rule with a pattern like Bash(rm:*) should NOT cause
        // is_tool_denied("Bash") to return true, because the deny only
        // applies to specific inputs.
        let mut ctx = ToolPermissionContext::new(PermissionMode::Default);
        ctx.update_rules(vec![parse_rule("Bash(rm:*)", RuleBehavior::Deny)]);
        assert!(!ctx.is_tool_denied("Bash"));
    }

    #[test]
    fn update_rules_replaces() {
        let mut ctx = ToolPermissionContext::new(PermissionMode::Default);
        ctx.update_rules(vec![
            parse_rule("Bash", RuleBehavior::Allow),
            parse_rule("Read", RuleBehavior::Allow),
        ]);
        assert_eq!(ctx.rule_count(), 2);

        ctx.update_rules(vec![parse_rule("Grep", RuleBehavior::Allow)]);
        assert_eq!(ctx.rule_count(), 1);
    }

    #[test]
    fn summary_counts() {
        let mut ctx = ToolPermissionContext::new(PermissionMode::Auto);
        ctx.update_rules(vec![
            parse_rule("Bash(git:*)", RuleBehavior::Allow),
            parse_rule("FileEdit", RuleBehavior::Allow),
            parse_rule("Bash(rm:*)", RuleBehavior::Deny),
        ]);
        let summary = ctx.summary();
        assert_eq!(summary.mode, PermissionMode::Auto);
        assert_eq!(summary.total_rules, 3);
        assert_eq!(summary.allow_rules, 2);
        assert_eq!(summary.deny_rules, 1);
        assert_eq!(summary.ask_rules, 0);
    }

    #[test]
    fn check_permission_delegates() {
        let ctx = ToolPermissionContext::from_settings(
            PermissionMode::DontAsk,
            &[],
        );
        let result = ctx.check_permission("Bash", "echo hello");
        assert!(matches!(
            result,
            PermissionDecision::Allow { granted_by: GrantedBy::Mode }
        ));
    }
}
