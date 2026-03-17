# Claude Code v2.1.75 — Complete TUI System Reference

> Definitive reverse-engineering of the React/Ink terminal UI from `cli.js` (module 20-tui.js, ~72K lines)
> For mapping to the Rust ratatui implementation in `crates/claude-tui/`

---

## 1. Architecture Overview

### React/Ink Runtime

The TUI is built on a **custom fork of Ink** (React renderer for CLI terminals). The core Ink instance is `Tu6` (line 161358 in cli.beautified.js):

```
React 18 (reconciler) ─► Ink DOM ─► Layout Engine (yoga-like flexbox) ─► ANSI Frame Buffer ─► stdout
```

**Key architectural properties:**

| Property | Detail |
|----------|--------|
| Renderer | `Tu6` — custom Ink instance with double-buffering |
| Reconciler | `react-reconciler` based, creates `ink-root` DOM node via `ow1()` |
| Frame scheduling | Throttled via `ev7()` (lodash-style throttle) with `NK6` ms period |
| Alt-screen | Supported via `\x1B[?1049h` / `\x1B[?1049l` escape sequences |
| Terminal size | Detected from `stdout.columns` (default 80) and `stdout.rows` (default 24) |
| Resize handling | Listens to stdout resize events, triggers re-render |
| SIGCONT | Handles terminal resume after Ctrl+Z (SIGTSTP) |

### Rendering Pipeline

```
1. React state change (setState / useAppState)
     │
     ▼
2. React reconciliation (virtual DOM diff)
     │
     ▼
3. Ink layout engine (flexbox: m=Box, T=Text)
     │  ├─ Computes positions for all nodes
     │  └─ Resolves styles (color, bold, dim, etc.)
     │
     ▼
4. Frame buffer generation
     │  ├─ frontFrame: new computed frame
     │  └─ backFrame: previous frame
     │
     ▼
5. Diff-based terminal write
     │  Only changed cells are written to stdout
     │
     ▼
6. stdout.write(ANSI escape sequences)
```

### Terminal Title Updates

The `cO1()` function (line 163952) updates the terminal title using OSC escape sequences:

```js
function cO1(title) {
    // On Windows: process.title = title
    // On Unix: writes OSC SET_TITLE_AND_ICON escape sequence
    // Called by spinner component with format: "⠂ <status_text>"
}
```

---

## 2. Component Catalog

### Primitive Components (Ink built-ins)

| Mangled Name | Real Name | Props | Description |
|-------------|-----------|-------|-------------|
| `m` | Box | `flexDirection`, `flexGrow`, `flexShrink`, `padding*`, `margin*`, `borderStyle`, `borderColor`, `width`, `height`, `minWidth`, `minHeight`, `alignItems`, `justifyContent`, `gap`, `overflow` | Flexbox layout container |
| `T` | Text | `color`, `backgroundColor`, `bold`, `italic`, `dimColor`, `underline`, `strikethrough`, `inverse`, `wrap` | Styled text output |
| `EK` | TextInput | `value`, `onChange`, `onSubmit`, `placeholder`, `focus`, `showCursor` | Single/multi-line text entry |
| `P8` | Select | `items`, `onSelect`, `indicatorComponent`, `itemComponent`, `limit` | Arrow-key option picker |

### Application Components

| Mangled Name | Component | Props | State | Behavior |
|-------------|-----------|-------|-------|----------|
| `es8` | REPL | `commands`, `debug`, `initialTools`, `initialMessages`, `mcpClients`, `dynamicMcpConfig`, `systemPrompt`, `remoteSessionConfig` | ~30+ state selectors via `M1()` | Main orchestrator; wires all hooks, manages tool resolution, MCP lifecycle |
| `Yj` | AppStateProvider | `children`, `initialState`, `onChangeAppState` | External store (Zustand-like) | Central state container; detects nesting; provides `tQ6.Provider` |
| `xO1` | ThemeProvider | `children`, `initialState`, `onThemeSave` | `themeSetting`, `previewTheme` | Theme context; supports live preview before save |
| `vBq` | Spinner | `isAnimating`, `title`, `disabled` | `frameIndex` (useState) | Animated braille spinner; updates terminal title |
| `h5` | ColorBox | `borderColor`, `children`, ...Box props | — | Box with colored border |
| `S8` | Dialog | `title`, `children`, `borderColor` | — | Modal dialog with border and title |
| `b8` | ShortcutBar | `shortcuts[]` | — | Row of keyboard shortcut hints |
| `e1` | ShortcutHint | `keys`, `label`, `dimColor` | — | Individual shortcut key+label |
| `$8` | ActionShortcut | `action`, `context`, `label` | — | Shortcut bound to a keybinding action |
| `jV` | DiffView | `hunks`, `stats`, `filePath` | — | Unified diff rendering with line numbers |
| `L7` | Hyperlink | `url`, `children` | — | Clickable URL (OSC 8 where supported) |

### Overlay Components (details in Section 9)

| Component | Trigger | Keybinding Context |
|-----------|---------|-------------------|
| PermissionDialog | Tool requests permission | Confirmation |
| SettingsPanel | `/config` command | Settings |
| ModelPicker | `Meta+P` | ModelPicker |
| ThemePicker | Via settings | ThemePicker |
| HistorySearch | `Ctrl+R` | HistorySearch |
| TodoList | `Ctrl+T` | Task |
| TranscriptView | `Ctrl+O` | Transcript |
| DiffDialog | File change review | DiffDialog |
| MessageSelector | Undo/rewind | MessageSelector |
| PluginDialog | Plugin management | Plugin |
| HelpPanel | `?` or `/help` | Help |
| AttachmentBar | File attachment | Attachments |
| ElicitationDialog | MCP elicitation | Confirmation |

---

## 3. State Management

### Store Architecture

The store is a **Zustand-like external store** created by `oD1()` (line 222106):

```js
function oD1(initialState, onChange) {
    let state = initialState;
    let listeners = new Set();
    return {
        getState: () => state,
        setState: (updater) => {
            let oldState = state;
            let newState = updater(oldState);
            if (Object.is(newState, oldState)) return;
            state = newState;
            onChange?.({ newState, oldState });
            for (let listener of listeners) listener();
        },
        subscribe: (listener) => {
            listeners.add(listener);
            return () => listeners.delete(listener);
        }
    };
}
```

### Hooks

| Hook | Mangled | Purpose |
|------|---------|---------|
| `useAppState(selector)` | `M1` | Selector-based state subscription via `useSyncExternalStore` |
| `useSetAppState()` | `gA` | Returns `store.setState` for mutations |
| `useTheme()` | `z7` | Returns `[currentTheme, setThemeSetting]` |
| `useThemeSetting()` | `$X6` | Returns raw theme setting string |
| `usePreviewTheme()` | `uO1` | Returns `{setPreviewTheme, savePreview, cancelPreview}` |
| `useKeybindingAction()` | `H8` | Registers an action handler for a keybinding context |
| `useActionMap()` | `A7` | Registers a map of action names to handlers |
| `useInput()` | `$A` | Low-level key input handler (Ink built-in) |
| `useMailbox()` | `$84` | Pub/sub message bus between components |

### AppState Fields (line 377276)

The initial state returned by `c66()`:

