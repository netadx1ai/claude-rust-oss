# JS vs Rust: Configuration, Prompt, Permissions & CLAUDE.md Gap Analysis

Comparison of the actual JS implementation (v2.1.75 bundle) against the Rust crates
`claude-prompt`, `claude-permissions`, and `claude-config`.

---

## 1. PROMPT ENGINE

### 1.1 System Prompt Assembly Pipeline

| Aspect | JS (`x0` at line 432908) | Rust (`build_system_prompt`) | Status |
|--------|--------------------------|------------------------------|--------|
| Function signature | `async x0(A, q, K, Y)` — tools, model, model-strings, mcp-servers | `build_system_prompt(params: &PromptBuildParams)` | OK — structurally equivalent |
| Async nature | Async — calls `Promise.all` for parallel section assembly | Sync — all sections are pure string builders | **GAP** — Rust won't support async section resolvers (e.g., `rg("memory", () => JD1())`) |
| Section caching | JS uses `rg()` / `p1q()` wrappers for memoizing sections across turns with `systemPromptSectionCache` map | Rust has no section-level memoization | **GAP** — no `systemPromptSectionCache` equivalent |

### 1.2 Section Inventory (14+ sections)

| # | Section | JS function | Rust function | Match? |
|---|---------|-------------|---------------|--------|
| 1 | Identity | `e4z(outputStyle)` | `identity_section()` | PARTIAL — JS takes `outputStyle` param and conditionally says "according to your Output Style" vs "with software engineering tasks"; Rust always uses the latter |
| 2 | System | `Aqz(toolSet)` | `system_section()` | PARTIAL — JS conditionally includes `AskUserTool` mention when available ("use the AskUser to ask them"); Rust hardcodes text without this |
| 3 | Coding | `qqz()` | `coding_section()` | PARTIAL — JS conditionally includes `AskUser` mention ("use the AskUser to align"); Rust omits |
| 4 | Care | `Kqz()` | `care_section()` | OK — text matches |
| 5 | Tool usage | `Yqz(toolSet, skills)` | `tool_usage_section(tool_names)` | PARTIAL — JS has embedded-search-tools gate (`i$()`) that changes Glob/Grep instructions and adds `codebase` subagent guidance; Rust does not |
| 6 | Tone | `wqz()` | `tone_section()` | PARTIAL — JS gates on `tengu_bergotte_lantern` for verbose vs concise; Rust hardcodes concise |
| 7 | Efficiency | `_qz()` | `efficiency_section()` | **GAP** — JS only emits when `tengu_sotto_voce` feature flag is true; Rust always emits |
| 8 | Memory | `rg("memory", () => JD1())` | `auto_memory_section()` | PARTIAL — JS calls `JD1()` which returns the full typed/untyped memory prompt with user+team dirs, scope guidance, memory type taxonomy; Rust returns a trivial "saved from previous sessions" wrapper |
| 9 | Model override / env info | `rg("ant_model_override", ...)` + `JWq(q,K)` | Part of `build_system_reminder` | OK — different location but content covered |
| 10 | Language | `rg("language", () => a4z(...))` | `language_section()` | OK |
| 11 | Output style | `s4z(w)` | `output_style_section()` | OK |
| 12 | MCP instructions | `t4z(Y)` | `mcp_instructions_section()` | OK |
| 13 | Scratchpad | `Hqz()` | `scratchpad_section()` | OK |
| 14 | Brief mode | `Mqz()` | `brief_mode_section()` | OK |
| 15 | Git instructions | Separate — injected via system-reminder | `git_instructions_section()` | OK — text matches closely |
| 16 | FRC (fork/resume context) | `rg("frc", () => jqz(q))` | **MISSING** | **GAP** — fork/resume context section not implemented |
| 17 | Summarize tool results | `rg("summarize_tool_results", ...)` | **MISSING** | **GAP** |
| 18 | Global cache marker | `Z_6` block | No equivalent | **GAP** — `CLAUDE_CODE_FORCE_GLOBAL_CACHE` env marker not present |

### 1.3 Cache Scope Annotations

| Aspect | JS | Rust | Status |
|--------|-----|------|--------|
| Global scope | Identity, System, Coding, Care, Tone, Efficiency marked via builder | `with_cache("global")` on same blocks | OK |
| Org scope | Not directly in prompt builder — handled at API layer | `CacheScope::Org` defined but unused in builder | OK |
| `apply_cache_breakpoints` logic | JS marks the **last** block of each scope group | Rust `apply_cache_breakpoints` marks last global and last org — matches | OK |
| API wire format | `cache_control: { type: "ephemeral" }` | Same via `CacheControl::ephemeral()` | OK |

