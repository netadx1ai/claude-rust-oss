# faangai Improvement Roadmap — Lessons from Claude Code Reverse Engineering

> Prioritized improvements based on deep analysis of Claude Code v2.1.75 internals vs faangai's current implementation.

---

## Priority Matrix

| Priority | Area | Impact | Effort | Status in faangai |
|----------|------|--------|--------|-------------------|
| ~~**P0**~~ | ~~Prompt caching (multi-tier)~~ | ~~Huge cost savings~~ | ~~Medium~~ | **DONE v0.1.20** |
| ~~**P0**~~ | ~~Lazy skill/tool loading~~ | ~~Token savings~~ | ~~Medium~~ | **DONE v0.1.20** |
| ~~**P0**~~ | ~~Deferred MCP tool schemas~~ | ~~Token savings~~ | ~~Medium~~ | **DONE v0.1.20** |
| ~~**P1**~~ | ~~Auto-mode safety classifier~~ | ~~Safer automation~~ | ~~High~~ | **DONE v0.1.22** |
| ~~**P1**~~ | ~~Streaming tool execution~~ | ~~Speed~~ | ~~Medium~~ | **DONE v0.1.22** |
| ~~**P1**~~ | ~~3-level context compaction~~ | ~~Reliability~~ | ~~Medium~~ | **DONE v0.1.22** |
| **P2** | Richer git context | Better code understanding | Low | One-line summary |
| **P2** | File checkpointing / rewind | Safety | High | Undo stack only |
| ~~**P2**~~ | ~~CLAUDE.md @include + conditionals~~ | ~~Flexibility~~ | ~~Medium~~ | **DONE v0.1.23** (conditional skills) |
| **P3** | Feature flags for prompts | Experimentation | Medium | None |
| ~~**P3**~~ | ~~Shell environment snapshots~~ | ~~Consistency~~ | ~~Low~~ | **DONE v0.1.23** |
| **P3** | Auto-update mechanism | UX | Medium | Missing entirely |
| ~~**P3**~~ | ~~Session branching (fork)~~ | ~~Flexibility~~ | ~~Medium~~ | **DONE v0.1.23** |

---

## P0 — Critical ✅ SHIPPED in v0.1.20

> All P0 items shipped 2026-03-17. See CHANGELOG.md for details.

### 1. Multi-Tier Prompt Caching ✅

**What Claude Code does**: 3-tier caching — `global` (shared across all orgs), `org` (shared within org), `null` (session-only). Static prompt sections cached globally; dynamic sections per-session. Uses `__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__` marker to split.

**faangai today**: Basic `cache_control: { type: "ephemeral" }` on Anthropic only. Rebuilds entire prompt string every turn. No split between static/dynamic.

**What to implement**:
```rust
// In assembler.rs, split PromptContext into cacheable layers:
pub struct CacheablePrompt {
    /// Static sections — cached across sessions (base template, tool instructions)
    pub static_blocks: Vec<PromptBlock>,
    /// Session sections — cached within session (env, FAANGAI.md, git status)
    pub session_blocks: Vec<PromptBlock>,
}

pub struct PromptBlock {
    pub text: String,
    pub cache_scope: Option<CacheScope>, // Global, Org, Session, None
}
```