```
AppState {
    // Model & AI
    mainLoopModel: null,              // Current model ID
    mainLoopModelForSession: null,    // Model locked for session
    effortValue: undefined,           // Thinking effort level
    thinkingEnabled: <from config>,   // Extended thinking on/off
    verbose: false,                   // Verbose output mode

    // Permissions
    toolPermissionContext: {
        ...uM(),                      // alwaysAllowRules, commandRules
        mode: "default"|"plan"|"auto" // Permission mode
    },

    // UI State
    settings: iA(),                   // Full settings object
    expandedView: "none",             // Current overlay view
    isBriefOnly: false,               // Brief output mode
    showTeammateMessagePreview: false, // Teammate preview panel
    selectedIPAgentIndex: -1,         // In-process agent selection
    viewSelectionMode: "none",        // Selection mode state
    activeOverlays: new Set(),        // Stack of active overlays

    // Session
    statusLineText: undefined,        // Custom status line text
    remoteSessionUrl: undefined,      // Remote session URL
    kairosEnabled: false,             // Kairos feature flag
    initialMessage: null,             // Pre-loaded message
    authVersion: 0,                   // Auth state version

    // REPL Bridge (IDE integration)
    replBridgeEnabled: false,
    replBridgeExplicit: false,
    replBridgeConnected: false,
    replBridgeReconnecting: false,
    replBridgeConnectUrl: undefined,
    replBridgeSessionUrl: undefined,
    replBridgeEnvironmentId: undefined,
    replBridgeSessionId: undefined,
    replBridgeError: undefined,
    replBridgeInitialName: undefined,
    replBridgeSessionActive: false,
    showRemoteCallout: false,

    // Tasks & Agents
    tasks: {},                        // Task tracking
    agentNameRegistry: new Map(),     // Sub-agent name registry
    agent: undefined,                 // Current agent definition
    agentDefinitions: {
        activeAgents: [],
        allAgents: []
    },

    // File Tracking
    fileHistory: {
        snapshots: [],
        trackedFiles: new Set(),
        snapshotSequence: 0
    },

    // MCP
    mcp: {
        clients: [],                  // Connected MCP clients
        tools: [],                    // MCP-provided tools
        commands: [],                 // MCP-provided commands
        resources: {},                // MCP resources by server
        pluginReconnectKey: 0         // Triggers plugin reconnect
    },

    // Plugins
    plugins: {
        enabled: [],
        disabled: [],
        commands: [],
        errors: [],
        installationStatus: { marketplaces: [], plugins: [] },
        needsRefresh: false
    },

    // Todos
    todos: {},                        // Per-file/task todo lists

    // Notifications
    notifications: { current: null, queue: [] },

    // Elicitation (MCP interactive prompts)
    elicitation: { queue: [] },

    // Prompt Suggestions
    promptSuggestionEnabled: <from config>,
    promptSuggestion: {
        text: null,
        promptId: null,
        shownAt: 0,
        acceptedAt: 0,
        generationRequestId: null
    },

    // Speculation (predictive execution)
    speculation: { status: "idle" },
    speculationSessionTimeSavedMs: 0,

    // Skill Improvement
    skillImprovement: { suggestion: null },

    // PR Status
    prStatus: {
        number: null, url: null,
        reviewState: null, lastUpdated: 0
    },

    // Attribution
    attribution: v06(),

    // Worker/Sandbox
    workerSandboxPermissions: { queue: [], selectedIndex: 0 },
    pendingWorkerRequest: null,
    pendingSandboxRequest: null,

    // Feedback
    feedbackSurvey: {
        timeLastShown: null,
        submitCountAtLastAppearance: null
    },

    // Session Hooks
    sessionHooks: new Map(),

    // Inbox (for teammate messages)
    inbox: { messages: [] }
}
```

---

## 4. Theme System

### 7 Theme Variants

| Theme Name | Mangled Var | Color Format | Background |
|------------|-------------|--------------|------------|
| `dark` (default) | `Kd5` | `rgb(R,G,B)` | Dark terminal |
| `light` | `tU5` | `rgb(R,G,B)` | Light terminal |
| `light-daltonized` | `qd5` | `rgb(R,G,B)` | Light, colorblind-safe |
| `dark-daltonized` | `Yd5` | `rgb(R,G,B)` | Dark, colorblind-safe |
| `light-ansi` | `eU5` | `ansi:<name>` | Light, 16-color only |
| `dark-ansi` | `Ad5` | `ansi:<name>` | Dark, 16-color only |
| `auto` | — | Detects from `COLORFGBG` env | Auto-detect |

Theme resolution function `UW()` (line 161917) maps name to palette.

### Color Token Format

Colors use three formats:
- **RGB**: `"rgb(R,G,B)"` — 24-bit true color (requires truecolor terminal)
- **ANSI**: `"ansi:<name>"` — 16-color ANSI (e.g., `ansi:red`, `ansi:blueBright`)
- **ANSI256**: `"ansi256(N)"` — 256-color palette (rarely used)

The `mO1()` function (line 161934) parses RGB strings and converts them to ANSI escape sequences via chalk. Falls back to magenta (`\x1B[35m`) on parse failure.

Apple Terminal gets special treatment: a separate chalk instance (`zd5`) with `level: 2` (256-color max) because Apple Terminal doesn't support truecolor.

### Complete Color Palettes

#### Dark Theme (`Kd5`) — Default

| Token | RGB Value | Purpose |
|-------|-----------|---------|
| `claude` | `rgb(215,119,87)` | Claude brand color (warm terracotta) |
| `claudeShimmer` | `rgb(235,159,127)` | Lighter variant for loading animation |
| `claudeBlue_FOR_SYSTEM_SPINNER` | `rgb(147,165,255)` | System spinner blue |
| `claudeBlueShimmer_FOR_SYSTEM_SPINNER` | `rgb(177,195,255)` | System spinner shimmer |
| `autoAccept` | `rgb(175,135,255)` | Auto-accept mode accent (purple) |
| `bashBorder` | `rgb(253,93,177)` | Bash tool border (hot pink) |
| `permission` | `rgb(177,185,249)` | Permission prompt accent (periwinkle) |
| `permissionShimmer` | `rgb(207,215,255)` | Permission shimmer |
| `planMode` | `rgb(72,150,140)` | Plan mode accent (teal) |
| `ide` | `rgb(71,130,200)` | IDE integration color |
| `promptBorder` | `rgb(136,136,136)` | Input prompt border |
| `promptBorderShimmer` | `rgb(166,166,166)` | Prompt border shimmer |
| `text` | `rgb(255,255,255)` | Primary text (white) |
| `inverseText` | `rgb(0,0,0)` | Text on colored backgrounds (black) |
| `inactive` | `rgb(153,153,153)` | Dimmed/disabled text |
| `inactiveShimmer` | `rgb(193,193,193)` | Inactive shimmer |
| `subtle` | `rgb(80,80,80)` | Very dim decorative text |
| `suggestion` | `rgb(177,185,249)` | Suggestion text color |
| `remember` | `rgb(177,185,249)` | Memory/remember feature color |
| `background` | `rgb(0,204,204)` | Accent background (cyan) |
| `success` | `rgb(78,186,101)` | Success messages (green) |
| `error` | `rgb(255,107,128)` | Error messages (salmon red) |
| `warning` | `rgb(255,193,7)` | Warning messages (gold) |
| `merged` | `rgb(175,135,255)` | Merged status (purple) |
| `warningShimmer` | `rgb(255,223,57)` | Warning shimmer |
| `diffAdded` | `rgb(34,92,43)` | Diff added line background (dark green) |
| `diffRemoved` | `rgb(122,41,54)` | Diff removed line background (dark red) |
| `diffAddedDimmed` | `rgb(71,88,74)` | Diff added context (muted green) |
| `diffRemovedDimmed` | `rgb(105,72,77)` | Diff removed context (muted red) |
| `diffAddedWord` | `rgb(56,166,96)` | Diff added word highlight (bright green) |
| `diffRemovedWord` | `rgb(179,89,107)` | Diff removed word highlight (bright red) |
| `fastMode` | `rgb(255,120,20)` | Fast mode indicator (orange) |
| `fastModeShimmer` | `rgb(255,165,70)` | Fast mode shimmer |
| `selectionBackground` | `rgb(38,58,94)` | Text selection background (navy) |
| `briefLabelYou` | `rgb(122,180,232)` | Brief mode "You" label (blue) |
| `briefLabelClaude` | `rgb(215,119,87)` | Brief mode "Claude" label |
| `professionalBlue` | `rgb(106,155,204)` | Professional features |
| `chromeYellow` | `rgb(251,188,4)` | Chrome integration |
| `clawd_body` | `rgb(215,119,87)` | ASCII art body color |
| `clawd_background` | `rgb(0,0,0)` | ASCII art background |
| `userMessageBackground` | `rgb(55,55,55)` | User message bg |
| `bashMessageBackgroundColor` | `rgb(65,60,65)` | Bash tool message bg |
| `memoryBackgroundColor` | `rgb(55,65,70)` | Memory feature bg |
| `rate_limit_fill` | `rgb(177,185,249)` | Rate limit bar fill |
| `rate_limit_empty` | `rgb(80,83,112)` | Rate limit bar empty |
| **Sub-agent colors** | | |
| `red_FOR_SUBAGENTS_ONLY` | `rgb(220,38,38)` | Sub-agent red |
| `blue_FOR_SUBAGENTS_ONLY` | `rgb(37,99,235)` | Sub-agent blue |
| `green_FOR_SUBAGENTS_ONLY` | `rgb(22,163,74)` | Sub-agent green |
| `yellow_FOR_SUBAGENTS_ONLY` | `rgb(202,138,4)` | Sub-agent yellow |
| `purple_FOR_SUBAGENTS_ONLY` | `rgb(147,51,234)` | Sub-agent purple |
| `orange_FOR_SUBAGENTS_ONLY` | `rgb(234,88,12)` | Sub-agent orange |
| `pink_FOR_SUBAGENTS_ONLY` | `rgb(219,39,119)` | Sub-agent pink |
| `cyan_FOR_SUBAGENTS_ONLY` | `rgb(8,145,178)` | Sub-agent cyan |
| **Rainbow shimmer** | | (loading animation) |
| `rainbow_red` | `rgb(235,95,87)` | |
| `rainbow_orange` | `rgb(245,139,87)` | |
| `rainbow_yellow` | `rgb(250,195,95)` | |
| `rainbow_green` | `rgb(145,200,130)` | |
| `rainbow_blue` | `rgb(130,170,220)` | |
| `rainbow_indigo` | `rgb(155,130,200)` | |
| `rainbow_violet` | `rgb(200,130,180)` | |
| `rainbow_red_shimmer` | `rgb(250,155,147)` | |
| `rainbow_orange_shimmer` | `rgb(255,185,137)` | |
| `rainbow_yellow_shimmer` | `rgb(255,225,155)` | |
| `rainbow_green_shimmer` | `rgb(185,230,180)` | |
| `rainbow_blue_shimmer` | `rgb(180,205,240)` | |
| `rainbow_indigo_shimmer` | `rgb(195,180,230)` | |
| `rainbow_violet_shimmer` | `rgb(230,180,210)` | |

