# 06 -- Sub-Agent & Team Orchestration System

> Reverse-engineered from `cli.js` v2.1.75 (build 2026-03-13) bundle
> Lines referenced are from the minified ESM bundle at:
> `/Users/hoangiso/.nvm/versions/node/v22.18.0/lib/node_modules/@anthropic-ai/claude-code/cli.js`
> Types from: `sdk-tools.d.ts` in the same package.

---

## Table of Contents

1. [Agent Tool Schema](#1-agent-tool-schema)
2. [Built-in Sub-Agent Types](#2-built-in-sub-agent-types)
3. [Agent Spawning Lifecycle](#3-agent-spawning-lifecycle)
4. [Fork vs Typed Sub-Agent](#4-fork-vs-typed-sub-agent)
5. [Worktree Isolation](#5-worktree-isolation)
6. [Background Agents](#6-background-agents)
7. [Agent Context & System Prompts](#7-agent-context--system-prompts)
8. [Agent Communication & Results](#8-agent-communication--results)
9. [Team Orchestration System](#9-team-orchestration-system)
10. [Plan Mode Interaction](#10-plan-mode-interaction)
11. [Agent Token & Resource Tracking](#11-agent-token--resource-tracking)
12. [Batch / Ultraplan Orchestration](#12-batch--ultraplan-orchestration)
13. [Hooks Integration](#13-hooks-integration)

---

## 1. Agent Tool Schema

### AgentInput (sdk-tools.d.ts:271-312)

```typescript
export interface AgentInput {
  description: string;       // 3-5 word task summary (required)
  prompt: string;            // Full task for the agent (required)
  subagent_type?: string;    // Which specialized agent type to use
  model?: "sonnet" | "opus" | "haiku";  // Override model for this agent
  resume?: string;           // Agent ID to resume from previous execution
  run_in_background?: boolean; // Launch async, get notified on completion
  name?: string;             // Addressable name for SendMessage({to: name})
  team_name?: string;        // Team for spawning (uses current team if omitted)
  mode?: "acceptEdits" | "bypassPermissions" | "default" | "dontAsk" | "plan";
  isolation?: "worktree";    // Run in isolated git worktree
}
```

### AgentOutput (sdk-tools.d.ts:63-124)

AgentOutput is a discriminated union with three statuses:

**Status: "completed"**
```typescript
{
  agentId: string;                    // Unique ID for resumption
  content: { type: "text"; text: string }[];  // Agent's final response
  totalToolUseCount: number;          // Total tools invoked
  totalDurationMs: number;            // Wall-clock execution time
  totalTokens: number;                // Total tokens consumed
  usage: {
    input_tokens: number;
    output_tokens: number;
    cache_creation_input_tokens: number | null;
    cache_read_input_tokens: number | null;
    server_tool_use: {
      web_search_requests: number;
      web_fetch_requests: number;
    } | null;
    service_tier: ("standard" | "priority" | "batch") | null;
    cache_creation: {
      ephemeral_1h_input_tokens: number;
      ephemeral_5m_input_tokens: number;
    } | null;
  };
  status: "completed";
  prompt: string;                     // Original prompt echoed back
}
```

**Status: "async_launched"** (background agents)
```typescript
{
  status: "async_launched";
  agentId: string;
  description: string;
  prompt: string;
  outputFile: string;        // Path to output file for progress checking
  canReadOutputFile?: boolean;
}
```

**Status: "queued_to_running"** (team context)
```typescript
{
  status: "queued_to_running";
  agentId: string;
  prompt: string;
}
```

---

## 2. Built-in Sub-Agent Types

The system defines several built-in agent types. Each has a distinct tool set, model default, and system prompt.

### 2.1 general-purpose (line ~1947)

- **When to use**: General-purpose agent for researching complex questions, searching for code, and executing multi-step tasks.
- **Tools**: `["*"]` (all tools)
- **Model**: Inherits from parent
- **Source**: built-in
- **System prompt**: Full Claude Code agent prompt (file search, code analysis, multi-step research). Includes the "tight weave" directive for concise reporting.
- **Selection**: Default when `subagent_type` is omitted and fork experiment is NOT active.

### 2.2 fork (line ~1797)

- **When to use**: Implicit fork -- inherits full conversation context. Not selectable via `subagent_type`; triggered by omitting `subagent_type` when the fork experiment is active.
- **Tools**: `["*"]` (all tools)
- **Model**: `"inherit"` (reuses parent's prompt cache)
- **Max turns**: 200
- **Permission mode**: `"bubble"` (permissions bubble up to parent)
- **Key difference**: Inherits the parent's full conversation history. The agent already knows everything the parent knows. The prompt is a directive, not a briefing.

### 2.3 Explore (line ~2094)

- **When to use**: Fast agent for codebase exploration -- find files, search code, answer questions.
- **Tools**: All tools EXCEPT: Agent, Write, ExitPlanMode, Edit, and file-creation tools
- **Disallowed tools**: Agent tool, Write tool, ExitPlanMode, Edit, file creation
- **Model**: `"haiku"` (fast and cheap)
- **Source**: built-in
- **System prompt**: READ-ONLY mode. Strictly prohibited from creating/modifying files. Optimized for parallel tool calls and fast return.
- **Critical reminder**: "CRITICAL: This is a READ-ONLY task. You CANNOT edit, write, or create files."

### 2.4 Plan (line ~2094)

- **When to use**: Software architect for designing implementation plans.
- **Tools**: Same restrictions as Explore (read-only)
- **Model**: `"inherit"`
- **System prompt**: Explore codebase, design implementation plans, identify critical files. Must end with "Critical Files for Implementation" section.

### 2.5 statusline-setup (line ~1947)

- **When to use**: Configure the user's Claude Code status line setting.
- **Tools**: `["Read", "Edit"]` only
- **Model**: `"sonnet"`
- **Color**: `"orange"`
- **System prompt**: Specialized for converting shell PS1 to Claude Code statusLine config.

### 2.6 claude-code-guide (line ~2143)

- **When to use**: When user asks "Can Claude...", "How do I..." about Claude Code, Agent SDK, or Claude API.
- **Tools**: Glob, Grep, Read, WebFetch, WebSearch (plus `find`/`grep` via Bash if available)
- **Model**: `"haiku"`
- **Permission mode**: `"dontAsk"` (no permission prompts)
- **System prompt**: Documentation specialist. Fetches docs from `code.claude.com/docs/en/claude_code_docs_map.md` and `platform.claude.com/llms.txt`.

### 2.7 Verification Agent (referenced as `w51`, line ~2224)

- **When to use**: Automatically spawned after 3+ tasks are completed without verification. Also used in batch orchestration.
- **Tools**: Bash, Read, various MCP tools (browser automation if available)
- **System prompt**: Adversarial verification specialist. Two documented failure patterns: verification avoidance and "seduced by the first 80%". Must run commands and report actual output, not narrate what it would test.
- **Critical rule**: "reading is not verification. Run it."

### 2.8 Custom Agents (project-defined)

Defined in `.claude/agents/` directory or via settings. Custom agents can specify:
- `identifier` (becomes `agentType`)
- `whenToUse` description
- `systemPrompt`
- `tools` array (or `["*"]` for all)
- `disallowedTools` array
- `model` override
- `color` for UI badge
- `memory` scope (user/project/local)
- `source` (projectSettings, userSettings)

---

## 3. Agent Spawning Lifecycle

```
                          AgentInput
                              |
                              v
                    +-------------------+
                    |  Agent Tool Call   |
                    +-------------------+
                              |
                   +----------+----------+
                   |                     |
             subagent_type         subagent_type
              specified?             omitted?
                   |                     |
                   v                     v
          +----------------+    +----------------+
          | Fresh agent    |    | Fork agent     |
          | (zero context) |    | (full context) |
          +----------------+    +----------------+
                   |                     |
                   v                     v
          +------------------------------------------+
          |        Resolve Agent Definition           |
          | (built-in, custom from .claude/agents/)   |
          +------------------------------------------+
                              |
                   +----------+----------+
                   |                     |
              isolation?           run_in_background?
              "worktree"               true?
                   |                     |
                   v                     v
          +----------------+    +------------------+
          | git worktree   |    | Async launch     |
          | add (isolated) |    | Return agentId   |
          +----------------+    | + outputFile     |
                   |            +------------------+
                   v                     |
          +------------------------------------------+
          |     Main Agent Loop (rR function)         |
          | - System prompt from definition           |
          | - Tool filtering per definition           |
          | - Permission mode per definition          |
          | - Model resolution (override > def > parent) |
          +------------------------------------------+
                              |
                              v
          +------------------------------------------+
          |  SubagentStart hook fires                 |
          |  (agent_id, agent_type in JSON)           |
          +------------------------------------------+
                              |
                              v
          +------------------------------------------+
          |  Agent executes turns until:              |
          |  - Task complete (returns content)        |
          |  - Max turns reached (200 for forks)      |
          |  - Abort signal                           |
          +------------------------------------------+
                              |
                              v
          +------------------------------------------+
          |  SubagentStop hook fires                  |
          |  (agent_id, agent_type, transcript_path)  |
          +------------------------------------------+
                              |
                              v
          +------------------------------------------+
          |  Return AgentOutput to parent             |
          |  (content, usage, agentId for resume)     |
          +------------------------------------------+
```

### Model Resolution (line ~H01 function)

Priority order:
1. `CLAUDE_CODE_SUBAGENT_MODEL` environment variable
2. `model` parameter on AgentInput
3. Agent definition's `model` frontmatter
4. `"inherit"` from parent model (default)

```
ENV var > AgentInput.model > definition.model > parent model
```

### Agent ID Generation (line ~kI function)

```javascript
function kI(A) {
  let q = randomBytes(8).toString("hex");
  return A ? `a${A}-${q}` : `a${q}`;
}
```

Format: `a<optional-prefix>-<16-hex-chars>` (e.g., `aExplore-3f4a7b2c1d9e8f0a`)

### Tool Filtering (line ~od function)

Each agent definition specifies available tools. The system:
1. Filters out internal-only tools (`PW6` set)
2. Filters out tools not available to non-built-in agents (`tV8` set)
3. Filters async-only restrictions if the agent is async
4. Applies `disallowedTools` from the definition
5. Resolves wildcard `["*"]` to all available tools
6. Returns `allowedAgentTypes` if the Agent tool itself has restrictions

---

## 4. Fork vs Typed Sub-Agent

The fork experiment (controlled by `tH()`) changes the default behavior when `subagent_type` is omitted:

| Aspect | Fork (omit subagent_type) | Typed (specify subagent_type) |
|--------|--------------------------|-------------------------------|
| Context | Inherits full conversation | Starts fresh (zero context) |
| Prompt style | Directive ("do X") | Briefing ("here's the situation, do X") |
| Cache sharing | Shares parent's prompt cache | Independent cache |
| Model | Should inherit (cache benefit) | Can override freely |
| When to use | Intermediate output not worth keeping in context | Specialized task needing specific tools |

Key guidance from the system prompt (line ~1801):

> "Fork yourself (omit `subagent_type`) when the intermediate tool output isn't worth keeping in your context. The criterion is qualitative -- 'will I need this output again' -- not task size."

Anti-patterns:
- "Don't peek" -- do not Read the fork's output file mid-flight
- "Don't race" -- never fabricate or predict fork results before notification arrives

---

## 5. Worktree Isolation

### Overview

Setting `isolation: "worktree"` on AgentInput creates a temporary git worktree, giving the agent an isolated copy of the repository.

### EnterWorktree Tool (sdk-tools.d.ts:2235-2240)

```typescript
export interface EnterWorktreeInput {
  name?: string;  // Optional name; random if not provided
}
export interface EnterWorktreeOutput {
  worktreePath: string;
  worktreeBranch?: string;
  message: string;
}
```

### ExitWorktree Tool (sdk-tools.d.ts:2241-2250)

```typescript
export interface ExitWorktreeInput {
  action: "keep" | "remove";
  discard_changes?: boolean;  // Required true for remove with uncommitted changes
}
export interface ExitWorktreeOutput {
  action: "keep" | "remove";
  originalCwd: string;
  worktreePath: string;
  worktreeBranch?: string;
  tmuxSessionName?: string;
  discardedFiles?: number;
  discardedCommits?: number;
  message: string;
}
```

### Worktree Location

Worktrees are created inside `.claude/worktrees/` with a new branch based on HEAD.

### Lifecycle (line ~3274-3330)

```
EnterWorktree
    |
    v
.claude/worktrees/<name>/     <-- isolated copy of repo
    |                              new branch: worktree-<name>
    v
Agent works in worktree
    |
    +-- Agent makes no changes --> worktree auto-cleaned up
    |
    +-- Agent makes changes --> worktree path + branch returned in result
    |
    v
ExitWorktree (or session end)
    |
    +-- action: "keep"   --> directory + branch left intact
    +-- action: "remove" --> delete worktree + branch
         |
         +-- has uncommitted changes? --> refuses unless discard_changes: true
```

### Context Injection for Worktree Agents (line ~1797)

When an agent runs in a worktree, it receives this context injection:

> "You've inherited the conversation context above from a parent agent working in {parentDir}. You are operating in an isolated git worktree at {worktreeDir} -- same repository, same relative file structure, separate working copy. Paths in the inherited context refer to the parent's working directory; translate them to your worktree root."

### WorktreeCreate / WorktreeRemove Hooks (line ~5145-5149)

Custom hooks for VCS-agnostic isolation:
- **WorktreeCreate**: Input JSON with `name`. Stdout must contain the absolute path to the created worktree.
- **WorktreeRemove**: Input JSON with `worktree_path`. Exit 0 = success.

---

## 6. Background Agents

### Launching (line ~1919-1920)

Setting `run_in_background: true` launches the agent asynchronously. The parent receives an immediate response with status `"async_launched"`.

```typescript
{
  status: "async_launched",
  agentId: string,
  description: string,
  prompt: string,
  outputFile: string,          // Path to check progress
  canReadOutputFile?: boolean  // Whether parent has Read/Bash tools
}
```

### Notification Flow

```
Parent spawns background agent
    |
    v
Immediate return: async_launched + outputFile
    |
    v
Parent continues working (or tells user what it launched)
    |
    [... time passes ...]
    |
    v
Agent completes --> notification arrives as user-role message
    |
    v
Parent processes result in a new turn
```

Key rules (line ~1807-1809):
- "Don't peek" -- do not Read or tail the outputFile unless the user explicitly asks for a progress check
- "Don't race" -- never fabricate or predict results; wait for the notification
- Notifications arrive as user-role messages in a later turn

### Restrictions

When running inside a sub-agent or teammate context, background agents may be disabled:

```
"The run_in_background, name, team_name, and mode parameters are not available
 in this context. Only synchronous subagents are supported." (line ~1929)
```

Teammates also cannot spawn other teammates:

```
"The name, team_name, and mode parameters are not available in this context --
 teammates cannot spawn other teammates." (line ~1930)
```

---

## 7. Agent Context & System Prompts

### System Prompt Construction

For typed sub-agents (line ~2794-2797), the system prompt is built from multiple layers:

```
Base system prompt (from x0() function -- tool descriptions, CLAUDE.md, etc.)
    +
Teammate system prompt addendum (if team context)
    +
Custom Agent Instructions (from definition.getSystemPrompt())
    +
Agent memory instructions (if memory scope configured)
    +
User system prompt override (if systemPromptMode = "append" or "replace")
```

### Fork Context (line ~1816)

When `subagent_type` is omitted (fork):
- Inherits the FULL conversation context
- System prompt: `""` (empty -- it already has the parent's)
- The prompt is a directive, not a briefing

### Typed Sub-Agent Context (line ~1822)

When `subagent_type` is specified:
- Starts fresh with zero conversation context
- Gets the type's system prompt
- Must be briefed like "a smart colleague who just walked into the room"

### Worktree Context Injection (line ~yz4 function)

Agents in worktrees get additional context about path translation:

```
"Paths in the inherited context refer to the parent's working directory;
 translate them to your worktree root. Re-read files before editing if the
 parent may have modified them since they appear in the context."
```

### Agent Color System (line ~X0)

Sub-agents are assigned colors for visual distinction in the UI:

```javascript
const colors = ["red", "blue", "green", "yellow", "purple", "orange", "pink", "cyan"];
// Each maps to a "{color}_FOR_SUBAGENTS_ONLY" CSS class
```

---

## 8. Agent Communication & Results

### Synchronous (Foreground) Agents

The parent blocks until the agent completes. The result is injected as a tool_result:

```
agentId: <id> (for resuming to continue this agent's work if needed)
worktreePath: <path>        // only if worktree isolation used
worktreeBranch: <branch>    // only if worktree isolation used
<usage>
  total_tokens: <N>
  tool_uses: <N>
  duration: <N>ms
</usage>
```

(Line ~2886-2891)

### Agent Resumption

Agents can be resumed using the `resume` parameter with a previous `agentId`. The agent continues with its full previous context preserved.

### Completion Notification Injection (line ~Zu8 function)

After agent completion, the system may inject additional instructions based on:
- `subagentType` and `totalToolUseCount`
- Current tool permission context
- Whether verification is needed (3+ tasks without verification triggers a nudge)

### Usage Tracking in Results (line ~3793)

For team context, usage is reported in XML format:

```xml
<usage>
  <total_tokens>12345</total_tokens>
  <tool_uses>42</tool_uses>
  <duration_ms>5000</duration_ms>
</usage>
```

---

## 9. Team Orchestration System

The team system enables multiple named agents to work in parallel with shared task lists and inter-agent messaging.

### Architecture

```
                    +-------------------+
                    |     User          |
                    +--------+----------+
                             |
                             v
                    +-------------------+
                    |   Team Lead       |
                    |   (main agent)    |
                    +--------+----------+
                             |
              +--------------+--------------+
              |              |              |
              v              v              v
        +-----------+  +-----------+  +-----------+
        | Teammate  |  | Teammate  |  | Teammate  |
        | "coder"   |  | "tester"  |  | "reviewer"|
        +-----------+  +-----------+  +-----------+
              |              |              |
              v              v              v
        +------------------------------------------+
        |  Shared Task List                         |
        |  ~/.claude/tasks/{team-name}/             |
        +------------------------------------------+
        |  Shared Team Config                       |
        |  ~/.claude/teams/{team-name}/config.json  |
        +------------------------------------------+
        |  Mailbox System                           |
        |  (per-agent message queues)               |
        +------------------------------------------+
```

### TeamCreate Tool (line ~3516-3620)

Creates a team with:
- Team file at `~/.claude/teams/{team-name}/config.json`
- Task list directory at `~/.claude/tasks/{team-name}/`
- The creator becomes `team-lead`

```json
{
  "team_name": "my-project",
  "description": "Working on feature X"
}
```

### Spawning Teammates (via Agent tool with name + team_name)

```json
{
  "prompt": "Start working on the API endpoints",
  "subagent_type": "general-purpose",
  "name": "api-builder",
  "team_name": "my-project",
  "mode": "default"
}
```

The teammate receives:
- Its own system prompt (based on `subagent_type`)
- Team coordination context (team name, config path, task list path)
- Identity: name, team membership, leader identity

### Teammate System Prompt Addendum (line ~6747-6771)

```
You are a teammate in team "{teamName}".

Your Identity:
- Name: {agentName}

Team Resources:
- Team config: {teamConfigPath}
- Task list: {taskListPath}

Team Leader: The team lead's name is "team-lead".
```

### SendMessage Tool (line ~3635-3710)

Inter-agent messaging with three message types:

| Field | Description |
|-------|-------------|
| `to` | Recipient name or `"*"` for broadcast |
| `message` | Plain text string OR structured protocol object |
| `summary` | 5-10 word preview for UI |

**Plain text message:**
```json
{"to": "researcher", "message": "Start working on task #1", "summary": "Assign task"}
```

**Broadcast (expensive -- sends to every teammate):**
```json
{"to": "*", "message": "Critical blocking issue", "summary": "Stop all work"}
```

**Shutdown request:**
```json
{"to": "researcher", "message": {"type": "shutdown_request", "reason": "Task complete"}}
```

**Plan approval (team lead receives from teammates):**
```json
{"type": "plan_approval_request", ...}
```

### Teammate Idle State (line ~3576-3581)

Teammates go idle after every turn. This is normal -- idle means "waiting for input".

- Idle teammates CAN receive messages (sending wakes them up)
- The system sends automatic idle notifications
- Peer DM visibility: when teammate A DMs teammate B, team lead sees a summary in A's idle notification

### Team Backend System

Three backend implementations for where teammate sessions run:

1. **InProcessBackend** (`fl4` class, line ~Gl4): Teammates run as in-process agent loops. No external processes. Used when tmux/iTerm2 are unavailable.

2. **TmuxBackend** (`kx8` class, line ~Fl4): Each teammate gets a tmux pane. Supports:
   - Pane border colors per teammate
   - Pane titles with teammate names
   - Layout rebalancing (main-vertical for leader, tiled for external)
   - Hide/show panes

3. **ITermBackend** (`Lx8` class, line ~dl4): Each teammate gets an iTerm2 split pane via `it2` CLI.

Backend selection priority:
```
Inside tmux?          --> TmuxBackend (native)
iTerm2 + it2 CLI?     --> ITermBackend (native)
iTerm2 + tmux?        --> TmuxBackend (fallback, recommends it2 setup)
tmux available?       --> TmuxBackend (external session)
Nothing?              --> Error (install tmux)
```

### Permission Routing in Teams (line ~cTY function)

When a teammate needs permission:
1. If team lead's UI is available (in-process): permission prompt shows in the lead's UI with a colored badge
2. If teammate is in a separate pane: permission request is sent via mailbox to the team lead
3. Team lead approves/rejects via `SendMessage` with structured protocol response
4. Polling loop checks mailbox every 500ms for responses

### TeamDelete Tool (line ~3622-3634)

Cleans up team resources. Fails if active members remain -- must gracefully terminate teammates first via SendMessage shutdown_request.

---

## 10. Plan Mode Interaction

### ExitPlanMode Tool (sdk-tools.d.ts:359-374)

```typescript
export interface ExitPlanModeInput {
  allowedPrompts?: {
    tool: "Bash";
    prompt: string;  // e.g., "run tests", "install dependencies"
  }[];
}
```

### Plan Mode in Agent Context

Agents can be spawned with `mode: "plan"` which:
1. Restricts the agent to read-only operations initially
2. Agent must call `ExitPlanMode` when ready to implement
3. For teammates with `plan_mode_required`, ExitPlanMode triggers a plan approval request sent to the team lead

### Plan File (line ~6629)

```
Plan file location: determined by planFilePath
- Read with Edit tool for incremental updates
- Created with Write tool if it doesn't exist
```

### Teammate Plan Approval Flow (line ~3743-3777)

```
Teammate (plan_mode_required)
    |
    v
Calls ExitPlanMode
    |
    v
System sends plan_approval_request to team lead
    |
    v
Team lead reviews plan
    |
    +-- Approve: teammate exits plan mode, proceeds with implementation
    +-- Reject: teammate gets feedback, revises plan
```

---

## 11. Agent Token & Resource Tracking

### Per-Agent Tracking

Each completed agent reports (sdk-tools.d.ts:63-88):

| Field | Type | Description |
|-------|------|-------------|
| `totalToolUseCount` | number | Total tool invocations during agent run |
| `totalDurationMs` | number | Wall-clock execution time |
| `totalTokens` | number | Total tokens consumed |
| `usage.input_tokens` | number | Input tokens |
| `usage.output_tokens` | number | Output tokens |
| `usage.cache_creation_input_tokens` | number/null | Tokens written to cache |
| `usage.cache_read_input_tokens` | number/null | Tokens read from cache |
| `usage.server_tool_use.web_search_requests` | number | Web searches |
| `usage.server_tool_use.web_fetch_requests` | number | Web fetches |
| `usage.service_tier` | string/null | "standard", "priority", or "batch" |
| `usage.cache_creation.ephemeral_1h_input_tokens` | number | 1-hour cache tokens |
| `usage.cache_creation.ephemeral_5m_input_tokens` | number | 5-minute cache tokens |

### Usage in Tool Results (line ~2889-2891)

```
total_tokens: {N}
tool_uses: {N}
duration: {N}ms
```

### Teammate Tracking

For in-process teammates, the system tracks:
- `totalPausedMs` -- time spent waiting for permission responses
- `startTime` / `endTime` -- lifecycle timestamps
- Per-turn progress via `O66(g)` progress tracking function

### Verification Nudge (line ~3472)

After 3+ tasks completed without a verification step, the system injects:

> "NOTE: You just closed out 3+ tasks and none of them was a verification step. Before writing your final summary, spawn the verification agent."

---

## 12. Batch / Ultraplan Orchestration

The `/batch` skill (line ~7996-8064) orchestrates large-scale parallel changes:

### Phase 1: Research and Plan (Plan Mode)

1. Enter plan mode via `EnterPlanMode` tool
2. Launch Explore agents to research scope
3. Decompose into 5-30 independent work units
4. Determine e2e test recipe
5. Write plan file
6. Call `ExitPlanMode` for approval

### Phase 2: Spawn Workers

After plan approval, spawn one background agent per work unit:

```
All agents MUST use:
  isolation: "worktree"
  run_in_background: true
```

Launch all in a single message block for maximum parallelism. Each worker prompt must be fully self-contained (goal, file list, conventions, e2e recipe).

### Phase 3: Track Progress

Render a status table:

```
| # | Unit         | Status  | PR  |
|---|-------------|---------|-----|
| 1 | auth-module | running | --  |
| 2 | api-layer   | done    | url |
| 3 | ui-forms    | failed  | --  |
```

Update as completion notifications arrive. Final summary: "22/24 units landed as PRs".

---

## 13. Hooks Integration

### SubagentStart Hook (line ~5108-5110)

Fires when any sub-agent (Agent tool call) starts.

- **Input**: JSON with `agent_id` and `agent_type`
- **Exit 0**: stdout shown to subagent (injected into its context)
- **Blocking errors**: ignored
- **Matcher**: `fieldToMatch: "agent_type"` (can filter by agent type)

### SubagentStop Hook (line ~5111-5114)

Fires right before a sub-agent concludes.

- **Input**: JSON with `agent_id`, `agent_type`, and `agent_transcript_path`
- **Exit 0**: stdout/stderr not shown
- **Exit 2**: show stderr to subagent and continue having it run (extends the agent's life)
- **Matcher**: `fieldToMatch: "agent_type"`

### TeammateIdle Hook (line ~5125-5128)

Fires when a teammate is about to go idle.

- **Input**: JSON with `teammate_name` and `team_name`
- **Exit 0**: stdout/stderr not shown
- **Exit 2**: show stderr to teammate and PREVENT idle (teammate continues working)

### TaskCompleted Hook (line ~5128-5131)

Fires when a task is being marked completed.

- **Input**: JSON with `task_id`, `task_subject`, `task_description`, `teammate_name`, `team_name`
- **Exit 0**: stdout/stderr not shown
- **Exit 2**: show stderr to model and PREVENT task completion

### WorktreeCreate / WorktreeRemove Hooks (line ~5145-5149)

For custom VCS-agnostic worktree isolation:

- **WorktreeCreate**: Input `{name}`, stdout must return the worktree path. Exit 0 = created.
- **WorktreeRemove**: Input `{worktree_path}`. Exit 0 = removed.

### Full Hook Event List (line ~12890)

```
PreToolUse, PostToolUse, PostToolUseFailure, Notification,
UserPromptSubmit, SessionStart, SessionEnd, Stop,
SubagentStart, SubagentStop, PreCompact, PermissionRequest,
Setup, TeammateIdle, TaskCompleted, ConfigChange,
Elicitation, ElicitationResult, WorktreeCreate, WorktreeRemove,
InstructionsLoaded
```

All tool-lifecycle hooks include `agent_id` and `agent_type` fields, allowing hooks to distinguish between main agent and sub-agent tool calls.

---

## Key Internal Identifiers

| Minified Symbol | Meaning |
|----------------|---------|
| `EW6` | Agent tool definition object |
| `c4` | Agent tool name string constant |
| `kW6` | Fork agent definition |
| `uB` | Explore agent definition |
| `M01` | Plan agent definition |
| `uz4` | claude-code-guide agent definition |
| `i56` | general-purpose agent definition |
| `Cz4` | statusline-setup agent definition |
| `w51` | Verification agent type string |
| `rR` | Main agent execution loop function |
| `Zu8` | Post-completion instruction injection |
| `od` | Tool filtering for agent definitions |
| `H01` | Model resolution function |
| `kI` | Agent ID generation |
| `Px8` | Teammate message wrapper function |
| `aTY` | In-process teammate runner function |
| `fl4` | InProcessBackend class |
| `kx8` | TmuxBackend class |
| `Lx8` | ITermBackend class |
