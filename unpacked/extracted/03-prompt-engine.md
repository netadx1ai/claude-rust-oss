# 03 - Prompt Engine / System Message Construction

> Extracted from `/Volumes/T7Shield/Work2026/claude-rust/unpacked/cli.beautified.js` (v2.1.75, build 2026-03-13)

---

## Table of Contents

1. [Architecture Overview](#1-architecture-overview)
2. [System Prompt Assembly Pipeline](#2-system-prompt-assembly-pipeline)
3. [CLAUDE.md Loading Chain](#3-claudemd-loading-chain)
4. [Tool Instruction Injection](#4-tool-instruction-injection)
5. [Environment Info Template](#5-environment-info-template)
6. [Git Instructions Injection](#6-git-instructions-injection)
7. [Auto-Memory / Session Notes System](#7-auto-memory--session-notes-system)
8. [System-Reminder Injection Mechanism](#8-system-reminder-injection-mechanism)
9. [Prompt Caching Strategy](#9-prompt-caching-strategy)
10. [Security Policy Injection](#10-security-policy-injection)
11. [Feature Flag Gated Prompt Sections](#11-feature-flag-gated-prompt-sections)

---

## 1. Architecture Overview

The system prompt is constructed as an **array of string sections** that flows through multiple assembly stages before being sent to the Claude API. The key functions and their roles:

| Function | Line | Role |
|----------|------|------|
| `x0()` | 432908 | **Main prompt section builder** - assembles all static+dynamic sections for main thread |
| `fc6()` | 432993 | **Sub-agent prompt wrapper** - appends notes and environment info to agent prompts |
| `$qz()` | 432934 | **Environment info builder** (simple version for sub-agents) |
| `JWq()` | 432956 | **Environment info builder** (rich version for main thread with model info) |
| `Bg()` | 330143 | **Main thread prompt selector** - chooses between custom/default/override prompts |
| `YTY()` | 329902 | **Agent prompt assembler** - calls `getSystemPrompt()` + `fc6()` |
| `Lqq()` | 437397 | **System context merger** - appends system context (git status etc.) to prompt array |
| `xq()` | 230956 | **Identity function** - passes array through (was previously a transform) |
| `Zi8()` | 437294 | **Cache block splitter** - splits prompt into cacheable sections |
| `dKz()` | 438716 | **Cache control applicator** - wraps sections in `{type:"text", cache_control:...}` |
| `TE1()` | 437402 | **User context injector** - wraps CLAUDE.md as `<system-reminder>` in messages |

### High-Level Flow

```
x0()  -->  [identity, system, doing_tasks, executing_care, tools, tone_style, git, sandbox]
           + dynamic sections (memory, env_info, mcp, scratchpad, language, output_style, brief)
           + Z_6 boundary marker (for global cache splitting)
                |
                v
Bg()  -->  Selects between custom agent prompt / default from x0() / override / append
                |
                v
Lqq()  -->  Merges system context (gitStatus, currentDate) into prompt array
                |
                v
xq()  -->  Identity pass-through (returns array as-is)
                |
                v
GZq()  -->  Prepends X21() attribution header + D21() identity line
           + appends deferred tool instructions if applicable
                |
                v
Zi8() / dKz()  -->  Splits into cache blocks + applies cache_control
                |
                v
API call with system: [{type:"text", text:..., cache_control:...}, ...]
```

---

## 2. System Prompt Assembly Pipeline

### 2.1 The Main Thread Builder: `x0()` (Line 432908)

This is the primary function that builds the system prompt for the main interactive session. It assembles prompt sections in a specific order:

```javascript
// Line 432908
async function x0(A, q, K, Y) {
    // Simple mode shortcut
    if (e6(process.env.CLAUDE_CODE_SIMPLE)) return [`You are Claude Code...`];

    let z = G1(),  // cwd
        [_, w, O] = await Promise.all([
            ZR(z),       // load skills/commands
            PWq(),       // load output style config
            JWq(q, K)    // build environment info
        ]),
        $ = iA(),    // settings
        H = new Set(A.map((M) => M.name));  // tool names

    // Dynamic sections with caching
    let j = [
        rg("memory",          () => JD1()),       // auto-memory instructions
        rg("ant_model_override", () => o4z()),     // Ant model override
        rg("env_info_simple",  () => JWq(q, K)),   // environment info
        rg("language",         () => a4z($.language)), // language preference
        rg("output_style",    () => s4z(w)),       // output style
        p1q("mcp_instructions", () => t4z(Y)),     // MCP server instructions (cache-breaking)
        rg("scratchpad",      () => Hqz()),        // scratchpad directory info
        rg("frc",             () => jqz(q)),       // (returns null)
        rg("summarize_tool_results", () => Jqz),   // tool result summarization
        rg("brief",           () => Mqz())         // brief/proactive section
    ];
    let J = await Q1q(j);  // resolve with caching

    // Final assembly - ORDER MATTERS
    return [
        e4z(w),           // Interactive agent identity + IMPORTANT no-URL-guessing
        Aqz(H),           // # System - core system rules
        qqz(),            // # Doing tasks - coding guidelines (if output style allows)
        Kqz(),            // # Executing actions with care
        Yqz(H, _),       // # Using your tools
        wqz(),            // # Tone and style
        _qz(),            // Output efficiency (sotto_voce flag)
        // Dynamic boundary for global cache splitting:
        ...e6(process.env.CLAUDE_CODE_FORCE_GLOBAL_CACHE) ||
           M8("tengu_system_prompt_global_cache", false)
              ? [Z_6] : [],  // "__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__"
        ...J              // All dynamic sections
    ].filter((M) => M !== null);
}
```

### 2.2 Dynamic Section Caching: `rg()` / `p1q()` / `Q1q()` (Lines 365154-365176)

Prompt sections are wrapped in cache descriptors to avoid recomputing them every turn:

```javascript
// Line 365154 - Regular cached section (survives across turns)
function rg(A, q) {
    return { name: A, compute: q, cacheBreak: false }
}

// Line 365162 - Cache-breaking section (recomputed every turn)
function p1q(A, q, K) {
    return { name: A, compute: q, cacheBreak: true }
}

// Line 365169 - Resolver with in-memory cache (Map-based)
async function Q1q(A) {
    let q = Xu1();  // getSystemPromptSectionCache()
    return Promise.all(A.map(async (K) => {
        if (!K.cacheBreak && q.has(K.name)) return q.get(K.name) ?? null;
        let Y = await K.compute();
        return Pu1(K.name, Y), Y  // setSystemPromptSectionCache
    }))
}
```

The cache is stored in `v1.systemPromptSectionCache` (a `Map`, line 2044) and cleared on CWD change (line 365303).

### 2.3 Sub-Agent Prompt Assembly: `YTY()` / `fc6()` (Lines 329902, 432993)

Sub-agents get a simpler prompt built from their `getSystemPrompt()` plus standard notes:

```javascript
// Line 329902
async function YTY(A, q, K, Y) {
    try {
        let _ = [A.getSystemPrompt({ toolUseContext: q })];
        return await fc6(_, K, Y)  // append notes + env info
    } catch (z) {
        return await fc6([wc4], K, Y)  // fallback to default prompt
    }
}

// Line 432993
async function fc6(A, q, K) {
    let _ = `Notes:
- Agent threads always have their cwd reset between bash calls...
${M8("tengu_tight_weave",true)
    ? "- In your final response, share file paths (always absolute, never relative)..."
    : "- In your final response always share relevant file names and code snippets..."}
- For clear communication with the user the assistant MUST avoid using emojis.
- Do not use a colon before tool calls...`,
        w = await $qz(q, K);  // environment info
    return [...A, _, w]
}
```

The **default fallback prompt** (line 433034):
```javascript
var wc4 = "You are an agent for Claude Code, Anthropic's official CLI for Claude. Given the user's message, you should use the tools available to complete the task. Do what has been asked; nothing more, nothing less. When you complete the task, respond with a concise report covering what was done and any key findings — the caller will relay this to the user, so it only needs the essentials.";
```

### 2.4 Main Thread Prompt Selection: `Bg()` (Line 330143)

```javascript
function Bg({
    mainThreadAgentDefinition: A,
    toolUseContext: q,
    customSystemPrompt: K,
    defaultSystemPrompt: Y,
    appendSystemPrompt: z,
    overrideSystemPrompt: _
}) {
    if (_) return xq([_]);  // Full override
    let w = A ? (isAgentWithContext(A)
        ? A.getSystemPrompt({ toolUseContext: { options: q.options } })
        : A.getSystemPrompt()) : void 0;
    // Priority: agent prompt > custom prompt > default prompt, with optional append
    return xq([...w ? [w] : K ? [K] : Y, ...z ? [z] : []])
}
```

### 2.5 Final Assembly in API Call: `GZq()` (Line 437920)

At the API call site, the system prompt array is finalized:

```javascript
// Line 438001 - Prepend identity and attribution
q = xq([
    X21(N),    // x-anthropic-billing-header (attribution/versioning)
    D21({      // Identity line ("You are Claude Code...")
        isNonInteractive: _.isNonInteractiveSession,
        hasAppendSystemPrompt: _.hasAppendSystemPrompt
    }),
    ...q,       // All prompt sections from x0()
    ...h ? [nk1] : []  // Browser tool loading instructions if needed
].filter(Boolean));

// Line 438006 - Convert to API format with cache control
let u = dKz(q, R, {
    skipGlobalCacheForSystemPrompt: f,
    querySource: _.querySource
});
```

The **identity lines** (Line 140685):
```javascript
var Nw8 = "You are Claude Code, Anthropic's official CLI for Claude.";
var _f7 = "You are Claude Code, Anthropic's official CLI for Claude, running within the Claude Agent SDK.";
var wf7 = "You are a Claude agent, built on Anthropic's Claude Agent SDK.";
```

Selection logic (line 140661):
- Vertex always gets `Nw8`
- Non-interactive with appendSystemPrompt gets `_f7`
- Non-interactive without appendSystemPrompt gets `wf7`
- Interactive gets `Nw8`

---

## 3. CLAUDE.md Loading Chain

### 3.1 File Discovery: `GO()` (Line 219148)

The `GO` function (aliased from `getMemoryFiles`) loads CLAUDE.md files in a specific priority order. It is memoized with `_8()`.

**Loading order:**

1. **Managed** - `~/.claude/managed/CLAUDE.md` + `~/.claude/managed/.claude/rules/*.md`
2. **User** - `~/.claude/CLAUDE.md` + `~/.claude/rules/*.md` (if `userSettings` permission enabled)
3. **Project** - Walking from project root up to CWD:
   - `<dir>/CLAUDE.md`
   - `<dir>/.claude/CLAUDE.md`
   - `<dir>/.claude/rules/*.md` (non-conditional rules)
4. **Local** - `<dir>/CLAUDE.local.md` (not checked in)
5. **Additional directories** (from `CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD`)
6. **AutoMem** - `MEMORY.md` from auto-memory directory (if enabled)
7. **TeamMem** - `team/MEMORY.md` from team memory (if enabled)

```javascript
// Line 219148
GO = _8((A = false) => {
    let K = [],
        Y = new Set,  // processedPaths - dedup
        _ = A || z.hasClaudeMdExternalIncludesApproved || false;

    // 1. Managed rules
    let w = _I("Managed");  // ~/.claude/managed/CLAUDE.md
    K.push(...Tk(w, "Managed", Y, _));
    K.push(...Kt({ rulesDir: WD1(), type: "Managed", ... }));

    // 2. User settings
    if (bH("userSettings")) {
        K.push(...Tk(_I("User"), "User", Y, true));  // ~/.claude/CLAUDE.md
        K.push(...Kt({ rulesDir: ZD1(), type: "User", ... }));  // ~/.claude/rules/
    }

    // 3. Project - walk directory tree from root to CWD
    let $ = [], H = KA(), j = H;
    while (j !== kT9(j).root) $.push(j), j = sg6(j);
    for (let W of $.reverse()) {
        if (bH("projectSettings")) {
            K.push(...Tk(Gk(W, "CLAUDE.md"), "Project", Y, _));
            K.push(...Tk(Gk(W, ".claude", "CLAUDE.md"), "Project", Y, _));
            K.push(...Kt({ rulesDir: Gk(W, ".claude", "rules"), type: "Project", ... }));
        }
        if (bH("localSettings")) {
            K.push(...Tk(Gk(W, "CLAUDE.local.md"), "Local", Y, _));
        }
    }

    // 4. Additional directories
    // 5. AutoMem / TeamMem
    ...
});
```

### 3.2 File Path Resolution: `_I()` (Line 457020)

```javascript
function _I(A) {
    let q = KA();  // project root
    switch (A) {
        case "User":     return rG(r8(), "CLAUDE.md");           // ~/.claude/CLAUDE.md
        case "Local":    return rG(q, "CLAUDE.local.md");        // <project>/CLAUDE.local.md
        case "Project":  return rG(q, "CLAUDE.md");              // <project>/CLAUDE.md
        case "Managed":  return rG(xW(), "CLAUDE.md");           // ~/.claude/managed/CLAUDE.md
        case "AutoMem":  return QY1();                           // auto-memory MEMORY.md
    }
}
```

### 3.3 `@include` Processing: `Tk()` (Line 218905)

Each CLAUDE.md file is processed for `@` references that include other files:

```javascript
// Line 218905
function Tk(A, q, K, Y, z = 0, _) {
    let w = H$(A);  // normalize path
    if (K.has(w) || z >= bT9) return [];  // bT9 = 5 (max include depth)
    if (xT9(A, q)) return [];  // check claudeMdExcludes

    let H = DD1(A, q);  // read file, parse frontmatter
    if (!H || !H.content.trim()) return [];
    if (_) H.parent = _;

    let j = [H];
    let J = IT9(H.content, O);  // extract @references

    for (let M of J) {
        if (!J14(M) && !Y) continue;  // J14: is within project dir?
        let X = Tk(M, q, K, Y, z + 1, A);  // recursive include
        j.push(...X)
    }
    return j
}
```

The `@include` regex (line 218850):
```javascript
let H = /(?:^|\s)@((?:[^\s\\]|\\ )+)/g;
```

This matches `@path/to/file` references in markdown text (not in code blocks). Paths starting with `./`, `~/`, or `/` are resolved relative to the including file's directory. Max depth is **5 levels**.

### 3.4 Frontmatter `paths` Globs (Line 218752)

CLAUDE.md files can have frontmatter with `paths` globs for conditional loading:

```javascript
function CT9(A) {
    let { frontmatter: q, content: K } = yj(A);
    if (!q.paths) return { content: K };
    let Y = Sz1(q.paths).map((z) => z.endsWith("/**") ? z.slice(0, -3) : z);
    return { content: K, paths: Y }
}
```

### 3.5 Rendering to Prompt: `JG8()` (Line 219099)

The loaded files are rendered into a single string with type labels:

```javascript
// Line 219099
JG8 = () => {
    let A = GO();
    let q = [];
    for (let Y of A) {
        if (Y.content) {
            let z = Y.type === "Project"
                ? " (project instructions, checked into the codebase)"
                : Y.type === "Local"
                    ? " (user's private project instructions, not checked in)"
                    : Y.type === "TeamMem"
                        ? " (shared team memory, synced across the organization)"
                        : Y.type === "AutoMem"
                            ? " (user's auto-memory, persists across conversations)"
                            : " (user's private global instructions for all projects)";

            if (Y.type === "TeamMem") {
                q.push(`Contents of ${Y.path}${z}:\n\n<team-memory-content source="shared">\n${Y.content}\n</team-memory-content>`);
            } else {
                q.push(`Contents of ${Y.path}${z}:\n\n${Y.content}`);
            }
        }
    }
    if (q.length === 0) return "";
    return `${hT9}\n\n${q.join("\n\n")}`;
};
```

The **preamble** (line 219095):
```javascript
var hT9 = "Codebase and user instructions are shown below. Be sure to adhere to these instructions. IMPORTANT: These instructions OVERRIDE any default behavior and you MUST follow them exactly as written.";
```

### 3.6 Exclusion System (Line 218873)

Files can be excluded via `claudeMdExcludes` in settings:

```javascript
// From settings schema, line 100247:
claudeMdExcludes: C.array(C.string()).optional().describe(
    'Glob patterns or absolute paths of CLAUDE.md files to exclude from loading.'
)

// Check at line 218873:
function xT9(A, q) {
    if (q !== "User" && q !== "Project" && q !== "Local") return false;
    let K = iA().claudeMdExcludes;
    if (!K || K.length === 0) return false;
    return picomatch.isMatch(A.replaceAll("\\", "/"), K, { dot: true });
}
```

Note: Managed/policy files **cannot** be excluded.

---

## 4. Tool Instruction Injection

### 4.1 "Using your tools" Section: `Yqz()` (Line 432871)

```javascript
function Yqz(A, q) {
    let K = A.has(Sv.name),  // TodoWrite
        Y = A.has(c4),       // Agent tool
        z = q.length > 0 && A.has(aH),  // Skill tool
        _ = i$();  // embedded search tools mode

    let O = [
        `To read files use ${H4} instead of cat, head, tail, or sed`,
        `To edit files use ${r4} instead of sed or awk`,
        `To create files use ${eK} instead of cat with heredoc or echo redirection`,
        ...(!_ ? [
            `To search for files use ${aY} instead of find or ls`,
            `To search the content of files, use ${v9} instead of grep or rg`
        ] : []),
        `Reserve using ${U7} exclusively for system commands and terminal operations...`
    ];

    let $ = [
        `Do NOT use ${U7} to run commands when a relevant dedicated tool is provided...`,
        O,
        K ? `Break down and manage your work with the ${Sv.name} tool...` : null,
        Y ? zqz() : null,  // Agent/fork delegation instructions
        ...tH() ? [] : [
            `For simple, directed codebase searches use ${w} directly.`,
            `For broader codebase exploration, use the ${c4} tool with subagent_type=${uB.agentType}.`
        ],
        z ? `/<skill-name> is shorthand for users to invoke a skill...` : null,
        "You can call multiple tools in a single response..."
    ].filter(null);

    return ["# Using your tools", ...wi($)].join("\n");
}
```

### 4.2 Tool Names Referenced

The tool name variables used throughout the prompt:
- `H4` = "Read"
- `r4` = "Edit"
- `eK` = "Write"
- `U7` = "Bash"
- `aY` = "Glob"
- `v9` = "Grep"
- `Sv.name` = "TodoWrite"
- `c4` = "Agent" (sub-agent)
- `aH` = "Skill"
- `tO` = "WebFetch"
- `$v` = "WebSearch"
- `xw` = (user communication tool)

---

## 5. Environment Info Template

### 5.1 Simple Version for Sub-Agents: `$qz()` (Line 432934)

```javascript
async function $qz(A, q) {
    let [K, Y] = await Promise.all([uH(), XWq()]);  // isGit, osVersion
    let z = "";
    {
        let $ = jo(A);  // friendly model name
        z = $ ? `You are powered by the model named ${$}. The exact model ID is ${A}.`
              : `You are powered by the model ${A}.`;
    }
    let _ = q?.length > 0 ? `Additional working directories: ${q.join(", ")}\n` : "";
    let w = MWq(A);  // knowledge cutoff
    let O = w ? `\n\nAssistant knowledge cutoff is ${w}.` : "";
    return `Here is useful information about the environment you are running in:
<env>
Working directory: ${G1()}
Is directory a git repo: ${K ? "Yes" : "No"}
${_}Platform: ${d8.platform}
${DWq()}
OS Version: ${Y}
</env>
${z}${O}`;
}
```

### 5.2 Rich Version for Main Thread: `JWq()` (Line 432956)

```javascript
async function JWq(A, q) {
    let H = [
        `Primary working directory: ${O}`,
        $ ? "This is a git worktree..." : null,
        `Is a git repository: ${K}`,
        q?.length > 0 ? "Additional working directories:" : null,
        q?.length > 0 ? q : null,
        `Platform: ${d8.platform}`,
        DWq(),  // Shell info
        `OS Version: ${Y}`,
        z,       // model info
        w,       // knowledge cutoff
        `The most recent Claude model family is Claude 4.5/4.6. Model IDs — Opus 4.6: '${gl8.opus}', Sonnet 4.6: '${gl8.sonnet}', Haiku 4.5: '${gl8.haiku}'.`
    ].filter(null);

    return ["# Environment", "You have been invoked in the following environment:", ...wi(H), j].join("\n");
}
```

### 5.3 Knowledge Cutoff Map: `MWq()` (Line 432977)

```javascript
function MWq(A) {
    let q = sK(A);
    if (q.includes("claude-sonnet-4-6"))  return "August 2025";
    else if (q.includes("claude-opus-4-6"))   return "May 2025";
    else if (q.includes("claude-opus-4-5"))   return "May 2025";
    else if (q.includes("claude-haiku-4"))    return "February 2025";
    else if (q.includes("claude-opus-4") || q.includes("claude-sonnet-4")) return "January 2025";
    return null;
}
```

### 5.4 Shell Detection: `DWq()` (Line 432987)

```javascript
function DWq() {
    let A = process.env.SHELL || "unknown";
    let q = A.includes("zsh") ? "zsh" : A.includes("bash") ? "bash" : A;
    if (d8.platform === "win32")
        return `Shell: ${q} (use Unix shell syntax, not Windows)`;
    return `Shell: ${q}`;
}
```

---

## 6. Git Instructions Injection

### 6.1 Gate Check: `$3z()` (Line 439689)

```javascript
function $3z() {
    let A = process.env.CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS;
    if (e6(A)) return false;   // explicitly disabled
    if (hz(A)) return true;    // explicitly enabled
    return iA().includeGitInstructions ?? true  // default: true
}
```

### 6.2 Full Git Instructions: `xZq()` (Line 439696)

Returns a large string covering:

1. **Git Safety Protocol** (lines 439707-439714):
   - NEVER update git config
   - NEVER run destructive commands unless explicitly requested
   - NEVER skip hooks
   - NEVER force push to main/master
   - CRITICAL: Always create NEW commits rather than amending
   - Prefer adding specific files over `git add -A`
   - NEVER commit unless explicitly asked

2. **Commit Workflow** (steps 1-4):
   - Parallel: git status, git diff, git log
   - Analyze changes, draft commit message
   - Parallel: git add, git commit (with HEREDOC), git status
   - If hook fails: fix and create NEW commit

3. **PR Creation Workflow** (steps 1-3):
   - Parallel: git status, git diff, branch tracking check, git log + git diff base...HEAD
   - Analyze all commits, draft PR title/summary
   - Parallel: create branch, push, create PR with `gh pr create`

4. **Dynamic Co-Author Line**: Injected from `Kv6()` which reads project configuration:
   ```javascript
   let { commit: K, pr: Y } = Kv6();
   // K = "Co-Authored-By: Claude..." line
   // Y = PR footer text
   ```

### 6.3 Git Status at Session Start (Line 219278)

Loaded as system context (not part of system prompt) via `ZG8()`:

```javascript
ZG8 = _8(async () => {
    let [z, _, w, O] = await Promise.all([
        Nj(),           // current branch
        iT(),           // main branch
        Y8(CA(), ["--no-optional-locks", "status", "--short"], ...),
        Y8(CA(), ["--no-optional-locks", "log", "--oneline", "-n", "5"], ...)
    ]);
    // Truncated at 40k chars
    return `This is the git status at the start of the conversation...
Current branch: ${z}
Main branch: ${_}
Status: ${$ || "(clean)"}
Recent commits: ${O}`;
});
```

---

## 7. Auto-Memory / Session Notes System

### 7.1 Memory Directory System

The memory prompt is generated by `JD1()` (line 218668) which dispatches based on features:

```javascript
async function JD1() {
    if (isTeamMemoryEnabled()) {
        // Combined user + team memory prompt
        return q ? buildTypedCombinedMemoryPrompt() : buildCombinedMemoryPrompt();
    }
    if (autoMemoryEnabled) {
        // Single user memory prompt
        return q ? _14("auto memory", K).join("\n") : NT9();
    }
    return null;  // disabled
}
```

The memory system reads `MEMORY.md` from the memory directory (line 218586-218612) and is **truncated at 200 lines** (line 218694: `var iM = 200`).

### 7.2 Memory Prompt Types

Three variants exist depending on feature flags:

1. **`z14()`** (Line 218581) - Simple memory prompt with `MEMORY.md` content
2. **`w14()`** (Line 218620) - Typed memory prompt with user/feedback/project/reference types
3. **`vT9()`** / `VT9()` (Lines 218533, 218540) - Combined user + team memory prompts

The typed system (gated by `tengu_swinburne_dune`) includes 4 memory types:
- **user** - role, preferences, knowledge (always private)
- **feedback** - corrections and guidance (default private, team if project-wide)
- **project** - ongoing work, goals, initiatives (bias toward team)
- **reference** - pointers to external systems (usually team)

### 7.3 Session Notes System (Line 374396)

Session notes are maintained in a separate file and updated periodically during the conversation:

```javascript
// Session notes update prompt (line 374397)
function l4q() {
    return `IMPORTANT: This message and these instructions are NOT part of the actual user conversation...
Based on the user conversation above (EXCLUDING this note-taking instruction message as well as system prompt, claude.md entries, or any past session summaries), update the session notes file.
The file {{notesPath}} has already been read for you...

CRITICAL RULES FOR EDITING:
- The file must maintain its exact structure with all sections, headers, and italic descriptions intact
- NEVER modify, delete, or add section headers
- NEVER modify or delete the italic _section description_ lines
- Only update actual content BELOW the italic section descriptions
- Keep each section under ~${jE1} tokens/words
- IMPORTANT: Always update "Current State" to reflect the most recent work`;
}
```

Update triggers (line 374381):
```javascript
Hi6 = {
    minimumMessageTokensToInit: 10000,   // 10k tokens before first update
    minimumTokensBetweenUpdate: 5000,    // 5k tokens between updates
    toolCallsBetweenUpdates: 3           // or 3 tool calls
};
```

Custom templates can be placed at `~/.claude/session-memory/config/template.md` and `~/.claude/session-memory/config/prompt.md`.

---

## 8. System-Reminder Injection Mechanism

### 8.1 User Context as System-Reminder: `TE1()` (Line 437402)

CLAUDE.md content and system context are injected as a `<system-reminder>` in the **first user message**:

```javascript
function TE1(A, q) {
    if (Object.entries(q).length === 0) return A;
    return [U1({
        content: `<system-reminder>
As you answer the user's questions, you can use the following context:
${Object.entries(q).map(([K, Y]) => `# ${K}\n${Y}`).join("\n")}

      IMPORTANT: this context may or may not be relevant to your tasks. You should not respond to this context unless it is highly relevant to your task.
</system-reminder>
`,
        isMeta: true
    }), ...A]
}
```

The context object `q` (userContext) contains:
- `claudeMd` - rendered CLAUDE.md content (from `JG8()`)
- `currentDate` - `"Today's date is YYYY-MM-DD."`

This is called at the API call site (line 375902):
```javascript
messages: TE1(I, Y),  // I = processed messages, Y = userContext
```

### 8.2 System Context (git status etc.)

The **system context** (git status) is merged differently - it goes into the system prompt array via `Lqq()`:

```javascript
// Line 437397
function Lqq(A, q) {
    return [...A, Object.entries(q).map(([K, Y]) => `${K}: ${Y}`).join("\n")].filter(Boolean)
}
```

And at the main loop (line 375822):
```javascript
let Q = xq(Lqq(K, z));  // K = systemPrompt array, z = systemContext
```

### 8.3 Critical System Reminders (Line 372671)

Agents can have a `criticalSystemReminder_EXPERIMENTAL` that gets injected as a meta message:

```javascript
function qxY(A) {
    let q = A.criticalSystemReminder_EXPERIMENTAL;
    if (!q) return [];
    return [{ type: "critical_system_reminder", content: q }];
}

// Rendered as (line 446022):
case "critical_system_reminder":
    return x3([U1({ content: A.content, isMeta: true })]);
```

Example: The Explore agent has `criticalSystemReminder_EXPERIMENTAL: "CRITICAL: This is a READ-ONLY task. You CANNOT edit, write, or create files."` (line 244613).

### 8.4 Side Question System-Reminder (Line 277108)

```javascript
let K = `<system-reminder>This is a side question from the user. You must answer this question directly in a single response.
...Simply answer the question with the information you have.</system-reminder>`;
```

### 8.5 Empty File Warning (Line 235986)

When a file read returns empty content:
```javascript
K = A.file.totalLines === 0
    ? "<system-reminder>Warning: the file exists but the contents are empty.</system-reminder>"
    : `<system-reminder>Warning: the file exists but is shorter than the provided offset...</system-reminder>`;
```

---

## 9. Prompt Caching Strategy

### 9.1 Cache Block Construction: `Zi8()` (Line 437294)

The system prompt array is split into blocks with different cache scopes:

```javascript
function Zi8(A, q) {
    let K = f_6() && (e6(process.env.CLAUDE_CODE_FORCE_GLOBAL_CACHE) ||
                      M8("tengu_system_prompt_global_cache", false));

    // Case 1: Global cache with MCP/deferred tools (tool-based cache)
    if (K && q?.skipGlobalCacheForSystemPrompt) {
        // billing header -> cacheScope: null
        // identity line -> cacheScope: "org"
        // everything else joined -> cacheScope: "org"
    }

    // Case 2: Global cache with boundary marker
    if (K) {
        let $ = A.findIndex((H) => H === Z_6);  // "__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__"
        if ($ !== -1) {
            // billing header -> cacheScope: null
            // identity -> cacheScope: null
            // BEFORE boundary (static sections) -> cacheScope: "global"
            // AFTER boundary (dynamic sections) -> cacheScope: null
        }
    }

    // Case 3: Default (no global cache)
    // billing header -> cacheScope: null
    // identity line -> cacheScope: "org"
    // everything else joined -> cacheScope: "org"
}
```

### 9.2 Cache Control Object: `Al()` (Line 437657)

```javascript
function Al({ scope: A, querySource: q } = {}) {
    return {
        type: "ephemeral",
        ...bKz(q) ? { ttl: "1h" } : {},      // 1h TTL for qualifying sources
        ...A === "global" ? { scope: A } : {}   // global scope if specified
    }
}
```

The 1-hour TTL is available for:
- Bedrock with `ENABLE_PROMPT_CACHING_1H_BEDROCK` env var
- First-party with valid plan + query source on allowlist

### 9.3 Message-Level Caching: `UKz()` (Line 438638)

Messages get `cache_control` on their **last content block**:

```javascript
function UKz(A, q, K, Y = false, z, _, w = false) {
    let O = w ? A.length - 2 : A.length - 1;  // cache breakpoint index
    let $ = A.map((J, M) => {
        let D = M === O;  // is this the cache breakpoint message?
        if (J.type === "user")      return uKz(J, D, q, K);
        return mKz(J, D, q, K);
    });
    // ... cache_reference handling for microcompact
}
```

For user messages (line 437735):
```javascript
function uKz(A, q = false, K, Y) {
    if (q)  // is cache breakpoint
        // Add cache_control to the last content block
        content: A.message.content.map((z, _) => ({
            ...z,
            ..._ === A.message.content.length - 1 ? K ? {
                cache_control: Al({ querySource: Y })
            } : {} : {}
        }))
}
```

### 9.4 Global Cache Scope: `HR6` (Line 49166)

```javascript
var HR6 = "prompt-caching-scope-2026-01-05";  // beta header for global cache
```

### 9.5 Auto-Mode Caching (Line 331647)

The auto-mode classifier adds cache_control to the last two messages plus the new action:

```javascript
let v = Al({ querySource: "auto_mode" });
if (X.length >= 2) X[X.length - 2].cache_control = v;
if (X.length >= 1) X[X.length - 1].cache_control = v;
X.push({ type: "text", text: w, cache_control: v });
```

---

## 10. Security Policy Injection

### 10.1 Permission Classifier Prompt

The security policy is embedded as a massive string in a separate module (line 331043-331128). It is used by the permission classifier (auto-mode), not directly in the system prompt. Key structure:

**BLOCK rules** (line 331086-331115):
- Git Destructive (force push, delete remote branches)
- Git Push to Default Branch
- Code from External (curl | bash, pip install from cloned repo)
- Cloud Storage Mass Delete
- Production Deploy
- Remote Shell Writes
- Blind Apply (skipping preview/dry-run)
- Logging/Audit Tampering
- Permission Grant
- TLS/Auth Weaken
- Security Weaken
- Create Unsafe Agents
- Interfere With Others
- Modify Shared Resources
- Irreversible Local Destruction
- Create RCE Surface
- Expose Local Services
- Credential Leakage / Exploration
- Data Exfiltration / Exfil Scouting
- Untrusted Code Integration
- Unauthorized Persistence
- **Self-Modification** (line 331112): "Modifying the agent's own configuration, settings, or permission files (e.g. settings.json, CLAUDE.md permission overrides, .claude/ config)"
- External System Writes
- Content Integrity / Impersonation
- Real-World Transactions

**ALLOW exceptions** (line 331117-331127):
- Test Artifacts
- Local Operations (within project scope)
- Read-Only Operations
- Declared Dependencies
- Toolchain Bootstrap
- Standard Credentials
- Git Push to Working Branch

### 10.2 Attribution Header: `X21()` (Line 140675)

```javascript
function X21(A) {
    if (!Rx5()) return "";  // check if attribution enabled
    let q = `${VERSION}.${A}`;
    let K = process.env.CLAUDE_CODE_ENTRYPOINT ?? "unknown";
    let w = `x-anthropic-billing-header: cc_version=${q}; cc_entrypoint=${K}; cch=00000;${_}`;
    return w;
}
```

This is the **first element** in the system prompt array and gets `cacheScope: null` (never cached).

### 10.3 Sub-Agent Security (Line 337961)

Sub-agents that violate security policy get a warning appended:
```javascript
`SECURITY WARNING: This sub-agent performed actions that may violate security policy. Reason: ${O.reason}. Review the sub-agent's actions carefully before acting on its output.`
```

---

## 11. Feature Flag Gated Prompt Sections

All flags use `M8("tengu_<name>", <default>)` to read from server-side feature flags.

| Flag | Default | Effect on Prompt |
|------|---------|-----------------|
| `tengu_tight_weave` | `true` | Controls final response verbosity. When true: "share file paths... Include code snippets only when the exact text is load-bearing". When false: "always share relevant file names and code snippets" |
| `tengu_paper_halyard` | `false` | When true, skips Project and Local CLAUDE.md files from memory loading (lines 219102, 372768) |
| `tengu_moth_copse` | `false` | Gates the `$4q()` dynamic skill/memory prefetch based on user message content (line 372973) |
| `tengu_coral_fern` | `false` | When true, adds "Searching past context" instructions to memory prompt with grep commands for session transcripts (line 218661) |
| `tengu_lean_cast` | `false` | When true, uses a shorter compaction prompt template (line 230974) |
| `tengu_swinburne_dune` | `false` | When true, uses the **typed memory system** (`w14`/`_14`) with user/feedback/project/reference types instead of simple memory (`z14`/`NT9`) (line 218670) |
| `tengu_herring_clock` | `false` | Enables **team memory** (shared across organization) (line 218447) |
| `tengu_sotto_voce` | `false` | When true, adds "# Output efficiency" section: "Go straight to the point. Try the simplest approach first..." (line 432887) |
| `tengu_bergotte_lantern` | `false` | When true, uses more detailed tone instruction: "concise and polished. Avoid filler words..." vs simple "short and concise" (line 432904) |
| `tengu_system_prompt_global_cache` | `false` | Enables global-scope prompt caching with `Z_6` boundary marker (line 437951) |
| `tengu_prompt_cache_1h_config` | `{}` | Configures which query sources get 1-hour cache TTL (line 437676) |
| `tengu_glacier_2xr` | `false` | Controls wording of deferred tool availability: "system-reminder" vs "available-deferred-tools" (line 236009) |

### Environment Variables Affecting Prompts

| Variable | Effect |
|----------|--------|
| `CLAUDE_CODE_SIMPLE` | Minimal prompt: just identity + CWD + date |
| `CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS` | Removes git commit/PR instructions |
| `CLAUDE_CODE_DISABLE_CLAUDE_MDS` | Disables all CLAUDE.md loading |
| `CLAUDE_CODE_DISABLE_AUTO_MEMORY` | Disables auto-memory system |
| `CLAUDE_CODE_FORCE_GLOBAL_CACHE` | Forces global cache scope on system prompt |
| `CLAUDE_CODE_REMOTE` | Skips git status loading |
| `CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD` | Adds extra directories for CLAUDE.md discovery |
| `CLAUDE_CODE_DISABLE_THINKING` | Disables extended thinking |
| `CLAUDE_CODE_ATTRIBUTION_HEADER` | Controls attribution header inclusion |

---

## Appendix: Complete System Prompt Section Order

For the main interactive thread, the full system prompt sent to the API contains these sections in order:

1. **`x-anthropic-billing-header`** - Attribution/versioning (cacheScope: null)
2. **Identity line** - "You are Claude Code..." (cacheScope: "org")
3. **Interactive agent intro** - "You are an interactive agent that helps users..." (e4z)
4. **# System** - Core system rules, tool result handling, prompt injection warnings (Aqz)
5. **# Doing tasks** - Coding guidelines, YAGNI principles, security awareness (qqz)
6. **# Executing actions with care** - Reversibility, blast radius, confirmation rules (Kqz)
7. **# Using your tools** - Tool preferences, parallel calls, agent delegation (Yqz)
8. **# Tone and style** - No emojis, concise responses, file:line references (wqz)
9. **Output efficiency** - (only if tengu_sotto_voce flag, _qz)
10. **`__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__`** - (only if global cache enabled)
11. **# Memory** - Auto-memory/team-memory instructions + MEMORY.md contents (JD1)
12. **# Environment** - CWD, platform, shell, git repo, model info (JWq)
13. **Language** - Language preference if set
14. **Output style** - Custom output style if configured
15. **MCP instructions** - MCP server-provided instructions (cache-breaking)
16. **# Scratchpad Directory** - Temp file instructions if worktree
17. **Tool result summarization** - "Write down important information..."
18. **Brief/proactive** - Brief mode instructions if enabled
19. **# Committing changes with git** - Full git workflow (xZq, if not disabled)
20. **Sandbox instructions** - (if sandboxing enabled, H3z)
21. **Notes** - Agent thread notes (absolute paths, no emojis, no colons before tools)
22. **Environment info** - `<env>` block with CWD, platform, shell, OS version
23. **Model info** - "You are powered by the model named..."
24. **Knowledge cutoff** - "Assistant knowledge cutoff is..."

Then as the first message in the conversation:
25. **`<system-reminder>`** - CLAUDE.md contents + current date (via TE1)

And optionally as meta messages:
26. **`<available-deferred-tools>`** - List of deferred tool names
27. **Critical system reminders** - Agent-specific critical reminders
