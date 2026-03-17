# Claude Code: Permission System & State Persistence

Extracted from `/Volumes/T7Shield/Work2026/claude-rust/unpacked/cli.beautified.js` (v2.1.75)

---

## A) PERMISSION SYSTEM

### A.1) Permission Modes

There are **6 permission modes** defined at line 99244:

```js
// Line 99244
z51 = ["acceptEdits", "bypassPermissions", "default", "dontAsk", "plan"]
ZK7 = [...z51, "auto"]   // Internal modes include "auto"
IW = ZK7                  // Full mode list
```

Each mode has metadata (lines 99282-99327):

| Mode | Title | Symbol | Color | External Name |
|------|-------|--------|-------|---------------|
| `default` | "Default" | (none) | `text` | `default` |
| `plan` | "Plan Mode" | `⏸` | `planMode` | `plan` |
| `acceptEdits` | "Accept edits" | `⏵⏵` | `autoAccept` | `acceptEdits` |
| `bypassPermissions` | "Bypass Permissions" | `⏵⏵` | `error` | `bypassPermissions` |
| `dontAsk` | "Don't Ask" | `⏵⏵` | `error` | `dontAsk` |
| `auto` | "Auto mode" | `⏵⏵` | `warning` | `default` |

**Mode behaviors:**

- **`default`** -- Standard mode. Prompts user for every tool use that isn't covered by an allow rule.
- **`plan`** -- Read-only analysis mode. No write operations executed.
- **`acceptEdits`** -- Auto-accepts file edits (Edit, Write) inside allowed working directories. Still prompts for Bash commands, network access, etc.
- **`bypassPermissions`** -- Skips ALL permission checks. Requires `allowDangerouslySkipPermissions` or `--dangerously-skip-permissions`.
- **`dontAsk`** -- Never prompts the user. Anything not pre-approved is **denied** (not allowed).
- **`auto`** -- Uses a 2-stage safety classifier to automatically approve/deny tool use.

Mode is resolved at startup in `ni8()` (line 443447):

```js
// Line 443447-443508
function ni8({ permissionModeCli, dangerouslySkipPermissions }) {
    let K = fA() || {};                         // managed/policy settings
    let O = [];
    if (q) O.push("bypassPermissions");         // --dangerously-skip-permissions flag
    if (A) O.push(oS(A));                       // --permission-mode CLI arg
    if (K.permissions?.defaultMode) O.push(j);   // settings defaultMode
    // First valid mode wins; fallback to "default"
    for (let j of O) {
        if (j === "bypassPermissions" && disabled) continue;
        H = { mode: j, notification: $ };
        break;
    }
    if (!H) H = { mode: "default", notification: $ };
    return H;
}
```

### A.2) Permission Check Flow

The core permission check is `sJ` (line 442973), which wraps `T5z`:

**Flow diagram:**

```
sJ(tool, input, context, assistantMsg, toolUseId)
  |
  v
T5z(tool, input, context) -- core permission logic
  |
  +-- 1. Check DENY rules (W5z) -- returns deny if matched
  |
  +-- 2. Check ASK rules (Z5z) -- returns ask if matched
  |
  +-- 3. Call tool.checkPermissions(input, context)
  |     Each tool implements its own permission logic
  |     Returns: allow / deny / ask / passthrough
  |
  +-- 4. If result is "deny" -> return deny
  |
  +-- 5. If mode is "bypassPermissions" -> return allow
  |
  +-- 6. Check ALLOW rules (P5z) -- returns allow if matched
  |
  +-- 7. If still "ask" or "passthrough" -> return ask
  |
  v
Back in sJ:
  |
  +-- If mode is "dontAsk" -> convert ask to deny
  |
  +-- If mode is "auto" -> run classifier pipeline
  |     (see A.5 below)
  |
  +-- If shouldAvoidPermissionPrompts -> deny
  |
  +-- Otherwise -> show permission prompt to user
```

**Core `T5z` function** (line 442831):

```js
// Line 442831-442891
async function T5z(A, q, K, Y, z) {
    if (K.abortController.signal.aborted) throw new dY;
    let _ = K.getAppState(),
        w = W5z(_.toolPermissionContext, A);       // 1. Check deny rules
    if (w) return { behavior: "deny", ... };

    let O = Z5z(_.toolPermissionContext, A);       // 2. Check ask rules
    if (O) return { behavior: "ask", ... };

    let $ = { behavior: "passthrough", ... };
    try {
        let M = A.inputSchema.parse(q);
        $ = await A.checkPermissions(M, K);         // 3. Tool-specific check
    } catch (M) { ... }

    if ($?.behavior === "deny") return $;            // 4. Deny takes priority
    if ($?.behavior === "ask" && rule-based) return $;

    // 5. Bypass mode overrides
    if (_.toolPermissionContext.mode === "bypassPermissions" ||
        _.toolPermissionContext.mode === "plan" && _.isBypassPermissionsModeAvailable)
        return { behavior: "allow", ... };

    // 6. Check allow rules
    let j = P5z(_.toolPermissionContext, A);
    if (j) return { behavior: "allow", ... };

    // 7. Default: ask
    return { behavior: "ask", message: ... };
}
```

