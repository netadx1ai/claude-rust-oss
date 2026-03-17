# Prompt Builder Comparison: faangai vs Claude Code

> Deep architectural comparison of how both systems construct, cache, and deliver system prompts to AI providers.

---

## Executive Summary

| Dimension | faangai | Claude Code |
|-----------|---------|-------------|
| **Language** | Rust (compiled) | TypeScript (bundled to JS) |
| **Prompt format** | Single concatenated string | Array of typed blocks with cache metadata |
| **Caching** | None (rebuilt every turn) | 3-tier: global → org → session, with `cache_control` |
| **Context injection** | XML tags (`<memory>`, `<steering>`, etc.) | `<system-reminder>` wrapper with `# key` sections |
| **Tool descriptions** | Separate `tools` field (JSON schema) | Separate `tools` field + inline instructions in prompt |
| **Memory** | FAANGAI.md + Memorix HTTP API | CLAUDE.md chain (7 sources) + auto-memory |
| **Sections** | 8 fixed sections | ~15 dynamic sections with feature flags |
| **Size guards** | 100KB per file, 20 steering files | 40K chars per memory file, 200 lines MEMORY.md |
| **Sub-agents** | Own system_prompt only (isolated) | Own prompt + reduced context via `Lqq()` |
| **Dynamic content** | 6 placeholders in template | Git status snapshot, date, env, model info, skills |
| **Provider** | Multi-provider (Claude, OpenAI, Gemini) | Anthropic-only (with prompt caching API) |

---

## 1. Architecture Overview

### faangai: Linear Pipeline

```
Startup
  │
  ├─ default.md (compiled-in template)
  │   └─ {{PLACEHOLDER}} substitution (6 vars)
  │
  ├─ collect_environment()     → OS, shell, cwd, git branch/status
  ├─ load_memory_for_prompt()  → FAANGAI.md (user + project, XML-wrapped)
  ├─ load_agents_md()          → AGENTS.md / AGENT.md (raw)
  ├─ recall_for_prompt()       → Memorix HTTP GET /context (raw)
  ├─ load_steering_files()     → .faangai/steering/*.md (XML-wrapped)
  ├─ build_prompt_context()    → plugins + skills (markdown formatted)
  ├─ config.custom_instructions → user config string (XML-wrapped)
  │
  ▼
  build_system_prompt()  →  parts.join("\n\n")
  │
  ▼
  ONE string → GenerateContentRequest.system_instruction
```

**Key trait**: Simple, linear, deterministic. 8 sections joined with `\n\n`. Empty sections skipped. Rebuilt from scratch every turn.

### Claude Code: Multi-Stage with Caching

```
x0(tools, model, additionalDirs, mcpStates)
  │
  ├─ [Block 1] Attribution header              (cacheScope: null)
  ├─ [Block 2] Identity string                  (cacheScope: "org")
  ├─ [Block 3] Core prompt (10+ sub-sections)   (cacheScope: "org")
  │   ├─ Persona + security policy (HWq)
  │   ├─ System instructions
  │   ├─ Coding instructions (conditional)
  │   ├─ Executing with care
  │   ├─ Tool usage guide
  │   ├─ Tone and style
  │   ├─ Output efficiency (flag: tengu_sotto_voce)
  │   ├─ ── DYNAMIC BOUNDARY (Z_6) ──
  │   ├─ Auto-memory instructions
  │   ├─ Language preference
  │   ├─ Output style
  │   ├─ MCP server instructions (cache-breaking)
  │   ├─ Scratchpad directory
  │   └─ Brief mode (conditional)
  │
  ├─ [Messages] <available-deferred-tools> block
  ├─ [Messages] <system-reminder> block
  │   ├─ # claudeMd     (7-source chain)
  │   ├─ # gitStatus    (snapshot, 40K char limit)
  │   └─ # currentDate
  │
  ▼
  Bg() combiner → xq() joiner → system prompt array
  │
  ▼
  Array of { text, cache_control: { type, scope?, ttl? } }
  → Messages API `system` field
```

**Key trait**: Multi-stage, cache-aware, feature-flagged. ~15 sections with lazy computation (`rg()` cache-friendly vs `p1q()` cache-breaking). Different sections cached at different scopes.

---

## 2. Section-by-Section Comparison

### Base Template / Identity

