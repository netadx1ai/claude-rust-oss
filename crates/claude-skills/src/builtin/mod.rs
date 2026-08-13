//! Built-in skill prompts shipped with Claude Code.

pub mod batch;
pub mod claude_api;
pub mod commit;
pub mod loop_skill;
pub mod sdk_docs;

use crate::types::{Skill, SkillSource, SkillType};

/// Returns the built-in git commit skill.
pub fn commit_skill() -> Skill {
    commit::commit_skill()
}

/// Returns the built-in loop/recurring interval skill.
pub fn loop_skill() -> Skill {
    loop_skill::loop_skill()
}

/// Returns the built-in batch/parallel worktree skill.
pub fn batch_skill() -> Skill {
    batch::batch_skill()
}

/// Returns the built-in code simplification/review skill.
pub fn simplify_skill() -> Skill {
    Skill {
        name: "simplify".to_string(),
        description: "Review changed code for reuse, quality, and efficiency, then fix any issues found".to_string(),
        allowed_tools: vec![
            "Read".to_string(),
            "Grep".to_string(),
            "Glob".to_string(),
            "Bash".to_string(),
            "Agent".to_string(),
        ],
        argument_hint: Some("<file_path>".to_string()),
        when_to_use: Some(
            "When the user asks to review, simplify, or clean up code".to_string(),
        ),
        model: None,
        user_invocable: true,
        source: SkillSource::Builtin,
        skill_type: SkillType::Prompt,
        is_enabled: true,
        paths: vec![],
        prompt: SIMPLIFY_PROMPT.to_string(),
        source_dir: None,
        disable_model_invocation: false,
        hooks: None,
        context: None,
        agent: None,
        version: None,
        tool_budget_tokens: None,
        content_hash: None,
    }
}

const SIMPLIFY_PROMPT: &str = r#"# Code Simplification Review

## Phase 1: Identify Changes
Run `git diff` to see what has been changed. If no diff is available, review the files specified by the user.

## Phase 2: Launch Three Parallel Review Agents

Launch THREE agents in parallel using the Agent tool with subagent_type "Explore":

### Agent 1 — Code Reuse Review
Search the codebase for existing utilities, helpers, and patterns that the changed code could reuse instead of reimplementing. Flag:
- Duplicate functions or logic that already exists elsewhere
- Opportunities to use existing utility modules
- Candidates for extracting into shared helpers

### Agent 2 — Code Quality Review
Review the changed code for quality issues:
- Redundant state or unnecessary variables
- Parameter sprawl (functions taking too many arguments)
- Copy-paste code that should be consolidated
- Leaky abstractions or wrong abstraction level
- Stringly-typed code that should use enums/types
- Unnecessary nesting or complexity

### Agent 3 — Efficiency Review
Review the changed code for performance and efficiency:
- Unnecessary work (recomputing values, redundant I/O)
- Missed concurrency opportunities (parallel I/O, parallel iteration)
- Hot-path bloat (expensive operations in tight loops)
- Overly broad operations (scanning entire collections when index available)
- Memory issues (unnecessary cloning, large allocations)

## Phase 3: Aggregate and Fix
After all three agents complete:
1. Collect their findings
2. Filter out false positives and trivial issues
3. Fix the real issues directly in the code
4. Report what was changed

## Additional Focus
$ARGUMENTS
"#;

/// Returns the built-in Claude API help skill (delegates to claude_api module).
pub fn claude_api_skill() -> Skill {
    claude_api::claude_api_skill()
}

/// Returns the built-in commit-push-pr skill (full commit -> push -> PR workflow).
pub fn commit_push_pr_skill() -> Skill {
    Skill {
        name: "commit-push-pr".to_string(),
        description: "Full commit, push, and pull request workflow".to_string(),
        allowed_tools: vec![
            "Bash(git:*)".to_string(),
            "Bash(gh:*)".to_string(),
            "ToolSearch".to_string(),
        ],
        argument_hint: Some("-m 'message' --title 'PR title'".to_string()),
        when_to_use: Some(
            "When the user asks to commit, push, and create a PR in one step".to_string(),
        ),
        model: None,
        user_invocable: true,
        source: SkillSource::Builtin,
        skill_type: SkillType::Prompt,
        is_enabled: true,
        paths: vec![],
        prompt: COMMIT_PUSH_PR_PROMPT.to_string(),
        source_dir: None,
        disable_model_invocation: false,
        hooks: None,
        context: None,
        agent: None,
        version: None,
        tool_budget_tokens: None,
        content_hash: None,
    }
}

