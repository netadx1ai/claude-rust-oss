# Tool System Implementation

Extracted from `/Volumes/T7Shield/Work2026/claude-rust/unpacked/cli.beautified.js` (v2.1.75).

---

## 1. Tool Definition Interface

Every tool is a plain object conforming to a common interface (no base class). The shape is:

```js
// Composite interface (assembled from all tools):
{
  name: string,                        // e.g. "Read", "Bash", "Edit"
  aliases?: string[],                  // Alternate names (e.g. Agent tool has alias k46)
  searchHint?: string,                 // Short hint for ToolSearch keyword matching
  maxResultSizeChars: number,          // Max chars in result before truncation (e.g. 1e5, 30000)
  strict?: boolean,                    // If true, strict JSON schema mode for API
  shouldDefer?: boolean,               // If true, tool can be deferred (loaded on demand via ToolSearch)
  isMcp?: boolean,                     // True for MCP-origin tools
  isLsp?: boolean,                     // True for LSP tool

  // --- Schema ---
  get inputSchema(): ZodSchema,        // Zod schema (lazy via d6()), converted to JSON Schema for API
  get outputSchema(): ZodSchema,       // Zod schema for structured output
  inputParamAliases?: Record<string, string>,  // Maps alternate param names -> canonical names
  inputJSONSchema?: object,            // Raw JSON Schema (MCP tools use this instead of Zod)
  input_examples?: object[],           // Example inputs sent to API when beta is enabled

  // --- Metadata methods ---
  async description(input?): string,   // Short human-readable description
  async prompt(ctx?): string,          // Full prompt/description sent to the model as the tool's description
  userFacingName(input?): string,      // Display name for UI rendering
  getToolUseSummary?(input): string|null,  // Short summary for display
  getActivityDescription?(input): string,  // "Running ...", "Editing ..." etc.
  isEnabled(): boolean,                // Whether tool is available in current context
  isConcurrencySafe(input?): boolean,  // Can run in parallel with other tools
  isReadOnly(input?): boolean,         // Does not modify state
  isSearchOrReadCommand?(input?): {isSearch, isRead},
  toAutoClassifierInput(input): string,  // Input summary for permission auto-classifier
  getPath?(input): string,             // Extracts file path from input (for permission checks)
  interruptBehavior?(): "block"|"cancel",  // What happens on user interrupt
  isDestructive?(): boolean,           // MCP annotation
  isOpenWorld?(): boolean,             // MCP annotation

  // --- Permission ---
  async checkPermissions(input, ctx): PermissionResult,
  async validateInput?(input, ctx): ValidationResult,
  needsPermissions?(): boolean,
  requiresUserInteraction?(): boolean,

  // --- Execution ---
  async call(input, ctx, canUseTool, assistantMsg, progressCb): { data: T },

  // --- Result formatting ---
  mapToolResultToToolResultBlockParam(data, toolUseId): ToolResultBlock,

  // --- UI rendering ---
  renderToolUseMessage(input): string,
  renderToolUseProgressMessage(input): string,
  renderToolUseRejectedMessage(input): string,
  renderToolUseErrorMessage(input): string,
  renderToolResultMessage(data): string,
  renderToolUseTag?(input): string,
  renderToolUseQueuedMessage?(input): string,
}
```

**Key line references:**
- Tool lookup function `dK`: line 140741
- Alias matching `_5`: line 140737
- Input param aliasing `Fk1`: line 369784

```js
// Line 140737-140742
function _5(A, q) {
    return A.name === q || (A.aliases?.includes(q) ?? !1)
}
function dK(A, q) {
    return A.find((K) => _5(K, q))
}
```

---

## 2. Tool Name Constants

All tool name strings are defined as module-level constants:

