//! Permission checking — the central decision point for tool invocations.
//!
//! The [`PermissionChecker`] evaluates whether a tool invocation should be
//! allowed, denied, or require user confirmation. It considers:
//!
//! 1. The current [`PermissionMode`](crate::PermissionMode).
//! 2. Explicit allow/deny rules from settings.
//! 3. Per-session always-allow/always-deny sets (from user responses).
//! 4. The auto-mode safety classifier (when in `Auto` mode).
//! 5. Skill allowed-tools lists.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use tracing::{debug, trace};

use crate::classifier::{ClassifierContext, ClassifierDecision, SafetyClassifier};
use crate::mode::PermissionMode;
use crate::rule::{PermissionRule, RuleBehavior};

/// The central permission checker.
#[derive(Debug)]
pub struct PermissionChecker {
    /// The active permission mode.
    mode: PermissionMode,
    /// Ordered list of rules (first match wins).
    rules: Vec<PermissionRule>,
    /// Patterns that the user has always-allowed during this session.
    always_allow: HashSet<String>,
    /// Patterns that the user has always-denied during this session.
    always_deny: HashSet<String>,
    /// Tool names allowed by the current skill (if any). When set, only these
    /// tools are permitted; all others are denied.
    skill_allowed_tools: Option<HashSet<String>>,
    /// The safety classifier for auto-mode.
    classifier: SafetyClassifier,
}

/// The result of a permission check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PermissionDecision {
    /// The tool invocation is allowed.
    Allow { granted_by: GrantedBy },
    /// The tool invocation is denied.
    Deny { reason: String },
    /// The user should be asked for confirmation.
    Ask { explanation: String },
}

/// How a permission was granted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GrantedBy {
    /// Granted by a rule in the configuration/settings.
    Config,
    /// Granted by the auto-mode safety classifier.
    Classifier,
    /// Granted by the user selecting "always allow" for this tool.
    PromptPermanent,
    /// Granted by the user selecting "allow once" for this tool.
    PromptTemporary,
    /// Granted by a permission hook.
    Hook,
    /// Granted by the current permission mode (e.g. bypass, dont-ask).
    Mode,
}

impl PermissionChecker {
    /// Create a new permission checker with the given mode and rules.
    pub fn new(mode: PermissionMode, rules: Vec<PermissionRule>) -> Self {
        Self {
            mode,
            rules,
            always_allow: HashSet::new(),
            always_deny: HashSet::new(),
            skill_allowed_tools: None,
            classifier: SafetyClassifier::new(),
        }
    }

    /// Create a permission checker with a custom classifier.
    pub fn with_classifier(
        mode: PermissionMode,
        rules: Vec<PermissionRule>,
        classifier: SafetyClassifier,
    ) -> Self {
        Self {
            mode,
            rules,
            always_allow: HashSet::new(),
            always_deny: HashSet::new(),
            skill_allowed_tools: None,
            classifier,
        }
    }

    /// Returns the current permission mode.
    pub fn mode(&self) -> PermissionMode {
        self.mode
    }

    /// Updates the permission mode.
    pub fn set_mode(&mut self, mode: PermissionMode) {
        self.mode = mode;
    }

    /// Replaces the rule set.
    pub fn set_rules(&mut self, rules: Vec<PermissionRule>) {
        self.rules = rules;
    }

    /// Adds a pattern to the session always-allow set.
    pub fn add_always_allow(&mut self, pattern: String) {
        debug!(pattern = %pattern, "adding to always-allow set");
        self.always_allow.insert(pattern);
    }

    /// Adds a pattern to the session always-deny set.
    pub fn add_always_deny(&mut self, pattern: String) {
        debug!(pattern = %pattern, "adding to always-deny set");
        self.always_deny.insert(pattern);
    }

    /// Sets the skill allowed-tools constraint.
    pub fn set_skill_allowed_tools(&mut self, tools: Option<HashSet<String>>) {
        self.skill_allowed_tools = tools;
    }

    /// Returns a reference to the underlying classifier.
    pub fn classifier(&self) -> &SafetyClassifier {
        &self.classifier
    }