#### Light Theme (`tU5`)

| Token | RGB Value | Difference from Dark |
|-------|-----------|---------------------|
| `claude` | `rgb(215,119,87)` | Same |
| `claudeShimmer` | `rgb(245,149,117)` | Brighter |
| `claudeBlue_FOR_SYSTEM_SPINNER` | `rgb(87,105,247)` | Deeper blue |
| `autoAccept` | `rgb(135,0,255)` | Deeper purple |
| `bashBorder` | `rgb(255,0,135)` | Brighter pink |
| `permission` | `rgb(87,105,247)` | Deeper blue |
| `text` | `rgb(0,0,0)` | **Black** (inverted) |
| `inverseText` | `rgb(255,255,255)` | **White** (inverted) |
| `inactive` | `rgb(102,102,102)` | Darker gray |
| `subtle` | `rgb(175,175,175)` | Lighter gray |
| `success` | `rgb(44,122,57)` | Deeper green |
| `error` | `rgb(171,43,63)` | Deeper red |
| `warning` | `rgb(150,108,30)` | Deeper gold |
| `diffAdded` | `rgb(105,219,124)` | **Bright green bg** |
| `diffRemoved` | `rgb(255,168,180)` | **Bright pink bg** |
| `diffAddedDimmed` | `rgb(199,225,203)` | Pale green |
| `diffRemovedDimmed` | `rgb(253,210,216)` | Pale pink |
| `diffAddedWord` | `rgb(47,157,68)` | Medium green |
| `diffRemovedWord` | `rgb(209,69,75)` | Medium red |
| `selectionBackground` | `rgb(181,211,255)` | Light blue |
| `userMessageBackground` | `rgb(240,240,240)` | Very light gray |
| `bashMessageBackgroundColor` | `rgb(250,245,250)` | Near-white lavender |
| `memoryBackgroundColor` | `rgb(230,245,250)` | Near-white blue |
| `rate_limit_fill` | `rgb(87,105,247)` | Deep blue |
| `rate_limit_empty` | `rgb(39,47,111)` | Dark navy |

#### Light Daltonized Theme (`qd5`) — Colorblind-Safe

Key differences from standard light:

| Token | RGB Value | Strategy |
|-------|-----------|----------|
| `claude` | `rgb(255,153,51)` | Orange instead of terracotta |
| `bashBorder` | `rgb(0,102,204)` | Blue instead of pink |
| `permission` | `rgb(51,102,255)` | Stronger blue |
| `success` | `rgb(0,102,153)` | **Blue-teal** instead of green |
| `error` | `rgb(204,0,0)` | Pure red (more distinguishable) |
| `warning` | `rgb(255,153,0)` | Orange |
| `diffAdded` | `rgb(153,204,255)` | **Blue** instead of green |
| `diffRemoved` | `rgb(255,204,204)` | Light red |
| `diffAddedWord` | `rgb(51,102,204)` | Blue |
| `diffRemovedWord` | `rgb(153,51,51)` | Dark red |
| `briefLabelClaude` | `rgb(255,153,51)` | Orange |

#### Dark Daltonized Theme (`Yd5`) — Colorblind-Safe

Key differences from standard dark:

| Token | RGB Value | Strategy |
|-------|-----------|----------|
| `claude` | `rgb(255,153,51)` | Orange instead of terracotta |
| `bashBorder` | `rgb(51,153,255)` | Blue instead of pink |
| `permission` | `rgb(153,204,255)` | Light blue |
| `success` | `rgb(51,153,255)` | **Blue** instead of green |
| `error` | `rgb(255,102,102)` | Bright red |
| `warning` | `rgb(255,204,0)` | Bright yellow |
| `diffAdded` | `rgb(0,68,102)` | **Dark blue** instead of green |
| `diffRemoved` | `rgb(102,0,0)` | Dark red |
| `diffAddedWord` | `rgb(0,119,179)` | Blue |
| `diffRemovedWord` | `rgb(179,0,0)` | Red |

#### Light ANSI Theme (`eU5`) — 16-color

| Token | ANSI Name | Purpose |
|-------|-----------|---------|
| `claude` | `ansi:redBright` | Claude brand |
| `claudeShimmer` | `ansi:yellowBright` | Shimmer |
| `bashBorder` | `ansi:magenta` | Bash border |
| `permission` | `ansi:blue` | Permission |
| `text` | `ansi:black` | Text |
| `inverseText` | `ansi:white` | Inverse text |
| `inactive` | `ansi:blackBright` | Inactive |
| `success` | `ansi:green` | Success |
| `error` | `ansi:red` | Error |
| `warning` | `ansi:yellow` | Warning |
| `diffAdded` | `ansi:green` | Added |
| `diffRemoved` | `ansi:red` | Removed |
| `diffAddedWord` | `ansi:greenBright` | Added word |
| `diffRemovedWord` | `ansi:redBright` | Removed word |
| `fastMode` | `ansi:red` | Fast mode |
| `selectionBackground` | `ansi:blueBright` | Selection |

#### Dark ANSI Theme (`Ad5`) — 16-color

| Token | ANSI Name | Purpose |
|-------|-----------|---------|
| `claude` | `ansi:redBright` | Claude brand |
| `claudeShimmer` | `ansi:yellowBright` | Shimmer |
| `bashBorder` | `ansi:magentaBright` | Bash border |
| `permission` | `ansi:blueBright` | Permission |
| `text` | `ansi:whiteBright` | Text |
| `inverseText` | `ansi:black` | Inverse text |
| `inactive` | `ansi:white` | Inactive |
| `success` | `ansi:greenBright` | Success |
| `error` | `ansi:redBright` | Error |
| `warning` | `ansi:yellowBright` | Warning |
| `diffAdded` | `ansi:green` | Added |
| `diffRemoved` | `ansi:red` | Removed |
| `diffAddedWord` | `ansi:greenBright` | Added word |
| `diffRemovedWord` | `ansi:redBright` | Removed word |
| `fastMode` | `ansi:redBright` | Fast mode |
| `selectionBackground` | `ansi:blue` | Selection |

### Theme Color Accessor

`HX6(colorName, palette)` (line 162363) resolves a color token:
- If `colorName` starts with `rgb(`, `#`, `ansi256(`, or `ansi:` — return as-is (literal color)
- Otherwise — look up `palette[colorName]` (semantic token)

Components use color tokens as string props: `<Text color="diffAddedWord">` which get resolved by the Ink renderer through the theme context.

---

## 5. Keybinding System

### Architecture

```
KeyEvent (from terminal)
    │
    ▼
useInput($A) — raw key handler
    │
    ▼
H8(action, handler, {context, isActive})
    │  Registers handler for action in context
    │
    ▼
A7(actionMap, {context, isActive})
    │  Registers multiple actions at once
    │
    ▼
t06 — default binding table
    │  Maps key combos to action names per context
    │
    ▼
Action dispatch → handler function
```

### 18 Keybinding Contexts (line 467164)