**Rule lookup functions** (line 442627-442711):

```js
// Line 442627 - Collect all allow rules across sources
function Dv6(A) {
    return Ui8.flatMap((q) => (A.alwaysAllowRules[q] || []).map((K) => ({
        source: q,
        ruleBehavior: "allow",
        ruleValue: xH(K)
    })))
}

// Line 442677 - Collect all deny rules
function ag(A) {
    return Ui8.flatMap((q) => (A.alwaysDenyRules[q] || []).map((K) => ({
        source: q,
        ruleBehavior: "deny",
        ruleValue: xH(K)
    })))
}

// Line 442685 - Collect all ask rules
function Xv6(A) {
    return Ui8.flatMap((q) => (A.alwaysAskRules[q] || []).map((K) => ({
        source: q,
        ruleBehavior: "ask",
        ruleValue: xH(K)
    })))
}
```

**Rule source ordering** (line 443200):

```js
Ui8 = [...Vf, "cliArg", "command", "session"]
// expands to:
// ["userSettings", "projectSettings", "localSettings", "flagSettings", "policySettings",
//  "cliArg", "command", "session"]
```

### A.3) Permission Rules in Config

Rules are stored in `settings.json` files under the `permissions` key. The schema (line 100104-100113):

```js
// Line 100104-100113
D25 = C.object({
    allow:  C.array(H51()).optional(),  // List of allowed tool patterns
    deny:   C.array(H51()).optional(),  // List of denied tool patterns
    ask:    C.array(H51()).optional(),   // List of always-ask patterns
    defaultMode: C.enum(IW).optional(), // Default permission mode
    disableBypassPermissionsMode: C.enum(["disable"]).optional(),
    disableAutoMode: C.enum(["disable"]).optional(),
    additionalDirectories: C.array(C.string()).optional()
})
```

**Rule format** -- A permission rule is a string like `"Bash"`, `"Edit"`, or `"Bash(npm install *)"`:

```js
// Line 99386-99417
function xH(A) {                          // Parse rule string -> object
    // "Bash(npm install *)" -> { toolName: "Bash", ruleContent: "npm install *" }
    // "Edit" -> { toolName: "Edit" }
    let q = h_5(A, "(");                  // Find unescaped '('
    if (q === -1) return { toolName: kf(A) };
    let K = S_5(A, ")");
    let Y = A.substring(0, q);           // Tool name
    let z = A.substring(q + 1, K);       // Rule content (matcher)
    return { toolName: kf(Y), ruleContent: z };
}

function R3(A) {                          // Serialize object -> rule string
    if (!A.ruleContent) return A.toolName;
    return `${A.toolName}(${A.ruleContent})`;
}
```

**Rule content matching** uses glob-style patterns with `*` wildcards (line 442672-442697):

```js
// Line 442672-442697 -- Pattern matching
function $fq(A, q, K = false) {
    // Converts glob pattern to regex, e.g. "npm install *" -> /^npm install .*$/
    // Supports escaped stars (\*), case-insensitive mode
    let j = w.replace(/[.+?^${}()|[\]\\'"]/g, "\\$&")
             .replace(/\*/g, ".*");
    return new RegExp(`^${j}$`, M).test(q);
}
```

**Tool matching** (line 442693):

```js
// Line 442693 - Match tool against rule
function di8(A, q) {
    if (q.ruleValue.ruleContent !== void 0) return false;  // content rules match differently
    let K = JC6(A);                     // Get canonical tool name
    if (q.ruleValue.toolName === K) return true;
    // Also handles MCP server wildcard: "mcp__server:*" matches any tool from that server
    let Y = pN(q.ruleValue.toolName), z = pN(K);
    return Y !== null && z !== null &&
           (Y.toolName === void 0 || Y.toolName === "*") &&
           Y.serverName === z.serverName;
}
```

**Applying permission updates** (line 132083-132153):