| Constant | Value | Line |
|----------|-------|------|
| `U7` | `"Bash"` | 135833 |
| `H4` | `"Read"` | 139366 |
| `r4` | `"Edit"` | 139301 |
| `eK` | `"Write"` | 140425 |
| `aY` | `"Glob"` | 140387 |
| `v9` | `"Grep"` | 140408 |
| `c4` | `"Agent"` | 99329 |
| `tO` | `"WebFetch"` | 139281 |
| `$v` | `"WebSearch"` | 140475 |
| `CJ` | `"NotebookEdit"` | 140429 |
| `wB` | `"TodoWrite"` | 219666 |
| `uv` | `"ToolSearch"` | 236034 |
| `aH` | `"Skill"` | 236332 |
| `aS` | `"TaskStop"` | 99332 |
| `sS` | `"TaskOutput"` | 99339 |
| `PR` | `"TaskCreate"` | 236330 |
| `xk` | `"TaskUpdate"` | 236331 |
| `xw` | `"AskUserQuestion"` | 236846 |
| `oJ` | `"ExitPlanMode"` | 234268 |
| `St` | `"EnterPlanMode"` | 236845 |
| `xl6` | `"LSP"` | 363827 |
| `ul6` | `"ListMcpResourcesTool"` | 364514 |

---

## 3. Tool Catalog / Registration

There is **no class-based registry**. Tools are collected in function `pg()` (line 369183) which returns an array of all tool definition objects:

```js
// Line 369183-369184
function pg() {
    return [
        EW6,    // Agent (prompt builder — the one at line 338117)
        Xk1,    // TaskOutput
        j4,     // Bash
        ...i$() ? [] : [Ug, yb],  // Glob, Grep (disabled on some platforms)
        wD,     // ExitPlanMode
        E9,     // Read
        iX,     // Edit
        pX,     // Write
        Ml,     // NotebookEdit
        dX,     // WebFetch
        Sv,     // TodoWrite
        Pk1,    // WebSearch
        Mk1,    // TaskStop
        JT6,    // AskUserQuestion
        V66,    // Skill
        ml6,    // EnterPlanMode
        ...n$() ? [k8q, b8q, U8q, t8q] : [],  // TaskCreate, TaskGet, TaskUpdate, TaskList
        ...P7q ? [P7q] : [],    // Optional tools (feature-flagged)
        ...W7q ? [W7q] : [],
        ...Z7q ? [Z7q] : [],
        Gg8,    // LSP
        ...ZT6() ? [U1q, e1q] : [],  // EnterWorktree, ExitWorktree
        ...y7() ? [lIY(), iIY(), nIY()] : [],  // TeamCreate, TeamDelete, SendMessage
        ...cIY,  // Additional tools array
        Wl,     // ListMcpResourcesTool
        fl,     // ReadMcpResourceTool
        ...GI() ? [Yp6] : []   // ToolSearch (conditionally added)
    ]
}
```

### Tool Filtering for a Query

Function `lX` (line 369218) filters `pg()` down to the set of tools available for the current query:

```js
// Line 369218-369228
lX = (A) => {
    if (e6(process.env.CLAUDE_CODE_SIMPLE))
        return kT6([j4, E9, iX], A);  // Simple mode: Bash, Read, Edit only
    let q = new Set([Wl.name, fl.name, ...]),
        K = pg().filter((_) => !q.has(_.name)),  // Exclude some tools
        Y = kT6(K, A);  // Apply deny rules from toolPermissionContext
    // Filter REPL mode overrides
    let z = Y.map((_) => _.isEnabled());
    return Y.filter((_, w) => z[w])
};
```

`kT6` (line 369187) removes tools that are denied by user permission rules:

```js
// Line 369187-369193
function kT6(A, q) {
    let K = ag(q);  // Get deny rules
    return A.filter((Y) => {
        let z = JC6(Y);
        return !K.some((_) => _.ruleValue.toolName === z && _.ruleValue.ruleContent === void 0)
    })
}
```

`v66` (line 369195) merges built-in tools with MCP tools:

```js
// Line 369195-369200
function v66(A, q) {
    let K = lX(A);
    let Y = kT6(q, A);   // q = mcp tools from state
    return O0([...K, ...Y], "name")  // dedupe by name
}
```

---

## 4. Tool Schema Definitions (Zod)

All input schemas use Zod (`C` = the Zod module), wrapped in `d6()` (a lazy factory). They are converted to JSON Schema via `jU()` (zodToJsonSchema wrapper) when sent to the API.

### Read (line 235747)
```js
pu9 = d6(() => C.strictObject({
    file_path: C.string().describe("The absolute path to the file to read"),
    offset: C.number().optional().describe("The line number to start reading from..."),
    limit: C.number().optional().describe("The number of lines to read..."),
    pages: C.string().optional().describe('Page range for PDF files (e.g., "1-5", "3", "10-20")...')
}))
```

