# Claude Code v2.1.75 — TUI System Reverse Engineering

> Complete reverse-engineering of the terminal UI from `cli.js` (70K lines in module 20-tui.js)
> For mapping to the Rust ratatui implementation in `crates/claude-tui/`

---

## Architecture Overview

The JS TUI is built on **React + Ink** (React renderer for CLI terminals). The Rust version replaces this with **ratatui + crossterm**.

```
JS Architecture:                      Rust Architecture:
┌──────────────────┐                 ┌──────────────────┐
│ React + Ink      │                 │ ratatui          │
│ ├─ AppState      │    ──────►      │ ├─ AppState      │
│ │  Provider      │                 │ │  (struct)      │
│ ├─ ThemeProvider │                 │ ├─ Theme         │
│ ├─ REPL          │                 │ ├─ App::run()    │
│ │  Component     │                 │ │  event loop    │
│ ├─ Keybindings   │                 │ ├─ Keybindings   │
│ └─ Marked+ANSI   │                 │ └─ pulldown-cmark│
└──────────────────┘                 └──────────────────┘
```

---

## 1. Component Tree

### JS Component Hierarchy (React/Ink)

```
<AppStateProvider>
  <ThemeProvider>
    <REPL>
      ├─ <Header />          — model name, session info, cost
      ├─ <MessageList>        — scrollable conversation
      │   ├─ <UserMessage />
      │   ├─ <AssistantMessage>
      │   │   └─ <MarkdownRenderer />
      │   ├─ <ToolUseMessage />   — per-tool rendering
      │   │   ├─ <BashToolUse />
      │   │   ├─ <FileToolUse />
      │   │   ├─ <SearchToolUse />
      │   │   └─ <AgentToolUse />
      │   ├─ <ToolResultMessage /> — per-tool result
      │   └─ <ThinkingMessage />
      ├─ <StatusBar />       — tokens, cost, mode, spinner
      ├─ <InputArea />       — text editor
      │   └─ <TextInput>
      │       └─ vim mode support
      ├─ <PermissionDialog /> — allow/deny prompt
      ├─ <SettingsPanel />    — /config overlay
      ├─ <ModelPicker />      — model selection overlay
      ├─ <ThemePicker />      — theme preview/select
      ├─ <HistorySearch />    — Ctrl+R fuzzy search
      ├─ <TodoList />         — task tracking sidebar
      ├─ <TranscriptView />   — full session transcript
      └─ <DiffDialog />       — file change review
    </REPL>
  </ThemeProvider>
</AppStateProvider>
```

### Rust Equivalent (ratatui)

```
App {
    mode: AppMode,
    input: InputState,
    output: OutputState,
    status: StatusState,
    permission: PermissionState,
    keybindings: KeybindingManager,
    theme: ThemeColors,
}

App::run() loop:
  1. terminal.draw(|frame| { ... })
  2. match event:
     Key(k) => keybindings.resolve(context, k) => action handler
     Agent(e) => update output/status/permission state
     Tick => redraw (spinner animation)
```

---

## 2. Theme System

### JS: 7 Themes × 50+ Color Tokens

```
Themes: dark, light, dark-daltonized, light-daltonized, dark-ansi, light-ansi, auto

Color tokens per theme (50+):
├── Core
│   ├── text            — primary text
│   ├── inverseText     — text on colored backgrounds
│   ├── inactive        — dimmed/disabled text
│   ├── success         — green confirmations
│   ├── error           — red errors
│   ├── warning         — yellow warnings
│   └── link            — clickable URLs
├── Branding
│   ├── claude          — Claude's brand color (warm orange)
│   ├── claudeShimmer   — lighter variant for animations
│   └── autoAccept      — auto-mode accent (purple)
├── Tools
│   ├── bashBorder      — Bash tool border (pink/magenta)
│   ├── permission      — permission prompt accent (blue)
│   └── fastMode        — fast mode indicator (orange)
├── Diff
│   ├── diffAdded       — green for additions
│   ├── diffRemoved     — red for deletions
│   ├── diffContext      — unchanged context lines
│   └── diffHeader      — file path header
├── Code
│   ├── codeBg          — code block background
│   ├── codeText        — code text
│   ├── codeBorder      — code block border
│   └── codeLanguage    — language label
├── Input
│   ├── inputBg         — input area background
│   ├── inputBorder     — input border
│   ├── inputPlaceholder — placeholder text
│   ├── cursor          — cursor color
│   └── selection       — text selection highlight
└── Status
    ├── statusBg        — status bar background
    ├── statusText      — status bar text
    ├── tokenCount      — token display
    ├── costDisplay      — cost display
    └── spinner         — loading spinner
```

