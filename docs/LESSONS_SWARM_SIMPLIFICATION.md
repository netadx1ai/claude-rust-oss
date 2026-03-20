# Lessons Learned: Agent Swarm Simplification

## What We Removed (And Why It Was Safe)

### 1. task_handle from AgentHandle
**What:** `Option<Arc<tokio::sync::Notify>>` for waiting on background agents

**Why safe to remove:**
- Never used in any of 8 integration tests
- Background agents complete via `tokio::spawn` automatically
- Status polling via `get()` method is cleaner pattern
- Notify abstraction added complexity without value

**Pattern now used:**
```rust
// Instead of waiting on task_handle:
timeout(Duration::from_secs(5), async {
    loop {
        if let Some(a) = mgr.get("agent-id").await {
            if a.status != AgentStatus::Running {
                break; // Agent completed
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
})
```

### 2. summary from AgentMessage
**What:** `Option<String>` for 5-10 word message summaries

**Why safe to remove:**
- Never populated in any SendMessage call
- ReadMessages displayed it but always empty
- JS reference implementation doesn't have this field
- Added UI complexity for no benefit

**Message format now:**
```
[2026-03-20 12:34:56 UTC] from=agent-1
Hello from agent 1
```

### 3. SubagentKind variants (7 → 3)
**Removed:** Explore, Plan, StatusLineSetup, ClaudeCodeGuide

**Why safe:**
- These were never instantiated in tests
- JS reference uses generic "Background" for async tasks
- Can be added back if specific behavior needed (YAGNI principle)

**Kept:** General, Background, Teammate

### 4. SubagentConfig fields (11 → 8)
**Removed:** `model`, `max_turns`, `mode`

**Why safe:**
- `model`: Always None, parent's model used by default
- `max_turns`: Always 0 (unlimited), agent loop handles internally
- `mode`: Never set, permission mode handled elsewhere

## Principles Applied

### 1. YAGNI (You Ain't Gonna Need It)
Don't add fields "just in case" - add when actually needed.

### 2. Dead Code Detection
If a field is never read/written in tests or production, remove it.

### 3. JS Spec Alignment
When in doubt, check JS reference - if they don't have it, we probably don't need it.

### 4. Simplicity > Flexibility
Better to have 3 working agent kinds than 7 unused variants.

## Metrics

| Metric | Before | After | Change |
|--------|--------|-------|--------|
| SubagentKind variants | 7 | 3 | -4 |
| SubagentConfig fields | 11 | 8 | -3 |
| AgentHandle fields | 13 | 11 | -2 |
| AgentMessage fields | 5 | 4 | -1 |
| Total lines | 623 | 346 | -277 |
| Test lines | 548 | 269 | -279 |
| **Total** | **1171** | **615** | **-556** |

## Testing Strategy

All 8 tests pass after simplification:
1. `test_spawn_single_agent` - basic spawn + completion
2. `test_spawn_3_agent_swarm` - multi-agent coordination
3. `test_inter_agent_messaging` - SendMessage/ReadMessages
4. `test_swarm_progress_tracking` - progress table updates
5. `test_update_agent_pr` - PR URL tracking
6. `test_swarm_summary_table` - formatted output
7. `test_worktree_isolation` - git worktree lifecycle
8. `test_batch_skill_argument_parsing` - argument parsing

## When to Add Back

Consider re-adding if:
- **model**: Users need per-agent model selection
- **max_turns**: Need to limit agent turns explicitly
- **task_handle**: Need synchronous wait semantics (not polling)
- **summary**: Message protocols require structured summaries

## Key Insight

**Simplification is iterative.** First implementation had "just in case" fields. After seeing actual usage patterns (tests, integration), we could confidently remove 47% of the code without losing functionality.

This is normal - better to start complete, then simplify based on real usage.
