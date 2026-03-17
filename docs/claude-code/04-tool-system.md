# 04 - Tool System (Claude Code v2.1.75)

> Deep reverse-engineering of the tool subsystem in `cli.js` (~14,814 lines, minified ESM).
> Types source: `sdk-tools.d.ts` (unminified, auto-generated from JSON Schema).

---

## 1. Tool Catalog

Claude Code ships **24+ built-in tools** plus an open-ended number of MCP tools.
The complete list of tool name constants extracted from the bundle:

| Minified var | Tool name string       | Object var | Category         |
|-------------|------------------------|------------|------------------|
| `U7`        | `"Bash"`               | `j4`       | Shell            |
| `H4`        | `"Read"`               | `E9`       | File read        |
| `r4`        | `"Edit"`               | `iX`       | File edit        |
| `eK`        | `"Write"`              | `pX`       | File write       |
| `aY`        | `"Glob"`               | `Ug`       | File search      |
| `v9`        | `"Grep"`               | `yb`       | Content search   |
| `c4`        | `"Agent"`              | `EW6`      | Sub-agent        |
| `tO`        | `"WebFetch"`           | `dX`       | Web fetch        |
| `$v`        | `"WebSearch"`          | `Pk1`      | Web search       |
| `CJ`        | `"NotebookEdit"`       | `Ml`       | Notebook         |
| `wB`        | `"TodoWrite"`          | `Sv`       | Task management  |
| `xw`        | `"AskUserQuestion"`    | `JT6`      | User interaction |
| `sS`        | `"TaskOutput"`         | `Xk1`      | Background tasks |
| `aS`        | `"TaskStop"`           | `Mk1`      | Background tasks |
| `bk`        | `"ExitPlanMode"`       | `wD`       | Plan mode        |
| `St`        | `"EnterPlanMode"`      | (inline)   | Plan mode        |
| `hP1`       | `"EnterWorktree"`      | `U1q`      | Git worktree     |
| `SP1`       | `"ExitWorktree"`       | `e1q`      | Git worktree     |
| `TI`        | `"SendMessage"`        | `dIY`      | Team/swarm       |
| `aH`        | `"Skill"`              | `V66`      | Skill/plugin     |
| `xl6`       | `"LSP"`                | `Gg8`      | Language server   |
| `ul6`       | `"ListMcpResourcesTool"` | `Wl`     | MCP resources    |
| (inline)    | `"ReadMcpResourceTool"` | `fl`      | MCP resources    |
| (const)     | `"ToolSearch"`         | `Yp6`      | Deferred loading |

Additional tools discovered: `CronCreate`, `CronDelete`, `CronList` (conditional), `Brief` (conditional), `TeamCreate`, `TeamDelete`, `Config`, `SubscribeMcpResource`, `UnsubscribeMcpResource`, `SubscribePolling`, `UnsubscribePolling`.

---

## 2. Tool Interface (Shape of Every Tool Object)

Every tool is a plain object conforming to an internal `Tool` interface. Key fields observed:

```
{
  name: string,                    // Wire name sent to API
  aliases?: string[],              // Alternate names (e.g., Agent has "Task" alias)
  searchHint?: string,             // Short description for ToolSearch ranking
  shouldDefer?: boolean,           // true = lazy-loaded via ToolSearch
  maxResultSizeChars: number,      // Max chars in tool result
  strict?: boolean,                // Enable strict JSON schema mode
  input_examples?: object[],       // Example inputs for API
  isMcp?: boolean,                 // true for MCP-sourced tools

  // Schema (Zod objects, lazily evaluated via d6())
  get inputSchema(): ZodSchema,
  get outputSchema(): ZodSchema,
  inputParamAliases?: Record<string, string>,  // e.g. {filePath: "file_path"}

  // Lifecycle
  isEnabled(): boolean,
  isConcurrencySafe(input?): boolean,
  isReadOnly(input?): boolean,
  toAutoClassifierInput(input): string,
  isSearchOrReadCommand(input?): {isSearch: boolean, isRead: boolean},

  // Prompting
  description(ctx?): Promise<string>,      // Short one-line
  prompt(ctx?): Promise<string>,           // Full system prompt section
  userFacingName(input?): string,          // UI display name

  // Permissions & validation
  validateInput(input, ctx): Promise<{result: boolean, message?: string, errorCode?: number}>,
  checkPermissions(input, ctx): Promise<{behavior: string, updatedInput: any}>,

  // Execution
  call(input, context, canUseTool?, message?): Promise<{data: any}>,

  // Result formatting
  mapToolResultToToolResultBlockParam(data, toolUseId): ToolResultBlock,

  // Rendering (React/Ink components for terminal UI)
  renderToolUseMessage(input, opts): ReactElement,
  renderToolResultMessage(data, toolUseId, opts): ReactElement,
  renderToolUseRejectedMessage(...): ReactElement,
  renderToolUseErrorMessage(...): ReactElement,
  renderToolUseProgressMessage(...): ReactElement,
  getToolUseSummary(input): string | null,
  getActivityDescription(input): string,
}
```