### Edit (line 343473)
```js
PN1 = d6(() => C.strictObject({
    file_path: C.string().describe("The absolute path to the file to modify"),
    old_string: C.string().describe("The text to replace"),
    new_string: C.string().describe("The text to replace it with (must be different from old_string)"),
    replace_all: HX(C.boolean().default(!1).optional()).describe("Replace all occurrences...")
}))
```

### Write (line 344938)
```js
QEY = d6(() => C.strictObject({
    file_path: C.string().describe("The absolute path to the file to write (must be absolute, not relative)"),
    content: C.string().describe("The content to write to the file")
}))
```

### Grep (line 345361)
```js
cEY = d6(() => C.strictObject({
    pattern: C.string().describe("The regular expression pattern to search for..."),
    path: C.string().optional().describe("File or directory to search in..."),
    glob: C.string().optional().describe('Glob pattern to filter files...'),
    output_mode: C.enum(["content", "files_with_matches", "count"]).optional(),
    "-B": C.number().optional(),
    "-A": C.number().optional(),
    "-C": C.number().optional(),
    context: C.number().optional(),
    "-n": HX(C.boolean().optional()),
    "-i": HX(C.boolean().optional()),
    type: C.string().optional(),
    head_limit: C.number().optional(),
    offset: C.number().optional(),
    multiline: HX(C.boolean().optional())
}))
```

### Glob (line 345766)
```js
nEY = d6(() => C.strictObject({
    pattern: C.string().describe("The glob pattern to match files against"),
    path: C.string().optional().describe("The directory to search in...")
}))
```

### Bash (line 440261)
```js
QZq = d6(() => C.strictObject({
    command: C.string().describe("The command to execute"),
    timeout: C.number().optional().describe("Optional timeout in milliseconds..."),
    description: C.string().optional().describe("Clear, concise description..."),
    run_in_background: HX(C.boolean().optional()).describe("Set to true to run in background..."),
    dangerouslyDisableSandbox: HX(C.boolean().optional()),
    _simulatedSedEdit: C.object({...}).optional()
}))
// Actual schema exposed may omit some fields:
UZq = d6(() => Jh1 ? QZq().omit({run_in_background: !0, _simulatedSedEdit: !0}) : QZq().omit({...}))
```

### ToolSearch (line 236173)
```js
z94 = d6(() => C.object({
    query: C.string().describe('Query to find deferred tools. Use "select:<tool_name>"...'),
    max_results: C.number().optional().default(5).describe("Maximum number of results...")
}))
```

---

## 5. Tool Serialization to API Format

Function `nR1` (line 437263) converts a tool definition into the Anthropic API `custom` tool format:

```js
// Line 437263-437282
async function nR1(A, q) {
    let K = CY("tengu_tool_pear"),
        // Use raw JSON Schema if available (MCP tools), else convert Zod
        Y = "inputJSONSchema" in A && A.inputJSONSchema
            ? A.inputJSONSchema
            : jU(A.inputSchema);  // jU = zodToJsonSchema wrapper
    let z = {
        name: A.name,
        description: await A.prompt({
            getToolPermissionContext: q.getToolPermissionContext,
            tools: q.tools,
            agents: q.agents,
            allowedAgentTypes: q.allowedAgentTypes
        }),
        input_schema: Y
    };
    if (K && A.strict === !0 && q.model && dY6(q.model))
        z.strict = !0;
    if (q.betas?.includes(yA1) && A.input_examples)
        z.input_examples = A.input_examples;
    if (q.deferLoading)
        z.defer_loading = !0;
    if (q.cacheControl)
        z.cache_control = q.cacheControl;
    return z
}
```

---

## 6. Tool Dispatch Mechanism

### Main Dispatch: `ol6` (line 369828)

This is an async generator that dispatches a single tool_use block to the correct handler:

```js
// Line 369828-369931
async function* ol6(A, q, K, Y) {
    // A = tool_use block (name, id, input)
    // q = assistant message
    // K = canUseTool function
    // Y = toolUseContext

    let z = A.name,
        _ = dK(Y.options.tools, z);  // Look up tool by name in available tools

    // Fallback: check global catalog for alias match
    if (!_) {
        let J = dK(pg(), z);
        if (J && J.aliases?.includes(z)) _ = J
    }

    if (!_) {
        // Unknown tool — return error
        yield { message: U1({
            content: [{
                type: "tool_result",
                content: `<tool_use_error>Error: No such tool available: ${z}</tool_use_error>`,
                is_error: !0,
                tool_use_id: A.id
            }]
        })};
        return
    }

    // Abort check, then delegate to tIY -> eIY
    for await (let J of tIY(_, A.id, j, Y, K, q, w, O, $, H))
        yield J
}
```

### Execution Pipeline: `eIY` (line 369974)

The full execution pipeline for a single tool call:

1. **Input validation** (line 369975): `A.inputSchema.safeParse(K)` -- validates input against Zod schema
2. **Tool-specific validation** (line 370015): `A.validateInput?.(J.data, Y)` -- custom validation
3. **Pre-tool hooks** (line 370069): Runs `PreToolUse` hooks via `S7q()`, which can modify input or stop execution
4. **Permission check** (line 370118-370126): Calls `canUseTool` (may prompt user or check rules)
5. **Tool execution** (line 370252): `u = await A.call(X, {...Y, toolUseId: q}, z, _, progressCb)`
6. **Result formatting** (line 370263+): Processes output, runs `mapToolResultToToolResultBlockParam`
7. **Post-tool hooks**: Runs `PostToolUse` hooks
8. **Telemetry**: Records tool use metrics

### Concurrency: `Pi6` class (line 375131)

The `Pi6` class manages parallel tool execution:

```js
// Line 375131-375356
class Pi6 {
    toolDefinitions;
    tools = [];

    addTool(A, q) {
        let K = dK(this.toolDefinitions, A.name);
        // Parse input, check isConcurrencySafe
        A.input = Fk1(K, A.input);  // Apply param aliases
        let Y = K.inputSchema.safeParse(A.input),
            z = Y?.success ? Boolean(K.isConcurrencySafe(Y.data)) : !1;
        this.tools.push({
            id: A.id, block: A, assistantMessage: q,
            status: "queued", isConcurrencySafe: z, pendingProgress: []
        });
        this.processQueue()
    }

    canExecuteTool(A) {
        let q = this.tools.filter((K) => K.status === "executing");
        return q.length === 0 || A && q.every((K) => K.isConcurrencySafe)
    }

    async processQueue() {
        for (let A of this.tools) {
            if (A.status !== "queued") continue;
            if (this.canExecuteTool(A.isConcurrencySafe))
                await this.executeTool(A);
            else if (!A.isConcurrencySafe) break  // Block until non-concurrent finishes
        }
    }

    async executeTool(A) {
        A.status = "executing";
        let O = ol6(A.block, A.assistantMessage, this.canUseTool, {
            ...this.toolUseContext,
            abortController: w
        });
        for await (let H of O) { /* collect results */ }
        A.status = "completed";
    }
}
```

**Concurrency rules:**
- Tools with `isConcurrencySafe() === true` (Read, Glob, Grep, ToolSearch, WebFetch, WebSearch) can run in parallel
- Tools with `isConcurrencySafe() === false` (Edit, Write, Bash, Agent, NotebookEdit, TodoWrite) block the queue
- If a non-concurrent tool errors, sibling tools are aborted via `siblingAbortController`

---

## 7. Built-in Tool Details

### Read (`E9`, line 235799)
- **Name**: `"Read"` (H4)
- **Concurrency safe**: Yes
- **Read-only**: Yes
- **Input**: `{ file_path, offset?, limit?, pages? }`
- **Validates**: File exists, not binary (unless PDF/image), not denied by permissions, not a device file
- **Call** (line 235911): Reads file content using `c54()`, handles text/images/PDFs/notebooks, respects size limits

### Edit (`iX`, line 436925)
- **Name**: `"Edit"` (r4)
- **Concurrency safe**: No
- **Read-only**: No
- **Input**: `{ file_path, old_string, new_string, replace_all? }`
- **Validates** (line 436981): old_string != new_string, file was previously read, not modified since read, not a notebook
- **Param aliases**: `old_str -> old_string`, `new_str -> new_string`, `filePath -> file_path`

