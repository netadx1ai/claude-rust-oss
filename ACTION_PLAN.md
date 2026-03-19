# Claude Code Gap Implementation - Action Plan

## Immediate Action Items

### Phase 1: Critical Skills Implementation (Priority 1)

#### Task 1: Implement `/commit` Skill
**Estimate**: 3-5 days
**Priority**: HIGH
**Dependencies**: None

**Implementation Steps**:
1. Create `crates/claude-skills/src/builtin/commit.rs`
2. Add git operations using `git2` crate
3. Implement commit message generation logic
4. Add to slash command parser
5. Write comprehensive tests

**Key Files to Modify**:
- `crates/claude-skills/src/builtin/mod.rs` - Add commit module
- `crates/claude-tui/src/slash.rs` - Add `/commit` handler
- `crates/claude-skills/Cargo.toml` - Add git2 dependency

#### Task 2: Implement `/loop` Skill  
**Estimate**: 4-6 days
**Priority**: HIGH
**Dependencies**: Task scheduler infrastructure

**Implementation Steps**:
1. Create task scheduler system in `claude-core`
2. Implement recurring task execution
3. Add persistence for scheduled tasks
4. Create `/loop` slash command handler
5. Add monitoring and cancellation support

#### Task 3: Implement `/brief` Skill
**Estimate**: 2-3 days  
**Priority**: MEDIUM
**Dependencies**: Conversation history access

**Implementation Steps**:
1. Create summarization logic
2. Implement context extraction
3. Add configurable summary levels
4. Integrate with conversation system

### Phase 2: Advanced Skills (Priority 2)

#### Task 4: Implement `/batch` Skill
**Estimate**: 5-7 days
**Priority**: MEDIUM
**Dependencies**: Git worktree support, task orchestration

#### Task 5: Implement `/claude-in-chrome` Skill
**Estimate**: 7-10 days
**Priority**: MEDIUM
**Dependencies**: Browser automation infrastructure

#### Task 6: Implement `/insights` Skill
**Estimate**: 4-6 days
**Priority**: LOW
**Dependencies**: Session analytics system

## Implementation Architecture

### Skill System Enhancement

```rust
// File: crates/claude-skills/src/builtin/commit.rs
use git2::Repository;
use crate::types::{Skill, SkillContext, SkillResult};

pub struct CommitSkill;

impl Skill for CommitSkill {
    async fn execute(&self, context: SkillContext) -> Result<SkillResult> {
        // 1. Analyze git status
        let repo = Repository::open(&context.working_dir)?;
        let status = repo.statuses(None)?;
        
        // 2. Generate commit message
        let diff = get_staged_diff(&repo)?;
        let message = generate_commit_message(&diff).await?;
        
        // 3. Create commit
        create_commit(&repo, &message)?;
        
        Ok(SkillResult::success("Commit created successfully"))
    }
}
```

### Task Scheduler for `/loop`

```rust
// File: crates/claude-core/src/scheduler.rs
use tokio::time::{interval, Duration};
use std::collections::HashMap;

pub struct TaskScheduler {
    tasks: HashMap<String, ScheduledTask>,
    executor: TaskExecutor,
}

pub struct ScheduledTask {
    id: String,
    command: String,
    interval: Duration,
    next_run: Instant,
    active: bool,
}
```

## Quick Start - `/commit` Implementation

Let's start with the most straightforward skill first. Here's the immediate implementation plan:

### Step 1: Add Dependencies
```toml
# Add to crates/claude-skills/Cargo.toml
[dependencies]
git2 = "0.18"
tokio = { version = "1.0", features = ["full"] }
```

### Step 2: Create Commit Skill Module
```rust
// crates/claude-skills/src/builtin/commit.rs
// Implementation of git workflow automation
```

### Step 3: Register Slash Command
```rust
// Update crates/claude-tui/src/slash.rs
// Add "/commit" to the command parser
```

### Step 4: Integration Points
- Git operations (status, diff, commit)
- AI-powered message generation  
- Error handling and user feedback
- Integration with existing conversation flow

## Testing Strategy

### Unit Tests
- Git operations in isolation
- Commit message generation
- Error handling scenarios

### Integration Tests  
- End-to-end commit workflow
- Multiple file scenarios
- Pre-commit hook handling

### Manual Testing Scenarios
1. Clean repository → stage files → `/commit`
2. Already staged files → `/commit`
3. Mixed staged/unstaged files → `/commit`
4. Empty repository → `/commit` (should fail gracefully)
5. Merge conflicts → `/commit` (should handle appropriately)

## Next Steps

1. **Start with `/commit`** - Most documented, highest impact
2. **Implement `/brief`** - Simpler implementation, good foundation
3. **Add `/loop`** - Requires more infrastructure but high value
4. **Continue with remaining skills** - Build momentum

Would you like me to start implementing any specific skill, or would you prefer to review and refine this plan first?