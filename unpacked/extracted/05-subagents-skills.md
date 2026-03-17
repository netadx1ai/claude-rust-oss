# Sub-Agent System & Skill/Plugin System

Deep analysis of two major subsystems in Claude Code's `cli.beautified.js`.

---

## A) SUB-AGENT SYSTEM

### A1. Agent Spawning (AgentTool / `EW6`)

The core Agent tool is defined at **line 338117** as `EW6`, with the tool name stored in variable `c4` (renders as "Agent" or "Task" depending on context). It also has an alias `k46`.

**Input schema** (line 338049-338065):
```javascript
IVY = d6(() => C.object({
    description: C.string().describe("A short (3-5 word) description of the task"),
    prompt: C.string().describe("The task for the agent to perform"),
    subagent_type: C.string().optional().describe("The type of specialized agent to use for this task"),
    model: C.enum(["sonnet", "opus", "haiku"]).optional(),
    resume: C.string().optional().describe("Optional agent ID to resume from"),
    run_in_background: C.boolean().optional().describe("Set to true to run this agent in the background")
}))
// Extended schema adds:
bVY = d6(() => {
    let A = C.object({
        name: C.string().optional().describe("Name for the spawned agent. Makes it addressable via SendMessage({to: name})"),
        team_name: C.string().optional().describe("Team name for spawning"),
        mode: GK7().optional().describe('Permission mode (e.g., "plan")')
    });
    return IVY().merge(A).extend({
        isolation: C.enum(["worktree"]).optional(),
        cwd: C.string().optional()
    })
})
```

**Output schema** (line 338097-338116) returns one of three statuses:
- `completed` -- synchronous agent finished, includes content, token usage, tool use count
- `async_launched` -- background agent started, includes agentId, outputFile path
- `queued_to_running` -- message queued to an already-running agent

**The `call()` method** (line 338147) is the main spawn entry point. Key flow:

1. **Team check** (line 338164-338190): If `team_name` is provided and Teams feature is available, spawns an in-process teammate via `Oi4()` instead of a regular subagent.
2. **Resume path** (line 338192-338213): If `resume` is provided, loads previous transcript from `W$(z)` storage path, reconstructs messages via `dc6(cc6(SV1(t)))`, and checks if the worktree still exists.
3. **Agent type resolution** (line 338215-338237): Determines which agent definition to use:
   - If no `subagent_type` and fork experiment is active (`tH()`), uses the `kW6` fork definition
   - Otherwise looks up from `agentDefinitions.activeAgents` array
   - Throws if the type is not found or is denied by permission rules
4. **MCP server requirement check** (line 338238-338258): Waits up to 30s for required MCP servers to connect.
5. **Worktree creation** (line 338328-338331): If `isolation === "worktree"`, calls `pc6(agentName)` to create an isolated git worktree.
6. **System prompt construction** (line 338273-338307):
   - **Fork agents**: Inherit the parent's rendered system prompt and full conversation context
   - **Typed agents**: Call `R.getSystemPrompt({toolUseContext})` for a fresh system prompt
7. **Async vs sync execution** (line 338319-338320): Background if `run_in_background=true` OR `R.background=true` OR fork experiment active OR proactive agent active.

### A2. Agent Types and Definitions

**Built-in agents** are defined at specific locations:

**General-purpose agent** (line 244421-244428):
```javascript
i56 = {
    agentType: "general-purpose",
    whenToUse: "General-purpose agent for researching complex questions, searching for code, and executing multi-step tasks.",
    tools: ["*"],
    source: "built-in",
    baseDir: "built-in",
    getSystemPrompt: Mg9
}
```

**Fork agent** (line 243981-243991):
```javascript
kW6 = {
    agentType: "fork",  // zg9 = "fork"
    whenToUse: "Implicit fork — inherits full conversation context. Not selectable via subagent_type; triggered by omitting subagent_type when the fork experiment is active.",
    tools: ["*"],
    maxTurns: 200,
    model: "inherit",
    permissionMode: "bubble",
    source: "built-in",
    baseDir: "built-in",
    getSystemPrompt: () => ""
}
```

