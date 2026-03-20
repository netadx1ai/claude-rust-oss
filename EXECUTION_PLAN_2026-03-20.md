# Gap Closure Execution Plan

**Date:** 2026-03-20
**Based on:** GAP_ANALYSIS_2026-03-20_MOCK_STUBS.md

---

## Phase 1: Critical Fixes (Day 1)

### Task 1.1: Wire Skill Registry in Agent Loop
**Priority:** P0 | **Estimate:** 30 min | **Owner:** Core Team

**Steps:**
1. Import `register_builtin_skills` and `SkillRegistry` in `agent_loop.rs`
2. Change `skill_registry: None` to `skill_registry: Some(Arc::new(register_builtin_skills()))`
3. Add skill registry loading from user/project directories
4. Test: Run agent, verify Skill tool works

**Files:**
- `crates/claude-core/src/agent_loop.rs`

**Acceptance Criteria:**
- [ ] `Skill` tool can be called by the model
- [ ] Built-in skills (`/commit`, `/compact`, etc.) are available
- [ ] User skills from `~/.claude/skills/` are loaded
- [ ] Project skills from `.claude/skills/` are loaded

---

### Task 1.2: Fix Panic Assertions in Production Code
**Priority:** P0 | **Estimate:** 4 hours | **Owner:** Core Team

**Steps:**
1. Replace `panic!()` with `Result::Err()` in:
   - `relay.rs` - Event variant matching
   - `turn.rs` - Turn outcome matching
   - `attachments.rs` - Content block matching
   - `compaction.rs` - Content block matching
2. Update function signatures to return `Result<>`
3. Propagate errors with `?` operator
4. Add tests for edge cases

**Files:**
- `crates/claude-core/src/relay.rs`
- `crates/claude-core/src/turn.rs`
- `crates/claude-core/src/attachments.rs`
- `crates/claude-core/src/compaction.rs`

**Acceptance Criteria:**
- [ ] Zero `panic!()` in production code paths
- [ ] All tests pass
- [ ] Error messages are descriptive
- [ ] No regression in existing functionality

---

### Task 1.3: Fix SkillTool User Interaction
**Priority:** P1 | **Estimate:** 2 hours | **Owner:** Skills Team

**Steps:**
1. Populate `skill_dir` from skill's source directory
2. Add `AskUserQuestion` integration to skill execution
3. Support interactive skill workflows

**Files:**
- `crates/claude-tools/src/skill.rs`
- `crates/claude-skills/src/execution.rs`

**Acceptance Criteria:**
- [ ] `skill_dir` is populated when skill is loaded
- [ ] Skills can request user input via `AskUserQuestion`
- [ ] Interactive skills work end-to-end

---

## Phase 2: Advanced Features (Day 2-3)

### Task 2.1: Implement A2A Protocol
**Priority:** P0 | **Estimate:** 6 hours | **Owner:** Core Team

**Steps:**
1. Create real `AgentLoop` instance in `run_agent()`
2. Wire conversation state transfer
3. Handle tool calls from sub-agents
4. Implement result aggregation
5. Add streaming support in `run_agent_streaming()`

**Files:**
- `crates/claude-core/src/a2a.rs`

**Acceptance Criteria:**
- [ ] Sub-agents execute real tasks
- [ ] Tool calls work in sub-agents
- [ ] Results are properly aggregated
- [ ] SSE streaming works for `tasks/sendSubscribe`

---

### Task 2.2: Implement Skill Workflows
**Priority:** P0 | **Estimate:** 2-3 days per skill | **Owner:** Skills Team

**Sub-task 2.2.1: `/commit` Skill**
- Add git2 dependency
- Implement git status/diff operations
- Add commit message generation
- Wire commit execution in agent loop

**Sub-task 2.2.2: `/loop` Skill**
- Implement task scheduler in `claude-core`
- Add recurring task execution
- Add persistence for scheduled tasks
- Create cancellation support

**Sub-task 2.2.3: `/batch` Skill**
- Add git worktree support
- Implement parallel task execution
- Add result aggregation
- Implement cleanup on failure

**Files:**
- `crates/claude-skills/src/builtin/commit.rs` (new)
- `crates/claude-skills/src/builtin/loop.rs` (new)
- `crates/claude-skills/src/builtin/batch.rs` (new)
- `crates/claude-core/src/scheduler.rs` (new)