| Context | Description | When Active |
|---------|-------------|-------------|
| `Global` | Always active | Throughout entire application |
| `Chat` | Main input mode | When typing in the input area |
| `Autocomplete` | Tab completion visible | When autocomplete menu is showing |
| `Confirmation` | Permission/confirmation prompt | When a yes/no dialog is displayed |
| `Help` | Help panel open | When viewing help |
| `Transcript` | Viewing transcript | `Ctrl+O` transcript view |
| `HistorySearch` | Searching history | `Ctrl+R` search mode |
| `Task` | Agent task running | When a task/agent is in foreground |
| `ThemePicker` | Theme selection open | When picking a theme |
| `Settings` | Settings panel open | `/config` menu |
| `Tabs` | Tab navigation active | Multi-tab interface |
| `Attachments` | Attachment bar focused | When managing file attachments |
| `Footer` | Footer indicators focused | When footer shortcuts have focus |
| `MessageSelector` | Rewind/message select | When selecting a message to rewind to |
| `DiffDialog` | Diff dialog open | When reviewing file changes |
| `ModelPicker` | Model selection open | `Meta+P` model picker |
| `Select` | Generic select/list | Any select component focus |
| `Plugin` | Plugin dialog open | Plugin management UI |

### Platform-Aware Key Detection (line 233132)

```js
// Paste key
Gx9 = (platform === "windows") ? "alt+v" : "ctrl+v";

// Cycle mode key
// Uses shift+tab if platform supports it (newer Node/Bun), else meta+m
Tx9 = (platform !== "windows") || (isBun ? bun >= "1.2.23" : node >= "22.17.0");
vx9 = Tx9 ? "shift+tab" : "meta+m";
```

### Complete Default Binding Table (`t06`, line 233133)

#### Global Context

| Key Combo | Action | Description |
|-----------|--------|-------------|
| `ctrl+c` | `app:interrupt` | Interrupt current operation |
| `ctrl+d` | `app:exit` | Exit application |
| `ctrl+t` | `app:toggleTodos` | Toggle todo panel |
| `ctrl+o` | `app:toggleTranscript` | Toggle transcript view |
| `ctrl+shift+b` | `app:toggleBrief` | Toggle brief output mode |
| `ctrl+shift+o` | `app:toggleTeammatePreview` | Toggle teammate preview |
| `ctrl+r` | `history:search` | Open history search |

#### Chat Context

| Key Combo | Action | Description |
|-----------|--------|-------------|
| `escape` | `chat:cancel` | Cancel current input |
| `ctrl+f` | `chat:killAgents` | Kill running agents |
| `shift+tab` or `meta+m` | `chat:cycleMode` | Cycle permission mode (platform-aware) |
| `meta+p` | `chat:modelPicker` | Open model picker |
| `meta+o` | `chat:fastMode` | Toggle fast mode |
| `meta+t` | `chat:thinkingToggle` | Toggle thinking mode |
| `enter` | `chat:submit` | Submit message |
| `up` | `history:previous` | Previous history entry |
| `down` | `history:next` | Next history entry |
| `ctrl+_` | `chat:undo` | Undo last action |
| `ctrl+shift+-` | `chat:undo` | Undo (alternative) |
| `ctrl+g` | `chat:externalEditor` | Open in external editor |
| `ctrl+s` | `chat:stash` | Stash current input |
| `ctrl+v` or `alt+v` | `chat:imagePaste` | Paste image (platform-aware) |
| `space` | `voice:pushToTalk` | Push-to-talk voice input |

#### Autocomplete Context

| Key Combo | Action | Description |
|-----------|--------|-------------|
| `tab` | `autocomplete:accept` | Accept suggestion |
| `escape` | `autocomplete:dismiss` | Dismiss menu |
| `up` | `autocomplete:previous` | Previous suggestion |
| `down` | `autocomplete:next` | Next suggestion |

#### Confirmation Context

| Key Combo | Action | Description |
|-----------|--------|-------------|
| `y` | `confirm:yes` | Accept/allow |
| `n` | `confirm:no` | Reject/deny |
| `enter` | `confirm:yes` | Accept (alternative) |
| `escape` | `confirm:no` | Reject (alternative) |
| `up` | `confirm:previous` | Previous option |
| `down` | `confirm:next` | Next option |
| `tab` | `confirm:nextField` | Next field (multi-field forms) |
| `space` | `confirm:toggle` | Toggle checkbox/option |
| `shift+tab` | `confirm:cycleMode` | Cycle permission mode |
| `ctrl+e` | `confirm:toggleExplanation` | Toggle explanation panel |
| `ctrl+d` | `permission:toggleDebug` | Toggle permission debug info |

#### Settings Context

| Key Combo | Action | Description |
|-----------|--------|-------------|
| `escape` | `confirm:no` | Close settings |
| `up` | `select:previous` | Previous item |
| `down` | `select:next` | Next item |
| `k` | `select:previous` | Vim up |
| `j` | `select:next` | Vim down |
| `ctrl+p` | `select:previous` | Emacs previous |
| `ctrl+n` | `select:next` | Emacs next |
| `space` | `select:accept` | Toggle/accept |
| `enter` | `settings:close` | Confirm and close |
| `/` | `settings:search` | Search settings |
| `r` | `settings:retry` | Retry connection |

#### Tabs Context

| Key Combo | Action |
|-----------|--------|
| `tab` | `tabs:next` |
| `shift+tab` | `tabs:previous` |
| `right` | `tabs:next` |
| `left` | `tabs:previous` |

#### Transcript Context

| Key Combo | Action |
|-----------|--------|
| `ctrl+e` | `transcript:toggleShowAll` |
| `ctrl+c` | `transcript:exit` |
| `escape` | `transcript:exit` |

#### HistorySearch Context

| Key Combo | Action |
|-----------|--------|
| `ctrl+r` | `historySearch:next` |
| `escape` | `historySearch:accept` |
| `tab` | `historySearch:accept` |
| `ctrl+c` | `historySearch:cancel` |
| `enter` | `historySearch:execute` |

#### Task Context

| Key Combo | Action |
|-----------|--------|
| `ctrl+b` | `task:background` |

#### ThemePicker Context

| Key Combo | Action |
|-----------|--------|
| `ctrl+t` | `theme:toggleSyntaxHighlighting` |

#### Help Context

| Key Combo | Action |
|-----------|--------|
| `escape` | `help:dismiss` |

#### Attachments Context

| Key Combo | Action |
|-----------|--------|
| `right` | `attachments:next` |
| `left` | `attachments:previous` |
| `backspace` | `attachments:remove` |
| `delete` | `attachments:remove` |
| `down` | `attachments:exit` |
| `escape` | `attachments:exit` |

#### Footer Context

| Key Combo | Action |
|-----------|--------|
| `right` | `footer:next` |
| `left` | `footer:previous` |
| `enter` | `footer:openSelected` |
| `escape` | `footer:clearSelection` |

#### MessageSelector Context

| Key Combo | Action |
|-----------|--------|
| `up` | `messageSelector:up` |
| `down` | `messageSelector:down` |
| `k` | `messageSelector:up` |
| `j` | `messageSelector:down` |
| `ctrl+p` | `messageSelector:up` |
| `ctrl+n` | `messageSelector:down` |
| `ctrl+up` | `messageSelector:top` |
| `shift+up` | `messageSelector:top` |
| `meta+up` | `messageSelector:top` |
| `shift+k` | `messageSelector:top` |
| `ctrl+down` | `messageSelector:bottom` |
| `shift+down` | `messageSelector:bottom` |
| `meta+down` | `messageSelector:bottom` |
| `shift+j` | `messageSelector:bottom` |
| `enter` | `messageSelector:select` |

#### DiffDialog Context

| Key Combo | Action |
|-----------|--------|
| `escape` | `diff:dismiss` |
| `left` | `diff:previousSource` |
| `right` | `diff:nextSource` |
| `up` | `diff:previousFile` |
| `down` | `diff:nextFile` |
| `enter` | `diff:viewDetails` |

#### ModelPicker Context

| Key Combo | Action |
|-----------|--------|
| `left` | `modelPicker:decreaseEffort` |
| `right` | `modelPicker:increaseEffort` |

#### Select Context (Generic)

| Key Combo | Action |
|-----------|--------|
| `up` | `select:previous` |
| `down` | `select:next` |
| `j` | `select:next` |
| `k` | `select:previous` |
| `ctrl+n` | `select:next` |
| `ctrl+p` | `select:previous` |
| `enter` | `select:accept` |
| `escape` | `select:cancel` |

#### Plugin Context

| Key Combo | Action |
|-----------|--------|
| `space` | `plugin:toggle` |
| `i` | `plugin:install` |

### All 74 Action Names (line 467180)