Schemas are defined using **Zod** and lazily evaluated through `d6()` (a memo wrapper). They are converted to JSON Schema for the Anthropic API via `jU()` which calls `Mp()` (zodToJsonSchema).

---

## 3. Full Input/Output Schemas (from sdk-tools.d.ts)

### 3.1 Bash

**Input (`BashInput`)**
```typescript
{
  command: string;                      // Required. The command to execute
  timeout?: number;                     // Optional. Max 600000ms
  description?: string;                 // Optional. Human-readable description
  run_in_background?: boolean;          // Optional. Background execution
  dangerouslyDisableSandbox?: boolean;  // Optional. Bypass sandbox
}
```

**Output (`BashOutput`)**
```typescript
{
  stdout: string;
  stderr: string;
  rawOutputPath?: string;               // For large MCP outputs
  interrupted: boolean;
  isImage?: boolean;                    // stdout contains base64 image data
  backgroundTaskId?: string;
  backgroundedByUser?: boolean;         // Ctrl+B manual background
  assistantAutoBackgrounded?: boolean;  // Auto-background for long commands
  dangerouslyDisableSandbox?: boolean;
  returnCodeInterpretation?: string;    // Semantic meaning of exit code
  noOutputExpected?: boolean;
  structuredContent?: unknown[];
  persistedOutputPath?: string;         // Large output persisted to disk
  persistedOutputSize?: number;
  tokenSaverOutput?: string;            // Compressed version for model
}
```

### 3.2 FileRead (Read)

**Input (`FileReadInput`)**
```typescript
{
  file_path: string;     // Absolute path
  offset?: number;       // Starting line number (1-based)
  limit?: number;        // Number of lines to read
  pages?: string;        // PDF page range, e.g. "1-5"
}
```

**Output (`FileReadOutput`)** -- discriminated union on `type`:
- `"text"`: `{ filePath, content, numLines, startLine, totalLines, resultWasTruncated? }`
- `"image"`: `{ base64, type: "image/jpeg"|"image/png"|"image/gif"|"image/webp", originalSize, dimensions? }`
- `"notebook"`: `{ filePath, cells: unknown[] }`
- `"pdf"`: `{ filePath, base64, originalSize }`
- `"parts"`: `{ filePath, originalSize, count, outputDir }` (extracted PDF pages)

### 3.3 FileEdit (Edit)

**Input (`FileEditInput`)**
```typescript
{
  file_path: string;      // Absolute path
  old_string: string;     // Text to find and replace
  new_string: string;     // Replacement text (must differ)
  replace_all?: boolean;  // Default false
}
```

**Output (`FileEditOutput`)**
```typescript
{
  filePath: string;
  oldString: string;
  newString: string;
  originalFile: string;         // Full file content before edit
  structuredPatch: Hunk[];      // { oldStart, oldLines, newStart, newLines, lines }[]
  userModified: boolean;        // User changed the proposed edit
  replaceAll: boolean;
  gitDiff?: { filename, status, additions, deletions, changes, patch, repository? };
}
```

### 3.4 FileWrite (Write)

**Input (`FileWriteInput`)**
```typescript
{
  file_path: string;    // Absolute path
  content: string;      // Full file content to write
}
```

**Output (`FileWriteOutput`)**
```typescript
{
  type: "create" | "update";
  filePath: string;
  content: string;
  structuredPatch: Hunk[];
  originalFile: string | null;   // null for new files
  gitDiff?: { filename, status, additions, deletions, changes, patch, repository? };
}
```

### 3.5 Glob

**Input (`GlobInput`)**
```typescript
{
  pattern: string;    // Glob pattern e.g. "**/*.ts"
  path?: string;      // Directory to search in (default: cwd)
}
```

**Output (`GlobOutput`)**
```typescript
{
  durationMs: number;
  numFiles: number;
  filenames: string[];    // Sorted by mtime (newest first)
  truncated: boolean;     // Capped at 100 files
}
```

