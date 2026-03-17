//! Permission rules that map tool invocations to allow/deny/ask behaviors.
//!
//! Rules are loaded from settings files and `.claude/settings.json` in the
//! project repository. Each rule specifies a tool pattern, a behavior, and an
//! optional human-readable reason.
//!
//! ## Rule string format
//!
//! Rules follow the pattern syntax used in the TypeScript implementation:
//!
//! - `"Bash"` — matches the Bash tool with any input.
//! - `"Bash(git push:*)"` — matches Bash when the command starts with `git push`.
//! - `"Bash(npm test:*)"` — matches Bash when the command starts with `npm test`.
//! - `"FileEdit"` — matches the file-edit tool with any input.
//! - `"Read(/etc/*)"` — matches Read for paths under `/etc/`.
//!
//! The general form is `ToolName` or `ToolName(pattern)` where `pattern` is a
//! glob-like string matched against the tool's primary input.

use std::fmt;

use regex::Regex;
use serde::{Deserialize, Serialize};
use tracing::warn;

/// A single permission rule.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionRule {
    /// The tool name this rule applies to (e.g. `"Bash"`, `"FileEdit"`).
    pub tool: String,

    /// What to do when this rule matches.
    pub behavior: RuleBehavior,

    /// Optional matcher that further constrains when this rule applies.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matcher: Option<RuleMatcher>,

    /// Optional human-readable reason for this rule.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl PermissionRule {
    /// Tests whether this rule matches a given tool invocation.
    ///
    /// `tool_name` is the canonical tool name (e.g. `"Bash"`, `"FileEdit"`).
    /// `input` is the primary input argument (e.g. the command string for Bash,
    /// the file path for Read/FileEdit).
    pub fn matches(&self, tool_name: &str, input: &str) -> bool {
        if !self.tool_matches(tool_name) {
            return false;
        }
        match &self.matcher {
            Some(m) => m.matches(input),
            None => true,
        }
    }

    /// Checks whether the tool name matches, case-insensitively.
    fn tool_matches(&self, tool_name: &str) -> bool {
        self.tool.eq_ignore_ascii_case(tool_name)
    }
}

/// The behavior a rule prescribes when it matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleBehavior {
    /// The tool invocation is allowed without prompting.
    Allow,
    /// The tool invocation is denied outright.
    Deny,
    /// The user should be asked for confirmation.
    Ask,
}

impl fmt::Display for RuleBehavior {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Allow => f.write_str("allow"),
            Self::Deny => f.write_str("deny"),
            Self::Ask => f.write_str("ask"),
        }
    }
}

/// A matcher that constrains when a rule applies based on the tool's input.
///
/// The matcher supports two strategies:
/// - **Prefix**: input must start with a given string (derived from `"cmd:*"` syntax).
/// - **Glob**: input is matched against a glob-like pattern converted to a regex.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleMatcher {
    /// The original pattern string.
    pub pattern: String,
    /// The compiled regex (constructed at parse time).
    #[serde(skip)]
    compiled: Option<Regex>,
    /// The kind of match strategy.
    kind: MatcherKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
enum MatcherKind {
    /// Match if the input starts with the prefix.
    Prefix(String),
    /// Match via a regex compiled from a glob pattern.
    Glob,
    /// Match the input exactly.
    Exact(String),
}

impl RuleMatcher {
    /// Create a prefix matcher (e.g. from `"git push:*"`).
    pub fn prefix(prefix: impl Into<String>, pattern: impl Into<String>) -> Self {
        Self {
            pattern: pattern.into(),
            compiled: None,
            kind: MatcherKind::Prefix(prefix.into()),
        }
    }

    /// Create a glob matcher (e.g. from `"/etc/*"`).
    pub fn glob(pattern: impl Into<String>) -> Self {
        let pat = pattern.into();
        let regex_str = glob_to_regex(&pat);
        let compiled = Regex::new(&regex_str).ok();
        Self {
            pattern: pat,
            compiled,
            kind: MatcherKind::Glob,
        }
    }

    /// Create an exact matcher.
    pub fn exact(value: impl Into<String>) -> Self {
        let val = value.into();
        Self {
            pattern: val.clone(),
            compiled: None,
            kind: MatcherKind::Exact(val),
        }
    }