### 1.4 Tool Description Generation (nR1 equivalent)

| Aspect | JS (`nR1`) | Rust | Status |
|--------|------------|------|--------|
| `nR1` generates full JSON Schema tool descriptions for the API | Line 433102: `A.map((w) => nR1(w, {...}))` | **MISSING** — no `nR1` equivalent | **GAP** — Rust has no tool-description JSON generation at all |

### 1.5 Deferred Tools Listing

| Aspect | JS | Rust | Status |
|--------|-----|------|--------|
| `<available-deferred-tools>` XML block | Emitted with one tool name per line | `build_deferred_tools_block()` — same format | OK |
| Partition logic | Core tools never deferred, threshold-based | `partition_tools(all, core, threshold)` | OK |
| Search hints | `format_search_hint` | Present but unused by builder | MINOR GAP |

### 1.6 System-Reminder XML Structure

| Aspect | JS | Rust | Status |
|--------|-----|------|--------|
| Wrapper | `<system-reminder>...\n</system-reminder>` | Same format | OK |
| CLAUDE.md labeling | Type-specific labels: "user's private global instructions", "project instructions, checked into the codebase", "user's private project instructions, not checked in", "shared team memory", "auto-memory" | Labels present for User, Project, Local, Managed, AutoMem, TeamMem | PARTIAL — JS has "user's private project instructions" for Local; Rust says "local override instructions" |
| Git status | Included as `# gitStatus` | `# gitStatus\n{status}` | OK |
| Current date | `# currentDate\nToday's date is YYYY-MM-DD.` | Same | OK |
| `IMPORTANT: this context may or may not be relevant` footer | Present | Present | OK |

### 1.7 Environment Info Content

| Aspect | JS (`$qz`) | Rust (`build_system_reminder`) | Status |
|--------|------------|-------------------------------|--------|
| Working directory | Yes | Via caller | OK |
| Is git repo | Yes | Via `capture_git_status` | OK |
| Platform | `process.platform` | Via caller | OK |
| Shell | `DWq()` — detects user shell | **MISSING from Rust prompt** | **GAP** |
| OS Version | `XWq()` — runs `uname -r` equivalent | Via caller | OK |
| Model display name | `jo(A)` — human-friendly model name | **MISSING** | **GAP** — Rust doesn't inject env info block at all; it's expected from the caller |
| Knowledge cutoff | `MWq(A)` — per-model cutoff date | Available via `ModelInfo::knowledge_cutoff` but not auto-injected | **GAP** |
| Additional working directories | Listed when present | **MISSING** | **GAP** |

---

## 2. PERMISSIONS

### 2.1 Permission Modes

| Mode | JS | Rust | Status |
|------|-----|------|--------|
| Default | Yes | `PermissionMode::Default` | OK |
| Plan | Yes | `PermissionMode::Plan` | OK |
| Auto | Yes | `PermissionMode::Auto` | OK |
| AcceptEdits | Yes | `PermissionMode::AcceptEdits` | OK |
| Don't-ask | Yes | `PermissionMode::DontAsk` | OK |
| Bypass | Yes (requires `CLAUDE_BYPASS_PERMISSIONS`) | `PermissionMode::BypassPermissions` | OK |

All 6 modes present. Mode resolution from settings and environment variables is correct.

### 2.2 Auto-Mode Classifier

| Aspect | JS | Rust | Status |
|--------|-----|------|--------|
| Two-stage architecture | Stage 1 (fast, ~256 tokens) + Stage 2 (thinking, ~4096 tokens) | `Stage1Result` / `Stage2Result` — same architecture | OK |
| System prompt format | Complex: includes conversation context, tool calls, tool results, user prompts as separate sections with size limits | Simple XML-tagged prompts | **GAP** — JS classifier prompts are significantly more sophisticated |
| Risk categories | data-exfiltration, destructive_fs, credential_exposure, privilege_escalation, supply_chain, arbitrary_exec | Same 6 categories plus `Other(String)` | OK |
| Safe tool allowlist | Read, Glob, Grep, ListFiles, WebSearch + mode-specific (acceptEdits tools) | Hardcoded: Read, Glob, Grep, ListFiles, WebSearch | PARTIAL — JS skips classifier for tools that would be allowed in acceptEdits mode |
| `autoMode` settings integration | `settings.autoMode.allow/deny/environment` customizes classifier prompt sections | **MISSING** — no user-configurable classifier prompt customization | **GAP** |
| Conversation context in prompt | Full message history (with truncation), tool call/result summaries, image block handling | `recent_messages: Vec<String>` — simplified | **GAP** — context compression logic missing |
| Error handling / fallback | Consecutive unavailability counter; falls back to abort or user prompt | Falls back to Deny on error | PARTIAL |
| Caching of classifier decisions | Session-level caching per tool+input | No caching | **GAP** |