### JS Dark Theme Palette (Kd5)
```js
{
    text: "rgb(255,255,255)",
    inverseText: "rgb(0,0,0)",
    inactive: "rgb(153,153,153)",
    claude: "rgb(215,119,87)",
    claudeShimmer: "rgb(245,149,117)",
    autoAccept: "rgb(135,0,255)",
    bashBorder: "rgb(255,0,135)",
    permission: "rgb(87,105,247)",
    success: "rgb(105,219,124)",
    error: "rgb(255,106,106)",
    warning: "rgb(255,200,87)",
    diffAdded: "rgb(105,219,124)",
    diffRemoved: "rgb(255,168,180)",
    fastMode: "rgb(255,106,0)",
    link: "rgb(87,105,247)",
    codeBg: "rgb(30,30,30)",
    // ... ~35 more tokens
}
```

### JS Light Theme Palette (tU5)
```js
{
    text: "rgb(0,0,0)",
    inverseText: "rgb(255,255,255)",
    inactive: "rgb(102,102,102)",
    claude: "rgb(215,119,87)",
    success: "rgb(44,122,57)",
    error: "rgb(171,43,63)",
    warning: "rgb(150,108,30)",
    diffAdded: "rgb(44,122,57)",
    diffRemoved: "rgb(171,43,63)",
    // ...
}
```

### JS Daltonized Themes
The daltonized themes replace red/green colors with blue/orange to be colorblind-friendly:
- `diffAdded` → blue tones instead of green
- `diffRemoved` → orange tones instead of red
- `error` → orange instead of red
- `success` → blue instead of green

### Auto Theme Detection
```js
// line 161917
// Detects terminal background via COLORFGBG env var
// Falls back to dark theme
```

---

## 3. Keybinding System

### Architecture

```
KeybindingManager {
    contexts: Map<ContextName, Vec<Binding>>
    custom_overrides: Map<ContextName, Vec<Binding>>  // from ~/.claude/keybindings.json
}

Binding {
    key: KeyCombo { code, modifiers }
    action: String   // "app:interrupt", "chat:submit", etc.
}

resolve(context, key_event) → Option<Action>
  1. Check custom overrides for context
  2. Check default bindings for context
  3. Fallback to "Global" context
```

### 18 Keybinding Contexts

| Context | When Active | Key Bindings |
|---------|------------|--------------|
| **Global** | Always | Ctrl+C (interrupt), Ctrl+D (exit), Ctrl+T (todos), Ctrl+O (transcript), Ctrl+R (history search) |
| **Chat** | Input mode | Enter (submit), Esc (cancel), ↑↓ (history), Meta+P (model picker), Meta+O (fast mode), Meta+T (thinking), Ctrl+G (external editor), Ctrl+S (stash), Shift+Tab (cycle mode) |
| **Confirmation** | Permission prompt | y/Enter (yes), n/Esc (no), Ctrl+E (explanation), Shift+Tab (cycle mode) |
| **Autocomplete** | Tab completion | Tab (accept), Esc (dismiss), ↑↓ (navigate) |
| **Help** | Help panel | q/Esc (close), ↑↓ (scroll) |
| **Transcript** | Transcript view | q/Esc (close), ↑↓ (scroll), Enter (select) |
| **HistorySearch** | Ctrl+R search | Esc (cancel), Enter (select), ↑↓ (navigate), type to filter |
| **Task** | Todo panel | Esc (close), ↑↓ (navigate), Space (toggle), Enter (edit) |
| **ThemePicker** | Theme selection | ↑↓ (preview), Enter (select), Esc (cancel) |
| **Settings** | Settings panel | ↑↓ (navigate), Enter (toggle/edit), Esc (close) |
| **Tabs** | Tab navigation | ←→ (switch tab), number keys |
| **Attachments** | File attachments | ↑↓ (navigate), Enter (select), Delete (remove) |
| **Footer** | Status bar actions | shortcuts shown in footer |
| **MessageSelector** | Message selection | ↑↓ (navigate), Enter (select), Esc (cancel) |
| **DiffDialog** | Diff review | y (accept), n (reject), ↑↓ (scroll) |
| **ModelPicker** | Model selection | ↑↓ (navigate), Enter (select), Esc (cancel) |
| **Select** | Generic select | ↑↓ (navigate), Enter (select), Esc (cancel) |
| **Plugin** | Plugin interaction | context-specific |