    /// Tests whether the given input matches this matcher.
    pub fn matches(&self, input: &str) -> bool {
        match &self.kind {
            MatcherKind::Prefix(prefix) => {
                input.starts_with(prefix.as_str())
            }
            MatcherKind::Glob => {
                if let Some(re) = &self.compiled {
                    re.is_match(input)
                } else {
                    // Fall back to re-compiling if deserialized without compiled regex.
                    let regex_str = glob_to_regex(&self.pattern);
                    Regex::new(&regex_str)
                        .map(|re| re.is_match(input))
                        .unwrap_or(false)
                }
            }
            MatcherKind::Exact(val) => input == val.as_str(),
        }
    }
}

/// Convert a simple glob pattern to a regex string.
///
/// Supports `*` (any sequence of non-path-separator chars), `**` (any sequence
/// including path separators), and `?` (any single char). All other regex
/// meta-characters are escaped.
fn glob_to_regex(glob: &str) -> String {
    let mut regex = String::from("^");
    let chars: Vec<char> = glob.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        match chars[i] {
            '*' => {
                if i + 1 < chars.len() && chars[i + 1] == '*' {
                    regex.push_str(".*");
                    i += 2;
                    // Skip optional trailing slash after **
                    if i < chars.len() && chars[i] == '/' {
                        regex.push_str("/?");
                        i += 1;
                    }
                } else {
                    regex.push_str("[^/]*");
                    i += 1;
                }
            }
            '?' => {
                regex.push('.');
                i += 1;
            }
            c => {
                if "\\^$.+|()[]{}".contains(c) {
                    regex.push('\\');
                }
                regex.push(c);
                i += 1;
            }
        }
    }
    regex.push('$');
    regex
}

/// Parse a rule string in the format `ToolName` or `ToolName(pattern)`.
///
/// Examples:
/// - `"Bash"` -> tool=Bash, no matcher
/// - `"Bash(git push:*)"` -> tool=Bash, prefix matcher "git push"
/// - `"Read(/etc/*)"` -> tool=Read, glob matcher "/etc/*"
/// - `"FileEdit"` -> tool=FileEdit, no matcher
///
/// The `behavior` argument specifies the rule behavior (Allow/Deny/Ask).
pub fn parse_rule(rule_string: &str, behavior: RuleBehavior) -> PermissionRule {
    parse_rule_with_reason(rule_string, behavior, None)
}

/// Parse a rule string with an optional reason.
pub fn parse_rule_with_reason(
    rule_string: &str,
    behavior: RuleBehavior,
    reason: Option<String>,
) -> PermissionRule {
    let trimmed = rule_string.trim();

    // Check for ToolName(pattern) form.
    if let Some(paren_start) = trimmed.find('(') {
        if trimmed.ends_with(')') {
            let tool = trimmed[..paren_start].trim().to_owned();
            let inner = &trimmed[paren_start + 1..trimmed.len() - 1];

            let matcher = parse_inner_pattern(inner);

            return PermissionRule {
                tool,
                behavior,
                matcher: Some(matcher),
                reason,
            };
        } else {
            warn!(
                rule = trimmed,
                "rule has opening paren but no closing paren, treating as bare tool name"
            );
        }
    }

    // Bare tool name.
    PermissionRule {
        tool: trimmed.to_owned(),
        behavior,
        matcher: None,
        reason,
    }
}

/// Parse the inner content of a `ToolName(...)` pattern.
///
/// Recognizes:
/// - `"prefix:*"` -> prefix matcher on "prefix"
/// - `"prefix:**"` -> prefix matcher on "prefix"
/// - Any pattern containing `*` or `?` -> glob matcher
/// - Everything else -> exact matcher
fn parse_inner_pattern(inner: &str) -> RuleMatcher {
    // Check for "prefix:*" or "prefix:**" syntax.
    if let Some(colon_pos) = inner.rfind(':') {
        let after_colon = &inner[colon_pos + 1..];
        if after_colon == "*" || after_colon == "**" {
            let prefix = inner[..colon_pos].to_owned();
            return RuleMatcher::prefix(prefix, inner);
        }
    }

    // Check for glob characters.
    if inner.contains('*') || inner.contains('?') {
        return RuleMatcher::glob(inner);
    }

    // Exact match.
    RuleMatcher::exact(inner)
}

