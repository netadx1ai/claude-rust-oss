# Claude Code Rust Rewrite — Architecture Design

> Maps Claude Code v2.1.75 JS architecture → Rust workspace crates.

---

## Workspace Structure

```
claude-rust/
├── Cargo.toml                 # Workspace root
├── crates/
│   ├── claude-core/           # Core types, message models, conversation state
│   ├── claude-api/            # Anthropic Messages API client (SSE streaming)
│   ├── claude-config/         # Settings, config files, directory management
│   ├── claude-permissions/    # Permission system (modes, rules, classifier)
│   ├── claude-tools/          # All built-in tools (Bash, Read, Edit, etc.)
│   ├── claude-prompt/         # System prompt assembly pipeline
│   ├── claude-skills/         # Skill/plugin system
│   ├── claude-mcp/            # MCP client (stdio/SSE transports)
│   ├── claude-tui/            # Terminal UI (ratatui + crossterm)
│   └── claude-cli/            # Binary: CLI entry point + main loop
```

---

## Crate Dependency Graph

```
claude-cli
├── claude-tui
│   ├── claude-core
│   └── claude-config
├── claude-core
│   ├── claude-api
│   ├── claude-tools
│   ├── claude-permissions
│   ├── claude-prompt
│   ├── claude-skills
│   ├── claude-mcp
│   └── claude-config
├── claude-api
│   └── claude-config
├── claude-tools
│   ├── claude-config
│   └── claude-permissions
├── claude-prompt
│   ├── claude-config
│   └── claude-skills
├── claude-skills
│   └── claude-config
├── claude-mcp
│   └── claude-config
└── claude-permissions
    └── claude-config
```

---

## Crate Details

### 1. `claude-config` (foundation — no internal deps)

Maps to: §10 State & Persistence, §9 CLI Layer (settings)

- `~/.claude/` directory management
- 5-tier settings merge (user < project < local < flag < policy)
- Settings schema (all 30+ settings)
- Session file I/O (JSONL format)
- File checkpointing (rewind)
- CLAUDE.md discovery and loading (@include, frontmatter)
- Auto-memory file management
- Auth: API key, OAuth, session token
- Environment variable handling

Key types:
```rust
pub struct Config { ... }
pub struct Settings { ... }
pub struct SessionStore { ... }
pub struct ClaudeMdChain { ... }
pub struct AutoMemory { ... }
```

### 2. `claude-api` (HTTP client)

Maps to: §3 API Call Construction, §4 SSE Stream Processing

- Anthropic Messages API client
- SSE streaming (reqwest + eventsource)
- Request body construction (M6 equivalent)
- Response parsing (message_start → message_stop)
- Retry logic with 529/overload backoff (gX1 equivalent)
- Non-streaming fallback
- Token counting and cost calculation
- Model definitions and capabilities
- Prompt caching (cache_control blocks)
- Beta headers management

Key types:
```rust
pub struct AnthropicClient { ... }
pub struct MessagesRequest { ... }
pub enum StreamEvent { MessageStart, ContentBlockStart, ContentBlockDelta, ContentBlockStop, MessageDelta, MessageStop }
pub struct Usage { input_tokens, output_tokens, cache_read, cache_creation, ... }
pub struct ContentBlock { Text, ToolUse, Thinking }
```

### 3. `claude-core` (agent loop + orchestration)

Maps to: §2 Main Conversation Loop, §6 Turn Management

- Main agent loop (while-loop with state object J)
- Turn management (continue vs stop logic)
- Tool dispatch orchestrator (Qk1 equivalent)
- Concurrent tool execution (up to 10 parallel)
- Context window management (3-level compaction)
- Max output tokens recovery (up to 3x)
- Stop hooks
- Attachment collection
- Message history management
- Conversation state machine

Key types:
```rust
pub struct AgentLoop { ... }
pub struct TurnState { messages, turn_count, transition, ... }
pub enum TurnTransition { NextTurn, ReactiveCompactRetry, MaxOutputRecovery, StopHookBlocking }
pub enum ExitReason { Completed, Aborted, MaxTurns, BlockingLimit, ... }
pub struct ConversationMessage { role, content, uuid, timestamp }
```

### 4. `claude-permissions`

Maps to: §7 Permission Model

- 6 permission modes (default, plan, auto, acceptEdits, dontAsk, bypass)
- Permission rule parsing ("Bash(git push:*)")
- Rule matching against tool inputs
- Auto-mode safety classifier (2-stage: fast + thinking)
- Permission prompt UI data
- Always-allow/always-deny rule sets
- Hook-based permission grants

Key types:
```rust
pub enum PermissionMode { Default, Plan, Auto, AcceptEdits, DontAsk, Bypass }
pub struct PermissionRule { tool, behavior, matcher, reason }
pub enum PermissionDecision { Allow, Deny, Ask }
pub trait PermissionChecker { fn check(&self, tool: &str, input: &Value) -> PermissionDecision; }
```

### 5. `claude-tools`