### Write (`pX`, line 344956)
- **Name**: `"Write"` (eK)
- **Concurrency safe**: No
- **Read-only**: No
- **Input**: `{ file_path, content }`
- **Validates** (line 345012): File was previously read (unless new file), not modified since read
- **Call** (line 345057): Creates directory if needed, writes with proper encoding/line-endings, notifies LSP

### Bash (`j4`, line 440304)
- **Name**: `"Bash"` (U7)
- **Concurrency safe**: Only if `isReadOnly` (determined by command analysis)
- **Read-only**: Depends on command classification
- **Input**: `{ command, timeout?, description?, run_in_background?, dangerouslyDisableSandbox? }`
- **Max result size**: 30000 chars (smaller than others)
- **Has sandbox support**: Runs commands through sandbox when configured

### Glob (`Ug`, line 345774)
- **Name**: `"Glob"` (aY)
- **Concurrency safe**: Yes
- **Read-only**: Yes
- **Input**: `{ pattern, path? }`
- **Call** (line 345866): Runs `Ma4()` glob search, limited to 100 files by default

### Grep (`yb`, line 345386)
- **Name**: `"Grep"` (v9)
- **Concurrency safe**: Yes
- **Read-only**: Yes
- **Input**: `{ pattern, path?, glob?, output_mode?, -B?, -A?, -C?, context?, -n?, -i?, type?, head_limit?, offset?, multiline? }`
- **Max result size**: 20000 chars
- **Param aliases**: `c -> "-C"`, `include -> "glob"`, `regex -> "pattern"`, etc.

### Agent (`EW6` at line 338117 with `c4` name at line 338134)
- **Name**: `"Agent"` (c4)
- **Aliases**: `k46` (likely "Dispatch" or similar)
- **Concurrency safe**: No
- **Input**: `{ prompt, subagent_type?, description?, model?, resume?, run_in_background?, name?, team_name?, mode?, isolation?, cwd? }`
- **Call** (line 338147): Spawns subagent with specified type, handles resume, background execution, worktree isolation, teammates

### WebFetch (`dX`, line 361620)
- **Name**: `"WebFetch"` (tO)
- **Concurrency safe**: Yes
- **Read-only**: Yes
- **Deferred**: Yes
- **Input**: `{ url, prompt? }`
- **Has 15-minute cache**
- **Handles redirects**: Informs model of cross-host redirects

### WebSearch (`Pk1`, line 362668)
- **Name**: `"WebSearch"` ($v)
- **Concurrency safe**: Yes
- **Read-only**: Yes
- **Deferred**: Yes
- **Input**: `{ query, allowed_domains?, blocked_domains? }`
- **Call** (line 362749): Creates an inner API call with `web_search` server tool, processes results

### NotebookEdit (`Ml`, line 346090)
- **Name**: `"NotebookEdit"` (CJ)
- **Concurrency safe**: No
- **Read-only**: No
- **Deferred**: Yes
- **Input**: `{ notebook_path, cell_id, new_source?, cell_type?, edit_mode? }`
- **Edit modes**: `replace`, `insert`, `delete`

### TodoWrite (`Sv`, line 220226)
- **Name**: `"TodoWrite"` (wB)
- **Concurrency safe**: No
- **Read-only**: No
- **Deferred**: Yes
- **Input**: `{ todos: [{content, status, activeForm}] }`
- **Call** (line 220287): Updates app state's todo list for the current agent

### ToolSearch (`Yp6`, line 236200)
- **Name**: `"ToolSearch"` (uv)
- **Concurrency safe**: Yes
- **Read-only**: Yes
- **Input**: `{ query, max_results? }`
- **Call** (line 236227): Supports `select:<name>` for exact match, keyword search for fuzzy match
- **Result format**: Returns `tool_reference` blocks containing tool names (which causes the API to load those tool schemas)

### Skill (`V66`, line 339170)
- **Name**: `"Skill"` (aH)
- **Input**: `{ skill, args? }`
- **Call** (line 339302): Resolves skill by name, validates it's prompt-type and model-invocable

### AskUserQuestion (`JT6`, line 363354)
- **Name**: `"AskUserQuestion"` (xw)
- **Deferred**: Yes
- **Purpose**: Prompts the user with a multiple-choice question