For Anthropic provider: Send as array of `{ text, cache_control }` blocks.
For other providers: Concatenate as before (they don't support caching).

**Impact**: 50-80% reduction in input token costs for Anthropic. Base prompt (~15K tokens) cached globally.

### 2. Lazy Skill Loading ✅

**What Claude Code does**: Only skill descriptions (name + one-liner) in system prompt. Full skill instructions injected ONLY when skill is invoked via `/command`. Saves massive context for users with many skills.

**faangai today**: `build_prompt_context()` inlines ALL skill instructions into `<plugins>` section of EVERY prompt. 10 skills × 2KB each = 20KB always in prompt.

**What to implement**:
```rust
// In registry.rs, change build_prompt_context():
pub fn build_prompt_context_lazy(&self, skill_manager: &SkillManager) -> String {
    // BEFORE: Full instructions always
    // AFTER: Only descriptions in system prompt
    let mut parts = Vec::new();
    parts.push("## Available Skills\n".to_string());
    for skill in skill_manager.list() {
        // Only name + description, NOT full instructions
        parts.push(format!("- **{}**: {}", skill.name, skill.description));
    }
    parts.join("\n")
}

// When skill invoked via /command, inject full instructions into USER message:
pub fn get_skill_prompt(&self, name: &str) -> Option<String> {
    self.skills.get(name).map(|s| s.instructions.clone())
}
```

**Impact**: 10-30KB saved per prompt for users with multiple skills. More room for actual conversation context.

---

## P1 — High Priority

### 3. Auto-Mode Safety Classifier

**What Claude Code does**: 2-stage classifier before each tool use in auto mode:
- Stage 1 (fast): 256 max tokens, XML-based quick risk assessment
- Stage 2 (thinking): 4096 tokens, extended analysis for escalated cases
- Customizable rules via enterprise policy

**faangai today**: Binary approval — `Auto` (approve all) or `Interactive` (ask user). No risk assessment.

**What to implement**:
```rust
pub enum AutoModeDecision {
    Allow,
    Deny(String),   // reason
    Escalate,       // ask user
}

pub struct SafetyClassifier {
    model: String,  // Use cheap/fast model (e.g., Haiku)
    rules: Vec<SafetyRule>,
}

impl SafetyClassifier {
    /// Quick check: is this tool call obviously safe or dangerous?
    async fn fast_check(&self, tool_name: &str, input: &Value) -> AutoModeDecision {
        // Rule-based + short LLM call (256 tokens)
    }

    /// Deep check: analyze context and intent
    async fn deep_check(&self, tool_name: &str, input: &Value, messages: &[Message]) -> AutoModeDecision {
        // Extended LLM analysis (4096 tokens)
    }
}
```

**Impact**: Enables safe `auto` mode without blindly approving destructive actions. Critical for CI/automation use cases.

### 4. Streaming Tool Execution

**What Claude Code does**: Tools start executing DURING SSE streaming, before `message_stop`. Up to 10 tools dispatched in parallel.

**faangai today**: Waits for full response, then executes tools sequentially.

**What to implement**:
```rust
// In agent_loop.rs, when streaming tool_use content blocks:
// Start tool execution as soon as tool input is fully received (content_block_stop)
// Don't wait for message_stop

// Group independent tools for parallel execution:
let tool_groups = group_by_concurrency_safety(&tool_calls);
for group in tool_groups {
    let results: Vec<_> = futures::future::join_all(
        group.iter().map(|tc| execute_tool(tc))
    ).await;
}
```

**Impact**: Significant latency reduction when model requests multiple tools. Parallel execution of independent file reads, greps, etc.

### 5. 3-Level Context Compaction

**What Claude Code does**:
- **Microcompact**: Every turn — lightweight pruning of redundant content
- **Autocompact**: When approaching threshold (context window - 33,000 tokens) — LLM summarization
- **Reactive compact**: On `prompt_too_long` error — emergency compression with retry

**faangai today**: Single threshold (30 messages or 80K estimated tokens) → full LLM summarization.

**What to implement**:
```rust
pub enum CompactionLevel {
    /// Lightweight: remove redundant tool results, trim verbose outputs
    Micro,
    /// Standard: LLM-summarize old messages, keep recent N
    Auto,
    /// Emergency: aggressive compression on API rejection
    Reactive,
}

// Run micro-compact every turn (fast, no LLM call):
fn micro_compact(messages: &mut Vec<Message>) {
    // Truncate long tool results to summaries
    // Remove duplicate file reads
    // Collapse repeated error-retry cycles
}
```

**Impact**: Prevents `prompt_too_long` errors (which currently crash the turn). Micro-compact is free (no LLM call) and reduces token waste.

---

## P2 — Medium Priority

### 6. Richer Git Context

**What Claude Code does**: Full `git status --short` + `git log --oneline -n 5`, captured once at session start, truncated at 40K chars. Includes current branch, main branch detection, recent commits.

**faangai today**: `"clean"` / `"N file(s) changed"` / `"N/A"` — one-line summary.

**What to implement**:
```rust
pub struct GitContext {
    pub branch: String,
    pub main_branch: String,       // "main" or "master" detection
    pub status_short: String,      // full git status --short
    pub recent_commits: String,    // git log --oneline -n 5
    pub is_dirty: bool,
}

// Capture once at session start, reuse across turns
// Truncate status at 40K chars
```

### 7. Deferred MCP Tool Schemas ✅ SHIPPED in v0.1.20

Implemented: `ToolSearch` built-in tool, `<available-deferred-tools>` prompt block, MCP tools registered as deferred (name+description only).

### 8. File Checkpointing / Rewind

**What Claude Code does**: Full file snapshots stored at `~/.claude/file-history/{sessionId}/{hash}@v{n}`. Snapshots taken at message boundaries. Users can "rewind" to any checkpoint.

**faangai today**: Undo stack (last edit per file). No full snapshots. No arbitrary rewind.

**What to implement**:
```rust
pub struct FileCheckpoint {
    pub session_id: String,
    pub message_index: usize,
    pub files: HashMap<PathBuf, FileSnapshot>,
}

pub struct FileSnapshot {
    pub content_hash: String,
    pub path: PathBuf,
    pub version: u32,
}

// Store at: ~/.faangai/file-history/{session_id}/{hash}@v{n}
// Take snapshot before each tool that modifies files
// /rewind command to restore to any checkpoint
```

### 9. CLAUDE.md-style @include + Conditionals

**What Claude Code does**: CLAUDE.md supports `@path/to/file` includes (5 levels deep), `paths` frontmatter for conditional activation (only load when matching files are touched), and `excludes` glob patterns.

**faangai today**: FAANGAI.md is flat — no includes, no conditionals.

**What to implement**:
```rust
// In memory/mod.rs, add include processing:
fn process_includes(content: &str, base_dir: &Path, depth: usize) -> String {
    if depth > 5 { return content.to_string(); }
    // Find @path/to/file references
    // Recursively load and inline
}

// Add frontmatter support to FAANGAI.md:
// ---
// paths: ["src/**/*.rs", "Cargo.toml"]
// ---
// These instructions only activate when matching files are accessed
```

---

## P3 — Nice to Have

### 10. Feature Flags for Prompt Sections

**What Claude Code does**: ~10 GrowthBook flags control prompt sections (`tengu_sotto_voce` for output efficiency, `tengu_bergotte_lantern` for concise style, etc.). Enables A/B testing prompt strategies.

**What to implement**: Simple flag system in config that enables/disables prompt sections. No need for external service initially — just config-driven toggles.

### 11. Shell Environment Snapshots

**What Claude Code does**: Captures full shell environment (functions, aliases, vars) at session start. Stored in `~/.claude/shell-snapshots/`. Ensures Bash tool executions have consistent environment.

**What to implement**: Capture `env`, shell aliases, and PATH at session start. Inject into Shell tool's environment for consistency.

### 12. Auto-Update Mechanism

**What Claude Code does**: Auto-update with channel system (latest/stable). Background check on startup. Downgrade protection dialog.

**faangai today**: No update mechanism at all. Users must manually `cargo install`.

**What to implement**: Version check against GitHub releases on startup. `faangai update` command.

### 13. Session Branching (Fork)

**What Claude Code does**: `--fork` flag creates a branch of current session with `isSidechain: true` field. `parentUuid` enables tree-structured conversations.

**What to implement**: `/fork` command that clones current session and starts a new branch. Useful for exploring alternative approaches without losing context.

---

## Already Strong (No Action Needed)

These areas are already on-par or ahead of Claude Code:

| Area | faangai Status | Notes |
|------|---------------|-------|
| **Multi-provider** | 6 providers | Claude Code is Anthropic-only |
| **Polyglot config** | Loads CLAUDE.md + Zed rules | Claude Code only loads its own |
| **Semantic memory** | Memorix with embeddings | Claude Code uses flat file read |
| **Tool count** | 45 built-in | Claude Code has 25 |
| **Hook events** | 13 lifecycle events | Claude Code has 22 but similar coverage |
| **Settings** | 15+ config sections | Comprehensive |
| **Team orchestration** | File-based coordination | Similar to Claude Code's team system |
| **Cron/scheduling** | Built-in | Claude Code added same recently |
| **Browser automation** | Built-in Browser tool | Claude Code uses MCP-based |
| **LSP integration** | Built-in | Claude Code doesn't have this |

---

## Implementation Order Recommendation

```
Sprint 1 ✅ DONE (v0.1.20, shipped 2026-03-17):
  ├─ P0.1: Multi-tier prompt caching         ✅
  ├─ P0.2: Lazy skill loading                ✅
  └─ P0.3: Deferred MCP tool schemas         ✅

Sprint 2 (safety + speed) — NEXT:
  ├─ P1.3: Auto-mode safety classifier
  ├─ P1.4: Streaming tool execution
  └─ P1.5: 3-level context compaction

Sprint 3 (polish):
  ├─ P2.6: Richer git context
  ├─ P2.9: @include + conditionals
  └─ P2.8: File checkpointing

Sprint 4 (advanced):
  ├─ P3.12: Auto-update
  ├─ P3.13: Session branching
  └─ P3.10: Feature flags for prompts
```