### 3.6 Grep

**Input (`GrepInput`)**
```typescript
{
  pattern: string;                                        // Regex pattern
  path?: string;                                          // Search directory
  glob?: string;                                          // File filter
  output_mode?: "content" | "files_with_matches" | "count";  // Default: files_with_matches
  "-B"?: number;                                          // Lines before
  "-A"?: number;                                          // Lines after
  "-C"?: number;                                          // Context lines (alias)
  context?: number;                                       // Context lines
  "-n"?: boolean;                                         // Line numbers (default true)
  "-i"?: boolean;                                         // Case insensitive
  type?: string;                                          // rg --type
  head_limit?: number;                                    // Limit results
  offset?: number;                                        // Skip N results
  multiline?: boolean;                                    // Multi-line mode (rg -U)
}
```

**Output (`GrepOutput`)**
```typescript
{
  mode?: "content" | "files_with_matches" | "count";
  numFiles: number;
  filenames: string[];
  content?: string;
  numLines?: number;
  numMatches?: number;
  appliedLimit?: number;
  appliedOffset?: number;
}
```

### 3.7 Agent

**Input (`AgentInput`)**
```typescript
{
  description: string;           // Short 3-5 word description
  prompt: string;                // Full task description
  subagent_type?: string;        // Specialized agent type
  model?: "sonnet" | "opus" | "haiku";  // Model override
  resume?: string;               // Agent ID to resume
  run_in_background?: boolean;   // Background execution
  name?: string;                 // Addressable name for SendMessage
  team_name?: string;            // Team context
  mode?: "acceptEdits" | "bypassPermissions" | "default" | "dontAsk" | "plan";
  isolation?: "worktree";        // Git worktree isolation
}
```

**Output (`AgentOutput`)** -- union of three variants:
- `status: "completed"`: `{ agentId, content: [{type:"text",text}], totalToolUseCount, totalDurationMs, totalTokens, usage, prompt }`
- `status: "async_launched"`: `{ agentId, description, prompt, outputFile, canReadOutputFile? }`
- `status: "queued_to_running"`: `{ agentId, prompt }`

### 3.8 WebFetch

**Input (`WebFetchInput`)**
```typescript
{
  url: string;      // URL to fetch
  prompt: string;   // Prompt to apply to fetched content
}
```

**Output (`WebFetchOutput`)**
```typescript
{
  bytes: number;
  code: number;
  codeText: string;
  result: string;       // AI-processed result
  durationMs: number;
  url: string;
}
```

### 3.9 WebSearch

**Input (`WebSearchInput`)**
```typescript
{
  query: string;
  allowed_domains?: string[];
  blocked_domains?: string[];
}
```

**Output (`WebSearchOutput`)**
```typescript
{
  query: string;
  results: ({ tool_use_id, content: {title, url}[] } | string)[];
  durationSeconds: number;
}
```

### 3.10 NotebookEdit

**Input (`NotebookEditInput`)**
```typescript
{
  notebook_path: string;
  cell_id?: string;
  new_source: string;
  cell_type?: "code" | "markdown";
  edit_mode?: "replace" | "insert" | "delete";
}
```

**Output (`NotebookEditOutput`)**
```typescript
{
  new_source: string;
  cell_id?: string;
  cell_type: "code" | "markdown";
  language: string;
  edit_mode: string;
  error?: string;
  notebook_path: string;
  original_file: string;
  updated_file: string;
}
```

### 3.11 TodoWrite

**Input (`TodoWriteInput`)**
```typescript
{
  todos: { content: string; status: "pending"|"in_progress"|"completed"; activeForm: string; }[];
}
```

**Output (`TodoWriteOutput`)**
```typescript
{
  oldTodos: { content, status, activeForm }[];
  newTodos: { content, status, activeForm }[];
  verificationNudgeNeeded?: boolean;
}
```

### 3.12 AskUserQuestion

**Input (`AskUserQuestionInput`)**
```typescript
{
  questions: (1-4 items) [
    {
      question: string;       // Full question text
      header: string;         // Short label (max 12 chars)
      options: (2-4 items) [  // Each has label, description, preview?
        { label: string; description: string; preview?: string; }
      ];
      multiSelect: boolean;
    }
  ];
}
```

**Output (`AskUserQuestionOutput`)**
```typescript
{
  questions: { question, header, options, multiSelect }[];
  answers: { [question: string]: string };       // Multi-select: comma-separated
  annotations?: { [question: string]: { preview?, notes? } };
}
```