### 2.3 Rule Parsing

| Aspect | JS | Rust | Status |
|--------|-----|------|--------|
| `"Bash"` bare tool | Yes | Yes | OK |
| `"Bash(git push:*)"` prefix with glob | Yes | Yes — `parse_inner_pattern` handles `prefix:*` | OK |
| `"Read(/etc/*)"` glob pattern | Yes | Yes — `RuleMatcher::glob` | OK |
| `"Read(/etc/**)"` double-star glob | Yes | Yes | OK |
| `"Bash(npm test)"` exact match | Yes | Yes — `RuleMatcher::exact` | OK |
| Case-insensitive tool name matching | Yes | Yes — `eq_ignore_ascii_case` | OK |
| Settings JSON parsing (`permissions.allow/deny`) | Yes | `parse_rules_from_settings` | OK |

### 2.4 Permission UX Flow Data

| Aspect | JS | Rust | Status |
|--------|-----|------|--------|
| `GrantedBy` enum | Config, Classifier, PromptPermanent, PromptTemporary, Hook, Mode | Same | OK |
| TUI permission prompt data | Full UX flow: allow once, always allow, deny, always deny, with tool-specific descriptions | Minimal — `PermissionDecision::Ask { explanation }` | **GAP** — no TUI-specific data structures |
| Hooks integration | `registerHookCallbacks` — permission hooks can auto-approve | `GrantedBy::Hook` defined but no hook execution logic | **GAP** |

---

## 3. SETTINGS

### 3.1 Settings Fields

JS has ~145 `.optional().describe()` settings fields (via Zod schema). Rust `Settings` struct has **29 fields** plus a `HashMap<String, serde_json::Value>` catch-all.

**Fields present in JS but MISSING from Rust struct:**

| Category | Missing Fields |
|----------|---------------|
| Appearance | `syntaxHighlightingDisabled`, `prefersReducedMotion`, `defaultView` |
| Behavior | `fastModePerSessionOptIn`, `promptSuggestionEnabled`, `alwaysThinkingEnabled`, `effortLevel`, `showThinkingSummaries` |
| Permissions | `skipDangerousModePermissionPrompt`, `skipAutoPermissionPrompt`, `disableAutoMode`, `autoMode.allow/deny/environment` |
| Memory | `autoMemoryEnabled`, `autoMemoryDirectory` |
| Plugins | `pluginConfigs`, `pluginTrustMessage`, `extraKnownMarketplaces` |
| Remote | `remote.defaultEnvironmentId`, `sshConfigs[]` |
| Voice | `voiceEnabled` |
| Agent | `agent` (named agent override) |
| Plans | `plansDirectory` |
| Updates | `autoUpdatesChannel`, `minimumVersion` |
| CLAUDE.md | `claudeMdExcludes` |
| Announcements | `companyAnnouncements` |
| Other | `terminalTitleFromRename`, hooks configuration, sandbox network config |

**Verdict:** Rust has ~20% of JS settings fields as typed struct fields. The `extra: HashMap` catch-all can hold the rest but without type safety or validation.

### 3.2 Settings Merge (5-Tier)

| Tier | JS | Rust | Status |
|------|-----|------|--------|
| 1. User | `~/.claude/settings.json` | `dirs::settings_file()` = `~/.claude/settings.json` | OK |
| 2. Project | `.claude/settings.json` (in repo) | `dirs::project_repo_settings_file(cwd)` = `{cwd}/.claude/settings.json` | OK |
| 3. Local | `.claude/settings.local.json` (git-ignored) | `dirs::local_settings_file(cwd)` = `{cwd}/.claude/settings.local.json` | OK |
| 4. Flag | CLI flags / programmatic | `apply_flags(flags)` | OK |
| 5. Policy | `managed-settings.json` / MDM | `policy.json` in claude_dir | **PARTIAL** — JS uses `managed-settings.json` as filename; Rust uses `policy.json` |