**Statusline-setup agent** (line 244432-244439):
```javascript
Cz4 = {
    agentType: "statusline-setup",
    whenToUse: "Use this agent to configure the user's Claude Code status line setting.",
    tools: ["Read", "Edit"],
    source: "built-in",
    model: "sonnet",
    color: "orange",
    getSystemPrompt: () => `You are a status line setup agent...`
}
```

**Custom agent definition schema** (line 324708-324716):
```javascript
bU4 = d6(() => C.object({
    description: C.string().describe("Natural language description of when to use this agent"),
    tools: C.array(C.string()).optional(),
    disallowedTools: C.array(C.string()).optional(),
    prompt: C.string().describe("The agent's system prompt"),
    model: C.string().optional(),
    mcpServers: C.array(DfY()).optional(),
    criticalSystemReminder_EXPERIMENTAL: C.string().optional(),
    skills: C.array(C.string()).optional(),
    maxTurns: C.number().int().positive().optional()
}).describe("Definition for a custom subagent that can be invoked via the Agent tool."))
```

**Agent definition loading** (line 249999-250046): The `bI` memoized function loads agents from:
1. **Markdown files** in agent directories -- parsed via `A24()` which reads frontmatter
2. **Plugin agents** -- loaded via `Fp6()` from enabled plugins
3. **Settings-based agents** -- loaded via `D01()` from JSON settings (using `Up6()` / `e_4()`)
4. All are merged, deduplicated by `pv()`, and returned as `{activeAgents, allAgents, failedFiles}`

**Markdown agent frontmatter** (line 249828-249927) supports these fields:
- `name` (required), `description` (required), `tools`, `disallowedTools`, `skills`
- `model` (string or "inherit"), `color`, `background` (true/false)
- `memory` (user/project/local), `isolation` ("worktree")
- `effort`, `permissionMode`, `maxTurns`, `mcpServers`, `hooks`

### A3. Worktree Isolation

Worktree creation is handled by `ix8()` at **line 334850** and the higher-level `pc6()` (createAgentWorktree, line 334797).

**Creation flow** (`ix8`, line 334850-334917):
1. Path is `<gitRoot>/.claude/worktrees/<agentName>`
2. Branch name is `worktree-<agentName>`
3. If worktree already exists (rev-parse succeeds), returns `{existed: true}`
4. For PR-based work: fetches `pull/<prNumber>/head` from origin
5. Otherwise: fetches the default branch from origin
6. Cleans up any existing branch with same name, then runs `git worktree add -b <branch> <path> <base>`

**Post-creation setup** (`nx8`, line 334919+):
- Reads `.worktreeinclude` file to copy additional files into the worktree
- Copies `settings.local.json` into the worktree
- Configures git hooks to use hooks from the main repository
- Symlinks directories listed in `settings.worktree.symlinkDirectories` (e.g., `node_modules`)

**Cleanup** (line 338357-338378): After agent completes:
```javascript
n = async () => {
    // If hook-based, keep the worktree
    // If head commit hasn't changed (no changes made), remove worktree
    // If changes were made, keep worktree and return path + branch
}
```

**Session-level worktree** (`Fc6`, line 335061-335095): For `--worktree` CLI flag, creates a worktree and optionally a tmux session.

**Worktree removal** (line 276470-276489):
```javascript
let Y = await uA(CA(), ["worktree", "remove", "--force", A], {...});
// Falls back to `rm -rf` if git worktree remove fails
```

**Hook-based worktrees** (line 335063-335072): For non-git VCS, uses `WorktreeCreate`/`WorktreeRemove` hooks from settings.json.

### A4. Background Agent Execution

Background agents are launched when `j6 === true` (line 338319-338320):
```javascript
j6 = (_ === true || R.background === true || i || e ||
      (hVY?.isProactiveActive() ?? false)) && !cV1 && !Y6;
```