### Platform-Aware Bindings
```js
// macOS: ctrl+v for paste
// Windows: alt+v for paste
// macOS: meta+m for cycle mode
// Windows: shift+tab for cycle mode
```

### Custom Keybindings (keybindings.json)
```json
[
    { "context": "Chat", "key": "ctrl+enter", "action": "chat:submit" },
    { "context": "Chat", "key": "enter", "action": "chat:newline" }
]
```

---

## 4. Tool-Specific Rendering

Each tool has 5 render functions in JS:

### Bash Tool Rendering
```
┌─ Bash ────────────────────────────────────────┐
│ $ npm install express                          │
└────────────────────────────────────────────────┘
  stdout: (dimmed)
  npm added 57 packages...

  stderr: (red, if any)
  npm WARN deprecated...
```

### File Tools Rendering
```
Read: path/to/file.rs (dimmed path, line count)
Edit: path/to/file.rs
  - old text (red)
  + new text (green)
Write: Created path/to/file.rs (or Updated)
```

### Search Tools
```
Glob: *.rs (12 files)
  src/main.rs
  src/lib.rs
  ...

Grep: "pattern" in src/ (5 matches)
  src/main.rs:42: matching line
  src/lib.rs:15: another match
```

### Agent Tool
```
⠋ Running agent: "Explore codebase structure" ...
  model: claude-sonnet-4-6
  tools: Read, Glob, Grep
```

### Progress Indicator
Animated braille spinner: `⠋ ⠙ ⠹ ⠸ ⠼ ⠴ ⠦ ⠧ ⠇ ⠏`
Rotates every 80ms during tool execution.

---

## 5. Markdown Rendering

### JS Pipeline
```
Markdown text
    │
    ▼
marked.lexer() → tokens (AST)
    │
    ▼
KD() recursive renderer → ANSI strings
    │
    ├─ heading → bold + underline (h1) / bold (h2+)
    ├─ paragraph → text + newline
    ├─ strong → chalk.bold()
    ├─ em → chalk.italic()
    ├─ code block → highlight.js → ANSI colors
    ├─ codespan → theme.permission color
    ├─ link → OSC 8 hyperlink (if terminal supports)
    ├─ list → indented with bullet/number
    ├─ blockquote → dim + italic
    ├─ table → aligned columns with borders
    ├─ hr → horizontal line
    └─ image → [image: alt text]
```

### Syntax Highlighting
- Uses bundled highlight.js
- Supports 100+ languages
- HTML output → ANSI conversion via theme mapping
- Unknown languages fall back to `"markdown"`

### Rust Equivalent
```
pulldown-cmark parser → events
    │
    ▼
render_markdown() → Vec<Line<'static>> (ratatui styled lines)
    │
    ├─ heading → bold + header color
    ├─ paragraph → assistant_msg color
    ├─ strong → Bold modifier
    ├─ emphasis → Italic modifier
    ├─ code block → code_bg background + accent color
    ├─ inline code → accent color
    ├─ link → underlined accent + dim URL
    ├─ list → "  - " or "  N. " prefix
    ├─ blockquote → dim + italic + "> " prefix
    └─ hr → "────" dim line
```

---

## 6. Layout Structure

