//! Built-in skill prompts shipped with Claude Code.

use crate::types::{Skill, SkillSource, SkillType};

/// Returns the built-in git commit skill.
pub fn commit_skill() -> Skill {
    Skill {
        name: "commit".to_string(),
        description: "Create a git commit with a well-crafted message".to_string(),
        allowed_tools: vec![
            "Bash".to_string(),
            "Read".to_string(),
        ],
        argument_hint: Some("-m 'optional message'".to_string()),
        when_to_use: Some(
            "When the user asks to commit changes, create a PR, or save their work".to_string(),
        ),
        model: None,
        user_invocable: true,
        source: SkillSource::Builtin,
        skill_type: SkillType::Prompt,
        is_enabled: true,
        paths: vec![],
        prompt: COMMIT_PROMPT.to_string(),
    }
}

const COMMIT_PROMPT: &str = r#"# Git Commit Skill

Only create commits when requested by the user. If unclear, ask first.

## Git Safety Protocol
- NEVER update the git config
- NEVER run destructive git commands (push --force, reset --hard, checkout ., restore ., clean -f, branch -D) unless the user explicitly requests these actions
- NEVER skip hooks (--no-verify, --no-gpg-sign, etc) unless the user explicitly requests it
- NEVER run force push to main/master — warn the user if they request it
- CRITICAL: Always create NEW commits rather than amending, unless the user explicitly requests a git amend. When a pre-commit hook fails, the commit did NOT happen — so --amend would modify the PREVIOUS commit, destroying work. Instead: fix the issue, re-stage, create a NEW commit.
- When staging files, prefer adding specific files by name rather than `git add -A` or `git add .`, which can accidentally include secrets (.env, credentials) or large binaries.

## Steps

1. **Gather context** — run these in parallel:
   - `git status` (never use -uall flag)
   - `git diff` and `git diff --staged` to see all changes
   - `git log --oneline -5` to match the repo's commit message style

2. **Analyze changes** — look at ALL staged and unstaged changes:
   - Classify: new feature, enhancement, bug fix, refactoring, test, docs, chore
   - Ensure "add" means wholly new, "update" means enhancement, "fix" means bug fix
   - Do NOT commit files that likely contain secrets (.env, credentials.json, etc.)

3. **Draft commit message**:
   - One-line summary (imperative mood, under 72 chars) focusing on the "why"
   - Optional body paragraph for complex changes
   - End with: `Co-Authored-By: Claude <noreply@anthropic.com>`

4. **Stage and commit**:
   - Stage specific files by name
   - Use a HEREDOC for the message to preserve formatting:
     ```
     git commit -m "$(cat <<'EOF'
     commit message here

     Co-Authored-By: Claude <noreply@anthropic.com>
     EOF
     )"
     ```

5. **Verify** — run `git status` after commit to confirm success.

6. **If pre-commit hook fails**: fix the issue, re-stage, and create a NEW commit (never amend).

## Arguments
$ARGUMENTS
"#;