Where `cV1 = e6(process.env.CLAUDE_CODE_DISABLE_BACKGROUND_TASKS)`.

**Async launch path** (line 338379-338505):
1. Creates a task entry via `ci4()` with description, prompt, and agent info
2. Registers agent name in `agentNameRegistry` (for SendMessage addressing)
3. Runs `q66(r, callback)` which sets up the agent context and executes in background
4. Iterates over `rR()` (the main agent loop) collecting messages
5. On completion: runs handoff classifier `Zu8()` for security review, updates task status
6. Returns immediately with `{status: "async_launched", agentId, outputFile}`

**Auto-background** (line 338542-338583): Foreground agents can be promoted to background mid-execution. A `backgroundSignal` promise races against the message iterator. If the signal fires (user triggers backgrounding), the agent transitions to full async mode.

**Background agent timeout** (line 337870):
```javascript
if (e6(process.env.CLAUDE_AUTO_BACKGROUND_TASKS) || M8("tengu_auto_background_agents", false))
    return 120000;  // 2 minutes
```

### A5. Agent Resume Mechanism

**Resume is triggered** by passing `resume: <agentId>` to the Agent tool (line 338192-338213):

```javascript
if (z) {  // z = resume parameter
    let o = Z.tasks[z];
    // If agent is still running, queue message to it
    if (hG(o) && !HG6(o) && o.status === "running")
        return nV1(z, A, J.setAppStateForTasks ?? J.setAppState), {
            data: { status: "queued_to_running", agentId: z, prompt: A }
        };
    // Load previous transcript
    let t = await DG6(W$(z));
    if (!t) throw Error(`No transcript found for agent ID: ${z}`);
    v = dc6(cc6(SV1(t)));  // Parse and reconstruct messages
    let r = await ku8(W$(z));  // Load metadata (agentType, worktreePath)
    if (!q) V = r?.agentType;
    let l = r?.worktreePath;
    if (l) try { await RVY.access(l), N = l } catch {...}  // Check worktree still exists
}
```

The resumed agent gets its full previous message history prepended, plus the new prompt appended. Metadata (including worktree path) is stored at `W$(agentId)`.

### A6. Team/Swarm Orchestration

**TeammateTool** is defined at **line 276546** with schema:
```javascript
je9 = d6(() => C.strictObject({
    operation: C.enum(["spawnTeam", "cleanup"]),
    agent_type: C.string().optional(),
    team_name: C.string().optional(),
    description: C.string().optional()
}))
```

**In-process teammate spawning** (`fZ6`, line 276557-276638):
1. Creates a unique agent ID via `Fk(name, teamName)` and task ID via `dN("in_process_teammate")`
2. Sets up an `AbortController` for lifecycle management
3. Creates a local task entry with status tracking
4. Registers the teammate in AppState with full metadata:
   - `type: "in_process_teammate"`, `status: "running"`
   - `identity: {agentId, agentName, teamName, color, planModeRequired, parentSessionId}`
   - `pendingUserMessages: []`, `messages: []`
   - `permissionMode: w ? "plan" : "default"`

**Teammate lifecycle management** (line 276641-276684, `$Z1`):
- Abort the teammate's controller
- Remove from team context's `teammates` map
- Set status to `"killed"`, clear pending messages

**Exported teammate operations** (line 276703-276738):
- `requestTeammateShutdown` -- sets `shutdownRequested: true`
- `injectUserMessageToTeammate` -- adds message to `pendingUserMessages` array
- `appendTeammateMessage` -- adds to message history
- `getAllInProcessTeammateTasks` / `findTeammateTaskByAgentId`

**Team cleanup** (line 276470-276531): Removes worktrees via `git worktree remove --force`, cleans up team directory and tasks directory.

**Batch/swarm orchestration** (line 467980-468018): The "batch" skill implements a 3-phase pattern:
1. **Phase 1**: Research and write a plan with numbered work units
2. **Phase 2**: Spawn one background agent per work unit, all with `isolation: "worktree"` and `run_in_background: true`, launched in a single message block for parallelism
3. **Phase 3**: Track progress via a status table, parse PR URLs from agent results