/// Parse a list of rule strings from a settings JSON array.
///
/// The settings format stores allow/deny lists as arrays of strings:
/// ```json
/// {
///   "permissions": {
///     "allow": ["Bash(git:*)", "FileEdit"],
///     "deny": ["Bash(rm -rf:*)"]
///   }
/// }
/// ```
pub fn parse_rules_from_settings(settings: &serde_json::Value) -> Vec<PermissionRule> {
    let mut rules = Vec::new();

    if let Some(perms) = settings.get("permissions") {
        if let Some(allow_arr) = perms.get("allow").and_then(|v| v.as_array()) {
            for entry in allow_arr {
                if let Some(s) = entry.as_str() {
                    rules.push(parse_rule(s, RuleBehavior::Allow));
                }
            }
        }
        if let Some(deny_arr) = perms.get("deny").and_then(|v| v.as_array()) {
            for entry in deny_arr {
                if let Some(s) = entry.as_str() {
                    rules.push(parse_rule(s, RuleBehavior::Deny));
                }
            }
        }
    }

    rules
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_bare_tool() {
        let rule = parse_rule("FileEdit", RuleBehavior::Allow);
        assert_eq!(rule.tool, "FileEdit");
        assert!(rule.matcher.is_none());
        assert!(rule.matches("FileEdit", "anything"));
        assert!(rule.matches("fileedit", "anything"));
        assert!(!rule.matches("Bash", "anything"));
    }

    #[test]
    fn parse_prefix_pattern() {
        let rule = parse_rule("Bash(git push:*)", RuleBehavior::Allow);
        assert_eq!(rule.tool, "Bash");
        assert!(rule.matcher.is_some());
        assert!(rule.matches("Bash", "git push origin main"));
        assert!(rule.matches("Bash", "git push"));
        assert!(!rule.matches("Bash", "git pull"));
        assert!(!rule.matches("Bash", "npm test"));
    }

    #[test]
    fn parse_glob_pattern() {
        let rule = parse_rule("Read(/etc/*)", RuleBehavior::Deny);
        assert_eq!(rule.tool, "Read");
        assert!(rule.matches("Read", "/etc/passwd"));
        assert!(rule.matches("Read", "/etc/hosts"));
        assert!(!rule.matches("Read", "/etc/ssh/config")); // * doesn't match /
        assert!(!rule.matches("Read", "/var/log/syslog"));
    }

    #[test]
    fn parse_double_star_glob() {
        let rule = parse_rule("Read(/etc/**)", RuleBehavior::Deny);
        assert!(rule.matches("Read", "/etc/ssh/config"));
        assert!(rule.matches("Read", "/etc/passwd"));
    }

    #[test]
    fn parse_exact_pattern() {
        let rule = parse_rule("Bash(npm test)", RuleBehavior::Allow);
        assert!(rule.matches("Bash", "npm test"));
        assert!(!rule.matches("Bash", "npm test --verbose"));
    }

    #[test]
    fn parse_rules_from_settings_json() {
        let settings = serde_json::json!({
            "permissions": {
                "allow": ["Bash(git:*)", "FileEdit"],
                "deny": ["Bash(rm -rf:*)"]
            }
        });
        let rules = parse_rules_from_settings(&settings);
        assert_eq!(rules.len(), 3);
        assert_eq!(rules[0].behavior, RuleBehavior::Allow);
        assert_eq!(rules[1].behavior, RuleBehavior::Allow);
        assert_eq!(rules[2].behavior, RuleBehavior::Deny);
    }

    #[test]
    fn glob_to_regex_basic() {
        let re = glob_to_regex("/etc/*");
        assert_eq!(re, r"^/etc/[^/]*$");
    }

    #[test]
    fn glob_to_regex_double_star() {
        let re = glob_to_regex("/etc/**");
        assert_eq!(re, r"^/etc/.*$");
    }
}