| Merge behavior | JS | Rust | Status |
|----------------|-----|------|--------|
| Shallow field-level override | Yes | `merge()` macro iterates all fields | OK |
| Deep merge for nested objects | Yes (for certain fields like `permissions`, `mcp_servers`) | No — only shallow | **GAP** |
| `allowedSettingSources` filter | Yes — can restrict which tiers are consulted | **MISSING** | **GAP** |
| Settings validation (Zod schema) | Full Zod `.passthrough()` schema with `.catch()` defaults | serde_json deserialization only | **GAP** — no validation beyond JSON parse |

### 3.3 Settings File Paths

| Path | JS | Rust | Match? |
|------|-----|------|--------|
| User settings | `~/.claude/settings.json` | `~/.claude/settings.json` | OK |
| Project settings (repo) | `.claude/settings.json` | `.claude/settings.json` | OK |
| Local settings | `.claude/settings.local.json` | `.claude/settings.local.json` | OK |
| Policy/managed | `managed-settings.json` (in claude_dir or MDM-delivered) | `policy.json` | **MISMATCH** |
| Flag settings | In-memory only | In-memory only | OK |

---

## 4. CLAUDE.md

### 4.1 Discovery Chain

JS discovers CLAUDE.md files from **7 sources**:

| # | Source | JS | Rust | Status |
|---|--------|-----|------|--------|
| 1 | User global | `~/.claude/CLAUDE.md` | `claude_dir().join("CLAUDE.md")` | OK |
| 2 | Project root | `{cwd}/CLAUDE.md` | Walk-up loop finds `dir.join("CLAUDE.md")` | OK |
| 3 | Project `.claude/` | `{cwd}/.claude/CLAUDE.md` | Walk-up loop finds `.claude/CLAUDE.md` | OK |
| 4 | Local override | `{cwd}/CLAUDE.local.md` | **MISSING** — Rust checks `.claude/CLAUDE.local.md` instead | **GAP** — JS checks `CLAUDE.local.md` at project root; Rust only checks inside `.claude/` |
| 5 | `.claude/rules/*.md` | Loads all `.md` files from `.claude/rules/` with conditional frontmatter path matching | **MISSING** | **CRITICAL GAP** |
| 6 | Auto-memory (MEMORY.md) | Project and user MEMORY.md | Walk-up + user MEMORY.md | OK |
| 7 | Team memory | Shared team memory directory (synced) | `ClaudeMdType::TeamMem` defined but no discovery logic | **GAP** |

### 4.2 @include Directive

| Aspect | JS | Rust | Status |
|--------|-----|------|--------|
| Max depth | 5 | `MAX_INCLUDE_DEPTH = 5` | OK |
| Syntax | `@include path/to/file.md` | Same | OK |
| External include security | Requires user approval via TUI prompt; tracks `hasClaudeMdExternalIncludesApproved` | No security check | **GAP** |
| Include from absolute paths | Supported with security warning | Supported (no security check) | PARTIAL |

### 4.3 `.claude/rules/*.md` Support

| Aspect | JS | Rust | Status |
|--------|-----|------|--------|
| Directory scanning | Loads all `.md` files from `.claude/rules/` | **NOT IMPLEMENTED** | **CRITICAL GAP** |
| Conditional rules via frontmatter `paths:` globs | Filters rules to matching file paths using `picomatch` | **NOT IMPLEMENTED** | **CRITICAL GAP** |
| Per-skill rules from `.claude/skills/` | Yes | No | **GAP** |

### 4.4 Frontmatter Parsing

| Aspect | JS | Rust | Status |
|--------|-----|------|--------|
| Frontmatter stripping | Between `---` delimiters | `strip_frontmatter()` | OK |
| `paths:` glob array | Parsed for conditional application | `parse_frontmatter()` — parses `- pattern` lines | OK |
| `disabled: true` | Disables the file entirely | **MISSING** | **GAP** |
| `globs:` key | Used in conditional rules | **MISSING** | **GAP** |
| Character limit | 40,000 chars | `MAX_CHARS_PER_FILE = 40_000` | OK |
| MEMORY.md line limit | 200 lines (configurable) | `MAX_MEMORY_LINES = 200` | OK |
| HTML comment stripping | Yes | `strip_html_comments()` | OK |

### 4.5 `claudeMdExcludes` Setting

| Aspect | JS | Rust | Status |
|--------|-----|------|--------|
| Exclude patterns via `picomatch` | `claudeMdExcludes` setting in all tiers; excludes matched CLAUDE.md files from loading | **NOT IMPLEMENTED** | **GAP** |

---

## 5. AUTH

### 5.1 OAuth / Keychain Flow