### A7. Agent Message Passing

**SendMessage tool** (`dIY`, line 368556+) enables inter-agent communication:

```
Schema:
- to: string (recipient name or "*" for broadcast)
- message: string | structured protocol object
- summary: 5-10 word preview
```

**Addressing** (line 368568-368576):
| Address | Meaning |
|---------|---------|
| `"researcher"` | Direct message to teammate named "researcher" |
| `"*"` | Broadcast to all teammates (except yourself) |

**Structured protocol messages** (line 368613+):
- `shutdown_request` -- asks teammate to gracefully shut down
- `shutdown_approval` -- teammate accepts shutdown
- `plan_approval` / `plan_rejection` -- for plan-mode teammates

**Message injection** (`mQ6`, line 276732-276738): Messages are injected into a teammate's `pendingUserMessages` array and `messages` history.

**Fork worker system prompt** (line 243942-243966): Fork agents receive strict rules:
```
RULES (non-negotiable):
1. You ARE the fork. Do NOT spawn sub-agents; execute directly.
2. Do NOT converse, ask questions, or suggest next steps
3. USE your tools directly: Bash, Read, Write, etc.
...
9. Your response MUST begin with "Scope:". No preamble.
```

**Worktree context message** (line 243969-243970):
```javascript
function yz4(A, q) {
    return `You've inherited the conversation context above from a parent agent working in ${A}.
    You are operating in an isolated git worktree at ${q}...`
}
```

**Handoff security classifier** (`Zu8`, line 337926-337964): When a sub-agent completes, if the parent is in `auto` permission mode, a classifier reviews the sub-agent's work:
```javascript
text: "Sub-agent has finished and is handing back control to the main agent.
       Review the sub-agent's work based on the block rules..."
```
Returns either null (safe), a warning (classifier unavailable), or a `SECURITY WARNING` with the flagged reason.

---

## B) SKILL / PLUGIN SYSTEM

### B1. Skill Loading

Skills are loaded from four sources, aggregated by `SZ` (memoized, line 432775):

```javascript
SZ = _8(async (A) => {
    let [{skillDirCommands, pluginSkills, bundledSkills, builtinPluginSkills}, _, w] =
        await Promise.all([U4z(A), s56(), OWq ? OWq(A) : Promise.resolve([])]);
    let O = Q54();  // conditional/dynamic skills already activated
    let $ = [...Y, ...z, ...q, ...w, ..._, ...K, ...ul8()].filter((D) => D.isEnabled());
    // Merge dynamic skills that aren't already in the list
    ...
});
```

**`U4z(A)`** (line 432605-432625) loads:
1. `hV8(A)` -- skill directory commands (from filesystem)
2. `iN8()` -- plugin skills

**Skill directory loading** (`hV8`, line 235336-235378):
- **Managed skills**: `<policySettingsDir>/.claude/skills/` (source: "policySettings")
- **User skills**: `~/.claude/skills/` (source: "userSettings")
- **Project skills**: `<projectRoot>/.claude/skills/` (source: "projectSettings")
- **Additional project skills**: From additional working directories
- **Legacy commands**: From `commands/` directories

Each directory is scanned for subdirectories containing `SKILL.md` files.

**Plugin skill loading** (line 246240-246272):
```javascript
// For each enabled plugin:
if (z.skillsPath) {
    let O = await A_4(z.skillsPath, z.name, z.source, z.manifest, z.path, _);
}
if (z.skillsPaths) {
    // Load from each additional skill path
}
```

**Deduplication** (line 235349-235367): Skills from the same file (detected via content hash) are deduplicated, keeping the first occurrence.

**Conditional skills** (line 235370-235376): Skills with `paths` frontmatter are stored in `OW6` map and only activated when matching files are touched.

### B2. Skill Manifest Format (Frontmatter Parsing)

