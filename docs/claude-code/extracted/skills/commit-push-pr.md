# Skill: commit-push-pr

## Metadata
- **Name**: `commit-push-pr`
- **Type**: `prompt`
- **Description**: Commit, push, and open a PR
- **Allowed Tools**: `Bash(git checkout --branch:*)`, `Bash(git checkout -b:*)`, `Bash(git add:*)`, `Bash(git status:*)`, `Bash(git push:*)`, `Bash(git commit:*)`, `Bash(gh pr create:*)`, `Bash(gh pr edit:*)`, `Bash(gh pr view:*)`, `Bash(gh pr merge:*)`, `ToolSearch`, `mcp__slack__send_message`, `mcp__claude_ai_Slack__slack_send_message`
- **Source**: `builtin`
- **Context**: `fork`
- **Is Hidden**: `false`
- **Progress Message**: "creating commit and PR"

## Full Prompt Text

```
[DYNAMIC: optional internal-only Anthropic preamble, empty for external users]

## Context

- `SAFEUSER`: [DYNAMIC: process.env.SAFEUSER]
- `whoami`: [DYNAMIC: process.env.USER]
- `git status`: !`git status`
- `git diff HEAD`: !`git diff HEAD`
- `git branch --show-current`: !`git branch --show-current`
- `git diff [DYNAMIC: main-branch]...HEAD`: !`git diff [DYNAMIC: main-branch]...HEAD`
- `gh pr view --json number 2>/dev/null || true`: !`gh pr view --json number 2>/dev/null || true`

## Git Safety Protocol

- NEVER update the git config
- NEVER run destructive/irreversible git commands (like push --force, hard reset, etc) unless the user explicitly requests them
- NEVER skip hooks (--no-verify, --no-gpg-sign, etc) unless the user explicitly requests it
- NEVER run force push to main/master, warn the user if they request it
- Do not commit files that likely contain secrets (.env, credentials.json, etc)
- Never use git commands with the -i flag (like git rebase -i or git add -i) since they require interactive input which is not supported

## Your task

Analyze all changes that will be included in the pull request, making sure to look at all relevant commits (NOT just the latest commit, but ALL commits that will be included in the pull request from the git diff [DYNAMIC: main-branch]...HEAD output above).

Based on the above changes:
1. Create a new branch if on [DYNAMIC: main-branch] (use SAFEUSER from context above for the branch name prefix, falling back to whoami if SAFEUSER is empty, e.g., `username/feature-name`)
2. Create a single commit with an appropriate message using heredoc syntax[DYNAMIC: attribution instruction if configured]:
```
git commit -m "$(cat <<'EOF'
Commit message here.[DYNAMIC: attribution trailer]
EOF
)"
```
3. Push the branch to origin
4. If a PR already exists for this branch (check the gh pr view output above), update the PR title and body using `gh pr edit` to reflect the current diff[DYNAMIC: " (and add `--add-reviewer anthropics/claude-code`)" for Anthropic internal]. Otherwise, create a pull request using `gh pr create` with heredoc syntax for the body[DYNAMIC: " and `--reviewer anthropics/claude-code`" for Anthropic internal].
   - IMPORTANT: Keep PR titles short (under 70 characters). Use the body for details.
```
gh pr create --title "Short, descriptive title" --body "$(cat <<'EOF'
## Summary
<1-3 bullet points>

## Test plan
[Bulleted markdown checklist of TODOs for testing the pull request...]

## Changelog
<!-- CHANGELOG:START -->
[If this PR contains user-facing changes, add a changelog entry here. Otherwise, remove this section.]
<!-- CHANGELOG:END -->
[DYNAMIC: PR attribution text from settings]
EOF
)"
```

You have the capability to call multiple tools in a single response. You MUST do all of the above in a single message.

5. After creating/updating the PR, check if the user's CLAUDE.md mentions posting to Slack channels. If it does, use ToolSearch to search for "slack send message" tools. If ToolSearch finds a Slack tool, ask the user if they'd like you to post the PR URL to the relevant Slack channel. Only post if the user confirms. If ToolSearch returns no results or errors, skip this step silently—do not mention the failure, do not attempt workarounds, and do not try alternative approaches.

Return the PR URL when you're done, so the user can see it.
```

### Dynamic Parts

- `[DYNAMIC: main-branch]` - Detected via `iT()` (git main branch detection), typically `main` or `master`
- `[DYNAMIC: attribution trailer]` - From `settings.attribution.commit`, default: `Co-Authored-By: Claude Opus 4.6 <noreply@anthropic.com>`
- `[DYNAMIC: PR attribution]` - From `settings.attribution.pr`, default: emoji + "Generated with Claude Code" link
- `[DYNAMIC: Anthropic internal additions]` - Reviewer flags and Slack integration hints, only for Anthropic employees
- If the user provides additional arguments, they are appended under `## Additional instructions from user`
- The `B3q` function checks for custom PR body template from settings