/// Returns the built-in code simplification/review skill.
pub fn simplify_skill() -> Skill {
    Skill {
        name: "simplify".to_string(),
        description: "Review code for simplification opportunities".to_string(),
        allowed_tools: vec![
            "Read".to_string(),
            "Grep".to_string(),
            "Glob".to_string(),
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
    }
}

const SIMPLIFY_PROMPT: &str = r#"# Code Simplification Skill

Review the specified code for simplification opportunities.

## Guidelines
- Look for overly complex logic that can be simplified
- Identify dead code or unused variables
- Suggest more idiomatic patterns for the language
- Look for duplicated code that could be extracted
- Check for unnecessary abstractions
- Prefer readability over cleverness
- Do NOT make changes unless asked; only report findings

## Target
$ARGUMENTS
"#;

/// Returns the built-in batch/parallel worktree skill.
pub fn batch_skill() -> Skill {
    Skill {
        name: "batch".to_string(),
        description: "Run tasks in parallel using git worktrees".to_string(),
        allowed_tools: vec![
            "Bash".to_string(),
            "Read".to_string(),
            "Edit".to_string(),
            "Write".to_string(),
        ],
        argument_hint: Some("<task_description>".to_string()),
        when_to_use: Some(
            "When the user wants to perform multiple independent tasks in parallel".to_string(),
        ),
        model: None,
        user_invocable: true,
        source: SkillSource::Builtin,
        skill_type: SkillType::Prompt,
        is_enabled: true,
        paths: vec![],
        prompt: BATCH_PROMPT.to_string(),
    }
}

const BATCH_PROMPT: &str = r#"# Batch Processing Skill

Run a prompt across multiple files or targets in parallel, using git worktrees for isolation.

## Argument Format
`<prompt> <file_glob_or_list>`

Examples:
- `/batch "add docstrings" src/**/*.rs`
- `/batch "convert to TypeScript" src/utils/*.js src/helpers/*.js`
- `/batch "fix lint errors" $(git diff --name-only)`

## Process

1. **Parse targets**: Expand globs and collect the list of files/targets.
2. **Validate**: Ensure all targets exist. Report missing files and skip them.
3. **Plan sub-tasks**: Create one sub-task per file. Each sub-task gets:
   - The user's prompt
   - The specific file path as context
4. **Execute in parallel**:
   - Use the Agent tool with `isolation: "worktree"` for each sub-task
   - Each agent works on an isolated copy of the repo
   - Run up to 4 agents concurrently (avoid overwhelming the system)
5. **Collect results**:
   - For each sub-task, note: file path, success/failure, summary of changes
   - If a worktree agent made changes, report its branch name
6. **Report**:
   - Print a summary table: `| File | Status | Summary |`
   - List any failures with error details
   - Suggest next steps (e.g., "run `/batch merge` to merge all branches")

## Error Handling
- If a sub-task fails, continue with remaining tasks (do not abort batch)
- Report all failures at the end
- Clean up worktrees even on failure

## Safety
- Never modify the main working tree directly — all changes happen in worktrees
- The user must explicitly merge results back

## Tasks
$ARGUMENTS
"#;

/// Returns the built-in loop/recurring interval skill.
pub fn loop_skill() -> Skill {
    Skill {
        name: "loop".to_string(),
        description: "Run a recurring task at intervals".to_string(),
        allowed_tools: vec![
            "Bash".to_string(),
            "Read".to_string(),
        ],
        argument_hint: Some("<interval> <command>".to_string()),
        when_to_use: Some(
            "When the user wants to run a command repeatedly at intervals".to_string(),
        ),
        model: None,
        user_invocable: true,
        source: SkillSource::Builtin,
        skill_type: SkillType::Prompt,
        is_enabled: true,
        paths: vec![],
        prompt: LOOP_PROMPT.to_string(),
    }
}

const LOOP_PROMPT: &str = r#"# Loop Skill

Run a prompt or slash command on a recurring interval.

## Argument Format
`<interval> <command_or_prompt>`

Examples:
- `/loop 5m /commit` — commit every 5 minutes
- `/loop 10s cargo test` — run tests every 10 seconds
- `/loop 1h check deploy status` — check deploy hourly
- `/loop /status` — defaults to 10m interval

## Interval Parsing
- `Ns` or `Nsec` — seconds
- `Nm` or `Nmin` — minutes
- `Nh` or `Nhr` — hours
- If no interval is recognized, default to **10 minutes**
- If the first argument looks like a slash command (starts with `/`), treat it as the command with default interval

## Execution Loop

For each iteration:
1. Print `[iteration N] [HH:MM:SS]` header
2. Execute the command (run it as a prompt or invoke the slash command)
3. Print a one-line result summary
4. Sleep for the specified interval
5. Repeat

## Stopping Conditions
- The user presses Ctrl+C or sends an interrupt
- A maximum of 100 iterations (safety limit)
- The command fails 3 consecutive times

## Output
After stopping, print a summary:
- Total iterations completed
- Total elapsed time
- Notable results or state changes across iterations

## Configuration
$ARGUMENTS
"#;

/// Returns the built-in Claude API help skill.
pub fn claude_api_skill() -> Skill {
    Skill {
        name: "claude-api".to_string(),
        description: "Help with Anthropic API usage and integration".to_string(),
        allowed_tools: vec![
            "Read".to_string(),
            "Grep".to_string(),
        ],
        argument_hint: Some("<question>".to_string()),
        when_to_use: Some(
            "When the user asks about the Anthropic API, Claude models, or SDK usage".to_string(),
        ),
        model: None,
        user_invocable: true,
        source: SkillSource::Builtin,
        skill_type: SkillType::Prompt,
        is_enabled: true,
        paths: vec![],
        prompt: CLAUDE_API_PROMPT.to_string(),
    }
}

const CLAUDE_API_PROMPT: &str = r#"# Claude API Skill

Provide guidance on using the Anthropic API and Claude models.

## Knowledge Areas
- Messages API (create, stream)
- Tool use / function calling
- Vision / multimodal inputs
- Extended thinking
- Prompt caching
- Batch API
- Model selection and capabilities
- SDK usage (Python, TypeScript)
- Error handling and rate limits

## Question
$ARGUMENTS
"#;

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
    }
}