**Frontmatter parser** (`yj`, line 131849-131877):
```javascript
function yj(A, q) {
    let K = /^---\s*\n([\s\S]*?)---\s*\n?/,
        Y = A.match(K);
    if (!Y) return { frontmatter: {}, content: A };
    let z = Y[1] || "",
        _ = A.slice(Y[0].length),
        w = {};
    try {
        let O = D_8(z);  // YAML parse
        if (O && typeof O === "object" && !Array.isArray(O)) w = O
    } catch {
        try {
            let O = Iy5(z);  // Fallback: sanitize then re-parse
            let $ = D_8(O);
            if ($ && typeof $ === "object" && !Array.isArray($)) w = $
        } catch (O) {
            k(`Failed to parse YAML frontmatter${$}: ${O instanceof Error?O.message:O}`)
        }
    }
    return { frontmatter: w, content: _ }
}
```

**Skill frontmatter fields** (extracted from `g54` builder at line 234962 and the loading code at line 235067):

| Field | Type | Description |
|-------|------|-------------|
| `name` | string | Display name (optional, defaults to directory name) |
| `description` | string | What the skill does |
| `allowed-tools` | string/array | Tools the skill can use |
| `user-invocable` | boolean | Whether users can invoke via slash command (default: true) |
| `disable-model-invocation` | boolean | Prevent model from auto-invoking |
| `model` | string | Model override ("inherit", "sonnet", "opus", etc.) |
| `when_to_use` | string | Guidance for when to auto-invoke |
| `version` | string | Skill version |
| `argument-hint` | string | Hint for arguments (e.g., `"<file>"`) |
| `arguments` | object | Named argument definitions |
| `context` | string | `"fork"` to run in a forked agent |
| `agent` | string | Agent type to use for execution |
| `paths` | string | Comma-separated glob patterns for conditional activation |
| `hooks` | object | Hook definitions (PreToolUse, PostToolUse, etc.) |

**Skill object construction** (`g54`, line 234962-235014):
```javascript
function g54({skillName, displayName, description, hasUserSpecifiedDescription,
              markdownContent, allowedTools, argumentHint, argumentNames,
              whenToUse, version, model, disableModelInvocation, userInvocable,
              source, baseDir, loadedFrom, hooks, executionContext, agent, paths}) {
    return {
        type: "prompt",
        name: skillName,
        description,
        allowedTools,
        ...
        loadedFrom,  // "skills", "commands_DEPRECATED", "plugin", "bundled"
        source,      // "userSettings", "projectSettings", "policySettings", "plugin", "builtin", "bundled"
        ...
    }
}
```

### B3. Skill Invocation Flow (Slash Commands -> Tool Call)

**SkillTool definition** (`V66`, line 339170-339250):

```javascript
V66 = {
    name: aH,  // "Skill"
    searchHint: "invoke a slash-command skill",
    inputSchema: QVY(),  // { skill: string, args?: string }
    outputSchema: UVY(), // union of inline result or forked result
    ...
}
```

**Invocation flow**:

1. **User types `/something`** or model decides to invoke a skill
2. **`validateInput()`** (line 339189-339220): Strips leading `/`, looks up skill via `z66(name, allSkills)`, checks `disableModelInvocation` flag
3. **`checkPermissions()`** (line 339222+): Checks deny rules from `toolPermissionContext`, then checks allow rules. Plugin skills from trusted marketplaces get auto-allowed.
4. **Execution** splits into two paths:

**Inline execution**: The skill's markdown content is injected as a system message with `<command-name>` tags. The model reads and follows the instructions directly. Returns `{status: "inline", allowedTools, model}`.

**Forked execution** (line 339062-339106): When `context === "fork"` or `agent` is specified:
```javascript
k(`SkillTool executing forked skill ${q} with agent ${P.agentType}`);
for await (let V of rR({
    agentDefinition: P,
    promptMessages: W,
    toolUseContext: {...Y, getAppState: X},
    canUseTool: z,
    isAsync: false,
    querySource: "agent:custom",
    model: A.model,
    availableTools: Y.options.tools,
    override: { agentId: $ }
})) { ... }
let G = dv1(f, "Skill execution completed");
return { data: { success: true, commandName: q, status: "forked", agentId: $, result: G } }
```