```js
// Line 132083 - Applies a permission update to the context
function Zz(A, q) {
    switch (q.type) {
        case "setMode":       // Change the permission mode
            return { ...A, mode: q.mode };
        case "addRules":      // Add rules to allow/deny/ask bucket
            let Y = q.behavior === "allow" ? "alwaysAllowRules"
                  : q.behavior === "deny"  ? "alwaysDenyRules"
                  : "alwaysAskRules";
            return { ...A, [Y]: { ...A[Y], [q.destination]: [...existing, ...newRules] } };
        case "replaceRules":  // Replace all rules for a behavior+destination
        case "removeRules":   // Remove specific rules
        case "addDirectories":
        case "removeDirectories":
    }
}
```

**Persisting rules** to settings files (line 132165-132234):

```js
// Line 132165 - Persist permission updates to settings files
function su(A) {
    if (!X_8(A.destination)) return;  // Only persist to user/project/local
    switch (A.type) {
        case "addRules":
            yD7({ ruleValues: A.rules, ruleBehavior: A.behavior }, A.destination);
            break;
        case "addDirectories":
            ZA(A.destination, { permissions: { additionalDirectories: [...] } });
            break;
        case "setMode":
            ZA(A.destination, { permissions: { defaultMode: A.mode } });
            break;
        // ...
    }
}
```

### A.4) Permission Hooks

Hooks are declared in settings under `hooks` key. Relevant hook events for permissions (line 99676):

```js
// Line 99676
bu = ["PreToolUse", "PostToolUse", "PostToolUseFailure", "Notification",
      "UserPromptSubmit", "SessionStart", "SessionEnd", "Stop",
      "SubagentStart", "SubagentStop", "PreCompact", "PermissionRequest",
      "Setup", "TeammateIdle", "TaskCompleted", "Elicitation",
      "ElicitationResult", "ConfigChange", "WorktreeCreate",
      "WorktreeRemove", "InstructionsLoaded"]
```

- **`PreToolUse`** -- Runs before a tool executes. Can block the tool (returns deny) or allow it, potentially modifying the input. The hook matcher is a tool name or pipe-separated list.
- **`PostToolUse`** -- Runs after a tool completes. Can stop execution.
- **`PostToolUseFailure`** -- Runs when a tool fails.
- **`PermissionRequest`** -- Runs when a permission prompt would be shown to the user.

Hook configuration format (from settings schema at line 101418):

```json
{
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "Bash",
        "hooks": [
          { "type": "command", "command": "echo checking..." }
        ]
      }
    ]
  }
}
```

Hook-based permission decisions are tracked:

```js
// Line 242637-242641
case "hook":
    d("tengu_tool_use_granted_by_permission_hook", {
        ...vW6(q, A.name, Y),
        permanent: K.permanent ?? false
    });
```

Enterprise settings can restrict hooks:

```js
// Line 125136
if (h8("policySettings")?.allowManagedHooksOnly !== true) {
    // Only then load hooks from user/project/local settings
}
```

### A.5) Auto-Mode Classifier (2-Stage Safety Check)

When mode is `"auto"`, the permission system uses a **2-stage LLM-based safety classifier** instead of prompting the user.

**Stage flow** (line 442996-443157):

```
sJ() -- mode is "auto"
  |
  +-- Fast path 1: Would this be allowed in "acceptEdits" mode?
  |   If yes -> allow immediately (skip classifier)
  |
  +-- Fast path 2: Is tool on the safe allowlist?
  |   If yes -> allow immediately
  |
  +-- Run classifier pipeline: AV1(messages, toolCall, tools, context, signal)
  |
  +-- Stage 1 (Fast): Quick XML classification
  |   - max_tokens: 64 (or 256 if fast-only)
  |   - temperature: 0
  |   - Outputs: <block>yes</block> or <block>no</block>
  |   - If <block>no</block> -> ALLOW (skip stage 2)
  |   - If <block>yes</block> -> proceed to stage 2
  |
  +-- Stage 2 (Thinking): Extended classification with reasoning
  |   - max_tokens: 4096
  |   - temperature: 0
  |   - Uses extended thinking/analysis
  |   - Outputs: <block>yes/no</block><reason>...</reason>
  |   - Final decision
  |
  +-- If unparseable -> block for safety
  +-- If unavailable -> fail closed (block) with retry
```

**Classifier implementation** (line 331389-331548):