### 3.13 TaskOutput / TaskStop

**TaskOutputInput**: `{ task_id: string; block: boolean; timeout: number; }`
**TaskStopInput**: `{ task_id?: string; shell_id?: string; }` (shell_id deprecated)
**TaskStopOutput**: `{ message, task_id, task_type, command? }`

### 3.14 Config / EnterWorktree / ExitWorktree

**ConfigInput**: `{ setting: string; value?: string|boolean|number; }`
**ConfigOutput**: `{ success, operation?, setting?, value?, previousValue?, newValue?, error? }`

**EnterWorktreeInput**: `{ name?: string; }`
**EnterWorktreeOutput**: `{ worktreePath, worktreeBranch?, message }`

**ExitWorktreeInput**: `{ action: "keep"|"remove"; discard_changes?: boolean; }`
**ExitWorktreeOutput**: `{ action, originalCwd, worktreePath, worktreeBranch?, tmuxSessionName?, discardedFiles?, discardedCommits?, message }`

### 3.15 SendMessage

**Input**: `{ to: string; message: string | structured; summary?: string; }`
Structured message types: `shutdown_request`, `shutdown_response`, `plan_approval_response`.

### 3.16 MCP Tools

**McpInput**: `{ [k: string]: unknown; }` (opaque pass-through)
**McpOutput**: `string`

**ListMcpResourcesInput**: `{ server?: string; }`
**ListMcpResourcesOutput**: `{ uri, name, mimeType?, description?, server }[]`

**ReadMcpResourceInput**: `{ server: string; uri: string; }`
**ReadMcpResourceOutput**: `{ contents: { uri, mimeType?, text?, blobSavedTo? }[] }`

**SubscribeMcpResourceInput**: `{ server, uri, reason? }`
**SubscribePollingInput**: `{ type: "tool"|"resource"; server; toolName?; arguments?; uri?; intervalMs; reason? }`

### 3.17 ExitPlanMode

**Input**: `{ allowedPrompts?: { tool: "Bash"; prompt: string; }[]; }`
**Output**: `{ plan: string|null; isAgent; filePath?; hasTaskTool?; awaitingLeaderApproval?; requestId?; isUltraplan? }`

---

## 4. Tool Registration

### 4.1 The Master Tool Array: `pg()`

All built-in tools are collected by the function `pg()` (line ~3787):

```javascript
// Deobfuscated from cli.js line 3787
function pg() {
  return [
    EW6,       // Agent
    Xk1,       // TaskOutput
    j4,        // Bash
    ...i$() ? [] : [Ug, yb],  // Glob, Grep (conditional)
    wD,        // ExitPlanMode
    E9,        // Read
    iX,        // Edit
    pX,        // Write
    Ml,        // NotebookEdit
    dX,        // WebFetch
    Sv,        // TodoWrite
    Pk1,       // WebSearch
    Mk1,       // TaskStop
    JT6,       // AskUserQuestion
    V66,       // Skill
    ml6,       // LSP
    ...n$() ? [k8q, b8q, U8q, t8q] : [],  // Cron tools (conditional)
    ...P7q ? [P7q] : [],    // conditional tools
    ...W7q ? [W7q] : [],
    ...Z7q ? [Z7q] : [],
    Gg8,       // LSP
    ...ZT6() ? [U1q, e1q] : [],  // EnterWorktree, ExitWorktree (conditional)
    ...y7() ? [lIY(), iIY(), nIY()] : [],  // TeamCreate, TeamDelete, SendMessage
    // ... more conditional tools ...
    Wl,        // ListMcpResources
    fl,        // ReadMcpResource
    // ... SubscribeMcpResource, UnsubscribeMcpResource, etc.
    ...GI() ? [Yp6] : [],  // ToolSearch (conditional)
  ];
}
```

### 4.2 Active Tools: `lX()` and `v66()`

The function `lX(appState)` filters `pg()` results:
1. In `CLAUDE_CODE_SIMPLE` mode: only `[j4, E9, iX]` (Bash, Read, Edit)
2. Otherwise: removes internal-only tools (Wl, fl, worktree tools, etc.), filters by `isEnabled()`, removes tools denied by permission rules, and respects `CLAUDE_REPL_MODE`.

The function `v66(toolPermissionContext, mcpTools)` combines built-in tools with MCP tools (deduplicating by name).

### 4.3 Tool Name Aliasing

A mapping table `EK7` aliases legacy names to current names:

```javascript
{
  Task: "Agent",           // c4
  KillShell: "TaskStop",   // aS
  AgentOutputTool: "TaskOutput",  // sS
  BashOutputTool: "TaskOutput",
}
```

Tool lookup uses `_5(tool, name)` which checks both `tool.name === name` and `tool.aliases?.includes(name)`.

---

## 5. Tool Dispatch

### 5.1 API Response Processing

When the Anthropic API returns a `tool_use` content block, the main loop (`rl()` / `GZq()` at line ~6342) processes it:

1. **Schema building**: Each tool's Zod schema is converted to JSON Schema via `nR1()` -> `jU()` -> `Mp()` (zodToJsonSchema) before being sent to the API.

2. **Tool lookup**: `dK(tools, toolName)` finds the tool by name or alias:
   ```javascript
   function _5(A, q) { return A.name === q || (A.aliases?.includes(q) ?? false); }
   function dK(A, q) { return A.find((K) => _5(K, q)); }
   ```

3. **Input normalization**: `DZq(tool, input, messages)` normalizes inputs per tool. For example, Bash strips `cd $CWD &&` prefixes; Edit parses edits; TaskOutput maps legacy field names.

4. **Validation**: `tool.validateInput(input, context)` checks constraints (file exists, path is absolute, binary file check, etc.).

5. **Permission check**: `tool.checkPermissions(input, context)` returns `{behavior: "allow"|"deny"|"ask", updatedInput}`.

6. **Execution**: `tool.call(input, context, canUseTool, message)` returns `{data: output}`.

7. **Result formatting**: `tool.mapToolResultToToolResultBlockParam(data, toolUseId)` converts to API format:
   ```javascript
   { tool_use_id: string, type: "tool_result", content: string | ContentBlock[] }
   ```

### 5.2 Input Normalization (DZq)

The `DZq` function (line ~6342) handles special normalization per tool:

- **Bash**: Strips `cd $CWD && ` prefix, handles `run_in_background`, `dangerouslyDisableSandbox`
- **Edit**: Parses `{file_path, old_string, new_string, replace_all}` through `ef7()` for multi-edit normalization
- **Write**: Calls `iw8()` on content (line ending normalization)
- **TaskOutput**: Maps `agentId`/`bash_id` to `task_id`, `wait_up_to` to `timeout`

---

## 6. MCP Tool Integration

### 6.1 Naming Convention

MCP tools use the naming pattern: `mcp__<serverName>__<toolName>`

The function `pN(name)` (line ~256) parses this:
```javascript
function pN(A) {
  let q = A.split("__"), [K, Y, ...z] = q;
  if (K !== "mcp" || !Y) return null;
  let _ = z.length > 0 ? z.join("__") : void 0;
  return { serverName: Y, toolName: _ };
}
```

Construction uses `RK8(serverName, toolName)`:
```javascript
function tS(A) { return `mcp__${iO(A)}__`; }
function RK8(A, q) { return `${tS(A)}${iO(q)}`; }
```

Where `iO()` sanitizes names by replacing non-alphanumeric chars (except `-_`) with `_`.

### 6.2 MCP Tool Call

MCP tool calls go through `NKz()` (line ~6309) which delegates to `tWq()`:

```javascript
async function tWq({ client: { client, name, config }, tool, args, meta, signal, onProgress }) {
  // Calls client.request({ method: "tools/call", params: { name: tool, arguments: args } })
}
```

MCP tool results are strings (`McpOutput = string`). Large results are truncated with a message directing the model to use pagination.

### 6.3 MCP Server Discovery

MCP clients are stored in `appState.mcp.clients`. Tools from connected MCP servers are merged into the tool list via `v66()`. Each MCP tool has `isMcp: true` set on it.

The function `JC6(tool)` gets the wire name:
```javascript
function JC6(A) {
  return A.mcpInfo ? RK8(A.mcpInfo.serverName, A.mcpInfo.toolName) : A.name;
}
```

---

## 7. Deferred Tool Loading (ToolSearch)

### 7.1 Concept

To reduce token usage, most tools are "deferred" -- only their name (and optionally a search hint) is sent to the API in an `<available-deferred-tools>` block. The model must call `ToolSearch` to fetch the full schema before it can invoke a deferred tool.

### 7.2 Which Tools are Deferred

The function `jZ(tool)` (line ~1644) determines deferral:
```javascript
function jZ(A) {
  if (A.isMcp === true) return true;          // ALL MCP tools are deferred
  if (A.name === "ToolSearch") return false;   // ToolSearch itself is never deferred
  if (M8("tengu_defer_all_bn4", true)) return true;  // Feature flag: defer all
  return A.shouldDefer === true;               // Explicit opt-in
}
```