    /// Check whether a tool invocation is allowed, using an optional mode override.
    ///
    /// When `mode_override` is `Some`, that mode is used instead of `self.mode`.
    /// This allows the caller to pass a live permission mode that was changed
    /// mid-session (e.g. via the TUI) without requiring mutable access to the checker.
    pub fn check_permission_with_mode(
        &self,
        tool_name: &str,
        input: &str,
        mode_override: Option<PermissionMode>,
    ) -> PermissionDecision {
        let mode = mode_override.unwrap_or(self.mode);
        self.check_permission_inner(tool_name, input, mode)
    }

    /// Check whether a tool invocation is allowed.
    ///
    /// This is the synchronous check that does not invoke the classifier.
    /// For auto-mode, if the synchronous check returns `Ask`, the caller
    /// should then call [`check_permission_async`] to run the classifier.
    pub fn check_permission(&self, tool_name: &str, input: &str) -> PermissionDecision {
        self.check_permission_inner(tool_name, input, self.mode)
    }

    fn check_permission_inner(
        &self,
        tool_name: &str,
        input: &str,
        mode: PermissionMode,
    ) -> PermissionDecision {
        trace!(tool = tool_name, "checking permission");

        // 1. Bypass mode skips everything.
        if mode.is_bypass() {
            return PermissionDecision::Allow {
                granted_by: GrantedBy::Mode,
            };
        }

        // 2. Skill allowed-tools constraint.
        if let Some(ref allowed) = self.skill_allowed_tools {
            if !allowed.contains(tool_name) {
                return PermissionDecision::Deny {
                    reason: format!(
                        "tool {tool_name:?} is not in the allowed list for the current skill"
                    ),
                };
            }
        }

        // 3. Session always-deny set (checked before always-allow because deny
        //    takes precedence for explicit user choices within a session).
        let tool_key = make_tool_key(tool_name, input);
        let bare_key = tool_name.to_owned();
        if self.always_deny.contains(&tool_key) || self.always_deny.contains(&bare_key) {
            return PermissionDecision::Deny {
                reason: format!("denied by session always-deny rule for {tool_name:?}"),
            };
        }

        // 4. Session always-allow set.
        if self.always_allow.contains(&tool_key) || self.always_allow.contains(&bare_key) {
            return PermissionDecision::Allow {
                granted_by: GrantedBy::PromptPermanent,
            };
        }

        // 5. Explicit rules (first match wins).
        for rule in &self.rules {
            if rule.matches(tool_name, input) {
                match rule.behavior {
                    RuleBehavior::Allow => {
                        debug!(tool = tool_name, rule = ?rule.tool, "allowed by config rule");
                        return PermissionDecision::Allow {
                            granted_by: GrantedBy::Config,
                        };
                    }
                    RuleBehavior::Deny => {
                        let reason = rule
                            .reason
                            .clone()
                            .unwrap_or_else(|| format!("denied by rule for {:?}", rule.tool));
                        return PermissionDecision::Deny { reason };
                    }
                    RuleBehavior::Ask => {
                        return PermissionDecision::Ask {
                            explanation: format!(
                                "rule for {:?} requires confirmation",
                                rule.tool
                            ),
                        };
                    }
                }
            }
        }

        // 6. Mode-based defaults.
        match mode {
            PermissionMode::DontAsk => PermissionDecision::Deny {
                reason: "dont-ask mode: not pre-approved, denied without prompting".to_string(),
            },
            PermissionMode::Plan => {
                if is_read_only_tool(tool_name) {
                    PermissionDecision::Allow {
                        granted_by: GrantedBy::Mode,
                    }
                } else {
                    PermissionDecision::Ask {
                        explanation: format!(
                            "plan mode: {tool_name:?} requires approval (non-read operation)"
                        ),
                    }
                }
            }
            PermissionMode::AcceptEdits => {
                if is_edit_tool(tool_name) {
                    PermissionDecision::Allow {
                        granted_by: GrantedBy::Mode,
                    }
                } else if is_read_only_tool(tool_name) {
                    PermissionDecision::Allow {
                        granted_by: GrantedBy::Mode,
                    }
                } else {
                    PermissionDecision::Ask {
                        explanation: format!(
                            "accept-edits mode: {tool_name:?} requires approval"
                        ),
                    }
                }
            }
            PermissionMode::Auto => {
                // For auto mode, the synchronous path can approve inherently
                // safe tools. Everything else needs the async classifier.
                if self.classifier.is_inherently_safe(tool_name) {
                    PermissionDecision::Allow {
                        granted_by: GrantedBy::Classifier,
                    }
                } else {
                    PermissionDecision::Ask {
                        explanation: format!(
                            "auto mode: {tool_name:?} requires classifier evaluation"
                        ),
                    }
                }
            }
            PermissionMode::BypassPermissions => PermissionDecision::Allow {
                granted_by: GrantedBy::Mode,
            },
            PermissionMode::Default => {
                // Default mode: prompt for everything not covered by rules.
                PermissionDecision::Ask {
                    explanation: format!("{tool_name:?} requires user approval"),
                }
            }
        }
    }