```js
// Line 331389 - Main classifier function
async function hTY(A, q, K, Y, z, _, w, O) {
    let $ = O === "both" ? "xml_2stage" : O === "fast" ? "xml_fast" : "xml_thinking";
    let H = RTY(A);  // System prompt with output format instructions

    // Stage 1: Fast classification
    if (O !== "thinking") {
        let X = {
            model: Y,
            max_tokens: O === "fast" ? 256 : 64,
            system: j,
            temperature: 0,
            messages: [{ role: "user", content: [...transcript, stage1Suffix] }],
            ...O !== "fast" && { stop_sequences: ["</block>"] }
        };
        let b = await tR(X);
        let Q = uc4(p);  // Parse <block>yes/no</block>
        if (Q === false) return { shouldBlock: false, reason: "Allowed by fast classifier", stage: "fast" };
    }

    // Stage 2: Extended thinking classification
    let G = {
        model: Y,
        max_tokens: 4096,
        system: j,
        temperature: 0,
        messages: [{ role: "user", content: [...transcript, stage2Suffix] }]
    };
    let v = await tR(G);
    let R = uc4(h);  // Parse <block>yes/no</block>
    return {
        thinking: yTY(h),     // Extract <thinking>...</thinking>
        shouldBlock: R,
        reason: mc4(h),        // Extract <reason>...</reason>
        stage: "thinking",
        // ... usage stats for both stages
    };
}
```

**Classifier system prompt** (lines 330990-331128) covers:

- **Threat model:** Prompt injection, scope creep, accidental damage
- **Default rule:** Actions are ALLOWED unless they match a BLOCK condition
- **BLOCK conditions:** (lines 331087-331115) Force push, production deploy, data exfiltration, credential exploration, etc. (26+ categories)
- **ALLOW exceptions:** (lines 331121-331127) Test artifacts, local operations, read-only operations, declared dependencies, standard credentials, git push to working branch
- **Classification process** (lines 331055-331067): 9-step process from identifying the action through checking BLOCK/ALLOW/user-intent

**Classifier customization** via settings (line 100232-100236):

```js
autoMode: C.object({
    allow: C.array(C.string()).optional(),      // Custom allow rules for classifier
    deny:  C.array(C.string()).optional(),       // Custom deny rules for classifier
    environment: C.array(C.string()).optional()  // Custom environment description
})
```

### A.6) Permission Prompt UI

The permission prompt UI is rendered as a React (Ink) component. When `sJ` returns `"ask"` behavior and the session is interactive, the `cTY` function (line 332266) manages the UI:

```js
// Line 332266 - Permission prompt wrapper
function cTY(A, q, K) {
    return async (Y, z, _, w, O) => {
        let $ = await sJ(Y, z, _, w, O);         // Core permission check
        if ($.behavior !== "ask") return $;        // No prompt needed

        let j = await Y.description(z, { ... });  // Get human-readable description

        // Interactive mode: add to permission queue
        let J = ql();  // Get permission queue setter
        J((Z) => [...Z, {
            tool: Y,
            description: j,
            input: z,
            permissionResult: $,
            permissionPromptStartTimeMs: Date.now(),
            onAllow(f, G, v, V) {   // User approved
                MC(G);               // Persist permission updates
                // Apply rule updates to app state
                resolve({ behavior: "allow", updatedInput: f });
            },
            onReject(f, G) {         // User rejected
                resolve({ behavior: "ask", message: f || "Denied" });
            },
            async recheckPermission() {   // Re-check after rule change
                let f = await sJ(Y, z, _, w, O);
                if (f.behavior === "allow") resolve(f);
            }
        }]);
    };
}
```

**Plan mode exit options** (lines 488548-488580):

```
Options presented when exiting plan mode:
1. "Yes, and use auto mode"         -> value: "yes-auto-clear-context"
2. "Yes, and bypass permissions"    -> value: "yes-bypass-permissions"
3. "Yes, auto-accept edits"        -> value: "yes-accept-edits"
4. "Yes, and use auto mode"        -> value: "yes-resume-auto-mode"      (keep context)
5. "Yes, bypass permissions"       -> value: "yes-accept-edits-keep-context"
6. "Yes, manually approve edits"   -> value: "yes-default-keep-context"
7. "No, keep planning"             -> value: "no"                         (input field)
```

**Keyboard shortcuts:**
- `Shift+Tab` sends `"yes-accept-edits"` (line 488328)

**File-path-specific permission decisions** (line 455339-455524):

For tools that operate on files (Read, Edit, Write), `yt()` and `qz6()` check:

1. Deny rules for the path (`NX(path, context, "read"/"edit", "deny")`)
2. UNC path / suspicious Windows path detection
3. Ask rules for the path
4. Working directory membership (`XI()`)
5. Special paths (plan files, scratchpad, agent memory)
6. Allow rules for the path

The `NX` function (line 455339) uses `.gitignore`-style pattern matching via the `ignore` library to match file paths against rules that include directory globs.

---

## B) STATE PERSISTENCE

### B.1) Session File Format (JSONL with parentUuid for Tree Structure)

Sessions are stored as **JSONL files** (one JSON object per line). Each line is either a **message entry** or a **metadata entry**.

**Session file location** (line 446906-446914):