Tools with `shouldDefer: true` include: WebFetch, WebSearch, NotebookEdit, EnterWorktree, ExitWorktree, ListMcpResources, ReadMcpResource, SendMessage, and all MCP tools (24 instances found with `shouldDefer:!0`).

### 7.3 ToolSearch Tool (`Yp6`)

**Input**: `{ query: string; max_results?: number; }` (default 5)

**Query forms**:
- `"select:Read,Edit,Grep"` -- fetch exact tools by name (comma-separated)
- `"notebook jupyter"` -- keyword search, up to max_results matches
- `"+slack send"` -- require "slack" in name, rank by remaining terms

**Matching algorithm** (`Am9` function):
1. Exact name match (case-insensitive)
2. MCP prefix match (`mcp__` prefix filtering)
3. Keyword scoring: tool name parts (+10-12), partial matches (+5-6), description (+2), searchHint (+4)
4. `+` prefix terms are required (filtering) before scoring

**Output**: `{ matches: string[]; query; total_deferred_tools; pending_mcp_servers? }`

When matches are found, the result contains `tool_reference` content blocks:
```javascript
{ type: "tool_result", tool_use_id, content: matches.map(name => ({ type: "tool_reference", tool_name: name })) }
```

The API then injects the full tool schema into the model's context.

### 7.4 Deferred Tool Display

When `shouldRenderSearchHints` is true (controlled by `tengu_tst_hint_m7r` feature flag), deferred tools are listed with their `searchHint`:
```
NotebookEdit -- edit Jupyter notebooks
WebFetch -- fetch and process web content
mcp__slack__send_message -- send messages in Slack
```

### 7.5 Dynamic Tool Inclusion

The main query function also dynamically includes deferred tools that were previously used in the conversation:
```javascript
let Z6 = ll8(A);  // Extract tool names from previous messages
J = Y.filter((y6) => {
  if (!jZ(y6)) return true;       // Non-deferred: always include
  if (_5(y6, uv)) return true;    // ToolSearch: always include
  return Z6.has(y6.name);         // Deferred: include if previously used
});
```

---

## 8. Bash Tool Specifics

### 8.1 Sandboxing (macOS)

The Bash tool uses macOS `sandbox-exec` for command isolation (line ~589, function `KZ7`):

```javascript
function KZ7({command, needsNetworkRestriction, httpProxyPort, socksProxyPort,
              allowUnixSockets, allowLocalBinding, readConfig, writeConfig, ...}) {
  // Generates a Seatbelt profile string via NI5()
  // Wraps command as: env <proxy-vars> sandbox-exec -p <profile> bash -c <command>
  let V = quote(["env", ...proxyVars, "sandbox-exec", "-p", profile, shellPath, "-c", command]);
  return V;
}
```

The sandbox profile restricts:
- **Network access**: Controlled per-command; proxy ports for allowed network
- **File read/write**: Configurable allow/deny lists
- **PTY access**: Controlled by `allowPty` flag
- **Git config**: Controlled by `allowGitConfig` flag

The `dangerouslyDisableSandbox` input parameter bypasses all sandboxing. The sandbox indicator in the UI is controlled by `CLAUDE_CODE_BASH_SANDBOX_SHOW_INDICATOR`.

### 8.2 Background Execution

Commands can run in the background via `run_in_background: true`. Background tasks:
- Get a `backgroundTaskId` returned immediately
- Output is written to a file at `u2(taskId)` path
- Can be checked via `TaskOutput` tool
- Auto-backgrounding occurs for assistant-mode when commands exceed a timeout budget (`T3z/1000` seconds)
- Manual backgrounding by user pressing Ctrl+B sets `backgroundedByUser: true`

### 8.3 Result Formatting

Bash results are formatted with stdout/stderr concatenated. Special handling:
- **Large output**: Persisted to disk when exceeding inline limit; `persistedOutputPath` and `persistedOutputSize` set
- **Token saver**: When active, `tokenSaverOutput` contains compressed version for the model while UI shows full `stdout`
- **Image output**: Base64 `data:mime;base64,...` images are detected and sent as `image` content blocks
- **Structured content**: `structuredContent` blocks pass through directly

---

## 9. File Tool Specifics

### 9.1 FileRead (Read, `E9`)

