# Lessons Learned: Agent Swarm Simplification & Restoration

## Summary

We simplified the agent swarm implementation by removing unused fields, then restored them when we realized they enable important functionality per the JS spec.

## What We Removed (And Why It Was Safe At The Time)

### 1. task_handle from AgentHandle
**What:** `Option<Arc<tokio::sync::Notify>>` for waiting on background agents

**Why removed:** Never used in tests, status polling seemed cleaner

**Why restored:** 
- Enables proper async wait semantics via `Notify::notified().await`
- More efficient than polling loop (no CPU waste)
- Required for synchronous workflows

**Pattern now:**
```rust
// Efficient async wait
if let Some(notify) = handle.task_handle {
    notify.notified().await; // Wait for completion
}
```

### 2. summary from AgentMessage
**What:** `Option<String>` for 5-10 word message summaries

**Why removed:** Never populated in initial tests

**Why restored:**
- JS spec uses summaries for message protocols
- Enables structured communication: shutdown_request, plan_approval, etc.
- ReadMessages displays summary for quick scanning

**Pattern now:**
```
[2026-03-20 12:34:56 UTC] from=agent-1 [shutdown_request]
Please complete current task and shut down.
```

### 3. SubagentKind variants (3 → 5)
**Restored:** Explore, Plan

**Why restored:**
- JS spec defines specialized agent kinds
- Explore: read-only tools for research
- Plan: produces structured plans with TodoWrite
- Enables tool restrictions per agent type

### 4. SubagentConfig fields (8 → 11)
**Restored:** `model`, `max_turns`, `mode`

**Why restored:**
- `model`: per-agent model selection (e.g., opus for planning, sonnet for tasks)
- `max_turns`: explicit turn limits to prevent runaway agents
- `mode`: permission mode control (plan mode, etc.)

## Principles Applied

### 1. YAGNI vs JS Spec Alignment
Initial simplification followed YAGNI (remove unused). Restoration followed JS spec alignment (implement full spec).

**Lesson:** Check JS reference BEFORE removing - may be required for spec compliance.

### 2. Test Coverage Reveals Usage
Initial tests didn't use advanced features. After adding comprehensive tests, we saw the need for:
- `task_handle` for efficient waiting
- `summary` for message protocols
- Specialized agent kinds

**Lesson:** Write tests first, then simplify - tests reveal what's actually needed.

### 3. Iterative Refinement
First pass: remove complexity. Second pass: restore what enables real functionality.

**Lesson:** Simplification is iterative - expect to adjust based on real usage patterns.

## Metrics

| Metric | Original | Simplified | Restored |
|--------|----------|------------|----------|
| SubagentKind variants | 7 | 3 | 5 |
| SubagentConfig fields | 11 | 8 | 11 |
| AgentHandle fields | 13 | 11 | 13 |
| AgentMessage fields | 5 | 4 | 5 |
| Total lines (lib.rs) | 623 | 346 | 501 |
| Test lines | 548 | 269 | 291 |
| Tests passing | 9 | 8 | 12 |

## Final Architecture

```
SubagentKind:
├── General      - full toolset
├── Explore      - read-only (Research)
├── Plan         - planning with TodoWrite
├── Background   - async execution
└── Teammate     - swarm member with messaging

SubagentConfig:
├── kind: SubagentKind
├── prompt: String
├── cwd: PathBuf
├── model: Option<String>     ← per-agent model
├── use_worktree: bool
├── max_turns: u32            ← turn limit
├── agent_id: String
├── name: Option<String>
├── team_name: Option<String>
├── mode: Option<String>      ← permission mode
└── run_in_background: bool

AgentHandle:
├── id, kind, cwd, worktree_path, status, output
├── task_handle: Option<Arc<Notify>>  ← async wait
├── name, team_name, started_at, completed_at, pr_url
└── ...

AgentMessage:
├── from, to, message
├── summary: Option<String>           ← protocol hints
└── timestamp
```

## Key Insights

### 1. Fields Enable Patterns
- `task_handle` → async wait pattern (not polling)
- `summary` → structured message protocols
- `model` → per-agent model optimization
- `max_turns` → runaway agent prevention
- `mode` → permission control

### 2. JS Spec Is The Guide
When in doubt, check JS reference:
- If they have it → probably needed
- If they don't → candidate for removal

### 3. Tests Drive Decisions
- Initial tests: didn't use advanced features → removed
- Comprehensive tests: revealed real needs → restored

## When To Remove vs Keep

**Remove when:**
- Never used in tests OR production
- JS reference doesn't have it
- Adds complexity without enabling patterns

**Keep when:**
- Enables important patterns (async wait, protocols)
- JS reference has it
- Provides escape hatches (model selection, turn limits)
- Future-proofing for known requirements

## Conclusion

Simplification is valuable, but must balance against:
- JS spec compliance
- Pattern enablement
- Real usage needs

**Net result:** 5 agent kinds, 11 config fields, 13 handle fields, 5 message fields - aligned with JS spec and real usage.