### LSP (`Gg8`, line 364338)
- **Name**: `"LSP"` (xl6)
- **Deferred**: Yes
- **Purpose**: Code intelligence (definitions, references, symbols, hover)

### Task Management Tools
- **TaskCreate** (`k8q`, line 366218): Creates tasks in the task list
- **TaskUpdate** (`U8q`, line 366577): Updates task status
- **TaskOutput** (`Xk1`, line 362322): Reads output from background tasks; aliases: `AgentOutputTool`, `BashOutputTool`
- **TaskStop** (`Mk1`, line 361948): Kills a running background task; alias: `KillShell`

### Plan Mode Tools
- **ExitPlanMode** (`wD`, line 363062): Prompts user to exit plan mode and start coding
- **EnterPlanMode** (`ml6`, line 365009): Requests permission to enter plan mode

### MCP Resource Tools
- **ListMcpResourcesTool** (`Wl`, line 364594): Lists resources from connected MCP servers
- **ReadMcpResourceTool** (`fl`, line 364758): Reads a specific MCP resource by URI

---

## 8. MCP Tool Integration

### MCP Tool Naming Convention

MCP tools are named `mcp__<serverName>__<toolName>`. Utility functions:

```js
// Line 99457-99483
function pN(A) {               // Parse MCP tool name
    let [K, Y, ...z] = A.split("__");
    if (K !== "mcp" || !Y) return null;
    return { serverName: Y, toolName: z.join("__") || void 0 }
}
function tS(A) { return `mcp__${iO(A)}__` }     // Build prefix
function RK8(A, q) { return `${tS(A)}${iO(q)}` } // Build full name
function Bk(A) { return A.name?.startsWith("mcp__") || A.isMcp === !0 } // Is MCP?
```

### MCP Tool Construction (line 436348)

When an MCP server connects, its tools are fetched via `tools/list` and converted to tool definitions:

```js
// Line 436348-436469
AE = NP(async (A) => {
    // A = connected MCP client
    let q = await A.client.request({ method: "tools/list" }, nE6);
    return q.tools.map((z) => {
        let _ = RK8(A.name, z.name);  // e.g. "mcp__myserver__my_tool"
        return {
            ...uWq,                    // Base MCP tool template
            name: _,
            mcpInfo: { serverName: A.name, toolName: z.name },
            isMcp: !0,
            async description() { return z.description ?? "" },
            async prompt() { return z.description ?? "" },
            isConcurrencySafe() { return z.annotations?.readOnlyHint ?? !1 },
            isReadOnly() { return z.annotations?.readOnlyHint ?? !1 },
            isDestructive() { return z.annotations?.destructiveHint ?? !1 },
            isOpenWorld() { return z.annotations?.openWorldHint ?? !1 },
            inputJSONSchema: z.inputSchema,  // Raw JSON Schema from MCP
            async call(w, O, $, H, j) {
                // Calls MCP server's tools/call with retry logic
                let W = await DT6(A);  // Get connected client
                let Z = await NKz({
                    client: W, tool: z.name, args: w,
                    signal: O.abortController.signal, ...
                });
                return { data: Z.content }
            },
            async checkPermissions() {
                return { behavior: "passthrough", message: "MCPTool requires permission." }
            }
        }
    })
});
```

### Base MCP Tool Template (`uWq`, line 434719)

```js
// Line 434719-434777
uWq = {
    isMcp: !0,
    isEnabled() { return !0 },
    isConcurrencySafe() { return !1 },  // Overridden per-tool
    isReadOnly() { return !1 },          // Overridden per-tool
    name: "mcp",
    maxResultSizeChars: 1e5,
    get inputSchema() { return iqz() },  // passthrough: C.object({}).passthrough()
    async call() { return { data: "" } },
    async checkPermissions() {
        return { behavior: "passthrough", message: "MCPTool requires permission." }
    },
    mapToolResultToToolResultBlockParam(A, q) {
        return { tool_use_id: q, type: "tool_result", content: A }
    }
}
```

---

## 9. Deferred Tool Loading (ToolSearch Mechanism)

### What Makes a Tool Deferred

Function `jZ` (line 236012) determines if a tool should be deferred:

```js
// Line 236012-236017
function jZ(A) {
    if (A.isMcp === !0) return !0;        // All MCP tools are deferred
    if (A.name === uv) return !1;          // ToolSearch itself is never deferred
    if (o54 && A.name === o54) return !1;  // Exempt tool
    if (M8("tengu_defer_all_bn4", !0)) return !0;  // Feature flag: defer everything
    return A.shouldDefer === !0            // Explicit shouldDefer property
}
```

Built-in tools with `shouldDefer: true`:
- TodoWrite, NotebookEdit, WebFetch, WebSearch, AskUserQuestion, TaskOutput, TaskStop, LSP

### ToolSearch Decision Logic (`wi6`, line 433809)

Decides whether to enable ToolSearch mode for a query:

```js
async function wi6(A, q, K, Y, z) {
    // A = model name, q = all tools
    if (!Ki6(A)) return false;  // Model must support tool_reference blocks
    if (!Yi6(q)) return false;  // ToolSearch must be in tool list
    let O = cl8();              // Get mode: "tst", "tst-auto", "standard"
    switch (O) {
        case "tst": return true;
        case "tst-auto":
            // Auto-detect based on tool count threshold
            let { enabled } = await bqz(q, K, Y, A);
            return enabled;
        case "standard": return false;
    }
}
```

### ToolSearch Name Hints (line 236026)

When ToolSearch is enabled, deferred tools are listed by name (with optional search hints):

```js
// Line 236026-236028
function Kp6(A) {
    if (a54() && A.searchHint)
        return `${A.name} — ${A.searchHint}`;
    return A.name
}
```

### ToolSearch Call Implementation (line 236227)

```js
async call(A, { options: { tools: q }, getAppState: K }) {
    let { query: Y, max_results: z = 5 } = A,
        _ = q.filter(jZ);  // Get deferred tools

    // Mode 1: Exact select — "select:toolName1,toolName2"
    let $ = Y.match(/^select:(.+)$/i);
    if ($) {
        let j = $[1].split(",").map((D) => D.trim());
        // Look up each name in deferred tools or all tools
        for (let D of j) {
            let X = dK(_, D) ?? dK(q, D);
            if (X) J.push(X.name);
        }
        return WP1(J, Y, _.length)
    }

    // Mode 2: Keyword search
    let H = await Am9(Y, _, q, z);  // Fuzzy keyword matching
    return WP1(H, Y, _.length)
}
```

### ToolSearch Result Format (line 236292)

Results are returned as `tool_reference` content blocks, which the API interprets to load the full schema:

```js
mapToolResultToToolResultBlockParam(A, q) {
    if (A.matches.length === 0)
        return { type: "tool_result", tool_use_id: q, content: "No matching deferred tools found" };
    return {
        type: "tool_result",
        tool_use_id: q,
        content: A.matches.map((K) => ({
            type: "tool_reference",
            tool_name: K
        }))
    }
}
```

### Keyword Search Scoring (line 236107)

Tools are scored based on name parts and MCP server names:

```js
// Line 236107-236155
if (A.startsWith("mcp__")) {
    let K = A.replace(/^mcp__/, "").toLowerCase();
    // Split into parts for matching
    return { name: A, parts: [...], isMcp: true }
}
// Scoring: exact part match = 10-12 points, partial = 5-6, MCP gets bonus
```

---

## 10. Tool Result Formatting

### Result Flow

1. Tool `call()` returns `{ data: T }`
2. `mapToolResultToToolResultBlockParam(data, toolUseId)` converts to API format
3. `o06()` / `C34()` (line 232506-232546) applies size limits and persistence

### Size Limiting (line 232520)

```js
// Line 232520-232546
async function C34(A, q, K) {
    let Y = A.content;
    if (Yx9(Y))  // Empty result
        return { ...A, content: `(${q} completed with no output)` };
    let z = u34(Y),        // Measure size
        _ = K ?? y34;      // Threshold
    if (z <= _) return A;  // Under limit, return as-is
    // Persist to disk and return summary
    let w = await nX1(Y, A.tool_use_id);
    let O = rX1(w);        // Create summary with filepath
    return { ...A, content: O }
}
```

### Per-Tool Max Result Sizes