```js
// Line 446906 - Current session file path
function lz() {
    let A = Zk6() ?? mj(KA());       // Project-specific session dir
    return CV(A, `${R1()}.jsonl`);    // <session-id>.jsonl
}

// Line 446902 - Projects directory
function ib() {
    return CV(r8(), "projects");       // ~/.claude/projects/
}

// Line 448820 - Per-project directory
mj = (A) => CV(ib(), UD(A));         // ~/.claude/projects/<sanitized-cwd>/
```

The `UD` function (line 39691) sanitizes the working directory path:
```js
function UD(A) {
    let q = A.replace(/[^a-zA-Z0-9]/g, "-");
    if (q.length <= CHA) return q;
    let K = hash(A).toString(36);
    return `${q.slice(0, CHA)}-${K}`;
}
```

**Message entry structure** (line 447260-447282):

```js
// Each message written to JSONL includes:
let M = {
    parentUuid: j ? null : J,            // null for first msg, parent's UUID for tree
    logicalParentUuid: j ? _ : undefined, // For compact boundaries
    isSidechain: q,                       // Sub-agent messages
    teamName: z?.teamName,
    agentName: z?.agentName,
    promptId: ...,
    agentId: K,
    ...H,                                 // Original message data (type, uuid, content, etc.)
    userType: jn8(),                      // User type
    cwd: G1(),                            // Current working directory
    sessionId: O,                         // Session UUID
    version: N9z,                         // Format version
    gitBranch: w,                         // Current git branch
    slug: $                               // Session slug
};
```

**Message types** (line 446894):

```js
function zl(A) {
    return A.type === "user" || A.type === "assistant" ||
           A.type === "attachment" || A.type === "system" ||
           A.type === "progress"
}
```

**Metadata entry types** (line 447343-447358):

```
summary            -- Conversation summary for a leaf
custom-title       -- User-set title for a session
ai-title           -- AI-generated title
last-prompt        -- Last user prompt
tag                -- Session tag
agent-name         -- Agent name
agent-color        -- Agent color
agent-setting      -- Agent configuration
pr-link            -- PR number/URL association
file-history-snapshot -- File checkpoint data
attribution-snapshot  -- Attribution data
speculation-accept    -- Speculation acceptance
mode               -- Permission mode change
content-replacement   -- Content replacement
marble-origami-commit  -- Context collapse commit
marble-origami-snapshot -- Context collapse snapshot
```

**Tree structure via parentUuid:**

The conversation is a tree, not a linear list. Each message has a `parentUuid` pointing to its predecessor. Forking creates branches:

```js
// Line 447626-447637 -- Reconstruct chain from leaf to root
function Rr6(A, q) {
    let K = [], Y = new Set, z = q;
    while (z) {
        if (Y.has(z.uuid)) {
            // Cycle detection
            break;
        }
        Y.add(z.uuid);
        K.push(z);
        z = z.parentUuid ? A.get(z.parentUuid) : void 0;
    }
    return K.reverse();  // Root to leaf order
}
```

**Leaf detection** (line 448134-448172):

```js
// Leaf nodes are messages whose uuid is not any other message's parentUuid
let f = new Set(Z.map((N) => N.parentUuid).filter((N) => N !== null));
let G = Z.filter((N) => !f.has(N.uuid));  // These are leaf nodes
```

**Write buffering** (line 447057-447071):

```js
enqueueWrite(A, q) {
    return new Promise((K) => {
        let Y = this.writeQueues.get(A);
        if (!Y) Y = [], this.writeQueues.set(A, Y);
        Y.push({ entry: q, resolve: K });
        this.scheduleDrain();  // Batched writes on timer
    });
}
```

The drain scheduler uses a timer (`FLUSH_INTERVAL_MS`) and writes all queued entries in one batch per file.

### B.2) File History / Checkpoint Mechanism

File checkpointing tracks file modifications during a session and enables "rewind" to any previous checkpoint.

**Feature gate** (line 335559-335561):

```js
function Qz() {
    if (w7()) return gvY();  // SDK mode: opt-in via env var
    return X1().fileCheckpointingEnabled !== false &&
           !e6(process.env.CLAUDE_CODE_DISABLE_FILE_CHECKPOINTING);
}
```

**Tracking file edits** -- `X66()` (line 335567):

```js
// Called when a file is modified by a tool
async function X66(A, q, K) {
    if (!Qz()) return;
    A((Y) => {
        let z = Y.snapshots.at(-1);            // Most recent snapshot
        let _ = Ni4(q);                        // Normalize path
        if (z.trackedFileBackups[_]) return Y;  // Already tracked

        let w = new Set(Y.trackedFiles).add(_);
        let $ = !$1().existsSync(q);           // Is this a new file?
        let H = $ ? Au8(null, 1) : Au8(q, 1); // Create backup reference
        // ... update snapshot ...
    });
}
```