const COMMIT_PUSH_PR_PROMPT: &str = r#"# Commit, Push & Pull Request Workflow

## Git Safety Protocol
- NEVER update the git config
- NEVER run destructive git commands (push --force, reset --hard, checkout ., clean -f) unless explicitly requested
- NEVER skip hooks (--no-verify, --no-gpg-sign) unless explicitly requested
- NEVER force push to main/master — warn the user if they request it
- CRITICAL: Always create NEW commits rather than amending
- Don't commit files with secrets (.env, credentials.json, etc.)
- Never use git commands with -i flag (git rebase -i, git add -i)

## Steps

### 1. Analyze Changes
Run these commands in parallel:
- `git status` — see all untracked/modified files
- `git diff HEAD` — see staged and unstaged changes
- `git log --oneline -10` — see recent commit style
- `git branch --show-current` — current branch name
- `git diff main...HEAD` (or `git diff master...HEAD`) — all changes since diverging from main

### 2. Create Branch (if on main/master)
If on main or master, create a new branch:
- Use pattern: `<username>/<feature-name>` (get username from `whoami`)
- `git checkout -b <branch-name>`

### 3. Create Commit
- Stage relevant files by name (prefer specific files over `git add -A`)
- Draft a concise commit message focusing on "why" not "what"
- Use HEREDOC syntax for the commit message:
```
git commit -m "$(cat <<'EOF'
Commit message here.

Co-Authored-By: Claude Opus 4.6 (1M context) <noreply@anthropic.com>
EOF
)"
```

### 4. Push to Remote
```
git push -u origin <branch-name>
```

### 5. Create or Update Pull Request
Check if a PR already exists: `gh pr view --json number 2>/dev/null`
- If PR exists: update with `gh pr edit` — update title and body
- If no PR: create with `gh pr create` using HEREDOC:
```
gh pr create --title "<concise title under 70 chars>" --body "$(cat <<'EOF'
## Summary
<1-3 bullet points describing the changes>

## Test plan
- [ ] <verification steps>

Generated with [Claude Code](https://claude.com/claude-code)
EOF
)"
```

### 6. Return the PR URL
Print the PR URL so the user can see it.

## Arguments
$ARGUMENTS
"#;

/// Returns the built-in init-verifiers skill.
pub fn init_verifiers_skill() -> Skill {
    Skill {
        name: "init-verifiers".to_string(),
        description: "Analyze project and create verifier skills for CI/verification".to_string(),
        allowed_tools: vec![
            "Read".to_string(),
            "Glob".to_string(),
            "Grep".to_string(),
            "Bash".to_string(),
            "Write".to_string(),
            "AskUserQuestion".to_string(),
        ],
        argument_hint: None,
        when_to_use: Some(
            "When the user wants to set up automated verification or CI check skills".to_string(),
        ),
        model: None,
        user_invocable: true,
        source: SkillSource::Builtin,
        skill_type: SkillType::Prompt,
        is_enabled: true,
        paths: vec![],
        prompt: INIT_VERIFIERS_PROMPT.to_string(),
        source_dir: None,
        disable_model_invocation: false,
        hooks: None,
        context: None,
        agent: None,
        version: None,
        tool_budget_tokens: None,
        content_hash: None,
    }
}

const INIT_VERIFIERS_PROMPT: &str = r#"# Init Verifiers — Project Analysis & Skill Generation

## Phase 1: Auto-Detection

Scan the project to identify:
- Top-level directories with distinct project areas (look for package.json, Cargo.toml, pyproject.toml, go.mod)
- For each area detect:
  - Project type/stack (Node.js, Rust, Python, Go, etc.)
  - Application type (web app, CLI, API service, library)
  - Existing verification tools (Jest, Vitest, pytest, Playwright, Cypress, cargo test)
  - Dev server configuration (scripts in package.json, Makefile, etc.)
  - CI configuration (.github/workflows/, .circleci/, Jenkinsfile, etc.)

## Phase 2: Verification Tool Check

For each detected project area:
- **Web apps**: Check for Playwright, Cypress, or browser automation MCP tools
- **CLI tools**: Check if tmux is available for terminal recording
- **API services**: Check for curl/httpie availability
- **Rust projects**: Check for cargo test, clippy, rustfmt

## Phase 3: Interactive Q&A (per area)