| Tool | `maxResultSizeChars` |
|------|---------------------|
| Read | 100,000 |
| Write | 100,000 |
| Edit | 100,000 |
| Bash | 30,000 |
| Glob | 100,000 |
| Grep | 20,000 |
| Agent | 100,000 |
| WebFetch | 100,000 |
| WebSearch | 100,000 |
| NotebookEdit | 100,000 |
| TodoWrite | 100,000 |
| ToolSearch | 100,000 |
| MCP (base) | 100,000 |

---

## 11. Input Parameter Aliasing

Function `Fk1` (line 369784) normalizes parameter names using tool-specific alias maps:

```js
// Line 369784-369798
function Fk1(A, q) {
    if (!A.inputParamAliases || !M8("tengu_tool_input_aliasing", !1)) return q;
    let K = A.inputParamAliases, Y = {};
    for (let [_, w] of Object.entries(q)) {
        let O = K[_];
        if (O && !(O in q)) Y[O] = w;  // Alias to canonical name
        else Y[_] = w
    }
    return Y
}
```

Alias maps per tool:

| Tool | Aliases |
|------|---------|
| Read | `filePath -> file_path`, `filepath -> file_path`, `path -> file_path` |
| Edit | `old_str -> old_string`, `new_str -> new_string`, `oldString -> old_string`, `newString -> new_string`, `filePath -> file_path` |
| Write | `filePath -> file_path`, `filepath -> file_path`, `path -> file_path` |
| Grep | `c -> "-C"`, `C -> "-C"`, `a -> "-A"`, `A -> "-A"`, `b -> "-B"`, `B -> "-B"`, `n -> "-n"`, `i -> "-i"`, `include -> "glob"`, `regex -> "pattern"`, `search -> "pattern"`, `directory -> "path"` |
| Glob | `directory -> "path"` |

---

## 12. Permission System Integration

Each tool implements `checkPermissions()` which returns one of:

- `{ behavior: "allow", updatedInput }` -- proceed
- `{ behavior: "deny", message }` -- block with error
- `{ behavior: "ask", message, suggestions }` -- prompt user
- `{ behavior: "passthrough", message }` -- defer to default permission logic

Key permission helpers:
- `yt(tool, input, ctx)` -- Standard read-only tool permission check (Read, Glob, Grep)
- `qz6(tool, input, ctx)` -- Write/edit tool permission check (Edit, Write, NotebookEdit)
- `yi8(input, ctx)` -- Bash-specific permission logic (analyzes command for safety)
- `Nb(ctx, tool, behavior)` -- Looks up permission rules matching a tool

The tool dispatch (`eIY`) integrates hooks at line 370069:
1. `PreToolUse` hooks run first, can approve/deny/modify input
2. `checkPermissions()` runs next (unless hook already approved)
3. User may be prompted (behavior = "ask")
4. `PostToolUse` hooks run after execution

---

## 13. Activity Description / UI Integration

Each tool provides rendering methods for the terminal UI:

```
renderToolUseMessage     — Shows what the tool is about to do
renderToolUseProgressMessage — Shows progress during execution
renderToolUseQueuedMessage   — Shows when tool is queued (Bash only)
renderToolResultMessage      — Shows the tool's result
renderToolUseRejectedMessage — Shows when permission was denied
renderToolUseErrorMessage    — Shows error details
```

Activity descriptions for the status bar (line 459150):

```js
{
    FileReadTool: "Reading",
    FileWriteTool: "Writing",
    GlobTool: "Searching",
    GrepTool: "Searching",
    BashTool: "Running",
}
```

---

## 14. Tool Classification Sets

At line 371411, tools are classified into read-safe and write groups for speculation/caching:

```js
XbY = new Set(["Edit", "Write", "NotebookEdit"]),       // Write tools
PbY = new Set(["Read", "Glob", "Grep", "ToolSearch", "LSP", "TaskGet", "TaskList"])  // Read tools
```

At line 237120, tools that should never be deferred in REPL mode:

```js
m94 = new Set(["Read", "Write", "Edit", "Glob", "Grep", "Bash", "NotebookEdit"])
```

At line 242700, tools that trigger "modification" tracking:

```js
QB9 = ["Edit", "Write", "NotebookEdit"]
```