```
app:interrupt, app:exit, app:toggleTodos, app:toggleTranscript,
app:toggleBrief, app:toggleTeammatePreview, app:toggleTerminal,
app:globalSearch, app:quickOpen,
history:search, history:previous, history:next,
chat:cancel, chat:cycleMode, chat:modelPicker, chat:thinkingToggle,
chat:submit, chat:newline, chat:undo, chat:externalEditor,
chat:stash, chat:imagePaste,
autocomplete:accept, autocomplete:dismiss, autocomplete:previous, autocomplete:next,
confirm:yes, confirm:no, confirm:previous, confirm:next,
confirm:nextField, confirm:previousField, confirm:cycleMode,
confirm:toggle, confirm:toggleExplanation,
tabs:next, tabs:previous,
transcript:toggleShowAll, transcript:exit,
historySearch:next, historySearch:accept, historySearch:cancel, historySearch:execute,
task:background,
theme:toggleSyntaxHighlighting,
help:dismiss,
attachments:next, attachments:previous, attachments:remove, attachments:exit,
footer:next, footer:previous, footer:openSelected, footer:clearSelection,
messageSelector:up, messageSelector:down, messageSelector:top,
messageSelector:bottom, messageSelector:select,
diff:dismiss, diff:previousSource, diff:nextSource, diff:back,
diff:viewDetails, diff:previousFile, diff:nextFile,
modelPicker:decreaseEffort, modelPicker:increaseEffort,
select:next, select:previous, select:accept, select:cancel,
plugin:toggle, plugin:install,
permission:toggleDebug,
settings:search, settings:retry, settings:close,
voice:pushToTalk
```

### Custom Keybindings (line 467183)

Users can customize keybindings via a JSON config file. Schema (`oE$`):

```json
{
    "$schema": "...",
    "$docs": "...",
    "bindings": [
        {
            "context": "Chat",
            "bindings": {
                "ctrl+enter": "chat:submit",
                "enter": "chat:newline",
                "ctrl+k": null
            }
        }
    ]
}
```

- **Action binding**: Map key to an action name from the 74 actions above
- **Command binding**: Map key to `"command:<name>"` (e.g., `"command:help"`, `"command:compact"`)
- **Unbinding**: Set value to `null` to remove a default binding
- Feature-gated via `tengu_keybinding_customization_release`

---

## 6. Message Rendering

### Message Types

| Message Type | Rendering Approach |
|-------------|-------------------|
| **User message** | Gray "You" label + text content; multiline preserved |
| **Assistant message** | Markdown rendered via `uW1()` pipeline |
| **Tool use** | Tool-specific `renderToolUseMessage()` with border/label |
| **Tool result** | Tool-specific `renderToolResultMessage()` |
| **Thinking** | Dimmed text block, collapsible |
| **System message** | Italic dimmed text |

### Tool Message Rendering Pipeline

Each tool defines up to 6 render functions:

```
renderToolUseMessage(input, options)          — invocation display
renderToolResultMessage(result, [], options)   — result display
renderToolUseRejectedMessage()                — permission denied
renderToolUseErrorMessage(error)              — error display
renderToolUseProgressMessage(progress)         — in-progress display
renderToolUseTag(input)                       — compact tag label
```

### Content Block Types

Tool results can contain mixed content blocks:

```js
// Detected types (line 133726):
"tool_use" | "server_tool_use" | "mcp_tool_use"

// Content blocks:
{ type: "text", text: "..." }
{ type: "image", source: { type: "base64", media_type: "...", data: "..." } }
{ type: "tool_result", content: [...] }
```

---

## 7. Tool-Specific Rendering

### Built-in Tool Rendering

#### Bash Tool

```
╭─ Bash ─────────────────────────────────────────╮
│ $ npm install express                           │ ← bashBorder color
╰─────────────────────────────────────────────────╯
  stdout:                                            ← dimColor text
  npm added 57 packages in 2.1s

  stderr:                                            ← error color (if present)
  npm WARN deprecated express@4.18.2
```

- Border uses `bashBorder` theme token
- Background uses `bashMessageBackgroundColor` token
- Command shown with `$` prefix
- stdout dimmed, stderr in error color
- Long output truncated with "(truncated)" indicator

#### File Read Tool

```
  📄 Read: path/to/file.rs (145 lines)              ← dimColor path + line count
```

#### File Edit Tool

```
  ✏️ Edit: path/to/file.rs
    - old text here                                   ← diffRemovedWord color
    + new text here                                   ← diffAddedWord color
```

Uses word-level diff highlighting:
- `diffAdded` / `diffRemoved` for line-level
- `diffAddedWord` / `diffRemovedWord` for word-level
- `diffAddedDimmed` / `diffRemovedDimmed` for context

#### File Write Tool

```
  📝 Write: Created path/to/file.rs                  ← success color for "Created"
```
or
```
  📝 Write: Updated path/to/file.rs                  ← warning color for "Updated"
```

#### Glob Tool

```
  🔍 Glob: *.rs (12 files)
    src/main.rs
    src/lib.rs
    ...                                               ← dimColor
```

#### Grep Tool

```
  🔍 Grep: "pattern" in src/ (5 matches)
    src/main.rs:42: matching line                     ← match highlighted
    src/lib.rs:15: another match
```

#### Agent Tool

```
  ⠂ Running agent: "Explore codebase structure" ...
    model: claude-sonnet-4-6
    tools: Read, Glob, Grep
```

Uses the spinner animation while running.

### Diff Rendering Detail (line 343654)

The diff view (`jV`) renders unified diffs with:

```
Mode "add":
  - Lines with `.added` flag → highlighted in `diffAddedWord`
  - Lines without `.removed` → shown as context

Mode "remove":
  - Lines with `.removed` flag → highlighted in `diffRemovedWord`
  - Lines without `.added` → shown as context

Line numbers:
  - Left-padded to consistent width
  - Shown before each line

Dimmed variants:
  - `diffAddedDimmed` / `diffRemovedDimmed` used for context lines around changes

Stats display:
  "+N" in diffAddedWord color, "-N" in diffRemovedWord color
```

---

## 8. Markdown Pipeline

### Tokenization

Uses **marked** library (custom build) with these classes:
- `Q64` — Main marked instance
- `eW` — Lexer (tokenizer)
- `eL` — Parser
- `ig6` — Renderer
- `KD1` — TextRenderer
- `lg6` — Tokenizer
- `cg6` — Hooks

### Terminal Renderer (`uW1` / `KD`)

Entry point `uW1(markdown, theme, plainMode)` (line 273042):

```js
function uW1(text, theme, plain = false) {
    xW1();  // Initialize marked
    return marked.lexer(normalize(text))
        .map(token => KD(token, theme, 0, null, null, plain))
        .join("")
        .trim();
}
```

`KD(token, theme, depth, orderedStart, index, plain)` (line 273046) handles each token type:

| Token Type | Rendering |
|------------|-----------|
| `blockquote` | `chalk.dim.italic(content)` |
| `code` | Syntax highlighted via `BP4()`, or plain text in plain mode |
| `codespan` | Theme `permission` color (inline code highlighted same as permissions) |
| `em` | `chalk.italic(content)` |
| `strong` | `chalk.bold(content)` |
| `heading` depth=1 | `chalk.bold.italic.underline(text) + "\n\n"` |
| `heading` depth=2+ | `chalk.bold(text) + "\n\n"` |
| `link` | `e06(href, text)` — OSC 8 hyperlink if terminal supports |
| `list` | Recursive with items, supports ordered (numbered) and unordered (bullet) |
| `list_item` | Indented `"  ".repeat(depth)` prefix with bullet or number |
| `paragraph` | `content + "\n"` |
| `table` | Full aligned table with column widths (see below) |
| `hr` | Horizontal rule line |
| `image` | `[image: alt_text]` placeholder |
| `html` | Stripped (not rendered) |
| `text` | Pass-through with newline normalization |
| `space` | Blank line |

### Syntax Highlighting (`BP4`, line 273006)

Uses bundled **highlight.js** via `cli-highlight` wrapper:

```js
function BP4(code, options) {
    if (options.language)
        result = highlightjs.highlight(code, { language: options.language, ignoreIllegals: true });
    else
        result = highlightjs.highlightAuto(code, options.languageSubset);
    return htmlToAnsi(result.value, options.theme);  // At9()
}
```

The `At9()` function (line 272996) converts HTML span elements with CSS classes to ANSI escape sequences. CSS class names from highlight.js (e.g., `hljs-keyword`, `hljs-string`) are mapped to terminal colors based on the current theme.

Language fallback (line 344107): Unknown languages fall back to `"markdown"` highlighting.

### Table Rendering

Tables are rendered with calculated column widths and alignment:

```
| Column 1  | Column 2 | Column 3   |
|-----------|----------|------------|
| left      |  center  |      right |
| aligned   |  text    |      here  |
```

- Column widths computed from max content width
- Alignment (`left`, `center`, `right`) respected per column
- Headers rendered in bold
- Separator row uses `─` characters
- Border characters: `│`, `─`, `┌`, `┐`, `└`, `┘`, `├`, `┤`, `┬`, `┴`, `┼`

### Hyperlinks (`e06`)

OSC 8 hyperlinks when terminal supports them:

```
\x1b]8;;https://example.com\x07link text\x1b]8;;\x07
```

Falls back to displaying `link text (https://example.com)` in terminals without hyperlink support.

---

## 9. Overlay Components

### Permission Dialog

**When**: A tool requests permission (not auto-allowed)
**Context**: `Confirmation`

```
╭─ Claude wants to run: Bash ─────────────────────╮
│                                                   │
│ $ rm -rf node_modules                             │
│                                                   │
│ [y] Allow  [n] Deny  [a] Always Allow            │
│                                                   │
│ shift+tab to switch mode                          │
╰───────────────────────────────────────────────────╯
```

Features:
- Shows tool name and input in bordered box
- `y`/`enter` to allow, `n`/`escape` to deny
- `ctrl+e` toggles explanation text
- `ctrl+d` toggles debug info
- `shift+tab` cycles permission mode
- `app:interrupt` (`ctrl+c`) also registered in Confirmation context

### Settings Panel

**When**: `/config` command or settings shortcut
**Context**: `Settings`

30+ configurable settings organized as a scrollable list:

| Setting ID | Type | Options |
|-----------|------|---------|
| `theme` | select | auto, dark, light, dark-daltonized, light-daltonized, dark-ansi, light-ansi |
| `editorMode` | toggle | normal, vim |
| `thinkingEnabled` | toggle | on/off |
| `fastMode` | toggle | on/off |
| `verbose` | toggle | on/off |
| `autoCompactEnabled` | toggle | on/off |
| `fileCheckpointingEnabled` | toggle | on/off |
| `defaultPermissionMode` | select | default, plan, auto, bypassPermissions |
| `outputStyle` | select | concise, normal, verbose |
| `language` | managed | Response language |
| `model` | managed | Model selection |
| `diffTool` | select | terminal, auto |
| `autoUpdatesChannel` | select | latest, stable |
| `claudeInChromeDefaultEnabled` | toggle | on/off |
| `remoteControlAtStartup` | select | true, false, default |
| `teammateMode` | select | auto, tmux, in-process |
| `notifChannel` | select | auto, iterm2, terminal_bell, kitty |
| `syntaxHighlightingDisabled` | toggle | on/off |

Navigation: `up`/`down`/`j`/`k`/`ctrl+p`/`ctrl+n` for selection, `space` to toggle, `enter` to close, `/` to search, `r` to retry.

### Model Picker

**When**: `Meta+P` from Chat context
**Context**: `ModelPicker`

Displays available models with effort slider:
- `left`/`right` arrows adjust effort level
- Standard select navigation for model choice

### Theme Picker

**When**: Via settings panel theme option
**Context**: `ThemePicker`

Shows all 7 themes with live preview:
- Displays theme name and description
- Preview applies immediately (via `setPreviewTheme`)
- `enter` saves, `escape` cancels (via `savePreview`/`cancelPreview`)
- `ctrl+t` toggles syntax highlighting

Theme labels:
```
auto      → "Auto (follow system)"
dark      → "Dark mode"
light     → "Light mode"
dark-daltonized  → "Dark mode (colorblind-friendly)"
light-daltonized → "Light mode (colorblind-friendly)"
dark-ansi        → "Dark mode (ANSI colors only)"
light-ansi       → "Light mode (ANSI colors only)"
```

### History Search

**When**: `Ctrl+R` from Global context
**Context**: `HistorySearch`

Fuzzy search through past messages:
- Type to filter; results update as you type
- `ctrl+r` cycles to next match
- `escape`/`tab` accepts match (inserts into input)
- `ctrl+c` cancels
- `enter` accepts and immediately executes
- Uses async search with abort controller for debouncing

Returns `{ historyQuery, setHistoryQuery, historyMatch, historyFailedMatch }`.

### Todo List

**When**: `Ctrl+T` from Global context
**Context**: `Task`

Task/todo tracking panel:
- `ctrl+b` to background current task
- Shows per-file and per-session todos
- Stored in `AppState.todos`

### Transcript View

**When**: `Ctrl+O` from Global context
**Context**: `Transcript`

Full session transcript:
- `ctrl+e` toggles show all messages
- `ctrl+c`/`escape` exits
- Scrollable with up/down keys

### Diff Dialog

**When**: File change review
**Context**: `DiffDialog`

Multi-file diff viewer:
- `up`/`down` navigate files
- `left`/`right` switch diff source
- `enter` views file details
- `escape` dismisses
- Shows stats: files changed, lines added (+N), lines removed (-N)

### Elicitation Dialog

**When**: MCP server requests user input
**Context**: `Confirmation`

Interactive form with:
- Text fields, checkboxes, selects
- `tab` navigates between fields
- `enter` submits, `escape` declines
- Spinner animation (`cSq` = `"⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏"`) while waiting

### Message Selector (Rewind)

**When**: `chat:undo` action
**Context**: `MessageSelector`

Navigate conversation history to rewind:
- `up`/`down`/`j`/`k` navigate messages
- `ctrl+up`/`shift+up`/`meta+up`/`shift+k` jumps to top
- `ctrl+down`/`shift+down`/`meta+down`/`shift+j` jumps to bottom
- `enter` selects and rewinds to that point

---

## 10. Input System

### Text Editor Component

The input area uses `EK` (TextInput) with these features:

- **Single-line mode**: Default for short inputs
- **Multi-line mode**: Expands as content grows (3+ lines)
- **Cursor navigation**: Arrow keys, Home/End, word-jump with Ctrl+Left/Right
- **Line wrapping**: Respects terminal width

### Vim Mode

Toggled via Settings (`editorMode: "vim"`).

- `vimMode` state tracked throughout component tree
- Passed down to input components as `vimMode` prop
- Affects cursor display and input handling
- Standard vim motions: `h`/`j`/`k`/`l`, `w`/`b`/`e`, `0`/`$`
- Normal/Insert/Visual modes
- State propagated via: `vimMode` prop passed to InputArea and child components

### Command History

- `up`/`down` arrows navigate through previous inputs
- History stored per-session
- `ctrl+r` opens fuzzy search (HistorySearch overlay)
- `historySearch:execute` (`enter`) immediately runs selected history item

### Tab Completion (Autocomplete)

The autocomplete system (line 494105):

- **Trigger**: Tab key when no menu visible, or type to filter
- **Ghost suggestion**: Right-arrow accepts inline ghost text
- **Menu navigation**: Up/down arrows when menu visible
- **Accept**: Tab accepts selected suggestion
- **Dismiss**: Escape closes menu
- **Actions**: `autocomplete:accept`, `autocomplete:dismiss`, `autocomplete:previous`, `autocomplete:next`

Completion sources:
- Slash commands (`/help`, `/config`, `/compact`, etc.)
- File paths (after `@` prefix)
- Tool names
- MCP command names

### External Editor

**Trigger**: `Ctrl+G` (`chat:externalEditor`)

```js
// Editor detection priority:
1. $VISUAL environment variable
2. $EDITOR environment variable
3. Default system editor

// Status message:
"Using $VISUAL=\"code\"." or "Using $EDITOR=\"vim\"."
"To change editor, set $EDITOR or $VISUAL environment variable."
```

Opens a temporary file in the external editor. On save and close, the content is loaded back into the input area. Uses alternate screen (`enterAlternateScreen`) for terminal editors.

### Input Stashing

`Ctrl+S` (`chat:stash`) saves current input text, allowing temporary work on something else. Can be restored later.

---

## 11. Spinner & Animation

### Main Spinner (`vBq`, line 507041)

Two-frame dot spinner for the main REPL:

```js
VBq = ["⠂", "⠐"];     // Two-frame braille dots
TBq = "✳";             // Static symbol when not animating
NGz = 960;             // Tick interval: 960ms
```

**Behavior**:
- When `isAnimating=true` and not `disabled`: cycles through `VBq` frames every 960ms
- Updates terminal title with `cO1()`: format is `"{spinner_char} {title}"`
- When done, terminal title is cleared (`null`)
- Frame advancement: `kGz(A) = (A + 1) % VBq.length`

### Elicitation Spinner (`cSq`, line 491672)