Use AskUserQuestion for each project area:
1. Confirm verifier name (suggest based on detection, e.g., `verifier-<project>-<type>`)
2. Project-specific questions:
   - Web apps: dev server command, URL, ready signal
   - CLI tools: entry point command
   - APIs: server start command, base URL
3. Authentication: Does the app require login? If yes: method (form, API token, OAuth), test credentials

## Phase 4: Generate Verifier Skill Files

Create skill files in `.claude/skills/<verifier-name>/SKILL.md` with:

```markdown
---
name: <verifier-name>
description: <what it verifies>
allowed-tools:
  - Bash(npm/yarn/cargo/python:*)
  - Read
  - Glob
  - Grep
---

# Verification Steps

## Setup
<dev server start instructions>

## Checks
<specific verification commands extracted from CI>

## Cleanup
<stop dev server, clean temp files>
```

## Phase 5: Confirm

Inform the user:
- List all created skill files with paths
- Explain that skills are auto-discovered (folder name must contain "verifier", case-insensitive)
- Note that skills can self-update if verification steps become outdated

## Arguments
$ARGUMENTS
"#;

/// Returns the built-in insights skill.
pub fn insights_skill() -> Skill {
    Skill {
        name: "insights".to_string(),
        description: "Analyze Claude Code session history and usage patterns".to_string(),
        allowed_tools: vec![
            "Bash".to_string(),
            "Read".to_string(),
            "Glob".to_string(),
            "Grep".to_string(),
        ],
        argument_hint: Some("<query>".to_string()),
        when_to_use: Some(
            "When the user wants to analyze their Claude Code usage, session history, or patterns"
                .to_string(),
        ),
        model: None,
        user_invocable: true,
        source: SkillSource::Builtin,
        skill_type: SkillType::Prompt,
        is_enabled: true,
        paths: vec![],
        prompt: INSIGHTS_PROMPT.to_string(),
        source_dir: None,
        disable_model_invocation: false,
        hooks: None,
        context: None,
        agent: None,
        version: None,
        tool_budget_tokens: None,
        content_hash: None,
    }
}

const INSIGHTS_PROMPT: &str = r#"# Session Insights & Usage Analysis

## Data Sources to Scan
- `~/.claude/projects/` — project-specific session data (JSON files)
- `~/.claude/sessions/` — global session history
- `~/.claude/sessions-index.json` — session index with metadata
- `~/.claude/settings.json` — user configuration
- Git log: `git log --all --oneline --since="30 days ago"` — recent commit patterns

## Analysis Process

### Step 1: Scan Sessions
Use Glob to find session JSON files, Read to parse them. Extract:
- Session timestamps, durations, message counts
- Token usage (input_tokens, output_tokens) per session
- Tool invocations and their success/failure
- Model used per session

### Step 2: Compute Metrics

**Token Usage & Cost:**
- Total input/output tokens across recent sessions
- Estimated cost: input at $5/MTok, output at $25/MTok (Opus rates)
- Most expensive sessions and why

**Tool Usage:**
- Frequency table: tool name, call count, success rate
- Average tool calls per session

**Session Patterns:**
- Average session duration and message count
- Most common session topics (inferred from first user message)

**Project Activity:**
- Files most frequently edited via Claude Code
- Commits with Co-Authored-By vs. manual commits: `git log --all --grep="Co-Authored-By"`

### Step 3: Generate Report

## Output Format

1. **At a Glance** — 3-5 key insights as bullet points
2. **Stats Table** — sessions analyzed, total messages, total hours, total commits
3. **What's Working** — patterns that are productive
4. **What's Slow** — areas where time/tokens are wasted
5. **Recommendations** — actionable suggestions

## Query
$ARGUMENTS
"#;

/// Returns the built-in debug skill.
pub fn debug_skill() -> Skill {
    Skill {
        name: "debug".to_string(),
        description: "Enable debug logging and diagnose issues".to_string(),
        allowed_tools: vec![
            "Bash".to_string(),
            "Read".to_string(),
            "Grep".to_string(),
        ],
        argument_hint: Some("<issue_description>".to_string()),
        when_to_use: Some(
            "When the user wants to enable debug logging or diagnose Claude Code issues"
                .to_string(),
        ),
        model: None,
        user_invocable: true,
        source: SkillSource::Builtin,
        skill_type: SkillType::Prompt,
        is_enabled: true,
        paths: vec![],
        prompt: DEBUG_PROMPT.to_string(),
        source_dir: None,
        disable_model_invocation: false,
        hooks: None,
        context: None,
        agent: None,
        version: None,
        tool_budget_tokens: None,
        content_hash: None,
    }
}