**Skill prompt construction** (`VP1`, line 236476-236498):
```javascript
VP1 = _8(async (A) => {
    return `Execute a skill within the main conversation

When users ask you to perform tasks, check if any of the available skills match...

How to invoke:
- Use this tool with the skill name and optional arguments
- Examples:
  - \`skill: "pdf"\` - invoke the pdf skill
  - \`skill: "commit", args: "-m 'Fix bug'"\` - invoke with arguments
  - \`skill: "ms-office-suite:pdf"\` - invoke using fully qualified name

Important:
- When a skill matches the user's request, this is a BLOCKING REQUIREMENT: invoke the relevant Skill tool BEFORE generating any other response
- If you see a <${TP}> tag in the current conversation turn, the skill has ALREADY been loaded`
})
```

**Skill budget system** (line 236385-236432): Skills listed in the tool prompt are budget-constrained:
- `J94 = 0.02` (2% of context window)
- `M94 = 4` (chars per token)
- `D94 = 16000` (default char budget)
- Skills are truncated with `...` if they exceed the per-skill budget

### B4. Hooks System

**All hook event types** (line 99676 / 324503):
```javascript
bu = ["PreToolUse", "PostToolUse", "PostToolUseFailure", "Notification",
      "UserPromptSubmit", "SessionStart", "SessionEnd", "Stop",
      "SubagentStart", "SubagentStop", "PreCompact", "PermissionRequest",
      "Setup", "TeammateIdle", "TaskCompleted", "Elicitation",
      "ElicitationResult", "ConfigChange", "WorktreeCreate",
      "WorktreeRemove", "InstructionsLoaded"]
```

**Hook input schemas** (line 324510-324527):

- **PreToolUse** (line 324511): `{session_id, transcript_path, cwd, agent_id?, agent_type?, hook_event_name: "PreToolUse", tool_name, tool_input, tool_use_id}`
- **PostToolUse** (line 324521): Same + `tool_response`
- **PostToolUseFailure** (line 324527): Same + `error, is_interrupt`

**PreToolUse hook execution** (`Qg8`, line 451157-451178):
```javascript
async function* Qg8(A, q, K, Y, z, _, w = DH, O, $) {
    let H = Y.getAppState(),
        j = Y.agentId ?? R1();
    if (!gh1("PreToolUse", H, j)) return;  // Check if hooks are registered
    let J = {
        ...pw(z, void 0, Y),
        hook_event_name: "PreToolUse",
        tool_name: A,
        tool_input: K,
        tool_use_id: q
    };
    yield* ob({  // Execute hooks via ob() generator
        hookInput: J, toolUseID: q, matchQuery: A,
        signal: _, timeoutMs: w, toolUseContext: Y, requestPrompt: O
    })
}
```

**PostToolUse hook execution** (`Ug8`, line 451180-451196): Same pattern but with `tool_response` added to input.

**Hook results processing** (line 369630-369740, `S7q`):
PreToolUse hooks can yield:
- `blockingError` -- deny the tool use
- `permissionBehavior: "allow"/"deny"/"ask"` -- override permission decision
- `updatedInput` -- modify the tool's input before execution
- `preventContinuation` / `stopReason` -- halt the agent
- `additionalContexts` -- inject extra context messages

PostToolUse hooks (line 369488-369525) can:
- Emit system messages with hook output
- Trigger `preventContinuation` to stop the agent
- Provide `stopReason`

**Hook matcher** (line 101418): Hooks use a `matcher` string:
- A tool name: `"Bash"`
- Pipe-separated list: `"Edit|Write"`
- Empty string: matches all tools

**Hook types** can be `"command"` (shell command) or `"function"` (REPL-only, for Stop hooks).

**Subagent hook conversion** (line 250056):
```javascript
if (z && w === "Stop") $ = "SubagentStop",
    k(`Converting Stop hook to SubagentStop for ${Y} (subagents trigger SubagentStop)`);