Ten-frame braille spinner for elicitation/MCP dialogs:

```js
cSq = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏";    // 10 characters
```

- Displayed in `warning` color
- Similar `setInterval` pattern
- Frame advancement: `ZPz(A) = (A + 1) % cSq.length`

### Rainbow Shimmer Animation

The loading animation cycles through 7 rainbow colors with shimmer variants:

```
rainbow_red → rainbow_orange → rainbow_yellow → rainbow_green →
rainbow_blue → rainbow_indigo → rainbow_violet
```

Each color has a `_shimmer` variant for the pulsing effect. The shimmer alternates between base and shimmer colors on each tick.

### Claude Brand Shimmer

When loading/thinking, the Claude brand color alternates between:
- `claude` → `claudeShimmer` (terracotta → lighter terracotta)
- `permission` → `permissionShimmer`
- `promptBorder` → `promptBorderShimmer`

---

## 12. Clipboard & Selection

### Text Selection

- Selection background color: `selectionBackground` theme token
  - Dark: `rgb(38,58,94)` (navy)
  - Light: `rgb(181,211,255)` (light blue)
  - ANSI dark: `ansi:blue`
  - ANSI light: `ansi:blueBright`

### Copy to Clipboard

`fZ(text)` function copies text to system clipboard:
- Uses platform-appropriate mechanism (pbcopy on macOS, xclip/xsel on Linux, clip.exe on Windows)
- Returns boolean success
- Used for: conversation resume commands, referral links, code blocks

### Image Paste

- **Trigger**: `ctrl+v` (macOS) or `alt+v` (Windows) — `chat:imagePaste` action
- **Detection**: `tf4()` checks if clipboard contains an image
- **Notification**: Shows "Image in clipboard . {key} to paste" hint
  - Hint key: `nuY = "clipboard-image-hint"`
  - Cooldown: `ouY = 30000` ms (30 seconds between hints)
  - Timeout: 8000ms before hint disappears
  - Poll interval: `ruY = 1000` ms

### OSC 52 Clipboard

The system may use OSC 52 escape sequences for clipboard access in remote/SSH sessions where native clipboard isn't available.

---

## 13. Layout System

### Flexbox Model (Ink/Yoga)

The layout uses CSS flexbox semantics via Ink's built-in layout engine (based on Facebook's Yoga):

```
┌──────────────────────────────────────────────────┐
│ Header (fixed height: 1 line)                     │ flexShrink: 0
│   Claude Code — model — session — cost            │
├──────────────────────────────────────────────────┤
│                                                    │
│ Message List (flexGrow: 1)                         │ Scrollable
│   > You: ...                                       │ overflow: scroll
│   Assistant: [markdown rendered]                   │
│   [tool] Bash: $ ...                              │
│   [result] stdout: ...                            │
│                                                    │
├──────────────────────────────────────────────────┤
│ Status Bar (fixed height: 1 line)                  │ flexShrink: 0
│   model | tokens | $cost | mode | ⠂               │
├──────────────────────────────────────────────────┤
│ > _                                                │ flexShrink: 0
│   (input area, 1-N lines)                          │ minHeight: 1
│                                                    │ grows with content
├──────────────────────────────────────────────────┤
│ [y] Allow  [n] Deny  [a] Always                   │ Shortcut bar
│                                                    │ (conditional)
└──────────────────────────────────────────────────┘
```

### Responsive Behavior

- Terminal size detected from `stdout.columns` and `stdout.rows`
- Default: 80 columns x 24 rows
- Resize events trigger full re-render
- Components use `percentage` or `flexGrow` for adaptive sizing

### Overlay Rendering

Overlays (settings, model picker, etc.) are rendered as **centered modal dialogs** on top of the main layout:

```
┌────────────────────────────────────────┐
│ ┌──────── Settings ──────────┐         │
│ │ Theme: dark               │         │
│ │ Vim: off                  │         │
│ │ Model: opus               │         │
│ │ ...                       │         │
│ └────────────────────────────┘         │
└────────────────────────────────────────┘
```

Overlay state tracked via `AppState.activeOverlays` (Set) and `AppState.expandedView`.

---

## 14. Accessibility

### Daltonized Themes

Two colorblind-friendly themes replace the red/green diff paradigm:

| Standard | Daltonized Replacement |
|----------|----------------------|
| Green (added) | Blue (added) |
| Red (removed) | Orange/dark red (removed) |
| Green (success) | Blue/teal (success) |
| Red (error) | Bright red (more saturated, distinguishable) |

This covers the most common form of color vision deficiency (red-green, ~8% of males).

### ANSI-Only Themes

For terminals that don't support 24-bit color:
- All colors mapped to the 16 standard ANSI colors
- Uses `ansi:<name>` format: `black`, `red`, `green`, `yellow`, `blue`, `magenta`, `cyan`, `white` and their `Bright` variants
- `professionalBlue` is the one exception that keeps `rgb(106,155,204)` even in ANSI dark theme

### Screen Reader Considerations

- Text-based UI is inherently screen-reader accessible
- All content rendered as plain text with ANSI styling
- No visual-only indicators (all states have text representation)
- Spinner includes text status alongside the visual character

---

## 15. Identifier Map

### Core Framework

| Minified | Purpose | Line (cli.beautified.js) |
|----------|---------|--------------------------|
| `Tu6` | Ink instance (terminal renderer) | 161358 |
| `ow1` | Create Ink DOM node | 161358 |
| `GH8` | Create Ink renderer | 161358 |
| `vU` | React reconciler | 161358 |
| `ev7` | Throttle function | 161358 |
| `NK6` | Render throttle period (ms) | 161358 |

### State Management

| Minified | Purpose | Line |
|----------|---------|------|
| `oD1` | Create external store (Zustand-like) | 222106 |
| `Yj` | AppStateProvider component | 377398 |
| `M1` | useAppState hook (selector) | 377452 |
| `gA` | useSetAppState hook | 377467 |
| `nF8` | Raw store access | 377467 |
| `c66` | Initial state factory | 377276 |
| `Qqq` | Nesting detection context | 377398 |
| `tQ6` | Store context | 377398 |

### Theme System

| Minified | Purpose | Line |
|----------|---------|------|
| `xO1` | ThemeProvider component | 161839 |
| `z7` | useTheme hook | 161869 |
| `$X6` | useThemeSetting hook | 161869 |
| `uO1` | usePreviewTheme hook | 161869 |
| `UW` | Theme palette resolver | 161917 |
| `mO1` | RGB string to ANSI converter | 161934 |
| `HX6` | Color token resolver | 162363 |
| `bO1` | Theme context | 161907 |
| `qy7` | Default theme setting | 161907 |
| `Kd5` | Dark theme palette | 162221 |
| `tU5` | Light theme palette | 161949 |
| `eU5` | Light ANSI theme palette | 162017 |
| `Ad5` | Dark ANSI theme palette | 162085 |
| `qd5` | Light daltonized palette | 162153 |
| `Yd5` | Dark daltonized palette | 162289 |
| `nH8` | Theme name array (6 themes) | 161949 |
| `h72` | Theme name array (7, includes auto) | 161949 |
| `zd5` | Apple Terminal chalk instance | 162358 |

### Keybinding System

| Minified | Purpose | Line |
|----------|---------|------|
| `t06` | Default keybinding table | 233133 |
| `Fo8` | Context name array (18 contexts) | 467164 |
| `XEq` | Context descriptions | 467164 |
| `po8` | Action name array (74 actions) | 467180 |
| `i$z` | Custom keybinding block schema | 467183 |
| `oE$` | Custom keybinding file schema | 467183 |
| `H8` | useKeybindingAction hook | (used throughout) |
| `A7` | useActionMap hook | (used throughout) |
| `$A` | useInput hook (raw keys) | (Ink built-in) |
| `Gx9` | Platform paste key | 233133 |
| `Tx9` | Platform supports shift+tab | 233133 |
| `vx9` | Platform cycle mode key | 233133 |
| `Lq` | Keybinding display formatter | 326388 |

### Components

| Minified | Purpose | Line |
|----------|---------|------|
| `es8` | REPL component (main) | 507068 |
| `vBq` | Spinner component | 507041 |
| `m` | Box (Ink) | (primitive) |
| `T` | Text (Ink) | (primitive) |
| `EK` | TextInput | (primitive) |
| `P8` | Select | (primitive) |
| `S8` | Dialog | (primitive) |
| `h5` | ColorBox | (primitive) |
| `b8` | ShortcutBar | (primitive) |
| `e1` | ShortcutHint | (primitive) |
| `$8` | ActionShortcut | (primitive) |
| `jV` | DiffView | (primitive) |
| `L7` | Hyperlink | (primitive) |

