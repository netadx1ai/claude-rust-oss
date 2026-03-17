//! Integration tests for the claude-permissions crate.

use claude_permissions::checker::{GrantedBy, PermissionChecker, PermissionDecision};
use claude_permissions::mode::PermissionMode;
use claude_permissions::rule::{parse_rule, RuleBehavior};

#[test]
fn test_bypass_mode() {
    let checker = PermissionChecker::new(PermissionMode::BypassPermissions, vec![]);

    // Everything should be allowed in bypass mode, including dangerous commands.
    let result = checker.check_permission("Bash", "rm -rf /");
    assert!(
        matches!(result, PermissionDecision::Allow { granted_by: GrantedBy::Mode }),
        "bypass mode should allow everything, got: {result:?}"
    );

    let result = checker.check_permission("Edit", "/etc/passwd");
    assert!(
        matches!(result, PermissionDecision::Allow { granted_by: GrantedBy::Mode }),
        "bypass mode should allow edits too, got: {result:?}"
    );

    let result = checker.check_permission("UnknownTool", "anything");
    assert!(
        matches!(result, PermissionDecision::Allow { granted_by: GrantedBy::Mode }),
        "bypass mode should allow unknown tools too, got: {result:?}"
    );
}

#[test]
fn test_default_mode() {
    let checker = PermissionChecker::new(PermissionMode::Default, vec![]);

    // In default mode without rules, all tools should prompt (Ask).
    let result = checker.check_permission("Bash", "echo hi");
    assert!(
        matches!(result, PermissionDecision::Ask { .. }),
        "default mode without rules should ask, got: {result:?}"
    );

    let result = checker.check_permission("Read", "/tmp/file.txt");
    assert!(
        matches!(result, PermissionDecision::Ask { .. }),
        "default mode without rules should ask for Read too, got: {result:?}"
    );

    let result = checker.check_permission("Edit", "/tmp/file.txt");
    assert!(
        matches!(result, PermissionDecision::Ask { .. }),
        "default mode without rules should ask for Edit, got: {result:?}"
    );
}

#[test]
fn test_deny_rule() {
    let rules = vec![parse_rule("Bash(rm -rf:*)", RuleBehavior::Deny)];
    let checker = PermissionChecker::new(PermissionMode::Default, rules);

    // Command matching the deny prefix should be denied.
    let result = checker.check_permission("Bash", "rm -rf /tmp/stuff");
    assert!(
        matches!(result, PermissionDecision::Deny { .. }),
        "matching deny rule should block, got: {result:?}"
    );

    // Non-matching command should fall through to Ask (default mode).
    let result = checker.check_permission("Bash", "echo hello");
    assert!(
        matches!(result, PermissionDecision::Ask { .. }),
        "non-matching command should ask, got: {result:?}"
    );

    // Different tool entirely should not match.
    let result = checker.check_permission("Read", "rm -rf /tmp");
    assert!(
        matches!(result, PermissionDecision::Ask { .. }),
        "different tool should not match Bash rule, got: {result:?}"
    );
}

#[test]
fn test_allow_rule() {
    let rules = vec![
        parse_rule("Bash(git:*)", RuleBehavior::Allow),
        parse_rule("Read", RuleBehavior::Allow),
    ];
    let checker = PermissionChecker::new(PermissionMode::Default, rules);

    // git commands should be allowed.
    let result = checker.check_permission("Bash", "git status");
    assert!(
        matches!(
            result,
            PermissionDecision::Allow {
                granted_by: GrantedBy::Config
            }
        ),
        "git command should be allowed by rule, got: {result:?}"
    );

    // Read tool should be allowed (bare tool name rule).
    let result = checker.check_permission("Read", "/any/path");
    assert!(
        matches!(
            result,
            PermissionDecision::Allow {
                granted_by: GrantedBy::Config
            }
        ),
        "Read should be allowed by bare rule, got: {result:?}"
    );

    // Non-git Bash commands should still ask.
    let result = checker.check_permission("Bash", "npm install");
    assert!(
        matches!(result, PermissionDecision::Ask { .. }),
        "non-git bash should ask, got: {result:?}"
    );
}

#[test]
fn test_rule_parsing() {
    // Test "Bash(git push:*)" rule parsing.
    let rule = parse_rule("Bash(git push:*)", RuleBehavior::Allow);
    assert_eq!(rule.tool, "Bash");
    assert!(rule.matcher.is_some());
    assert_eq!(rule.behavior, RuleBehavior::Allow);

    // Should match "git push" prefix.
    assert!(rule.matches("Bash", "git push origin main"));
    assert!(rule.matches("Bash", "git push --force"));
    assert!(rule.matches("Bash", "git push"));

    // Should not match non-matching prefixes.
    assert!(!rule.matches("Bash", "git pull"));
    assert!(!rule.matches("Bash", "npm test"));

    // Case-insensitive tool matching.
    assert!(rule.matches("bash", "git push origin main"));

    // Test bare tool name.
    let bare = parse_rule("FileEdit", RuleBehavior::Deny);
    assert_eq!(bare.tool, "FileEdit");
    assert!(bare.matcher.is_none());
    assert!(bare.matches("FileEdit", "anything"));
    assert!(bare.matches("fileedit", "anything"));
    assert!(!bare.matches("Bash", "anything"));

    // Test glob pattern.
    let glob_rule = parse_rule("Read(/etc/*)", RuleBehavior::Deny);
    assert!(glob_rule.matches("Read", "/etc/passwd"));
    assert!(!glob_rule.matches("Read", "/etc/ssh/config")); // * doesn't cross /
    assert!(!glob_rule.matches("Read", "/var/log/syslog"));
}