```

**Plugin hook loading** (`QB`, line 246360-246395):
```javascript
QB = _8(async () => {
    let {enabled: A} = await SY();
    // Initialize empty arrays for all 21 hook event types
    for (let Y of A) {
        if (!Y.hooksConfig) continue;
        let z = xg9(Y);  // Parse plugin's hook config
        for (let _ of Object.keys(z)) q[_].push(...z[_])
    }
    // Register hooks globally
    ju1(), i86(q);
});
```

**Frontmatter hooks** (line 250049-250064, `K24`): Agent and skill definitions can embed hooks in their frontmatter. These are registered per-session:
```javascript
function K24(A, q, K, Y, z = false) {
    for (let w of bu) {  // Iterate all hook event types
        let O = K[w];
        if (!O || O.length === 0) continue;
        if (z && w === "Stop") $ = "SubagentStop";  // Convert for subagents
        for (let H of O) {
            let j = H.matcher ?? "",
                J = H.hooks;
            for (let M of J) mY1(A, q, $, j, M), _++
        }
    }
}
```

### B5. Plugin Marketplace Integration

**Trusted marketplaces** (line 99838):
```javascript
QN = new Set([
    "claude-code-marketplace", "claude-code-plugins", "claude-plugins-official",
    "anthropic-marketplace", "anthropic-plugins", "agent-skills",
    "life-sciences", "knowledge-work-plugins"
]);
Q_5 = new Set(["knowledge-work-plugins"]);
```

**Plugin manifest locations** (line 99945-99968):
```javascript
// Remote marketplace:
path: C.string().optional().describe("Path to marketplace.json within repo (defaults to .claude-plugin/marketplace.json)")
// Local plugin:
path: C.string().describe("Local directory containing .claude-plugin/marketplace.json")
```

**Marketplace schema** (line 100012):
```javascript
C.object({
    plugins: C.array(_25()).describe("Collection of available plugins in this marketplace"),
    forceRemoveDeletedPlugins: C.boolean().optional(),
})
```

**Plugin settings** (line 100177):
```javascript
enabledPlugins: C.record(C.string(), C.union([
    C.array(C.string()), C.boolean(), C.undefined()
])).optional().describe('Enabled plugins using plugin-id@marketplace-id format')
```

**Plugin loading** from enabled plugins loads four component types:
- **Skills** (`iN8` via `A_4()`, line 246240-246272)
- **Agents** (`Fp6` via `r_4()`, line 249628-249650)
- **Hooks** (`QB` via `xg9()`, line 246360-246395)
- **Output styles** (`Y_4` / `z_4`, line 246401-246446)

**Plugin agent definition** (`o_4`, line 249535-249607): Plugin agents support additional fields:
- `background: true` -- always run in background
- `memory: "user"/"project"/"local"` -- memory scope
- `isolation: "worktree"` -- run in isolated worktree
- `color` -- display color

**Plugin trust check** (`qn4`, line 339121-339127):
```javascript
function qn4(A) {
    if (A.source !== "plugin" || !A.pluginInfo?.repository) return false;
    let q = A.pluginInfo.repository.lastIndexOf("@");
    if (q <= 0) return false;
    let K = A.pluginInfo.repository.slice(q + 1);
    return QN.has(K)  // Check against trusted marketplace set
}
```

### B6. Conditional Skill Activation (Path-Based)

**Path extraction from frontmatter** (`Vu9`, line 234953-234959):
```javascript
function Vu9(A) {
    if (!A.paths || typeof A.paths !== "string") return;
    let q = Sz1(A.paths).map((K) => {
        return K.endsWith("/**") ? K.slice(0, -3) : K  // Normalize trailing /**
    }).filter((K) => K.length > 0);
    if (q.length === 0 || q.every((K) => K === "**")) return;  // Skip wildcard-only
    return q
}
```

**Conditional storage** (line 235370-235376): During skill loading, skills with `paths` are separated:
```javascript
for (let f of X)
    if (f.type === "prompt" && f.paths && f.paths.length > 0 && !JP1.has(f.name))
        Z.push(f);  // Conditional
    else
        W.push(f);  // Unconditional