### Markdown Rendering

| Minified | Purpose | Line |
|----------|---------|------|
| `uW1` | Markdown-to-terminal entry point | 273042 |
| `KD` | Recursive token renderer | 273046 |
| `BP4` | Syntax highlight function | 273006 |
| `At9` | HTML-to-ANSI converter | 272996 |
| `bW1` | highlight.js instance | 273006 |
| `xW1` | marked initialization | 273042 |
| `U9` | marked instance | 273042 |
| `e06` | Hyperlink renderer (OSC 8) | 273100 |
| `Q64` | marked class | 217904 |
| `eW` | Lexer class | 217904 |
| `eL` | Parser class | 217904 |
| `ig6` | Renderer class | 217904 |
| `KD1` | TextRenderer class | 217904 |
| `lg6` | Tokenizer class | 217904 |
| `cg6` | Hooks class | 217904 |
| `FE8` | Syntax highlighting function reference | 273042 |

### Spinner & Animation

| Minified | Purpose | Line |
|----------|---------|------|
| `VBq` | Main spinner frames `["⠂", "⠐"]` | 508848 |
| `TBq` | Static spinner symbol `"✳"` | 508848 |
| `NGz` | Main spinner interval (960ms) | 508849 |
| `kGz` | Main spinner frame advance function | 507064 |
| `cSq` | Elicitation spinner `"⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏"` | 491672 |
| `ZPz` | Elicitation spinner frame advance | 490778 |
| `cO1` | Terminal title setter | 163952 |

### Clipboard & Input

| Minified | Purpose | Line |
|----------|---------|------|
| `fZ` | Copy to clipboard | 322545 |
| `tf4` | Check clipboard for image | 378445 |
| `nuY` | Clipboard image hint key | 378456 |
| `ouY` | Clipboard hint cooldown (30s) | 378458 |
| `ruY` | Clipboard poll interval (1s) | 378457 |
| `DE` | Open file in external editor | 390808 |

### Global Utilities

| Minified | Purpose |
|----------|---------|
| `w1` | Chalk instance (terminal colors) |
| `a6` | Icons/symbols object |
| `k` | Debug logger |
| `d` | Telemetry event dispatch |
| `A6` | React memo cache (`useMemoCache`) |
| `E` | Lazy module initializer |
| `N1` | Named export definer |
| `s` | Module import wrapper |
| `D6` | React module reference |
| `C` | Zod schema library |
| `R8` | Platform detection function |

---

## Appendix A: Color Token Reference (Quick Lookup)

### All 60+ Semantic Color Tokens

| Token Name | Category | Description |
|-----------|----------|-------------|
| `claude` | Brand | Claude brand color |
| `claudeShimmer` | Brand | Claude shimmer variant |
| `claudeBlue_FOR_SYSTEM_SPINNER` | Brand | System-level spinner |
| `claudeBlueShimmer_FOR_SYSTEM_SPINNER` | Brand | System spinner shimmer |
| `autoAccept` | Mode | Auto-accept mode accent |
| `bashBorder` | Tool | Bash tool border |
| `permission` | UI | Permission prompt accent |
| `permissionShimmer` | UI | Permission shimmer |
| `planMode` | Mode | Plan mode accent |
| `ide` | Integration | IDE integration color |
| `promptBorder` | UI | Input prompt border |
| `promptBorderShimmer` | UI | Prompt border shimmer |
| `text` | Core | Primary text |
| `inverseText` | Core | Text on colored backgrounds |
| `inactive` | Core | Dimmed/disabled text |
| `inactiveShimmer` | Core | Inactive shimmer |
| `subtle` | Core | Very dim decorative text |
| `suggestion` | UI | Suggestion text |
| `remember` | Feature | Memory/remember feature |
| `background` | Core | Accent background |
| `success` | Semantic | Success messages |
| `error` | Semantic | Error messages |
| `warning` | Semantic | Warning messages |
| `merged` | Status | Merged status |
| `warningShimmer` | Semantic | Warning shimmer |
| `diffAdded` | Diff | Added line background |
| `diffRemoved` | Diff | Removed line background |
| `diffAddedDimmed` | Diff | Added context |
| `diffRemovedDimmed` | Diff | Removed context |
| `diffAddedWord` | Diff | Added word highlight |
| `diffRemovedWord` | Diff | Removed word highlight |
| `fastMode` | Mode | Fast mode indicator |
| `fastModeShimmer` | Mode | Fast mode shimmer |
| `selectionBackground` | UI | Text selection bg |
| `briefLabelYou` | Brief | "You" label |
| `briefLabelClaude` | Brief | "Claude" label |
| `professionalBlue` | Feature | Professional features |
| `chromeYellow` | Integration | Chrome integration |
| `clawd_body` | ASCII Art | ASCII art body |
| `clawd_background` | ASCII Art | ASCII art background |
| `userMessageBackground` | Message | User message bg |
| `bashMessageBackgroundColor` | Message | Bash tool bg |
| `memoryBackgroundColor` | Message | Memory feature bg |
| `rate_limit_fill` | UI | Rate limit bar fill |
| `rate_limit_empty` | UI | Rate limit bar empty |
| `red_FOR_SUBAGENTS_ONLY` | Sub-agent | Red |
| `blue_FOR_SUBAGENTS_ONLY` | Sub-agent | Blue |
| `green_FOR_SUBAGENTS_ONLY` | Sub-agent | Green |
| `yellow_FOR_SUBAGENTS_ONLY` | Sub-agent | Yellow |
| `purple_FOR_SUBAGENTS_ONLY` | Sub-agent | Purple |
| `orange_FOR_SUBAGENTS_ONLY` | Sub-agent | Orange |
| `pink_FOR_SUBAGENTS_ONLY` | Sub-agent | Pink |
| `cyan_FOR_SUBAGENTS_ONLY` | Sub-agent | Cyan |
| `rainbow_red` | Animation | Rainbow red |
| `rainbow_orange` | Animation | Rainbow orange |
| `rainbow_yellow` | Animation | Rainbow yellow |
| `rainbow_green` | Animation | Rainbow green |
| `rainbow_blue` | Animation | Rainbow blue |
| `rainbow_indigo` | Animation | Rainbow indigo |
| `rainbow_violet` | Animation | Rainbow violet |
| `rainbow_*_shimmer` | Animation | Shimmer variants (7 total) |

---

## Appendix B: Rendering Comparison (JS vs Rust)

| Feature | JS (React/Ink) | Rust (ratatui) |
|---------|---------------|----------------|
| Rendering model | Virtual DOM diff → incremental ANSI | Immediate mode → full frame each tick |
| State management | External store + `useSyncExternalStore` | `Arc<RwLock<AppState>>` |
| Layout | Yoga-based flexbox | Manual `Rect` splitting via `Layout` |
| Markdown | marked lexer + recursive KD renderer | pulldown-cmark events → `Line<'static>` |
| Syntax highlighting | highlight.js → HTML → ANSI | syntect or tree-sitter |
| Themes | React context + 60+ string tokens | Struct with `Color` fields |
| Keybindings | 18 contexts × action maps | `HashMap<Context, Vec<Binding>>` |
| Animation | `setInterval` in `useEffect` | Tick events on event loop |
| Components | React function components with hooks | Widget trait implementations |
| Overlays | Conditional rendering in component tree | Layer system or popup widget |
| Scrolling | Custom scroll state + Ink | `ratatui::Scrollbar` widget |
| Clipboard | Platform exec (pbcopy/xclip) | `arboard` or `cli-clipboard` crate |
| Terminal title | OSC escape via `cO1()` | crossterm `SetTitle` command |
| Alt screen | `\x1B[?1049h`/`l` | crossterm `EnterAlternateScreen` |

---

## Appendix C: Key Constants

| Constant | Value | Purpose |
|----------|-------|---------|
| Main spinner interval | 960ms | `NGz` |
| Main spinner frames | `["⠂", "⠐"]` | `VBq` |
| Static spinner symbol | `"✳"` | `TBq` |
| Elicitation spinner frames | `"⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏"` (10 frames) | `cSq` |
| Clipboard image hint cooldown | 30000ms | `ouY` |
| Clipboard poll interval | 1000ms | `ruY` |
| Clipboard hint timeout | 8000ms | In notification options |
| Default terminal width | 80 columns | Tu6 constructor |
| Default terminal height | 24 rows | Tu6 constructor |
| Claude brand color | `rgb(215,119,87)` | All themes |
| Auto theme default | `"dark"` | `Owz` variable (line 461118) |
