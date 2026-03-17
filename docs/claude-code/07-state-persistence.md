# 07 — State & Persistence System

> Deep reverse-engineering of Claude Code v2.1.75 (`cli.js`, ~14,814 lines minified ESM).
> Runtime directory: `~/.claude/`

---

## Table of Contents

1. [Directory Layout](#1-directory-layout)
2. [In-Memory App State (Zustand-like Store)](#2-in-memory-app-state)
3. [Settings Layers (5 tiers)](#3-settings-layers)
4. [Session Persistence](#4-session-persistence)
5. [Session Resume / Fork / Teleport](#5-session-resume--fork--teleport)
6. [File Checkpointing (Rewind)](#6-file-checkpointing-rewind)
7. [Auto-Memory System](#7-auto-memory-system)
8. [CLAUDE.md Management](#8-claudemd-management)
9. [Plans and Todos](#9-plans-and-todos)
10. [Shell Snapshots & Session Environment](#10-shell-snapshots--session-environment)
11. [Settings.json Schema](#11-settingsjson-schema)
12. [Cleanup & Housekeeping](#12-cleanup--housekeeping)

---

## 1. Directory Layout

```
~/.claude/
  CLAUDE.md                     # User-level CLAUDE.md (instructions)
  .mcp.json                     # MCP server configurations
  settings.json                 # Global user settings (permissions, preferences)
  history.jsonl                 # Global prompt history (all sessions, all projects)
  stats-cache.json              # Aggregated usage statistics cache
  backups/                      # Config file backups (auto-created on writes)
  cache/                        # General-purpose cache
  debug/                        # Debug log files (one per session, plus "latest" symlink)
  downloads/                    # Downloaded files
  file-history/                 # Per-session file checkpoints for "Rewind" feature
    {sessionId}/
      {hash}@v{n}              # Versioned file snapshots (plain text copies)
  paste-cache/                  # Cached pasted content (hashed filenames)
  plans/                        # Plan files (adjective-verb-noun.md)
  plugins/                      # Plugin marketplace clones
    marketplaces/
  projects/                     # Per-project data (keyed by mangled absolute path)
    {mangledPath}/
      settings.json             # Shared project settings (.claude/settings.json)
      settings.local.json       # Local project settings (.claude/settings.local.json)
      {sessionId}.jsonl         # Session transcript (JSONL)
      {sessionId}/              # Session subdir
        subagents/              # Sub-agent transcripts
          agent-{id}.jsonl
          agent-{id}.meta.json
      memory/                   # Auto-memory files
        MEMORY.md               # Memory index
        *.md                    # Individual memory topic files
  session-env/                  # Per-session environment hooks
    {sessionId}/
      setup-hook-{n}.sh
      sessionstart-hook-{n}.sh
  sessions/                     # Session metadata (keyed by PID)
    {pid}.json                  # {pid, sessionId, cwd, startedAt}
  shell-snapshots/              # Shell environment snapshots
    snapshot-{shell}-{timestamp}-{random}.sh
  skills/                       # Custom skill definitions
  statsig/                      # Feature flag cache
  tasks/                        # Multi-agent task coordination
    {taskListId}/
      {taskId}.json             # Individual task JSON
      .highwatermark            # Highest task ID counter
      .lock                     # Task list lock file
  telemetry/                    # Telemetry data
  todos/                        # Per-agent todo state
    {sessionId}-agent-{agentId}.json
```

---

## 2. In-Memory App State

Claude Code uses a **custom Zustand-like reactive store** (not actual Zustand). It uses `immer` for immutable updates (118 references in the bundle).

### Core functions

| Minified | Purpose |
|----------|---------|
| `getAppState()` | Read current state (183 call sites) |
| `setAppState(fn)` | Update state with immer-style updater (153 call sites) |

### State fields

Found via `getAppState().{field}` across the bundle:

| Field | Type | Description |
|-------|------|-------------|
| `toolPermissionContext` | Object | Permission rules: `alwaysAllowRules`, `command` rules, mode state |
| `tasks` | Record<string, Task> | Multi-agent task tracking (in-process teammates, status, idle callbacks) |
| `todos` | Record<string, Todo[]> | Per-agent todo lists (content, status, activeForm) |
| `mcp` | Object | MCP client connections (`mcp.clients` array) |
| `voiceState` | Object | Voice input state |
| `voiceEnabled` | boolean | Whether voice is enabled |
| `fastMode` | Object | Fast mode (low-latency) state |
| `agentDefinitions` | Object | Active agent definitions (`activeAgents` array with `agentType`, `color`) |
| `replBridgePermissionCallbacks` | Object | REPL bridge permission callbacks |
| `replBridgeSessionId` | string | REPL bridge session identifier |
| `isBriefOnly` | boolean | Whether in brief-only output mode |

### Reactive subscription

The store supports `subscribe()` for change listeners. Components (Ink/React) read state via a `getState()` / `subscribe()` / `getSnapshot` pattern compatible with React's `useSyncExternalStore`.

### Focus management sub-store

A separate smaller store manages TUI focus state:

- `activeFocusId` — Currently focused element
- `focusables[]` — Registered focusable elements with `id`, `isActive`
- `isFocusEnabled` — Global focus toggle

---

## 3. Settings Layers (5 Tiers)

Claude Code merges settings from **5 ordered sources**, later layers override earlier ones:

```
userSettings < projectSettings < localSettings < flagSettings < policySettings
```

### Layer details

| Layer | Minified reader | File location | Description |
|-------|----------------|---------------|-------------|
| `userSettings` | `h8("userSettings")` | `~/.claude/settings.json` | Global user preferences |
| `projectSettings` | `h8("projectSettings")` | `{projectRoot}/.claude/settings.json` | Shared project settings (committed to git) |
| `localSettings` | `h8("localSettings")` | `{projectRoot}/.claude/settings.local.json` | Local project settings (gitignored) |
| `flagSettings` | `h8("flagSettings")` | CLI `--settings` flag file + runtime overrides | Command-line and SDK flag overrides |
| `policySettings` | `h8("policySettings")` | MDM / managed-settings.json / registry | Enterprise managed settings (highest priority) |

### Key functions

| Function | Purpose |
|----------|---------|
| `h8(layer)` | Read a specific layer's settings |
| `F_(layer)` | Get file path for a layer |
| `ZA(layer, patch)` | Write/merge updates to a layer |
| `fA()` / `iA()` | Get effective merged settings across all layers |
| `lc()` | Get merged settings + validation errors |
| `SQ()` | Get ordered list of active settings sources |

### Policy settings sources (in priority order)

1. **Remote managed** — fetched from API (`Xf1()`)
2. **MDM plist** — macOS: `/Library/Managed Preferences/com.anthropic.claudecode.plist`
3. **Managed file** — `{dataDir}/managed-settings.json`
4. **Registry HKLM** — Windows: `HKLM\SOFTWARE\Policies\ClaudeCode\Settings`
5. **Registry HKCU** — Windows: `HKCU\SOFTWARE\Policies\ClaudeCode\Settings`

### File watching

The `eO` (settings watcher) object uses **chokidar** to watch settings files for changes:

- `stabilityThreshold`: 1000ms
- `pollInterval`: 500ms
- `deletionGrace`: ~1700ms (stability + poll + 200ms)
- MDM settings polled every 30 minutes via `setInterval`
- `markInternalWrite(layer)` suppresses self-triggered change events (5-second window)

---

## 4. Session Persistence

### Session ID

Generated once per CLI invocation via `R1()` — a UUID v4.

### Session metadata file

`~/.claude/sessions/{pid}.json`:

```json
{
  "pid": 12385,
  "sessionId": "262b64e4-bcc8-4a0b-ae73-acefe7433d59",
  "cwd": "/Volumes/T7Shield/Work2026/memorix",
  "startedAt": 1773563393120
}
```

Keyed by OS process PID. Used to detect running sessions and enable `--resume`/`--continue`.

### Session transcript (JSONL)

`~/.claude/projects/{mangledPath}/{sessionId}.jsonl`

Each line is a JSON object. Message types:

| `type` | Description |
|--------|-------------|
| `"file-history-snapshot"` | File checkpoint (tracks `trackedFileBackups`, `timestamp`) — always first entry |
| `"user"` | User message (with `content`, `uuid`, `parentUuid`, `cwd`, `version`, `gitBranch`) |
| `"assistant"` | Assistant response (with `model`, `usage`, `content` blocks, tool calls) |
| `"attachment"` | File attachment |
| `"system"` | System message |
| `"progress"` | Progress update |

### JSONL entry schema (common fields)

```typescript
{
  parentUuid: string | null;    // Tree structure (branching support)
  isSidechain: boolean;         // Whether this is a side-chain branch
  promptId: string;             // Groups messages in a single prompt
  type: "user" | "assistant";
  message: { role, content };
  uuid: string;                 // Unique message ID
  timestamp: string;            // ISO 8601
  permissionMode: string;       // "default", "plan", "acceptEdits", etc.
  userType: "external";
  cwd: string;
  sessionId: string;
  version: string;              // e.g. "2.1.75"
  gitBranch: string;
}
```

### Session metadata storage (in-transcript)

The transcript system (`PGq` class) also stores session-level metadata that gets re-appended:

- `currentSessionTag` — user-set tag
- `currentSessionTitle` — custom title
- `currentSessionAgentName` / `currentSessionAgentColor`
- `currentSessionMode` — permission mode
- `currentSessionPrNumber` / `currentSessionPrUrl` / `currentSessionPrRepository`

### Write buffering

The `PGq` class batches writes:

- `FLUSH_INTERVAL_MS` = 100ms
- `MAX_CHUNK_BYTES` = 100MB
- Entries queued per-file, drained on timer
- `appendToFile()` creates parent directories on first ENOENT

### Global history

`~/.claude/history.jsonl` stores every user prompt across all projects:

```json
{
  "display": "user prompt text",
  "pastedContents": {},
  "timestamp": 1773563393120,
  "project": "/path/to/project",
  "sessionId": "uuid"
}
```

Used for prompt history (up-arrow) across sessions.

---

## 5. Session Resume / Fork / Teleport

### `--resume` (15 occurrences)

Resumes the **most recent session** for the current project. Loads the transcript JSONL, restores messages, and continues the conversation.

### `--continue` (6 occurrences)

Alias for `--resume`. Functionally identical.

### Fork (`forkSession`, 15 occurrences)

Creates a **new session** that starts from a specific point in an existing session's message tree. The `parentUuid` / `isSidechain` fields in JSONL entries enable branching — a fork sets `isSidechain: true` on the diverging branch.

### Teleport (76 occurrences)

**Session teleporting** transfers a session context to a different environment or instance. Used heavily in the SDK/REPL bridge for moving sessions between:

- CLI instances
- WebSocket connections (SDK mode)
- Remote sessions

The teleport mechanism serializes session state and replays messages to reconstruct the conversation in the new context.

### Session restoration flow

1. Find session file: `{projectDir}/{sessionId}.jsonl`
2. Read all JSONL lines
3. Reconstruct message tree (following `parentUuid` chains)
4. Restore file-history snapshots
5. Restore tool permission state
6. Resume from the last message

Function `restoreSessionMetadata` (`TF`) restores tag, title, mode, agent info, PR links from saved metadata entries.

---

## 6. File Checkpointing (Rewind)

### Overview

The "Rewind code" feature tracks file changes made by Claude and allows rolling them back to any previous user message boundary.

### Storage

`~/.claude/file-history/{sessionId}/{hash}@v{n}`

- `{hash}` — 16-character hex hash of the file path
- `v{n}` — version number (incrementing)
- Contents are **full file snapshots** (plain text copies of the original file)

### How it works

1. **Before each tool execution** that modifies files, a `file-history-snapshot` entry is recorded in the session JSONL:

```json
{
  "type": "file-history-snapshot",
  "messageId": "uuid",
  "snapshot": {
    "messageId": "uuid",
    "trackedFileBackups": {},
    "timestamp": "ISO-8601"
  },
  "isSnapshotUpdate": false
}
```

2. The `trackedFileBackups` map records which files were backed up and their versions.

3. On **rewind**: the system finds the snapshot for the target message, then restores all tracked files to their state at that snapshot.

### Settings control

- `fileCheckpointingEnabled` — global config key (default: `true`)
- Can be disabled via `n1((s) => ({...s, fileCheckpointingEnabled: false}))`

### SDK support

The `rewind_files` control request accepts:
- `user_message_id` — target message to rewind to
- `dry_run` — preview without applying

Returns `{canRewind, error, filesChanged, insertions, deletions}`.

---

## 7. Auto-Memory System

### Architecture

Auto-memory writes persistent notes to markdown files that are injected into the system prompt on subsequent sessions.

### Key functions

| Function | Purpose |
|----------|---------|
| `c5()` | Check if auto-memory is enabled |
| `CM()` | Get memory directory path |
| `QY1()` | Get MEMORY.md path |
| `JD1()` | Build memory prompt for system message |
| `ag6(path, opts)` | Register a memory directory with metadata |
| `_14(label, path)` | Build memory prompt lines from a directory |

### Memory directory resolution

1. If `CLAUDE_CODE_REMOTE_MEMORY_DIR` is set, use it
2. If `autoMemoryDirectory` is configured in settings, use it
3. Default: `~/.claude/projects/{mangledProjectPath}/memory/`

### MEMORY.md format

An index file linking to topic files:

```markdown
# Memory Index -- faangai

## Project
- [project_a2a_agui_protocols.md](project_a2a_agui_protocols.md) -- description

## Feedback
- [feedback_assistant_ui_api.md](feedback_assistant_ui_api.md) -- description
```

Topic files are individual markdown documents with specific observations, decisions, or lessons.

### Memory types

- `auto` — Standard auto-memory (per-project)
- `team` — Team memory (shared across team, if enabled via `isTeamMemoryEnabled()`)

### Typed/combined memory

When feature flag `tengu_swinburne_dune` is enabled, the system uses `buildTypedCombinedMemoryPrompt()` which organizes memories by type. Otherwise, `buildCombinedMemoryPrompt()` produces a flat list.

### Age warnings

Memories older than 1 day get a staleness warning injected:

> "This memory is N days old. Memories are point-in-time observations, not live state -- claims about code behavior or file:line citations may be outdated."

### Controls

- `CLAUDE_CODE_DISABLE_AUTO_MEMORY` env var — disable
- `autoMemoryEnabled` in merged settings
- `memoryUsageCount` in global config — tracks how many times memory was used

---

## 8. CLAUDE.md Management

### Discovery locations

CLAUDE.md files are discovered from multiple locations, loaded in priority order:

| Type | Path | Function |
|------|------|----------|
| `User` | `~/.claude/CLAUDE.md` | `_I("User")` |
| `Project` | `{projectRoot}/CLAUDE.md` | `_I("Project")` |
| `Local` | `{projectRoot}/CLAUDE.local.md` | `_I("Local")` |
| `Managed` | `{dataDir}/CLAUDE.md` | `_I("Managed")` |
| `AutoMem` | `{memoryDir}/MEMORY.md` | `_I("AutoMem")` via `QY1()` |
| `ExperimentalUltraClaudeMd` | `~/.claude/ULTRACLAUDE.md` | Experimental override |

### Additional discovery

- **Rules directories**: `{dataDir}/rules/` (user rules) and `{dataDir}/.claude/rules/` (managed rules)
- **Parent directory traversal**: The system walks up from the project root checking for CLAUDE.md files in parent directories

### Injection into prompts

CLAUDE.md content is wrapped in `<system-reminder>` tags and injected into the system prompt, typically labelled as:

```
Contents of /path/to/CLAUDE.md (description of source):
```

### Cache invalidation

The `GO.cache.clear?.()` call invalidates the CLAUDE.md cache when settings sync applies new memory content.

---

## 9. Plans and Todos

### Plan files

Stored in `~/.claude/plans/` as markdown files with whimsical names:

```
squishy-churning-glacier.md
starry-waddling-octopus.md
zippy-conjuring-owl.md
```

Plan files contain structured markdown with architecture analysis, comparisons, and implementation strategies. They are cleaned up after `cleanupPeriodDays` (default 30 days).

### Todo system (TodoWrite tool)

The `TodoWrite` tool manages per-session task checklists.

**Schema**:
```typescript
{
  content: string;    // "Fix authentication bug"
  status: "pending" | "in_progress" | "completed";
  activeForm: string; // "Fixing authentication bug" (present tense)
}
```

**Storage**: Stored in app state `todos[agentId]` (in-memory), persisted as part of the session transcript.

**File storage**: `~/.claude/todos/{sessionId}-agent-{agentId}.json` — contains a JSON array of todos.

### Task system (multi-agent coordination)

For multi-agent scenarios (teammates), a separate task system exists:

**Storage**: `~/.claude/tasks/{taskListId}/{taskId}.json`

**Task schema**:
```typescript
{
  id: string;
  subject: string;
  description: string;
  activeForm?: string;
  owner?: string;         // Agent that claimed the task
  status: "pending" | "in_progress" | "completed";
  blocks: string[];       // Task IDs this task blocks
  blockedBy: string[];    // Task IDs blocking this task
  metadata?: Record<string, unknown>;
}
```

**Locking**: Uses `proper-lockfile` with `{retries: 10, minTimeout: 5, maxTimeout: 100}` for concurrent access.

**High watermark**: `.highwatermark` file tracks the highest task ID to prevent reuse after deletion.

---

## 10. Shell Snapshots & Session Environment

### Shell snapshots

**Location**: `~/.claude/shell-snapshots/snapshot-{shell}-{timestamp}-{random}.sh`

**Purpose**: Capture the shell environment (functions, aliases, variables) at session start so that Bash tool invocations run in a consistent environment.

**How they work**:
1. On session start, Claude Code spawns a login shell (`zsh -c -l` or `bash -c -l`)
2. Executes a script that dumps all defined functions, aliases, and variables
3. Saves the output as a `.sh` file
4. Subsequent `Bash` tool executions source this snapshot before running commands

**Content sample**:
```bash
# Snapshot file
# Unset all aliases to avoid conflicts with functions
unalias -a 2>/dev/null || true
# Functions
bashcompinit () { ... }
compdef () { ... }
# ... all shell functions, aliases, env vars
```

**Timeout**: 10 seconds (`Y34 = 1e4`)

### Session environment

**Location**: `~/.claude/session-env/{sessionId}/`

Contains hook scripts that set up the session environment:

- `setup-hook-{n}.sh` — Pre-session setup scripts
- `sessionstart-hook-{n}.sh` — Session start scripts

**Loading order**: `setup` hooks run before `sessionstart` hooks. Within each type, ordered by numeric suffix.

**Sources**:
1. `CLAUDE_ENV_FILE` environment variable
2. Hook scripts in the session-env directory

**Caching**: Session environment is cached in memory (`To` variable) and invalidated via `U57()` (invalidate session environment cache).

---

## 11. Settings.json Schema

### Global config (`~/.claude/.claude.json` written as `FD()`)

The global config is a **separate file** from `settings.json`. It stores authentication state, onboarding progress, and user identity.

**Default values** (`tb` constant):

| Key | Type | Default | Description |
|-----|------|---------|-------------|
| `numStartups` | number | 0 | Total CLI startup count |
| `installMethod` | string | undefined | "native", "local", "global", or "unknown" |
| `autoUpdates` | boolean | undefined | Whether auto-updates are enabled |
| `theme` | string | "dark" | UI theme |
| `preferredNotifChannel` | string | "auto" | Notification channel preference |
| `verbose` | boolean | false | Verbose output |
| `editorMode` | string | "normal" | Editor keybinding mode |
| `autoCompactEnabled` | boolean | true | Auto-compact long conversations |
| `showTurnDuration` | boolean | true | Show turn timing |
| `hasSeenTasksHint` | boolean | false | Tasks hint shown |
| `hasUsedStash` | boolean | false | Stash feature used |
| `queuedCommandUpHintCount` | number | 0 | Hint counter |
| `diffTool` | string | "auto" | Diff tool preference |
| `customApiKeyResponses` | object | `{approved:[], rejected:[]}` | Custom API key approvals |
| `env` | object | {} | Environment variable overrides |
| `tipsHistory` | object | {} | Which tips have been shown |
| `memoryUsageCount` | number | 0 | Times auto-memory was used |
| `promptQueueUseCount` | number | 0 | Prompt queue usage counter |
| `btwUseCount` | number | 0 | "By the way" feature counter |
| `todoFeatureEnabled` | boolean | true | Todo feature toggle |
| `showExpandedTodos` | boolean | false | Expanded todo display |
| `messageIdleNotifThresholdMs` | number | 60000 | Idle notification threshold |
| `autoConnectIde` | boolean | false | Auto-connect to IDE |
| `autoInstallIdeExtension` | boolean | true | Auto-install IDE extension |
| `fileCheckpointingEnabled` | boolean | true | File checkpointing toggle |
| `terminalProgressBarEnabled` | boolean | true | Terminal progress bar |
| `cachedStatsigGates` | object | {} | Feature flag cache |
| `cachedDynamicConfigs` | object | {} | Dynamic config cache |
| `cachedGrowthBookFeatures` | object | {} | GrowthBook feature cache |
| `respectGitignore` | boolean | true | Respect .gitignore in searches |
| `copyFullResponse` | boolean | false | Copy full response to clipboard |

### Global config keys (editable by user)

From `Pvq` array:

```
apiKeyHelper, installMethod, autoUpdates, autoUpdatesProtectedForNative,
theme, verbose, preferredNotifChannel, shiftEnterKeyBindingInstalled,
editorMode, hasUsedBackslashReturn, autoCompactEnabled, showTurnDuration,
diffTool, env, tipsHistory, todoFeatureEnabled, showExpandedTodos,
messageIdleNotifThresholdMs, autoConnectIde, autoInstallIdeExtension,
fileCheckpointingEnabled, terminalProgressBarEnabled, respectGitignore,
claudeInChromeDefaultEnabled, hasCompletedClaudeInChromeOnboarding,
lspRecommendationDisabled, lspRecommendationNeverPlugins,
lspRecommendationIgnoredCount, copyFullResponse, copyOnSelect,
permissionExplainerEnabled, prStatusFooterEnabled,
remoteControlAtStartup, remoteDialogSeen
```

### Project config keys

From `Wvq` array:

```
allowedTools, hasTrustDialogAccepted, hasCompletedProjectOnboarding
```

### Settings.json schema (settings layers)

The settings files (`settings.json`, `settings.local.json`) use a shared schema (`AX()`) validated via Zod. Key fields include:

- `permissions` — `{allow: string[], deny: string[]}` tool permission rules
- `sandbox` — `{network, ignoreViolations, excludedCommands, ...}` sandbox config
- `hooks` — Pre/Post tool use hooks, session hooks, notification hooks
- `model` — Default model override
- `smallModel` — Model for low-complexity tasks
- `apiKeyHelper` — Command to get API key
- `awsAuthRefresh` / `gcpAuthRefresh` — Auth refresh commands
- `awsCredentialExport` — AWS credential export command
- `autoMemoryEnabled` — Toggle auto-memory
- `autoMemoryDirectory` — Custom memory directory
- `cleanupPeriodDays` — Data retention period (default 30)
- `permissions.defaultMode` — Default permission mode
- `skipDangerousModePermissionPrompt` — Skip bypass permissions warning

### Config write safety

1. **Lock-based writes**: Uses `proper-lockfile` for atomic config updates
2. **Auth loss prevention**: Before writing, checks if the new config would lose OAuth state (GH #3117 fix)
3. **Backup rotation**: Keeps up to 5 backups in `~/.claude/backups/`
4. **Cache with mtime checking**: Config cached for 1000ms, invalidated if file mtime changes
5. **Atomic file writes**: Writes to `.tmp.{pid}.{timestamp}` then renames

---

## 12. Cleanup & Housekeeping

Background housekeeping runs every 10 minutes (`co8 = 600000`):

### Cleaned resources

| Resource | Location | Retention |
|----------|----------|-----------|
| Session transcripts | `projects/{id}/*.jsonl` | `cleanupPeriodDays` (30 days) |
| File history | `file-history/{sessionId}/` | 30 days (by directory mtime) |
| Session environments | `session-env/{sessionId}/` | 30 days (by directory mtime) |
| Plan files | `plans/*.md` | 30 days |
| Debug logs | `debug/*.txt` | 30 days |
| MCP logs | `mcp-logs-*/` | 30 days |
| Shell snapshots | `shell-snapshots/` | Not explicitly cleaned (accumulates) |
| Native versions | versions/ | Keeps last 2 + currently running |
| Config backups | backups/ | Keeps last 5 per file |

### Stats cache

`~/.claude/stats-cache.json` stores aggregated usage:

```json
{
  "version": 2,
  "lastComputedDate": "2026-03-14",
  "dailyActivity": [
    {"date": "...", "messageCount": N, "sessionCount": N, "toolCallCount": N}
  ],
  "dailyModelTokens": [
    {"date": "...", "tokensByModel": {"claude-opus-4-6": N, ...}}
  ],
  "modelUsage": {
    "claude-opus-4-6": {
      "inputTokens": N, "outputTokens": N, "cacheReadInputTokens": N, ...
    }
  }
}
```

---

## Summary of Key Architectural Patterns

1. **Layered settings merge**: 5 layers with array union semantics, file-watched with chokidar + MDM polling
2. **JSONL transcripts**: Append-only session logs with tree-structured messages (`parentUuid` enables branching/forking)
3. **File-level undo**: Full-file snapshots keyed by content hash, versioned, tied to message boundaries
4. **Immer-based reactive store**: In-memory app state with subscriber pattern, no actual Zustand dependency
5. **Auto-memory as markdown**: Persistent project knowledge in markdown files, injected as system prompts with staleness warnings
6. **Lock-file coordination**: `proper-lockfile` used throughout for concurrent access safety (config, tasks, version management)
7. **Cleanup by mtime**: Background job scans directories for files older than retention period, runs every 10 minutes