Key validations:
- Rejects device files (`/dev/zero`, `/dev/random`, etc.) via `xu9` set
- Rejects binary files (checks extension against known binary types, excluding images and notebooks)
- Token limit: `MaxFileReadTokenExceededError` thrown when content exceeds `maxTokens`
- File size limit: Configurable via `fileReadingLimits` in context
- Image files (png, jpg, gif, webp): Read as base64, returned as `type: "image"` with optional dimension info
- PDF files: Returned as base64 or extracted page images (when using `pages` parameter, max 20 pages per request via `R06`)
- Jupyter notebooks: Parsed and returned as `type: "notebook"` with cell array
- Fuzzy path correction: On ENOENT, suggests similar paths via `Lt()` and `XP1()`

Input aliases: `filePath` and `filepath` and `path` all map to `file_path`.

### 9.2 FileEdit (Edit, `iX`)

Key validations:
- `old_string` must be unique in the file (or `replace_all: true`)
- File must have been read first (checked via `readFileState`)
- File must not have been modified externally since last read (mtime check)
- Rejects if file path is in a denied directory

The edit applies via `b21()`:
```javascript
function b21({ filePath, fileContents, oldString, newString, replaceAll }) {
  // Returns { patch: Hunk[], updatedFile: string }
}
```

Caseless matching fallback: `cq6(content, oldString)` tries case-insensitive matching if exact match fails.
Whitespace normalization: `JD6(oldString, matchedString, newString)` adjusts indentation.

Post-edit: notifies LSP server (`changeFile`, `saveFile`), updates `readFileState`, tracks in file history.

### 9.3 FileWrite (Write, `pX`)

Key validations:
- File must have been read first (`readFileState` check) -- prevents blind overwrites
- External modification check (mtime comparison)
- Line ending normalization via `iw8(content)` and `to4()` (auto-detect platform)
- Creates parent directories automatically

Input aliases: `filePath` and `filepath` and `path` all map to `file_path`.

---

## 10. Grep/Glob Specifics

### 10.1 Ripgrep Binary Resolution

The Grep tool uses a vendored ripgrep binary. Resolution logic (`C81`, lazy-evaluated):

```javascript
C81 = _8(() => {
  // 1. Check USE_BUILTIN_RIPGREP env var (if disabled, use system "rg")
  if (hz(process.env.USE_BUILTIN_RIPGREP)) {
    let { cmd } = G11("rg", []);
    if (cmd !== "rg") return { mode: "system", command: "rg", args: [] };
  }
  // 2. If using Bun runtime, use embedded rg (process.execPath with argv0 override)
  if (UY()) return { mode: "embedded", command: process.execPath, args: ["--no-config"], argv0: "rg" };
  // 3. Default: vendored binary at vendor/ripgrep/<arch>-<platform>/rg
  let q = path.resolve(vOK, "vendor", "ripgrep");
  return {
    mode: "builtin",
    command: process.platform === "win32"
      ? path.resolve(q, `${process.arch}-win32`, "rg.exe")
      : path.resolve(q, `${process.arch}-${process.platform}`, "rg"),
    args: []
  };
});
```

The vendored binary lives at:
```
@anthropic-ai/claude-code/vendor/ripgrep/<arch>-<platform>/rg
```

On first use, ripgrep is tested (`NOK`) and on macOS, may be code-signed and have quarantine xattr removed.

### 10.2 Grep Execution

The `DjA()` function builds and executes rg commands:
```javascript
function DjA(A, q, K, Y, z = false) {
  let { rgPath, rgArgs, argv0 } = f$6();
  // z=true adds "-j 1" for single-threaded mode
  // Builds args: --glob, -i, -B, -A, -C, -n, --type, -U (multiline), etc.
  // Applies sandbox restrictions for read-denied paths
}
```

Output modes:
- `files_with_matches`: Returns sorted file paths (by mtime, newest first)
- `content`: Returns matching lines with optional context
- `count`: Returns match counts per file

Results support `head_limit` and `offset` for pagination via `Zm8(results, limit, offset)`.

### 10.3 Glob Implementation

The Glob tool (`Ug`) uses the `Ma4()` function which walks directories matching glob patterns. Results:
- Sorted by modification time (newest first)
- Capped at configurable limit (default 100 files via `globLimits?.maxResults`)
- Respects permission deny rules (filtered by `toolPermissionContext`)

---

## 11. Tool Result Formatting for API

Each tool implements `mapToolResultToToolResultBlockParam(data, toolUseId)` which returns:

```typescript
{
  tool_use_id: string;
  type: "tool_result";
  content: string | ContentBlock[];
}
```

Common patterns:
- **Bash**: Concatenates stdout + stderr + background info, with `\n` separators. Large outputs get persisted and a reference message is returned via `rX1()`.
- **Read**: Text files return formatted content with line numbers. Images return `{type: "image", source: {type: "base64", ...}}`. PDFs return summary text.
- **Edit**: Returns success message: `"The file ${path} has been updated successfully."` (or with replace_all note).
- **Write**: Returns `"File created successfully at: ${path}"` or `"The file ${path} has been updated successfully."`.
- **Glob**: Returns newline-joined file paths, or `"No files found"`.
- **Grep**: Returns newline-joined file paths (files_with_matches mode) or content with line numbers.
- **Agent**: Returns JSON stringified output for completed agents.
- **ToolSearch**: Returns `tool_reference` content blocks that trigger schema injection.

---

## 12. Schema Conversion Pipeline

The pipeline from tool definition to API request:

```
Tool.inputSchema (Zod)
  -> jU(schema)  [cache via $f7 WeakMap]
    -> Mp(schema) [zodToJsonSchema, target "draft-2020-12"]
      -> JSON Schema object
        -> nR1(tool, opts) [adds name, description, strict, defer_loading, cache_control]
          -> API tool definition in messages.create() call
```

The `nR1()` function (line ~6325) builds the final API tool object:
```javascript
async function nR1(tool, opts) {
  let schema = "inputJSONSchema" in tool ? tool.inputJSONSchema : jU(tool.inputSchema);
  // Strip internal-only properties for non-team contexts
  if (!y7()) schema = CKz(tool.name, schema);
  return {
    name: tool.name,
    description: await tool.prompt({ getToolPermissionContext, tools, agents }),
    input_schema: schema,
    strict: tool.strict === true && dY6(opts.model) ? true : undefined,
    input_examples: tool.input_examples,
    defer_loading: opts.deferLoading ? true : undefined,
    cache_control: opts.cacheControl,
    eager_input_streaming: featureFlag ? true : undefined,
  };
}
```

---

## 13. Feature Flags and Environment Variables

Key flags controlling tool behavior:

| Variable / Flag | Effect |
|----------------|--------|
| `CLAUDE_CODE_SIMPLE` | Restricts to only Bash, Read, Edit tools |
| `CLAUDE_REPL_MODE` | Filters out certain tools when IP1 classifier active |
| `USE_BUILTIN_RIPGREP` | When falsy, use system `rg` instead of vendored |
| `CLAUDE_CODE_BASH_SANDBOX_SHOW_INDICATOR` | Show "SandboxedBash" in UI |
| `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS` | Disable background task spawning |
| `CLAUDE_CODE_SEARCH_HINTS_IN_LIST` | Show searchHint next to deferred tool names |
| `tengu_defer_all_bn4` | Feature flag: defer all tools (default true) |
| `tengu_glacier_2xr` | Feature flag: use `<system-reminder>` instead of `<available-deferred-tools>` |
| `tengu_tst_hint_m7r` | Feature flag: show search hints in tool list |
| `tengu_tool_pear` | Feature flag: enable strict JSON schema mode |
| `tengu_fgts` | Feature flag: enable fine-grained tool streaming |

---

## 14. Permission System Integration

Every tool call goes through permission checking:

1. **Tool-level deny rules**: `kT6(tools, appState)` filters out tools denied by `alwaysDenyRules`.
2. **Per-call permission**: `tool.checkPermissions(input, context)` returns `allow`, `deny`, or `ask`.
3. **Auto-classifier**: For `auto` mode, `AV1()` runs a safety classifier on the tool input.
4. **Rule matching**: `xH(ruleString)` parses rules like `"Bash(git push:*)"` into `{toolName, ruleContent}`.

Permission modes: `default`, `acceptEdits`, `bypassPermissions`, `dontAsk`, `plan`, `auto`.

---

## 15. Concurrency and Safety

Tools declare concurrency behavior:
- `isConcurrencySafe()`: Read, Glob, Grep, ToolSearch return `true` (can run in parallel)
- `isReadOnly()`: Read, Glob, Grep, ToolSearch return `true` (no side effects)
- Bash is conditionally safe: `isReadOnly(input)` parses the command to check if it's read-only via `oP1(input, parsedCommand).behavior === "allow"`
- Edit and Write return `false` for both (must be serialized)

The system uses these to determine if tool_use blocks from the same assistant turn can be executed concurrently.