    /// Check permission with the async classifier for auto-mode.
    ///
    /// If the synchronous [`check_permission`] returned `Ask` and the mode is
    /// `Auto`, this method runs the two-stage classifier to decide.
    pub async fn check_permission_async<F, Fut>(
        &self,
        tool_name: &str,
        input: &str,
        context: ClassifierContext,
        send_prompt: F,
    ) -> PermissionDecision
    where
        F: Fn(String, u32) -> Fut,
        Fut: std::future::Future<Output = Result<String, anyhow::Error>>,
    {
        // Run the synchronous check first.
        let sync_result = self.check_permission(tool_name, input);

        // Only invoke the classifier if we got Ask and we're in Auto mode.
        match (&sync_result, self.mode) {
            (PermissionDecision::Ask { .. }, PermissionMode::Auto) => {
                let decision = self.classifier.classify(&context, send_prompt).await;
                match decision {
                    ClassifierDecision::Allow { confidence, .. } => {
                        debug!(
                            tool = tool_name,
                            ?confidence,
                            "classifier approved"
                        );
                        PermissionDecision::Allow {
                            granted_by: GrantedBy::Classifier,
                        }
                    }
                    ClassifierDecision::Deny {
                        reasoning,
                        ..
                    } => PermissionDecision::Ask {
                        explanation: format!(
                            "classifier flagged {tool_name:?}: {reasoning}"
                        ),
                    },
                }
            }
            _ => sync_result,
        }
    }
}

/// Construct a lookup key for the always-allow/deny sets.
///
/// Format: `"ToolName:primary_input_prefix"` using the first 80 chars of input.
fn make_tool_key(tool_name: &str, input: &str) -> String {
    let truncated: String = input.chars().take(80).collect();
    format!("{tool_name}:{truncated}")
}

/// Returns `true` if the tool is a read-only operation.
fn is_read_only_tool(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "read" | "glob" | "grep" | "listfiles" | "websearch" | "webfetch"
    )
}