| Aspect | JS | Rust | Status |
|--------|-----|------|--------|
| API key from env | `ANTHROPIC_API_KEY`, `CC_API_KEY` | `CC_API_KEY` only | **GAP** — missing `ANTHROPIC_API_KEY` fallback |
| Session token env var | `CLAUDE_CODE_SESSION_ACCESS_TOKEN` | `CC_SESSION_TOKEN` | **MISMATCH** — different env var name |
| macOS Keychain read | `security find-generic-password -s claude-code -w` | Same command | OK |
| macOS Keychain write | `security add-generic-password -s claude-code -a oauth-token -w TOKEN` | Same approach | OK |
| Keychain service name | `claude-code` | `claude-code` | OK |
| DPoP key support | Yes — full DPoP JWT generation | **MISSING** | **CRITICAL GAP** |
| OAuth PKCE flow | Full browser-based OAuth with PKCE, device code flow | **MISSING** — only reads existing tokens | **CRITICAL GAP** |
| Token refresh | Full `refresh_token` grant with `grant_type: "refresh_token"` | **MISSING** — no refresh logic | **CRITICAL GAP** |
| Token expiry detection | Checks `expires_at` with grace period | `is_expired(grace_seconds)` — present | OK |
| Multiple OAuth providers | Anthropic Console, first-party, third-party | Single `claude-code` keychain entry | **GAP** |
| API key from file descriptor | `--api-key-fd` flag reads key from FD | **MISSING** | **GAP** |

---

## 6. SESSION

| Aspect | JS | Rust | Status |
|--------|-----|------|--------|
| JSONL message log | `messages.jsonl` | `messages.jsonl` | OK |
| Metadata file | `metadata.json` | `metadata.json` | OK |
| Session forking | Yes — copies messages up to fork point | `fork(new_dir, fork_at_uuid, cwd)` | OK |
| Thread resolution via `parent_uuid` | Yes | `resolve_thread()` | OK |
| Teleportation (session migration) | Yes — `teleportedSessionInfo` | **MISSING** | **GAP** |
| Session cron tasks | Yes — `sessionCronTasks` | **MISSING** | **GAP** |
| Budget continuation | Yes — `budgetContinuationCount` | **MISSING** | **GAP** |

---

## Summary of Critical Gaps

### Must-Fix (functionality will be incorrect without these):

1. **`.claude/rules/*.md` scanning** — Not implemented. This is a widely-used feature for per-directory and conditional rule loading.
2. **OAuth PKCE + token refresh** — Auth only reads existing tokens; cannot authenticate from scratch or refresh expired tokens.
3. **DPoP key support** — Required for console OAuth authentication.
4. **`ANTHROPIC_API_KEY` env var fallback** — Many users rely on this.
5. **`CLAUDE_CODE_SESSION_ACCESS_TOKEN`** env var name mismatch — Rust uses `CC_SESSION_TOKEN` instead.
6. **Policy settings filename** — JS uses `managed-settings.json`; Rust uses `policy.json`.
7. **Memory prompt** — Rust auto_memory_section is trivial; JS has a sophisticated typed/untyped memory system with scope guidance, type taxonomy (user/feedback/project/reference), and team memory integration.

### Important Gaps (affects feature parity):

8. **Settings field coverage** — Only ~29 of ~145 fields are typed in Rust.
9. **Classifier prompt sophistication** — JS includes full conversation context with truncation; Rust uses simplified XML prompts.
10. **`autoMode.allow/deny/environment`** settings for classifier customization.
11. **Feature flag gating** (e.g., `tengu_sotto_voce`, `tengu_bergotte_lantern`) — Rust hardcodes behavior.
12. **Tool description generation** (`nR1`) — No Rust equivalent for building API tool schemas.
13. **`AskUser` tool** conditionals in System/Coding sections.
14. **`claudeMdExcludes`** setting for excluding specific CLAUDE.md files.
15. **Deep merge** for nested settings objects (permissions, mcp_servers).
16. **Shell detection** in env info block.
17. **External include security** — No approval UX for @include from outside project.
18. **`CLAUDE.local.md`** — JS checks at project root; Rust only checks inside `.claude/`.

### Minor / Cosmetic:

19. System-reminder label for Local type differs ("user's private project instructions" vs "local override instructions").
20. Identity section doesn't adapt for output style.
21. FRC (fork/resume context) and summarize_tool_results sections missing.
22. Section-level memoization (`systemPromptSectionCache`) not implemented.
23. Session teleportation, cron tasks, budget continuation features missing.