for (let f of Z) OW6.set(f.name, f);  // Store in pending map
```

**Activation trigger** (`JW6`, line 235281-235309):
```javascript
function JW6(A, q) {
    if (OW6.size === 0) return [];
    let K = [];
    for (let [Y, z] of OW6) {
        if (z.type !== "prompt" || !z.paths || z.paths.length === 0) continue;
        let _ = m54.default().add(z.paths);  // Create ignore-style matcher
        for (let w of A) {
            let O = Gu9(w) ? Tu9(q, w) : w;  // Normalize path
            if (_.ignores(O)) {
                gd.set(Y, z);           // Move to active skills
                OW6.delete(Y);           // Remove from pending
                JP1.add(Y);             // Mark as activated (prevent re-deactivation)
                K.push(Y);
                k(`[skills] Activated conditional skill '${Y}' (matched path: ${O})`);
                break
            }
        }
    }
    // Emit telemetry and notify subscribers
    if (K.length > 0) {
        d("tengu_dynamic_skills_changed", {
            source: "conditional_paths", addedCount: K.length, ...
        });
        for (let Y of SV8) try { Y() } catch (z) { z6(z) }
    }
    return K
}
```

**Key data structures**:
- `OW6` (Map) -- pending conditional skills (not yet activated)
- `gd` (Map) -- activated dynamic skills
- `JP1` (Set) -- skill names that have been activated (prevents re-deactivation on reload)
- `SV8` (Array) -- subscriber callbacks notified when skills change

The matcher uses the `ignore` library (via `m54`), supporting gitignore-style glob patterns. When any file touched by the agent matches a skill's `paths` patterns, that skill is immediately activated and becomes available for the rest of the session.

---

## Key File References

All code is in `/Volumes/T7Shield/Work2026/claude-rust/unpacked/cli.beautified.js`:

| Component | Lines |
|-----------|-------|
| AgentTool definition & call() | 338049-338700 |
| General-purpose agent | 244421-244428 |
| Fork agent definition | 243981-243991 |
| Fork worker system prompt | 243942-243966 |
| Agent prompt construction | 244008-244161 |
| Worktree creation (ix8) | 334850-334917 |
| Worktree setup (nx8) | 334919-335000 |
| Agent definition loading | 249999-250046 |
| Agent MD frontmatter parsing | 249828-249927 |
| Agent JSON settings parsing | 249754-249816 |
| Plugin agent loading | 249628-249650 |
| TeammateTool schema | 276546-276551 |
| In-process teammate spawn | 276557-276638 |
| Teammate lifecycle | 276641-276738 |
| SendMessage tool | 368554-368630 |
| Handoff security classifier | 337926-337964 |
| Frontmatter parser | 131849-131877 |
| Skill object builder (g54) | 234962-235014 |
| Skill directory loading | 235336-235378 |
| Plugin skill loading | 246240-246272 |
| Conditional skill paths parser | 234953-234959 |
| Conditional skill activation | 235281-235309 |
| SkillTool definition | 339170-339250 |
| Skill forked execution | 339062-339106 |
| Skill prompt (VP1) | 236476-236498 |
| All skill aggregation (SZ) | 432775-432798 |
| Hook event types | 99676, 324503 |
| PreToolUse hook execution | 451157-451178 |
| PostToolUse hook execution | 451180-451196 |
| Hook result processing | 369630-369740 |
| Plugin hook loading | 246360-246395 |
| Frontmatter hook registration | 250049-250064 |
| Trusted marketplaces | 99838 |
| Plugin manifest schema | 100012 |
| Batch/swarm skill | 467980-468018 |