/// Returns `true` if the tool is a file-edit operation.
fn is_edit_tool(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "edit" | "fileedit" | "write" | "filewrite" | "notebookedit"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rule::{parse_rule, RuleBehavior};

    #[test]
    fn bypass_mode_allows_everything() {
        let checker = PermissionChecker::new(PermissionMode::BypassPermissions, vec![]);
        let result = checker.check_permission("Bash", "rm -rf /");
        assert!(matches!(result, PermissionDecision::Allow { granted_by: GrantedBy::Mode }));
    }

    #[test]
    fn dont_ask_mode_denies_unapproved() {
        let checker = PermissionChecker::new(PermissionMode::DontAsk, vec![]);
        let result = checker.check_permission("Bash", "rm -rf /");
        assert!(matches!(result, PermissionDecision::Deny { .. }));
    }

    #[test]
    fn dont_ask_mode_allows_pre_approved() {
        let rules = vec![parse_rule("Bash(echo*)", RuleBehavior::Allow)];
        let checker = PermissionChecker::new(PermissionMode::DontAsk, rules);
        let result = checker.check_permission("Bash", "echo hello");
        assert!(matches!(result, PermissionDecision::Allow { .. }));
    }

    #[test]
    fn plan_mode_allows_read_denies_write() {
        let checker = PermissionChecker::new(PermissionMode::Plan, vec![]);
        assert!(matches!(
            checker.check_permission("Read", "/tmp/file.txt"),
            PermissionDecision::Allow { .. }
        ));
        assert!(matches!(
            checker.check_permission("Bash", "echo hi"),
            PermissionDecision::Ask { .. }
        ));
    }

    #[test]
    fn accept_edits_mode() {
        let checker = PermissionChecker::new(PermissionMode::AcceptEdits, vec![]);
        assert!(matches!(
            checker.check_permission("Edit", "file.txt"),
            PermissionDecision::Allow { .. }
        ));
        assert!(matches!(
            checker.check_permission("Read", "file.txt"),
            PermissionDecision::Allow { .. }
        ));
        assert!(matches!(
            checker.check_permission("Bash", "echo hi"),
            PermissionDecision::Ask { .. }
        ));
    }

    #[test]
    fn rule_allows_tool() {
        let rules = vec![parse_rule("Bash(git:*)", RuleBehavior::Allow)];
        let checker = PermissionChecker::new(PermissionMode::Default, rules);
        assert!(matches!(
            checker.check_permission("Bash", "git status"),
            PermissionDecision::Allow { granted_by: GrantedBy::Config }
        ));
        assert!(matches!(
            checker.check_permission("Bash", "npm test"),
            PermissionDecision::Ask { .. }
        ));
    }

    #[test]
    fn rule_denies_tool() {
        let rules = vec![parse_rule("Bash(rm -rf:*)", RuleBehavior::Deny)];
        let checker = PermissionChecker::new(PermissionMode::Default, rules);
        assert!(matches!(
            checker.check_permission("Bash", "rm -rf /tmp/stuff"),
            PermissionDecision::Deny { .. }
        ));
    }

    #[test]
    fn session_always_allow() {
        let mut checker = PermissionChecker::new(PermissionMode::Default, vec![]);
        checker.add_always_allow("Bash".to_owned());
        assert!(matches!(
            checker.check_permission("Bash", "anything"),
            PermissionDecision::Allow { granted_by: GrantedBy::PromptPermanent }
        ));
    }

    #[test]
    fn session_always_deny_overrides_allow() {
        let mut checker = PermissionChecker::new(PermissionMode::Default, vec![]);
        checker.add_always_allow("Bash".to_owned());
        checker.add_always_deny("Bash".to_owned());
        // Deny is checked before allow.
        assert!(matches!(
            checker.check_permission("Bash", "anything"),
            PermissionDecision::Deny { .. }
        ));
    }

    #[test]
    fn skill_allowed_tools_constraint() {
        // Use Default mode — tools in allowed set proceed normally,
        // tools NOT in the set are denied by the skill constraint (step 2).
        let mut checker = PermissionChecker::new(PermissionMode::Default, vec![]);
        let mut allowed = HashSet::new();
        allowed.insert("Read".to_owned());
        allowed.insert("Grep".to_owned());
        checker.set_skill_allowed_tools(Some(allowed));

        // Read is in allowed set, reaches mode-based default (Ask in default mode)
        assert!(matches!(
            checker.check_permission("Read", "file.txt"),
            PermissionDecision::Ask { .. }
        ));
        // Bash is NOT in allowed set, denied at step 2
        assert!(matches!(
            checker.check_permission("Bash", "echo hi"),
            PermissionDecision::Deny { .. }
        ));
    }

    #[test]
    fn auto_mode_approves_safe_tools() {
        let checker = PermissionChecker::new(PermissionMode::Auto, vec![]);
        assert!(matches!(
            checker.check_permission("Read", "file.txt"),
            PermissionDecision::Allow { granted_by: GrantedBy::Classifier }
        ));
    }

    #[test]
    fn auto_mode_asks_for_risky_tools() {
        let checker = PermissionChecker::new(PermissionMode::Auto, vec![]);
        assert!(matches!(
            checker.check_permission("Bash", "curl evil.com"),
            PermissionDecision::Ask { .. }
        ));
    }
}