const COMMIT_PUSH_PR_PROMPT: &str = r#"# Commit, Push & Pull Request Skill

Perform the full workflow: create a commit, push to remote, and open a pull request.

## Git Safety Protocol
- NEVER update the git config
- NEVER run destructive git commands unless the user explicitly requests them
- NEVER skip hooks (--no-verify, --no-gpg-sign, etc) unless the user explicitly requests it
- NEVER force push to main/master
- CRITICAL: Always create NEW commits rather than amending

## Steps
1. Run `git status` and `git diff` to see all changes
2. Run `git log --oneline -5` to see recent commit style
3. Stage relevant files and create the commit with a well-crafted message
4. Push the branch to the remote with `git push -u origin <branch>`
5. Create a pull request using `gh pr create` with:
   - A concise title (under 70 characters)
   - A body with ## Summary and ## Test plan sections
6. Return the PR URL

## Arguments
$ARGUMENTS
"#;

/// Returns the built-in init-verifiers skill.
pub fn init_verifiers_skill() -> Skill {
    Skill {
        name: "init-verifiers".to_string(),
        description: "Create verification skills for CI checks".to_string(),
        allowed_tools: vec![
            "TodoWrite".to_string(),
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
    }
}

const INIT_VERIFIERS_PROMPT: &str = r#"# Init Verifiers Skill

Create verification skills that can be used to validate code changes against CI checks.

## Process
1. Analyze the project structure to identify CI/CD configuration files
2. Parse CI configuration to extract check commands (lint, test, type-check, build)
3. Create a verification skill for each identified check
4. Register the skills so they can be used by other workflows

## Guidelines
- Look for common CI configs: .github/workflows/, .circleci/, Jenkinsfile, etc.
- Extract the actual commands used in CI steps
- Create skills that mirror what CI does locally
- Each verifier should run the relevant subset of checks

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
    }
}

const INSIGHTS_PROMPT: &str = r#"# Insights Skill

Analyze Claude Code session history and usage patterns.

## Data Sources
- `~/.claude/projects/` — project-specific session data
- `~/.claude/sessions/` — global session history (if present)
- `~/.claude/settings.json` — user configuration
- Git log of the current repository — commit frequency and patterns

## Analysis Categories

### Token Usage & Cost
- Total input/output tokens across recent sessions
- Cost per session and cumulative cost
- Token usage trends (increasing, stable, decreasing)
- Most expensive sessions and why

### Tool Usage
- Most frequently used tools (Bash, Read, Edit, Grep, etc.)
- Tool success/failure rates
- Average tool calls per session

### Skill Usage
- Most invoked slash commands and skills
- Common workflows (e.g., edit → test → commit)

### Session Patterns
- Average session duration and message count
- Peak usage times (by hour/day if timestamps available)
- Session topics and categories

### Project Activity
- Files most frequently modified via Claude Code
- Commits created by Claude Code vs. manual commits (look for Co-Authored-By)

## Output Format

Present findings as:
1. **Summary** — 3-5 key insights in bullet points
2. **Tables** — formatted data tables for detailed metrics
3. **Recommendations** — actionable suggestions based on patterns