**Acceptance Criteria:**
- [ ] `/commit` creates real git commits
- [ ] `/loop` runs recurring tasks
- [ ] `/batch` executes parallel worktrees

---

## Phase 3: Polish & Extensions (Day 4-5)

### Task 3.1: Implement Plugin System
**Priority:** P1 | **Estimate:** 2-3 days | **Owner:** Config Team

**Steps:**
1. Define plugin manifest format (`plugin.toml`)
2. Implement plugin discovery in `~/.claude/plugins/`
3. Add plugin loading/unloading
4. Define plugin API interface
5. Add plugin lifecycle hooks

**Files:**
- `crates/claude-config/src/plugin.rs`
- `crates/claude-skills/src/registry.rs`

**Acceptance Criteria:**
- [ ] Plugins can be discovered and loaded
- [ ] Plugins can register skills
- [ ] Plugins can register tools
- [ ] Plugin errors don't crash the main app

---

### Task 3.2: Implement Conversation Branching
**Priority:** P2 | **Estimate:** 1-2 days | **Owner:** Core Team

**Steps:**
1. Add `snapshot()` method to `Conversation`
2. Add `restore()` method to `Conversation`
3. Implement branch management in agent loop
4. Wire `/branch` command in TUI
5. Add branch listing/navigation

**Files:**
- `crates/claude-core/src/conversation.rs`
- `crates/claude-tui/src/app.rs`

**Acceptance Criteria:**
- [ ] `/branch name` creates a branch
- [ ] `/rewind` restores previous state
- [ ] Branches can be listed
- [ ] Branches persist across sessions

---

## Testing Strategy

### Unit Tests
- Test each fix in isolation
- Mock external dependencies
- Verify error handling paths

### Integration Tests
- Test skill execution end-to-end
- Test A2A protocol with real agent loop
- Test conversation branching workflows

### Manual Testing
```bash
# Skill registry test
/skills  # Should list all skills
# Ask model: "Use the commit skill to commit my changes"

# A2A test
tasks/send "analyze this file"  # Should get real analysis

# Skill workflow test
/commit -m "test commit"  # Should create real commit
```

---

## Success Metrics

### After Phase 1 (Day 1)
- [ ] Skill registry wired (verified by model tool calls)
- [ ] Zero panic assertions in production code
- [ ] Skills can interact with users

### After Phase 2 (Day 3)
- [ ] A2A protocol functional
- [ ] `/commit` skill works end-to-end
- [ ] `/loop` skill runs recurring tasks
- [ ] `/batch` skill executes parallel worktrees

### After Phase 3 (Day 5)
- [ ] Plugin system loads third-party plugins
- [ ] Conversation branching works
- [ ] All tests passing (unit + integration)
- [ ] Zero warnings in build

---

## Risk Mitigation

| Risk | Mitigation |
|------|------------|
| A2A implementation complex | Start with synchronous, add streaming later |
| Skill workflows break existing | Add feature flag, test extensively |
| Plugin system security | Sandboxed execution, permission model |
| Conversation branching perf | Lazy loading, snapshot compression |

---

## Dependencies

```
Task 1.1 → Task 2.2 (skills need registry)
Task 1.2 → None (standalone fix)
Task 1.3 → Task 2.2 (interactive skills)
Task 2.1 → None (standalone feature)
Task 2.2 → Task 1.1, Task 1.3
Task 3.1 → None (standalone feature)
Task 3.2 → None (standalone feature)
```

---

## Resource Allocation

| Team | Tasks | Days |
|------|-------|------|
| Core Team | 1.1, 1.2, 2.1, 3.2 | 4 days |
| Skills Team | 1.3, 2.2 | 3 days |
| Config Team | 3.1 | 2 days |

**Total:** 9 person-days over 5 calendar days

---

## Next Steps

1. **Start with Task 1.1** - Quick win, unblocks everything else
2. **Parallel: Task 1.2** - Can be done independently
3. **Then Task 1.3** - Prepares for skill workflows
4. **Then Task 2.1 and 2.2** - Core features
5. **Finally Task 3.1 and 3.2** - Polish items