const DEBUG_PROMPT: &str = r#"# Debug — Diagnose Claude Code Issues

## Session Debug Log

Check for debug log at `~/.claude/debug/` — look for the most recent .txt or .log file.
Read the last 50 lines of the log file if it exists.

If no debug log exists: inform the user that debug logging was not active for prior messages.
Suggest they restart with `clauderust --debug` to capture full logs.

## Diagnostic Steps

1. **Read the debug log**: Grep for `[ERROR]` and `[WARN]` entries, stack traces, and failure patterns
2. **Check settings files**:
   - User settings: `~/.claude/settings.json`
   - Project settings: `.claude/settings.json` (in project root)
   - Project local settings: `~/.claude/projects/<hash>/settings.local.json`
3. **Check configuration state**:
   - API key: is `ANTHROPIC_API_KEY` set? (don't print the value)
   - Model: what model is configured?
   - Permission mode: what mode is active?
   - MCP servers: are any configured? Are they responding?
4. **Consider launching `claude-code-guide` subagent** if the issue relates to feature usage or configuration
5. **Explain findings in plain language** and suggest concrete fixes or next steps

## Common Issue Categories
- **Auth/API**: Invalid key, expired key, rate limits, billing issues
- **Config**: Malformed settings.json, conflicting settings tiers
- **Tools**: Permission denied, sandbox blocking, tool not found
- **MCP**: Server not responding, transport errors, OAuth failures
- **Performance**: Slow responses, high token usage, context too large

## Issue Description
$ARGUMENTS
"#;

/// Returns the built-in keybindings-help skill (user-invocable via /keybindings-help).
pub fn keybindings_help_skill() -> Skill {
    Skill {
        name: "keybindings-help".to_string(),
        description: "Help customize keyboard shortcuts, rebind keys, add chord bindings".to_string(),
        allowed_tools: vec!["Read".to_string(), "Edit".to_string()],
        argument_hint: None,
        when_to_use: Some("When the user wants to customize keyboard shortcuts, rebind keys, add chord bindings, or modify ~/.claude/keybindings.json".to_string()),
        model: None,
        user_invocable: true,
        source: SkillSource::Builtin,
        skill_type: SkillType::Prompt,
        is_enabled: true,
        paths: vec![],
        prompt: KEYBINDINGS_HELP_PROMPT.to_string(),
        source_dir: None,
        disable_model_invocation: false,
        hooks: None,
        context: None,
        agent: None,
        version: None,
        tool_budget_tokens: None,
        content_hash: None,
    }
}

const KEYBINDINGS_HELP_PROMPT: &str = r#"# Keybindings Customization

CRITICAL: Always read `~/.claude/keybindings.json` first (it may not exist yet).
Merge changes with existing bindings — NEVER replace the entire file.

## File Format

`~/.claude/keybindings.json`:
```json
{
  "$schema": "https://www.schemastore.org/claude-code-keybindings.json",
  "$docs": "https://code.claude.com/docs/en/keybindings",
  "bindings": [
    {
      "context": "Chat",
      "bindings": {
        "ctrl+e": "chat:externalEditor"
      }
    }
  ]
}
```

## Keystroke Syntax
- **Modifiers**: `ctrl`/`control`, `alt`/`opt`/`option`, `shift`, `meta`/`cmd`/`command`
- **Special keys**: `escape`/`esc`, `enter`/`return`, `tab`, `space`, `backspace`, `delete`, `up`, `down`, `left`, `right`
- **Combination**: `ctrl+k` (modifier + key)
- **Chords**: Space-separated sequences, e.g., `ctrl+k ctrl+s` (1-second timeout between keys)

## Unbinding
Set a key to `null` to remove its default binding:
```json
{ "ctrl+l": null }
```

## How Bindings Interact
- User bindings are **additive** (appended after defaults)
- To **move** a binding: unbind old key (set to null) + add new binding
- Only include a context section if you're changing something in that context

## Common Patterns
- **Rebind a key**: Set old key to `null`, add new key with the action
- **Add chord binding**: Use space-separated keys, e.g., `ctrl+k ctrl+c`

## Reserved Shortcuts (Cannot Be Rebound)
- `ctrl+c` (SIGINT), `ctrl+z` (SIGTSTP), `ctrl+d` (EOF)
- These are handled by the terminal and cannot be intercepted

## User Request
$ARGUMENTS
"#;

/// Returns the built-in claude-in-chrome skill.
pub fn claude_in_chrome_skill() -> Skill {
    Skill {
        name: "claude-in-chrome".to_string(),
        description: "Automate Chrome to click elements, fill forms, capture screenshots, read console logs".to_string(),
        allowed_tools: vec![
            "Bash".to_string(),
            "Read".to_string(),
            "mcp__claude-in-chrome__*".to_string(),
        ],
        argument_hint: Some("<url_or_instruction>".to_string()),
        when_to_use: Some(
            "When the user wants to automate browser actions or interact with web pages via Chrome"
                .to_string(),
        ),
        model: None,
        user_invocable: true,
        source: SkillSource::Builtin,
        skill_type: SkillType::Prompt,
        is_enabled: true,
        paths: vec![],
        prompt: CLAUDE_IN_CHROME_PROMPT.to_string(),
        source_dir: None,
        disable_model_invocation: false,
        hooks: None,
        context: None,
        agent: None,
        version: None,
        tool_budget_tokens: None,
        content_hash: None,
    }
}

const CLAUDE_IN_CHROME_PROMPT: &str = r#"# Chrome Browser Automation

You have access to Chrome browser automation tools via the `mcp__claude-in-chrome__*` MCP tools.

## Getting Started
CRITICAL: Call `mcp__claude-in-chrome__tabs_context_mcp` FIRST to get current browser tabs.
- Never reuse tab IDs from previous sessions
- Only reuse an existing tab if the user explicitly asks
- Otherwise create a new tab with `mcp__claude-in-chrome__tabs_create_mcp`
- Handle closed/invalid tabs by calling `tabs_context_mcp` for fresh IDs

## GIF Recording
Use `mcp__claude-in-chrome__gif_creator` for multi-step interactions:
- Capture extra frames before AND after actions for smooth playback
- Name meaningfully (e.g., "login_process.gif", "form_submission.gif")

## Console Debugging
Use `mcp__claude-in-chrome__read_console_messages` to read output:
- Use the `pattern` parameter with regex for filtering (e.g., pattern: "[MyApp]")

## Alerts & Dialogs — IMPORTANT
Do NOT trigger JavaScript alerts, confirms, prompts, or modal dialogs — they block all browser events and prevent extension commands.
- Avoid clicking buttons known to trigger dialogs
- Use `mcp__claude-in-chrome__javascript_tool` to check for and dismiss dialogs
- If accidentally triggered: inform the user they must manually dismiss in the browser

## Avoid Rabbit Holes
Stop if encountering:
- Unexpected complexity or tool failures after 2-3 attempts
- No response or unresponsive elements
- Page timeouts
Explain what was attempted, what went wrong, and ask how to proceed.
Do not keep retrying the same failing action.

## Safety
- Never submit payment forms or perform destructive actions without explicit confirmation
- Never store or transmit credentials found on pages
- Always report what actions were taken

## Task
$ARGUMENTS
"#;

/// Returns the built-in brief/summary skill.
pub fn brief_skill() -> Skill {
    Skill {
        name: "brief".to_string(),
        description: "Summarize the current conversation — key decisions, changes, and next steps"
            .to_string(),
        allowed_tools: vec![],
        argument_hint: Some("<optional_focus_topic>".to_string()),
        when_to_use: Some(
            "When the user asks for a summary, recap, or brief of the conversation".to_string(),
        ),
        model: None,
        user_invocable: true,
        source: SkillSource::Builtin,
        skill_type: SkillType::Prompt,
        is_enabled: true,
        paths: vec![],
        prompt: BRIEF_PROMPT.to_string(),
        source_dir: None,
        disable_model_invocation: false,
        hooks: None,
        context: None,
        agent: None,
        version: None,
        tool_budget_tokens: None,
        content_hash: None,
    }
}

const BRIEF_PROMPT: &str = r#"# Brief / Summary Skill

Produce a concise summary of the current conversation.

## Output Format

### Decisions Made
- List every decision or conclusion reached during the conversation.

### Code Changes
- List files modified, created, or deleted with a one-line description of each change.
- Note any commits created (hash + message).

### Open Issues
- List anything unresolved, blocked, or explicitly deferred.

### Next Steps
- List concrete action items that follow from the conversation.

## Guidelines
- Be factual — do not infer intent beyond what was stated.
- Use bullet points, not paragraphs.
- If a focus topic is provided, filter the summary to that topic only.
- Keep the total summary under 40 lines.

## Focus Topic
$ARGUMENTS
"#;

/// Returns the built-in compact skill (Local type, triggers compaction).
pub fn compact_skill() -> Skill {
    Skill {
        name: "compact".to_string(),
        description: "Compact the current conversation to reduce context size".to_string(),
        allowed_tools: vec![],
        argument_hint: Some("<optional_focus_topic>".to_string()),
        when_to_use: Some(
            "When the conversation is getting long and the user wants to compact/summarize it"
                .to_string(),
        ),
        model: None,
        user_invocable: true,
        source: SkillSource::Builtin,
        skill_type: SkillType::Local,
        is_enabled: true,
        paths: vec![],
        prompt: String::new(), // Local skill — no prompt, triggers compaction directly.
        source_dir: None,
        disable_model_invocation: false,
        hooks: None,
        context: None,
        agent: None,
        version: None,
        tool_budget_tokens: None,
        content_hash: None,
    }
}

/// Returns all built-in skills as a Vec for inspection.
pub fn list_builtin_skills() -> Vec<Skill> {
    vec![
        commit_skill(),
        simplify_skill(),
        batch_skill(),
        loop_skill(),
        claude_api_skill(),
        commit_push_pr_skill(),
        init_verifiers_skill(),
        insights_skill(),
        debug_skill(),
        keybindings_help_skill(),
        claude_in_chrome_skill(),
        brief_skill(),
        compact_skill(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::SkillSource;

    #[test]
    fn list_builtin_skills_returns_more_than_zero() {
        let skills = list_builtin_skills();
        assert!(!skills.is_empty());
    }

    #[test]
    fn all_builtin_skills_have_non_empty_name() {
        for skill in list_builtin_skills() {
            assert!(!skill.name.is_empty(), "Empty name for a skill");
        }
    }

    #[test]
    fn all_builtin_skills_have_non_empty_description() {
        for skill in list_builtin_skills() {
            assert!(
                !skill.description.is_empty(),
                "Empty description for skill: {}",
                skill.name
            );
        }
    }

    #[test]
    fn all_builtin_skills_are_enabled() {
        for skill in list_builtin_skills() {
            assert!(skill.is_enabled, "Skill not enabled: {}", skill.name);
        }
    }

    #[test]
    fn all_builtin_skills_have_builtin_source() {
        for skill in list_builtin_skills() {
            assert_eq!(
                skill.source,
                SkillSource::Builtin,
                "Skill {} has wrong source",
                skill.name
            );
        }
    }

    #[test]
    fn commit_skill_exists_and_has_arguments_in_prompt() {
        let skill = commit_skill();
        assert_eq!(skill.name, "commit");
        assert!(skill.prompt.contains("$ARGUMENTS"));
        assert!(skill.user_invocable);
    }

    #[test]
    fn compact_skill_is_local_type() {
        use crate::types::SkillType;
        let skill = compact_skill();
        assert_eq!(skill.name, "compact");
        assert_eq!(skill.skill_type, SkillType::Local);
        assert!(skill.user_invocable);
    }

    #[test]
    fn keybindings_help_skill_is_user_invocable() {
        let skill = keybindings_help_skill();
        assert!(skill.user_invocable);
    }

    #[test]
    fn most_builtin_skills_have_arguments_placeholder_in_prompt() {
        // All prompt-based skills (except compact which has empty prompt) should have $ARGUMENTS
        for skill in list_builtin_skills() {
            if !skill.prompt.is_empty() {
                assert!(
                    skill.prompt.contains("$ARGUMENTS"),
                    "Skill '{}' prompt does not contain $ARGUMENTS",
                    skill.name
                );
            }
        }
    }

    #[test]
    fn commit_push_pr_skill_name_correct() {
        let skill = commit_push_pr_skill();
        assert_eq!(skill.name, "commit-push-pr");
    }

    #[test]
    fn debug_skill_exists() {
        let skill = debug_skill();
        assert_eq!(skill.name, "debug");
        assert!(!skill.description.is_empty());
    }

    #[test]
    fn insights_skill_has_argument_hint() {
        let skill = insights_skill();
        assert!(skill.argument_hint.is_some());
    }
}