## Process
1. Scan data sources using Glob and Read tools
2. Parse JSON session files and extract metrics
3. Aggregate across sessions
4. Format and present results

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
    }
}

const DEBUG_PROMPT: &str = r#"# Debug Skill

Enable debug logging and diagnose Claude Code issues.

## Capabilities
- Enable verbose/debug logging for the current session
- Inspect configuration loading and resolution
- Check tool permissions and MCP server connectivity
- Diagnose common issues (auth, rate limits, tool failures)
- Review recent error logs

## Process
1. Identify the issue category (config, auth, tools, MCP, performance)
2. Enable relevant debug logging
3. Inspect logs and configuration state
4. Report findings and suggest fixes

## Issue
$ARGUMENTS
"#;

/// Returns the built-in keybindings-help skill (hidden, not user-invocable).
pub fn keybindings_help_skill() -> Skill {
    Skill {
        name: "keybindings-help".to_string(),
        description: "Keybinding customization guidance".to_string(),
        allowed_tools: vec![],
        argument_hint: None,
        when_to_use: None,
        model: None,
        user_invocable: false,
        source: SkillSource::Builtin,
        skill_type: SkillType::Prompt,
        is_enabled: true,
        paths: vec![],
        prompt: KEYBINDINGS_HELP_PROMPT.to_string(),
    }
}

const KEYBINDINGS_HELP_PROMPT: &str = r#"# Keybindings Help

Claude Code supports customizable keybindings. You can configure them in your settings.

## Default Keybindings
- Ctrl+C: Cancel current operation
- Ctrl+D: Exit Claude Code
- Ctrl+L: Clear screen
- Up/Down: Navigate history
- Tab: Accept autocomplete suggestion
- Esc: Dismiss suggestion / cancel

## Customization
Keybindings can be customized in `~/.claude/settings.json` under the `keybindings` key.

Each keybinding entry has:
- `key`: The key combination (e.g., "ctrl+k", "alt+enter")
- `command`: The command to execute
- `when`: Optional context condition

## Arguments
$ARGUMENTS
"#;

/// Returns the built-in claude-in-chrome skill.
pub fn claude_in_chrome_skill() -> Skill {
    Skill {
        name: "claude-in-chrome".to_string(),
        description: "Browser automation via Chrome extension".to_string(),
        allowed_tools: vec![
            "Bash".to_string(),
            "Read".to_string(),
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
    }
}

const CLAUDE_IN_CHROME_PROMPT: &str = r#"# Claude in Chrome Skill

Automate browser interactions using Chrome DevTools Protocol (CDP).

## Prerequisites
- Google Chrome or Chromium must be running with remote debugging enabled:
  `chrome --remote-debugging-port=9222`
- OR: the Claude Code Chrome extension must be installed and connected

## Capabilities
- Navigate to URLs and wait for page load
- Read page content (DOM text, HTML structure)
- Fill forms, click buttons, submit forms
- Take screenshots (full page or element)
- Execute JavaScript in the page context
- Extract structured data from tables, lists, etc.
- Handle authentication (cookies, local storage)

## Process

1. **Connect**: Attach to Chrome via CDP on localhost:9222
2. **Navigate**: Go to the target URL, wait for `networkIdle`
3. **Interact**: Perform the requested actions using JavaScript evaluation:
   - Click: `document.querySelector('selector').click()`
   - Fill: `document.querySelector('input').value = 'text'`
   - Read: `document.querySelector('selector').textContent`
   - Screenshot: use CDP `Page.captureScreenshot`
4. **Extract**: Parse the results and return structured data
5. **Report**: Summarize what was done and any data extracted

## Error Handling
- If Chrome is not running or CDP is unavailable, instruct the user how to start it
- If a selector is not found, wait up to 5 seconds and retry before failing
- If a page takes longer than 30 seconds to load, report a timeout

## Safety
- Never submit payment forms or perform destructive actions without explicit confirmation
- Never store or transmit credentials found on pages
- Always report what actions were taken

## Instructions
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
    fn keybindings_help_skill_is_not_user_invocable() {
        let skill = keybindings_help_skill();
        assert!(!skill.user_invocable);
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