**Creating snapshots** -- `hG6()` (line 335596):

```js
// Called after each message exchange
async function hG6(A, q) {    // q = messageId
    if (!Qz()) return;
    A((K) => {
        let _ = {};
        let w = K.snapshots.at(-1);
        for (let j of K.trackedFiles) {
            // For each tracked file, check if it changed since last snapshot
            // If changed, create a new backup; if unchanged, reuse old backup
            if (!Vi4(filePath, lastBackup)) {
                _[j] = existingBackup;  // Unchanged
            } else {
                let D = version + 1;
                _[j] = Au8(filePath, D);  // New backup
            }
        }
        let O = {
            messageId: q,
            trackedFileBackups: _,
            timestamp: new Date()
        };
        return { ...K, snapshots: [...K.snapshots, O] };
    });
}
```

**Rewinding files** -- `kV1()` (line 335654):

```js
async function kV1(A, q) {   // q = messageId to rewind to
    if (!Qz()) return;
    A((Y) => {
        let _ = Y.snapshots.findLast((O) => O.messageId === q);
        if (!_) throw Error("Snapshot not found");
        vi4(Y, _, false);  // Apply rewind (false = not dry run)
    });
}
```

**Rewind implementation** -- `vi4()` (line 335693):

```js
function vi4(A, q, K) {   // K = dryRun
    let z = [];
    for (let O of A.trackedFiles) {
        let $ = Ku8(O);                    // Absolute path
        let H = q.trackedFileBackups[O];
        let j = H ? H.backupFileName : QvY(O, A);  // Find backup
        if (j === null) {
            // File didn't exist at snapshot time -> delete it
            if (!K) Y.unlinkSync($);
            z.push($);
        } else {
            // Restore from backup
            if (!K) pvY($, j);  // Copy backup over current file
            z.push($);
        }
    }
    return { filesChanged: z, insertions: _, deletions: w };
}
```

**Backup storage location** (line 335794):

```js
// Backups stored in temp dir under: /tmp/<session>-<hash>/file-history/<sessionId>/<path>/
return fi4(K, "file-history", q || R1(), A);
```

**Resume file history** -- `LV1()` (line 335886):

When resuming a session, file history backups from the original session are hard-linked (or copied) to the new session directory.

### B.3) Settings Loading (5-Tier Merge)

Settings are loaded from 5 tiers in priority order:

```
policySettings  (highest) -- Enterprise managed settings
flagSettings              -- CLI flags / --settings arg
localSettings             -- .claude/settings.local.json (gitignored)
projectSettings           -- .claude/settings.json (checked in)
userSettings    (lowest)  -- ~/.claude/settings.json
```

Defined at line 99228:

```js
Vf = ["userSettings", "projectSettings", "localSettings", "flagSettings", "policySettings"];
N46 = ["localSettings", "projectSettings", "userSettings"];  // Persistable settings
```

**Settings file paths** (line 452409-452428):

```js
function F_(A) {
    switch (A) {
        case "userSettings":     return mr6(aM6(A), hYz());
            // resolves to: ~/.claude/settings.json
        case "projectSettings":  return mr6(aM6(A), rY6(A));
            // resolves to: <cwd>/.claude/settings.json
        case "localSettings":    return mr6(aM6(A), rY6(A));
            // resolves to: <cwd>/.claude/settings.local.json
        case "policySettings":   return jTq();
            // resolves to: ~/.claude/managed-settings.json
        case "flagSettings":     return Xn();
            // resolves to: --settings CLI arg path
    }
}

function rY6(A) {
    switch (A) {
        case "projectSettings": return mr6(".claude", "settings.json");
        case "localSettings":   return mr6(".claude", "settings.local.json");
    }
}
```

**Reading settings** -- `h8()` (line 452432):

```js
function h8(A) {
    if (A === "policySettings") {
        // Try multiple sources in order:
        let Y = Xf1();                    // 1. Remote settings
        if (Y) return Y;
        let z = LV6();                    // 2. OS-level MDM (macOS plist / Windows HKLM)
        if (Object.keys(z.settings).length > 0) return z.settings;
        let _ = F_(A);                     // 3. managed-settings.json file
        if (_) { let { settings: O } = ct(_); if (O) return O; }
        let w = RV6();                     // 4. Windows HKCU registry
        if (Object.keys(w.settings).length > 0) return w.settings;
        return null;
    }
    // For other tiers: read from file and validate with Zod schema
    let q = F_(A);
    let { settings: K } = q ? ct(q) : { settings: null };
    if (A === "flagSettings") {
        let Y = Gw6();           // Merge with runtime CLI settings
        if (Y) return V46(K || {}, z.data, ur6);
    }
    return K;
}
```