| | faangai | Claude Code |
|-|---------|-------------|
| **Source** | `default.md` (233 lines, compiled at build time) | Inline string literals in bundle |
| **Override** | `--system-prompt` flag or `config.system_prompt` | `--system-prompt` flag (replaces entire prompt) |
| **Append** | `custom_instructions` config | `--append-system-prompt` flag |
| **Identity** | "You are faangai, a multi-provider AI coding agent..." | "You are Claude Code, Anthropic's official CLI for Claude..." |
| **Sections** | Environment, Communication Style, Tool Usage, Code Citation, Discovery, Verification, Think/Reflect, Git Safety, Security, Memory, Planning | System, Doing Tasks, Executing with Care, Using Tools, Tone/Style, Output Efficiency |

### Environment Info

| | faangai | Claude Code |
|-|---------|-------------|
| **When captured** | Every turn (fresh) | Once at conversation start (memoized) |
| **Injection** | `{{PLACEHOLDER}}` substitution in template | Dedicated environment block in prompt + `<system-reminder>` |
| **Fields** | datetime, OS, shell, CWD, git_branch, git_status (summary) | CWD, platform, shell, OS version, model name, knowledge cutoff, git status (detailed) |
| **Git detail** | `"clean"` / `"N file(s) changed"` / `"N/A"` | Full `git status --short` + `git log --oneline -n 5` (truncated at 40K chars) |
| **Staleness** | Never stale (re-collected each turn) | Snapshot — explicitly noted "will not update during conversation" |

**Gap in faangai**: Git status is a one-line summary vs Claude Code's full diff + recent commits. faangai also rebuilds env every turn (more accurate but more overhead).

### Memory / Instructions Files

| | faangai | Claude Code |
|-|---------|-------------|
| **Primary** | `FAANGAI.md` (user + project scope) | `CLAUDE.md` (7-source chain) |
| **Discovery** | 2 fixed paths | Walk up from CWD + managed + user + local + additional dirs + team |
| **Nesting** | None | `@include` references, max 5 levels deep |
| **Conditional** | None | `paths` glob in frontmatter — activate only when matching files touched |
| **Excludes** | None | `claudeMdExcludes` setting (glob patterns) |
| **XML wrapping** | `<memory scope="user/project">` | `<system-reminder># claudeMd` with file annotations |
| **Size limit** | 100KB per file | 40K chars per file, 200 lines for MEMORY.md |
| **Polyglot** | Loads `.claude/CLAUDE.md` + `.zed/settings.json` too | N/A (only its own format) |

**faangai advantage**: Polyglot loading means switching from Claude Code to faangai doesn't lose existing instructions.

**Claude Code advantage**: 7-source chain with nesting, conditional activation, and excludes is far more sophisticated.

### Semantic Memory

| | faangai | Claude Code |
|-|---------|-------------|
| **System** | Memorix (external HTTP API) | Auto-memory (local markdown files) |
| **Storage** | Memorix server (PostgreSQL + embeddings) | `~/.claude/projects/<hash>/memory/*.md` |
| **Recall** | `GET /context` (compact markdown) or `POST /search` (semantic) | File read of `MEMORY.md` index |
| **Store** | Auto at session end + Memory tool at runtime | Agent writes memory files via Write tool |
| **Session tracking** | Memorix sessions (`POST /session`) | Session JSONL files |
| **Prompt tag** | `<memorix-context>` | Inside `<system-reminder># claudeMd` as auto-memory |
| **Opt-in** | Config toggle (`memorix.enabled`) | Always on (disable via env var) |
| **Errors** | Non-fatal, silently logged | N/A (local filesystem) |

**faangai advantage**: Semantic search via embeddings — can find relevant memories even without exact keyword match. Structured types (decision, lesson, user, project, etc.).

**Claude Code advantage**: No external dependency — works offline, zero setup. Simpler but more reliable.

### Steering / Additional Instructions