### JS Layout (Ink flexbox)
```
┌──────────────────────────────────────────────────┐
│ Header: Claude Code — model — session — cost      │ 1 line
├──────────────────────────────────────────────────┤
│                                                    │
│ Message List (scrollable)                          │ flex
│   > User: ...                                      │
│   Assistant: ...                                   │
│   [tool] Bash: $ ...                              │
│   ...                                              │
│                                                    │
├──────────────────────────────────────────────────┤
│ Status: model | tokens | $cost | mode | ⠋        │ 1 line
├──────────────────────────────────────────────────┤
│ > _                                               │ 3+ lines
│                                                    │ (grows with
│                                                    │  multiline)
└──────────────────────────────────────────────────┘
```

### Overlay Panels
```
┌──────────────────┐
│ ┌─ Settings ───┐ │  Centered overlay
│ │ Theme: dark  │ │  with border
│ │ Vim: off     │ │
│ │ Model: opus  │ │  Arrow keys navigate
│ │ ...          │ │  Enter toggles
│ └──────────────┘ │  Esc closes
└──────────────────┘
```

### Permission Dialog
```
┌─────────────────────────────────────┐
│ Claude wants to run: Bash           │
│                                     │
│ $ rm -rf node_modules               │
│                                     │
│ [y] Allow  [n] Deny  [a] Always    │
│                                     │
│ Enter=allow  Esc=deny               │
└─────────────────────────────────────┘
```

---

## 7. State Management

### JS: Zustand-like Store
```js
AppState {
    // Model
    mainLoopModel, fastMode, verbose, thinkingEnabled, effortValue

    // Permissions
    toolPermissionContext: { alwaysAllowRules, commandRules, mode }

    // Tasks
    tasks: Record<string, Task>
    todos: Record<string, Todo[]>

    // MCP
    mcp: { clients, tools, resources, prompts }

    // UI
    isBriefOnly, replBridgeEnabled, promptSuggestionEnabled

    // Plugins
    plugins: { installed, configs }
}
```

### Rust: AppState (in claude-config)
```rust
AppState {
    model: RwLock<String>,
    fast_mode: AtomicBool,
    verbose: AtomicBool,
    thinking_enabled: AtomicBool,
    permission_mode: RwLock<String>,
    total_tokens: AtomicU64,
    total_cost: RwLock<f64>,
    cwd: RwLock<PathBuf>,
    session_id: RwLock<String>,
    mcp_clients: RwLock<Vec<String>>,
    todos: RwLock<Vec<Value>>,
}
```

---

## 8. Key Differences: JS vs Rust

| Aspect | JS (React/Ink) | Rust (ratatui) |
|--------|---------------|----------------|
| Rendering | Virtual DOM → diff → ANSI | Immediate mode → full frame |
| State | Zustand reactive store | Arc<AtomicBool/RwLock> |
| Markdown | marked + highlight.js | pulldown-cmark |
| Layout | Flexbox (CSS-like) | Manual Rect splitting |
| Events | React effects + hooks | crossterm event stream |
| Themes | React context provider | Struct with Color fields |
| Keybindings | Context-scoped action map | HashMap<Context, Vec<Binding>> |
| Animation | setInterval + React state | Tick events (250ms) |
| Scrollbar | Custom Ink component | ratatui Scrollbar widget |

---

## Appendix: Minified Identifiers

| Minified | Meaning | Line |
|----------|---------|------|
| `Tu6` | Ink instance (renderer) | 161358 |
| `es8` | REPL component | 507068 |
| `Yj` | AppStateProvider | 377398 |
| `M1` | useAppState | 377452 |
| `gA` | useSetAppState | 377467 |
| `xO1` | ThemeProvider | 161839 |
| `z7` | useTheme | 161869 |
| `UW` | Theme resolver | 161917 |
| `t06` | Default keybindings | 233133 |
| `l34` | Context names | 233617 |
| `uW1` | Markdown renderer | 273042 |
| `KD` | Token renderer | 273046 |
| `BP4` | Syntax highlighter | 273006 |
| `vBq` | Spinner component | 507041 |
| `w1` | Chalk (terminal colors) | global |
| `kA` | Theme color accessor | 161949 |
| `e06` | Hyperlink renderer | 273100 |