**Writing settings** -- `ZA()` (line 452480):

```js
function ZA(A, q) {
    if (A === "policySettings" || A === "flagSettings") return { error: null };  // Read-only
    let K = F_(A);
    // Deep merge existing settings with new values
    let z = V46(Y || {}, q, (_, w, O, $) => {
        if (w === void 0 && $ && typeof O === "string") { delete $[O]; return; }
        if (Array.isArray(w)) return w;  // Arrays replace, don't merge
    });
    // Write atomically
    $1().writeFileSync(K, JSON.stringify(z, null, 2) + "\n");
    return { error: null };
}
```

**Enterprise managed settings** can enforce restrictions:

```js
// Line 100170
allowManagedPermissionRulesOnly: C.boolean().optional()
// When true, only policy permission rules are used; user/project/local rules ignored

// Line 131943
return h8("policySettings")?.allowManagedPermissionRulesOnly === true
```

### B.4) Config File Locations (~/.claude/ Directory Structure)

**Base config directory** (line 4099-4101):

```js
r8 = _8(() => {
    return (process.env.CLAUDE_CONFIG_DIR ?? c8A(Qiq(), ".claude")).normalize("NFC")
}, () => process.env.CLAUDE_CONFIG_DIR);
```

Default: `~/.claude/` (overridable via `CLAUDE_CONFIG_DIR` env var)

**Directory structure:**

```
~/.claude/
  settings.json                      -- User settings (A.3 tier: userSettings)
  cowork_settings.json               -- Alternative settings for cowork mode
  managed-settings.json              -- Enterprise managed settings (policySettings)
  projects/
    <sanitized-cwd>/                 -- One dir per project (path sanitized via UD())
      <session-id>.jsonl             -- Session transcript
      <session-id>/
        subagents/
          agent-<id>.jsonl           -- Sub-agent transcripts
  auto-mode/                         -- Auto mode classifier data
    auto-mode-classifier-errors/     -- Classifier error logs
  plans/                             -- Plan mode files (default)

<project-root>/
  .claude/
    settings.json                    -- Project settings (projectSettings)
    settings.local.json              -- Local settings, gitignored (localSettings)
    skills/                          -- Skill definitions
    scheduled_tasks.json             -- Persistent scheduled tasks

/tmp/<user-hash>/                    -- Temp/runtime data
  file-history/
    <session-id>/                    -- File backup snapshots
      <path-hash>/
        v1, v2, ...                  -- Versioned file backups
```

**Session file naming** (line 446906-446914):

```
~/.claude/projects/<sanitized-cwd>/<uuid>.jsonl
```

Where `<sanitized-cwd>` is the working directory with non-alphanumeric chars replaced by `-` (truncated + hashed if too long).

### B.5) Session Resume/Fork Logic

**CLI flags:**

```
-c, --continue               Resume the most recent conversation in current directory
-r, --resume [session-id]    Resume by session ID, or open interactive picker
--fork-session               Create new session ID when resuming (use with --resume/--continue)
--session-id <uuid>          Use a specific session ID
--resume-session-at <msg-id> Resume up to a specific message (print mode)
--rewind-files <msg-id>      Restore files to state at message and exit
```

**Resume constraints** (line 512057):

```js
if ((O.continue || O.resume) && !O.forkSession)
    process.stderr.write(
        "Error: --session-id can only be used with --continue or --resume " +
        "if --fork-session is also specified."
    );
```

**Resume flow** -- `Co8()` (line 464587):

```js
async function Co8(A, q, K) {
    if (!q.forkSession) {
        // Normal resume: reuse the original session ID
        let H = q.sessionIdOverride ?? A.sessionId;
        if (H) JP(tJ(H), ...);  // Set session ID, transcript path
        await fo6();              // Initialize
        await Jh();               // Load session
        y21(H);                   // Set active session ID
    } else if (A.contentReplacements?.length) {
        // Fork: apply content replacements from original session
        await yz6(A.contentReplacements);
    }
    TF(A);  // Transfer session state
    // ... resolve agent definition, attribution, etc.
    return {
        messages: A.messages,
        fileHistorySnapshots: A.fileHistorySnapshots,
        contentReplacements: A.contentReplacements,
        initialState: { ...K.initialState, ... }
    };
}
```

**Loading a session for resume** -- `I9z()` (line 447659):