| | faangai | Claude Code |
|-|---------|-------------|
| **Mechanism** | `.faangai/steering/*.md` files | CLAUDE.md `@include`, rules/*.md directories |
| **Wrapping** | `<steering file="filename.md">` per file | Part of `# claudeMd` in `<system-reminder>` |
| **Limits** | 100KB/file, max 20 files | 40K chars per file |
| **Sorting** | Alphabetical | Discovery order (managed → user → project → local) |

### Skills / Plugins in Prompt

| | faangai | Claude Code |
|-|---------|-------------|
| **Injection** | Full skill instructions inlined in `<plugins>` | Skill descriptions in system prompt, full instructions on invocation |
| **Format** | `## Active Skills\n### Skill: name — description\n[instructions]` | Skill descriptions in `<system-reminder># skills` |
| **When loaded** | All at startup, always in prompt | Descriptions always; full prompt only when skill invoked |
| **Size impact** | All skill instructions always consume context | Minimal until skill actually used |

**Claude Code advantage**: Lazy skill loading — only skill descriptions in prompt, full instructions injected on invocation. Much more token-efficient for users with many skills.

**faangai gap**: All skill instructions always inlined, consuming context even when not used.

### Tool Descriptions

| | faangai | Claude Code |
|-|---------|-------------|
| **Mechanism** | `GenerateContentRequest.tools` (JSON schema) | `tools` API field + inline usage instructions in system prompt |
| **Generation** | `ToolRegistry::to_declarations()` (cached) | Dynamic `tool.prompt()` per-query via `nR1()` |
| **Deferred** | No concept | `<available-deferred-tools>` — MCP tools listed by name, schemas fetched on-demand |
| **Tiering** | `to_declarations_tiered(max_tier)` for sub-agents | Sub-agent types restrict tool access by allow/deny lists |

**Claude Code advantage**: Deferred tool loading is brilliant — 100+ MCP tools don't consume tokens until actually needed. Tool descriptions are dynamic (can change based on context).

**faangai similarity**: Both pass tool schemas in the API `tools` field, not inline in the prompt. Both cache tool declarations.

### Custom Instructions

| | faangai | Claude Code |
|-|---------|-------------|
| **Source** | `config.custom_instructions` string | `--append-system-prompt` flag |
| **Wrapping** | `<custom-instructions>` | Appended after all other blocks |
| **Location** | End of prompt | End of prompt |

---

## 3. Prompt Caching Comparison

### faangai: No Caching

```
Every turn:
  collect_environment() → fresh
  load_memory_for_prompt() → fresh file read
  load_agents_md() → fresh file read
  recall_for_prompt() → fresh HTTP call
  load_steering_files() → fresh file reads
  build_prompt_context() → fresh
  build_system_prompt() → join all → ONE new string
```

**Cost implication**: Full prompt re-sent every turn. With Anthropic's API, this means ~0 cache hits on the system prompt portion.

### Claude Code: 3-Tier Caching

```
                    ┌──────────────────────────────────┐
Tier 1: "global"    │ Static core prompt (identity,     │  Shared across ALL orgs
(before Z_6 marker) │ security, instructions, tools)    │  Highest cache hit rate
                    ├──────────────────────────────────┤
Tier 2: "org"       │ Dynamic sections (auto-memory,    │  Shared within org
(after Z_6 marker)  │ language, output style, MCP)      │  Good cache hit rate
                    ├──────────────────────────────────┤
Tier 3: null        │ CLAUDE.md, git status, date       │  Session-only
(system-reminder)   │ Deferred tools, skill invocations │  No cross-session cache
                    └──────────────────────────────────┘
```

**Cache control fields**:
```json
{
  "type": "ephemeral",
  "scope": "global",     // only for tier 1
  "ttl": "1h"           // for certain sources
}
```

**Cost implication**: Static prompt cached globally (massive savings at scale). Only dynamic portions re-processed.

**faangai gap**: No prompt caching support. Every turn pays full input token cost for the entire system prompt. This is the **single biggest efficiency gap** vs Claude Code.

---

## 4. Sub-Agent Prompt Comparison

### faangai: Isolated Prompt

```
Parent agent spawns sub-agent via SpawnTeammate tool
  │
  └─ Sub-agent gets ONLY its own system_prompt (from agent definition .md)
     No parent context, no FAANGAI.md, no steering, no plugins
     Tool access via ToolTier (Core/Standard/Extended)
```

### Claude Code: Reduced Context

```
Parent agent spawns sub-agent via Agent tool
  │
  ├─ Sub-agent gets its TYPE's prompt (e.g., Explore = read-only instructions)
  ├─ Context injected via Lqq() (plain key-value, no <system-reminder>)
  ├─ Fork mode: inherits parent's full conversation context + prompt cache
  ├─ Tool restrictions per agent type
  └─ Model override per agent type (e.g., Explore → Haiku for cost)
```

**Claude Code advantage**: Fork mode shares prompt cache (zero additional cost). Agent types with model overrides optimize cost/speed. Context sharing is configurable.

**faangai approach**: Simpler but more isolated. Sub-agents are truly independent — good for sandboxing but loses parent context.

---

## 5. Feature Flag Integration

### faangai: None

Prompt assembly is deterministic — same config always produces same prompt.

### Claude Code: Heavily Flag-Gated

| Flag | Controls |
|------|----------|
| `tengu_sotto_voce` | Output efficiency section inclusion |
| `tengu_bergotte_lantern` | Concise style prompt variant |
| `tengu_defer_all_bn4` | Defer ALL tools (not just MCP) |
| `tengu_tst_hint_m7r` | Search hints in deferred tools list |
| `tengu_system_prompt_global_cache` | Global cache scope |
| Various A/B flags | Prompt wording experiments |

**Implication**: Claude Code's prompt is not deterministic — it varies by user, org, and experiment cohort. This enables A/B testing of prompt strategies at scale.

---

## 6. Size Guard Comparison

| Component | faangai | Claude Code |
|-----------|---------|-------------|
| Memory files | 100KB each | 40K chars each |
| Steering/rules | 100KB/file, 20 max | Part of CLAUDE.md chain limits |
| AGENTS.md | 100KB | N/A |
| Git status | N/A (one-line summary) | 40K chars |
| MEMORY.md | N/A | 200 lines |
| @include depth | N/A | 5 levels |
| Total prompt | **No limit** | **No limit** (but caching reduces cost) |

**Shared gap**: Neither system has a hard limit on total prompt size. Both can exceed context windows with enough instructions/memory.

---

## 7. Recommendations for faangai

Based on this comparison, these are the highest-impact gaps to address:

### Priority 1: Prompt Caching (Critical)
Claude Code's 3-tier caching is its biggest advantage. faangai should:
- Split system prompt into static (cacheable) and dynamic (per-turn) portions
- Use Anthropic's `cache_control` when provider is Claude
- For other providers, at minimum avoid regenerating unchanged sections

### Priority 2: Lazy Skill Loading (High)
Stop inlining all skill instructions into every prompt. Instead:
- Include only skill descriptions (name + one-liner) in the system prompt
- Inject full skill instructions only when the skill is actually invoked
- Saves significant context for users with many skills

### Priority 3: Deferred Tool Loading (High)
When many MCP tools are registered:
- List tool names only in the prompt
- Fetch full schemas on-demand (like Claude Code's ToolSearch)
- Prevents MCP-heavy setups from consuming the entire context window

### Priority 4: Richer Git Context (Medium)
Replace one-line git summary with:
- Full `git status --short` (truncated at reasonable limit)
- Recent commits (`git log --oneline -n 5`)
- Snapshot semantics (capture once, note staleness)

### Priority 5: Conditional Memory Files (Medium)
Add CLAUDE.md-style features:
- `@include` for composable instruction files
- `paths` glob for conditional activation
- `excludes` for filtering unwanted files

### Priority 6: Feature Flags for Prompt A/B Testing (Low)
Add ability to gate prompt sections behind feature flags for experimentation.

---

## 8. Summary Diagram

```
┌─────────────────────────────────────────────────────────────────────┐
│                        PROMPT ASSEMBLY COMPARISON                    │
├──────────────────────────────┬──────────────────────────────────────┤
│          faangai              │           Claude Code                │
├──────────────────────────────┼──────────────────────────────────────┤
│                              │                                      │
│  default.md + {{PLACEHOLDERS}} │  Static core prompt (org-cached)    │
│          ↓                   │          ↓                           │
│  <memory> FAANGAI.md         │  ── DYNAMIC BOUNDARY ──              │
│          ↓                   │          ↓                           │
│  <agents-md> AGENTS.md       │  Dynamic sections (flag-gated)       │
│          ↓                   │          ↓                           │
│  <memorix-context>           │  <available-deferred-tools>          │
│          ↓                   │          ↓                           │
│  <steering> files            │  <system-reminder>                   │
│          ↓                   │    ├─ # claudeMd (7 sources)         │
│  <plugins> skills (ALL)      │    ├─ # gitStatus (full snapshot)    │
│          ↓                   │    └─ # currentDate                  │
│  <custom-instructions>       │          ↓                           │
│          ↓                   │  --append-system-prompt              │
│                              │          ↓                           │
│  parts.join("\n\n")          │  Bg() → xq() → typed array          │
│          ↓                   │          ↓                           │
│  ONE string                  │  Array of {text, cache_control}      │
│          ↓                   │          ↓                           │
│  system_instruction field    │  system field (Messages API)         │
│                              │                                      │
│  Tools: separate field       │  Tools: separate field + deferred    │
│  Caching: NONE               │  Caching: global → org → session    │
│  Rebuild: EVERY turn         │  Rebuild: lazy, cached sections      │
│  Skills: ALL always inlined  │  Skills: descriptions only, lazy     │
│  Sub-agents: isolated prompt │  Sub-agents: fork or type-specific   │
│  Flags: none                 │  Flags: ~10 controlling prompt       │
│                              │                                      │
└──────────────────────────────┴──────────────────────────────────────┘
```
