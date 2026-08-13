//! # claude-permissions
//!
//! Permission management for Claude Code tool invocations.
//!
//! This crate provides:
//! - **Permission modes** ([`PermissionMode`]) — default, plan, auto, accept-edits,
//!   don't-ask, and bypass modes that govern overall approval behavior.
//! - **Permission rules** ([`PermissionRule`]) — configurable allow/deny/ask rules
//!   with glob and prefix matching against tool names and inputs.
//! - **Permission checking** ([`PermissionChecker`]) — the central decision point
//!   that evaluates rules, session state, mode, and classifier results.
//! - **Safety classifier** ([`SafetyClassifier`]) — a two-stage classifier for
//!   auto-mode that assesses tool invocation risk.
//! - **Permission context** ([`ToolPermissionContext`]) — aggregates all active
//!   rules, mode, and state into a single queryable object.

pub mod checker;
pub mod classifier;
pub mod context;
pub mod mode;
pub mod rule;

// Re-export key types at crate root for convenience.
pub use checker::{GrantedBy, PermissionChecker, PermissionDecision};
pub use classifier::{
    ClassifierContext, ClassifierDecision, ClassifierStage, Confidence, RiskCategory,
    SafetyClassifier, Stage1Result, Stage2Result,
};
pub use context::{PermissionSummary, RuleSource, ToolPermissionContext};
pub use mode::PermissionMode;
pub use rule::{
    parse_rule, parse_rule_with_reason, parse_rules_from_settings, PermissionRule, RuleBehavior,
    RuleMatcher,
};