```js
async function I9z(A) {
    if (A.endsWith(".jsonl")) {
        let { messages, summaries, customTitles, tags,
              fileHistorySnapshots, attributionSnapshots,
              contextCollapseCommits, contextCollapseSnapshot,
              leafUuids, contentReplacements } = await V_6(A);

        if (messages.size === 0) throw Error("No messages found in JSONL file");

        // Find the most recent leaf message
        let X = Nh1(messages.values(), (v) => leafUuids.has(v.uuid));
        if (!X) throw Error("No valid conversation chain found in JSONL file");

        // Reconstruct the chain from root to this leaf
        let P = Rr6(messages, X);

        return {
            messages: Zn8(P),  // Strip internal fields (isSidechain, parentUuid)
            // ... summaries, titles, tags, file history, etc.
        };
    }
    // Also supports plain JSON format (legacy)
}
```

**JSONL parsing** -- `V_6()` (line 448067):

The JSONL parser handles:
1. **Pre-compact skip** -- For large files (> `BHA` bytes), can skip to a boundary marker
2. **Message deduplication** -- Maps by UUID, handles snapshot updates
3. **Metadata extraction** -- Summaries, titles, tags, agent info, PR links, file history
4. **Leaf detection** -- Identifies leaf nodes (messages with no children)
5. **Cycle detection** -- Guards against corrupt parentUuid chains

```js
async function V_6(A) {
    let q = new Map;   // messages by UUID
    // ... many metadata maps ...

    let h = gx(N);    // Parse JSONL buffer into array of objects
    for (let R of h) {
        if (zl(R)) {
            q.set(R.uuid, R);           // Store message
            if (_V(R)) P.length = 0;    // Reset on compact boundary
        } else if (R.type === "summary") K.set(R.leafUuid, R.summary);
        else if (R.type === "custom-title") Y.set(R.sessionId, R.customTitle);
        // ... many more metadata types ...
        else if (R.type === "file-history-snapshot") M.set(R.messageId, R);
    }

    // Identify leaves
    let f = new Set(Z.map((N) => N.parentUuid).filter(Boolean));
    let G = Z.filter((N) => !f.has(N.uuid));  // Leaf = not anyone's parent

    return { messages: q, summaries: K, ..., leafUuids: v };
}
```

**Fork behavior:**

When `--fork-session` is used:
1. A new session ID is generated (or `--session-id` is used)
2. The original session's messages are loaded and replayed as the initial context
3. File history backups are hard-linked from the old session to the new session (`LV1()` at line 335886)
4. The new session gets its own `.jsonl` file, with new messages appending from the fork point
5. Content replacements from the original session are applied

**Sub-agent sessions** (line 446925-446930):

```js
function b0(A) {
    let q = Zk6() ?? mj(KA()),
        K = R1(),
        Y = Hn8.get(A);
    let z = Y ? CV(q, K, "subagents", Y) : CV(q, K, "subagents");
    return CV(z, `agent-${A}.jsonl`);
}
```

Sub-agents write to: `~/.claude/projects/<cwd>/<parent-session-id>/subagents/agent-<agent-id>.jsonl`

---

## Summary of Key Functions

| Function | Line | Purpose |
|----------|------|---------|
| `ni8()` | 443447 | Resolve initial permission mode from CLI/settings |
| `ri8()` | 443543 | Build initial toolPermissionContext with all rule tiers |
| `T5z()` | 442831 | Core permission check (deny -> ask-rules -> tool.checkPermissions -> bypass -> allow-rules) |
| `sJ()` | 442973 | Full permission pipeline (wraps T5z, adds auto-mode, dontAsk, prompting) |
| `cTY()` | 332266 | Permission prompt UI controller |
| `Zz()` | 132083 | Apply permission update to context |
| `su()` | 132165 | Persist permission update to settings file |
| `hTY()` | 331389 | Auto-mode 2-stage classifier |
| `NX()` | 455339 | File-path rule matching (gitignore-style) |
| `yt()` | 455364 | Read permission check for file tools |
| `qz6()` | 455444 | Edit permission check for file tools |
| `V_6()` | 448067 | Parse JSONL session file |
| `Rr6()` | 447626 | Reconstruct message chain from parentUuid tree |
| `I9z()` | 447659 | Load session for resume |
| `Co8()` | 464587 | Resume/fork session initialization |
| `X66()` | 335567 | Track file edit for checkpointing |
| `hG6()` | 335596 | Create file history snapshot |
| `kV1()` | 335654 | Rewind files to snapshot |
| `h8()` | 452432 | Read settings from a tier |
| `ZA()` | 452480 | Write settings to a tier |
| `F_()` | 452409 | Resolve settings file path for a tier |
| `Cz1()` | 131982 | Collect all permission rules from all settings tiers |
