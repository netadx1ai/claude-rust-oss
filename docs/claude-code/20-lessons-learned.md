# Lessons Learned: Claude Code Rust Parity Sprint

**Date:** 2026-03-18

## What worked well

### Parallel agent swarms
- 5 agents running simultaneously cut wall time by ~5x vs sequential
- Non-overlapping file assignment is critical — plan it before launching
- `isolation: "worktree"` parameter prevents git conflicts between agents
- Agents write to absolute paths in the main repo regardless of worktree isolation — changes land in master working tree automatically

### Spec-driven development
- Requirements → Design → Tasks decomposition forced clear scope boundaries
- `.kiro/specs/` directory as single source of truth for each feature domain
- Master plan with scope boundaries table prevented agents from stepping on each other

### Pre-flight git commit
- Must have a HEAD commit before using `isolation: "worktree"` — fails with "git rev-parse failed" otherwise
- Stage and commit everything before launching a swarm

## What to improve

### Agent output file paths
- Agents don't self-report their worktree branch in their result text
- Future: instruct agents to print their branch name at the end of their response

### Dependency conflicts
- Multiple agents adding overlapping fields (e.g. `token_saver`, `mcp_manager`) to the same struct caused minor collision — one agent fixed the other's work
- Solution: pre-allocate struct fields before launching agents, or assign one "struct owner" per struct

### Build verification per agent
- Each agent ran `cargo build` in its worktree, but those builds may not reflect changes from other agents
- Final `cargo build` in master is the real gate — always run it after merging all worktrees

### Memorix not always available
- MCP server tools (memorix) may not be available in all sessions
- Fall back to file-based memory (`/Users/.../.claude/projects/.../memory/`) when MCP is unavailable

## Key technical discoveries

- `read.rs`, `edit.rs` already had binary detection and CRLF — re-verified rather than re-implemented
- `events.rs` already had `TurnStarted` — TTFT agent only needed to wire up timing
- `ignore` crate was already in workspace deps (used by grep) — no new dep needed for glob
- P-256 / DPoP: use `p256::elliptic_curve::rand_core::OsRng` directly to avoid `rand_core` version mismatch with workspace `rand = "0.9"`