Maps to: §5 Tool System, §8 Bash specifics, §9 File specifics

Each tool as a trait implementation:
```rust
#[async_trait]
pub trait Tool: Send + Sync {
    fn name(&self) -> &str;
    fn aliases(&self) -> &[&str] { &[] }
    fn description(&self) -> &str;
    fn input_schema(&self) -> Value; // JSON Schema
    fn is_enabled(&self) -> bool { true }
    fn is_concurrency_safe(&self, input: &Value) -> bool { false }
    fn is_read_only(&self, input: &Value) -> bool { false }
    fn should_defer(&self) -> bool { false }
    async fn validate_input(&self, input: &Value) -> Result<()>;
    async fn execute(&self, input: Value, ctx: &ToolContext) -> Result<ToolResult>;
    fn format_result(&self, result: &ToolResult) -> Vec<ContentBlock>;
}
```

Built-in tools:
- `BashTool` — shell execution with macOS sandbox-exec
- `ReadTool` — file read (text, image, PDF, notebook)
- `EditTool` — exact string replacement
- `WriteTool` — file create/overwrite
- `GlobTool` — file pattern matching
- `GrepTool` — ripgrep-powered search
- `AgentTool` — sub-agent spawning
- `WebFetchTool` — URL content fetching
- `WebSearchTool` — web search
- `NotebookEditTool` — Jupyter notebook editing
- `TodoWriteTool` — task management
- `AskUserQuestionTool` — user interaction
- `TaskOutputTool` — background task output
- `TaskStopTool` — stop background task
- `ToolSearchTool` — deferred tool schema loading
- `ExitPlanModeTool` — plan mode exit
- `EnterWorktreeTool` / `ExitWorktreeTool` — git worktree
- `SendMessageTool` — inter-agent messaging
- `SkillTool` — skill invocation
- `ConfigTool` — runtime config
- `CronTools` — scheduled tasks

### 6. `claude-prompt`

Maps to: §4 Prompt Construction

- System prompt assembly pipeline (x0 equivalent)
- Prompt combiner (Bg equivalent)
- CLAUDE.md content injection
- System-reminder block builder (TE1 equivalent)
- Git status snapshot
- Deferred tools block (<available-deferred-tools>)
- Tool description generation (nR1 equivalent)
- Zod → JSON Schema conversion
- Prompt caching strategy
- Thinking/effort configuration
- Environment info template
- Knowledge cutoff dates
- Dynamic prompt sections (memory, MCP instructions, language, etc.)

### 7. `claude-skills`

Maps to: §6 Skill & Plugin System

- Skill registration (lw equivalent)
- Skill loading (user, project, managed, plugin)
- SKILL.md frontmatter parsing
- Slash command → tool call mapping
- Argument template replacement ($ARGUMENTS, $1, etc.)
- Conditional skill activation (paths-based)
- Embedded bash execution in skills (```! blocks)
- Plugin manifest parsing
- Plugin marketplace integration
- Hook system (PreToolUse, PostToolUse, Stop, etc.)
- Verifier skills

### 8. `claude-mcp`

Maps to: §11 External Integrations (MCP section)

- MCP server discovery (.mcp.json config)
- Transport: stdio process spawning
- Transport: SSE HTTP connection
- Tool registration from MCP servers
- Resource handling (list, read, subscribe, poll)
- OAuth authentication flow
- Instruction pool injection
- Tool naming convention (mcp__server__tool)
- Connection lifecycle management

### 9. `claude-tui`

Maps to: §9 CLI & TUI Layer

- ratatui-based terminal UI (replaces React/Ink)
- Input area (text editor with vim mode support)
- Output area (streaming markdown rendering)
- Permission prompt dialog
- Tool execution progress display
- Status bar (model, tokens, cost)
- Theme system (6 themes)
- Keyboard shortcuts / keybindings
- Diff viewer
- Settings panel
- Syntax highlighting

### 10. `claude-cli`

Maps to: §2 Bootstrap & Entry Flow

- CLI argument parsing (clap)
- Subcommands: mcp, config, update
- Authentication flow
- Session initialization (new, resume, fork)
- MCP client setup
- Main REPL loop (ties TUI + agent loop)
- Signal handling (Ctrl+C graceful abort)
- Telemetry (optional)

---

## Implementation Phases

### Phase 1: Foundation
- [ ] claude-config: types, settings, directory layout
- [ ] claude-api: HTTP client, SSE streaming, basic types

### Phase 2: Tool System
- [ ] claude-permissions: modes, rules, decisions
- [ ] claude-tools: trait + all built-in tool implementations

### Phase 3: Intelligence
- [ ] claude-prompt: system prompt assembly
- [ ] claude-core: agent loop, turn management, compaction

### Phase 4: Extensions
- [ ] claude-skills: skill loading, slash commands
- [ ] claude-mcp: MCP client, tool integration

### Phase 5: Interface
- [ ] claude-tui: terminal UI
- [ ] claude-cli: binary, REPL, bootstrap
