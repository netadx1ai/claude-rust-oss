# Claude Code v2.1.75 — Bundle Architecture

> Deep reverse-engineering of `/Users/hoangiso/.nvm/versions/node/v22.18.0/lib/node_modules/@anthropic-ai/claude-code/cli.js`
> Build: `2026-03-13T15:49:35Z` | 14,814 lines | 12,124,158 bytes (~12 MB) | Minified ESM

---

## 1. Package Layout

```
@anthropic-ai/claude-code/
├── cli.js              12 MB   Single-file minified ESM bundle (the entire app)
├── package.json                Minimal: only optionalDependencies for sharp
├── bun.lock                    Lockfile (only sharp platform binaries)
├── resvg.wasm          2.4 MB  SVG-to-PNG renderer (WASM binary)
├── sdk-tools.d.ts              TypeScript type definitions for tool input schemas
├── LICENSE.md
├── README.md
├── node_modules/               Only @img/sharp-* platform binaries (16 MB)
│   └── @img/
│       ├── sharp-darwin-arm64/
│       └── sharp-libvips-darwin-arm64/
└── vendor/                     Pre-compiled native binaries (40 MB)
    ├── ripgrep/                Platform-specific rg binaries
    │   ├── arm64-darwin/rg     (4.4 MB)
    │   ├── arm64-linux/rg      (5.2 MB)
    │   ├── arm64-win32/rg.exe  (3.9 MB)
    │   ├── x64-darwin/rg       (5.2 MB)
    │   ├── x64-linux/rg        (6.6 MB)
    │   └── x64-win32/rg.exe    (5.4 MB)
    └── tree-sitter-bash/       Platform-specific .node addons
        ├── arm64-darwin/tree-sitter-bash.node  (1.9 MB)
        ├── arm64-linux/tree-sitter-bash.node   (1.8 MB)
        ├── arm64-win32/tree-sitter-bash.node   (1.7 MB)
        ├── x64-darwin/tree-sitter-bash.node    (1.8 MB)
        ├── x64-linux/tree-sitter-bash.node     (1.8 MB)
        └── x64-win32/tree-sitter-bash.node     (1.7 MB)
```

**Total installed size**: ~70 MB (12 MB JS + 2.4 MB WASM + 16 MB sharp + 40 MB vendor binaries).

---

## 2. Module System

The bundle uses **esbuild**-generated module wrappers. Three core primitives are defined on lines 8-9:

### 2.1 `E()` — Lazy Module Initializer (431 modules)

```js
var E = (A, q) => () => (A && (q = A(A = 0)), q);
```

Returns a thunk that runs the factory `A` exactly once, caches result in `q`, then nulls `A` so it cannot run again. Every internal module is wrapped in this pattern:

```js
var nM = E(() => {
  // module body — runs on first access
  p4(); V1(); RA(); m9(); k1(); rg6(); u_(); e8(); iY(); T7(); P3(); L8(); K8(); Kv(); Y0(); j1(); x_(); TA(); Ej();
  // ... define exports ...
});
```

Calling `nM()` triggers the initializer. Dependencies are invoked as function calls (e.g., `p4()`, `V1()`) at the top of each module body.

**Total count**: 431 lazy modules via `var <name>=E(()=>{...})`.

### 2.2 `N1()` — ESM Export Mapping (241 modules)

```js
var N1 = (A, q) => {
  for (var K in q)
    Yk6(A, K, { get: q[K], enumerable: true, configurable: true, set: Dpq.bind(q, K) });
};
```

Defines lazy getters on an object, simulating ESM named exports. Each public module follows this pattern:

```js
var X14 = {};
N1(X14, {
  stripHtmlComments: () => M14,
  getClaudeMds: () => JG8,
  getMemoryFiles: () => GO,
  MAX_MEMORY_CHARACTER_COUNT: () => _B,
  // ...
});
```

**Total count**: 241 modules with N1-exported namespaces.

### 2.3 `x()` — CommonJS Wrapper (2,021 modules)

```js
var x = (A, q) => () => (q || A((q = { exports: {} }).exports, q), q.exports);
```

Wraps CommonJS-style modules (those using `module.exports`). This is how third-party npm packages that use CJS are inlined.

**Total count**: 2,021 CommonJS-wrapped modules.

### 2.4 `s()` and `F4()` — Interop Helpers

```js
// s() — ESM default import helper (handles __esModule flag)
var s = (A, q, K) => { /* creates proxy with default export */ };

// F4() — namespace object creator (caches in WeakMap)
var F4 = (A) => { /* creates {__esModule: true, ...} namespace */ };
```

### 2.5 `u6` — CommonJS require()

```js
var u6 = Xpq(import.meta.url);  // createRequire(import.meta.url)
```

Used to `require()` native addons (tree-sitter-bash.node) from within the ESM bundle.

### 2.6 Dynamic Imports (116 call sites)

Lazy code-splitting is simulated via `Promise.resolve().then(() => (init(), namespace))`:

```js
let { Onboarding: O } = await Promise.resolve().then(() => (mkq(), ukq));
let { TrustDialog: $ } = await Promise.resolve().then(() => (AEq(), ekq));
let { bridgeMain: H } = await Promise.resolve().then(() => (sr8(), ar8));
```

The init function (e.g., `mkq()`) triggers the lazy `E()` module, then the namespace (e.g., `ukq`) is returned. There are **116** such dynamic import sites, giving the bundle a form of code-splitting within a single file.

---

## 3. Module Census

| Category | Count | Description |
|----------|-------|-------------|
| `E()` lazy init modules | 431 | ESM-style internal modules |
| `N1()` export namespaces | 241 | Modules with named exports |
| `x()` CJS wrappers | 2,021 | Bundled npm dependencies (CJS) |
| Dynamic import sites | 116 | `Promise.resolve().then()` lazy loads |
| Node.js core imports | 79 | Unique `import from "node:*"` statements |
| **Total module units** | **~2,450** | Lazy + CJS combined |

---

## 4. Bundled Dependencies

Everything is inlined into `cli.js`. The `package.json` has **zero runtime dependencies** — only `optionalDependencies` for sharp platform binaries. All third-party code is bundled.

### 4.1 Major Bundled Libraries

| Library | Evidence | Lines | Purpose |
|---------|----------|-------|---------|
| **React** | `createElement` (189 occurrences) | ~108+ | UI rendering (Ink TUI) |
| **Ink** | `yogaNode`, `render`, `unmount`, `waitUntilExit` | ~752+ | Terminal UI framework |
| **Yoga** | `yogaNode` layout engine | ~752 | Flexbox layout for terminal |
| **Zod** | `vendor:"zod"`, `.parse()`, `.safeParse()` | ~12, ~56 | Schema validation |
| **Axios** | `isAxiosError`, `W8.get`, `W8.post` | ~74, ~82 | HTTP client |
| **Commander** | `Command`, `.parseAsync(process.argv)` | ~71, ~73 | CLI argument parsing |
| **Chalk** | `FORCE_COLOR`, `w1.red()`, `w1.green()` | ~77, ~697 | Terminal colors |
| **Marked** | Markdown lexer (`eW().lex()`) | ~312, ~966 | Markdown parsing |
| **Turndown** | `turndown`, HTML-to-Markdown | ~3017 | HTML to Markdown conversion |
| **Sharp** | `sharp`, `libvips` | ~1265, ~1268 | Image processing |
| **Semver** | `semver`, `SemVer` | ~256, ~731 | Version comparison |
| **WebSocket** | `WebSocket`, websocket protocol | ~42 | Real-time communication (bridge) |
| **Ora** | Spinner patterns | ~38 | CLI spinner |
| **GrowthBook** | `GrowthBook`, feature flags | ~108 | Feature flag evaluation |
| **OpenTelemetry** | `@opentelemetry`, OTEL traces | ~108 | Distributed tracing / telemetry |
| **Sentry** | `sentry` references | ~2924, ~7086 | Error reporting |
| **JWT** | JWT token handling, `base64url` | ~15, ~38 | OAuth token management |
| **YAML** | yaml parsing | ~379, ~382 | Config file parsing |
| **node-ignore** | gitignore pattern matching | ~60 | .gitignore handling |
| **Glob/minimatch** | glob pattern matching | ~8, ~40 | File globbing |
| **QR Code** | QR generation (UTF-8 mode) | ~56, ~138 | Remote control QR display |
| **resvg** (WASM) | SVG rendering via `resvg.wasm` | ~5299 | SVG to PNG conversion |
| **Diff** | diff algorithms | ~77, ~260 | File diffing |
| **@modelcontextprotocol** | MCP SDK | ~10476 | Model Context Protocol |
| **@anthropic-ai/sdk** | Anthropic API client | ~74, ~131 | API communication |
| **DOM manipulation** | `MutationObserver`, DOM emulation | ~various | HTML/turndown support |

### 4.2 Node.js Core Module Usage

The bundle imports from 79 unique `node:*` specifiers, including:
- `node:fs`, `node:path`, `node:os`, `node:crypto`, `node:child_process`
- `node:http`, `node:net`, `node:stream`, `node:url`
- `node:async_hooks` (AsyncLocalStorage, AsyncResource)
- `node:module` (createRequire for native addons)
- `node:buffer`, `node:util`, `node:worker_threads`

### 4.3 Bun Runtime Detection

Multiple `typeof Bun` checks (lines ~74, ~85, ~101, ~104) detect Bun runtime and use Bun-specific APIs when available:

```js
typeof Bun < "u" && typeof Bun.write === "function"
```

This suggests the bundle is designed to run on both Node.js (>=18) and Bun.

---

## 5. Entry Points

The bundle (`Dgq` module at line 14767) exports 4 named functions:

```js
var Dgq = {};
N1(Dgq, {
  startDeferredPrefetches: () => _t8,
  showSetupScreens:        () => Mgq,
  main:                    () => lTz,
  completeOnboarding:      () => Jgq,
});
```

### 5.1 `main()` — Primary CLI Entry

The actual entry point is `tTz()` at the very bottom of the file (line ~14810+), which:

1. Handles `--version` fast path
2. Detects special modes: `--claude-in-chrome-mcp`, `--chrome-native-host`
3. Detects bridge mode: `remote-control`, `rc`, `remote`, `sync`, `bridge`
4. Detects tmux/worktree fast path
5. Handles `--update`/`--upgrade` redirect
6. Imports and calls `main()` from `Dgq`

`main()` itself (`lTz`):
- Sets `process.title = "claude"`
- Determines client type (cli, sdk-typescript, sdk-python, github-action, remote, etc.)
- Initializes Commander with all subcommands (mcp, auth, plugin, agents, auto-mode, remote-control, doctor, update, install)
- The default action parses all CLI flags and renders the React/Ink UI

### 5.2 `startDeferredPrefetches()` — Background Warm-Up

Called after the first render. Performs:
- Memory file loading (`l2()` / `j$()` — system context)
- File count estimation for the repo
- Bedrock/Vertex auth if configured
- MCP server initialization
- Ripgrep availability test

### 5.3 `showSetupScreens()` — Onboarding Flow

Renders React/Ink dialogs in sequence:
1. **Onboarding** — first-time theme/setup
2. **TrustDialog** — workspace trust approval
3. **GroveDialog** — policy/legal acceptance
4. **ApproveApiKey** — custom API key approval
5. **BypassPermissionsModeDialog** — dangerous mode confirmation
6. **AutoModeOptInDialog** — auto mode opt-in
7. **ClaudeInChromeOnboarding** — Chrome integration setup
8. **ClaudeMdExternalIncludesDialog** — external @includes approval

### 5.4 `completeOnboarding()` — Mark Setup Done

Simple state update:
```js
function Jgq() {
  n1((A) => ({
    ...A,
    hasCompletedOnboarding: true,
    lastOnboardingVersion: "2.1.75"
  }));
}
```

---

## 6. Code Organization — Line Range Map

The bundle is densely packed. Lines are extremely long (each "line" can be 50-500 KB of minified code). The approximate layout:

| Line Range | Content | Description |
|-----------|---------|-------------|
| 1-7 | Shebang + copyright + version | `#!/usr/bin/env node`, version 2.1.75, hiring link |
| 8 | Core runtime helpers | `s()`, `F4()`, `x()`, `N1()`, `E()`, `u6`, `PY`, `WY` |
| 9-15 | Low-level utilities | Polyfills, global detection, JWT, base64, UUID |
| 38-42 | Network/IO libraries | Ora, JWT, prompts, WebSocket |
| 48-56 | Platform utilities | Win32/darwin detection, OAuth, zod core |
| 60-77 | File system / ignore | node-ignore, chalk, diff, glob |
| 82-108 | Major subsystems | Credentials, axios, ripgrep, OpenTelemetry, GrowthBook |
| 138-149 | Image/SVG processing | QR code, SVG, WASM loading (undici HTTP parser) |
| 180 | Build tools | esbuild references |
| 200-260 | SDK / API client | Anthropic SDK, deserialization, diff |
| 298-400 | Plugin system | Plugin manifest, validation, markdown processing |
| 500-750 | Text processing | Buffer handling, ANSI escape codes, hyperlinks |
| 752-833 | Terminal UI (Ink) | Yoga layout, Ink renderer, React reconciler |
| 850-1000 | Memory system | MEMORY.md loading, CLAUDE.md processing |
| 1000-1500 | File tools | File read, git status, system context |
| 1745-1800 | Bash security | Tree-sitter bash parsing, command analysis |
| 2000-2500 | SDK documentation | Embedded API docs (stream-json format specs) |
| 3000-3500 | HTML-to-Markdown | Turndown library (full implementation inlined) |
| 4000-5500 | System prompts | Embedded prompts: security audit, code review, verifier |
| 5500-6500 | Agent prompts | Time-of-day awareness, tool error handling, agent instructions |
| 6500-7000 | Bridge / Remote Control | Session management, WebSocket bridge, QR display |
| 7000-7500 | Bridge loop | Poll loop, heartbeat, multi-session management |
| 7500-8500 | Embedded docs (API) | Anthropic API documentation (Python, TypeScript, Go) |
| 8500-9500 | Embedded docs (Go/Rust) | SDK examples in multiple languages |
| 9500-10500 | Embedded docs (PHP/.NET) | More SDK documentation |
| 10500-11500 | Embedded docs (Python) | Python SDK patterns, agent SDK |
| 11500-12500 | Embedded docs (advanced) | Memory tools, extended thinking, MCP |
| 12500-13500 | Embedded docs (Agent SDK) | TypeScript agent patterns, MCP integration |
| 13500-14500 | Embedded docs (patterns) | Caching, streaming, tool use patterns |
| 14500-14767 | CLI action handler | Main interactive/print mode logic |
| 14767-14810 | Module exports + CLI boot | `Dgq` exports, `tTz()` entry, subcommands |
| 14810-14814 | Bootstrap | COREPACK pin, memory config, final `tTz()` call |

**Key observation**: Lines 2000-14500 (roughly 85% of line count) contain **embedded documentation strings** — full API docs for Python, TypeScript, Go, Rust, PHP, .NET SDKs. These are system prompts / skill content used by the AI assistant. The actual application logic is concentrated in lines 1-2000 and 14500-14814.

---

## 7. Build System & Toolchain

### 7.1 Bundler: esbuild

Evidence at line 180 (`esbuild` reference) and the module wrapper patterns (`E()`, `N1()`, `x()`) are characteristic of esbuild's bundle format. The helpers `s()` (ESM interop) and `F4()` (namespace creation) match esbuild's `--format=esm` output.

### 7.2 bun.lock

Minimal lockfile — only records sharp optional dependencies:

```json
{
  "lockfileVersion": 1,
  "workspaces": {
    "": {
      "name": "@anthropic-ai/claude-code",
      "optionalDependencies": {
        "@img/sharp-darwin-arm64": "^0.34.2",
        // ... 8 more platform variants
      }
    }
  },
  "packages": {}
}
```

No runtime dependencies are resolved at install time. Everything is pre-bundled into `cli.js`.

### 7.3 package.json

```json
{
  "name": "@anthropic-ai/claude-code",
  "version": "2.1.75",
  "bin": { "claude": "cli.js" },
  "engines": { "node": ">=18.0.0" },
  "type": "module",
  "dependencies": {},
  "optionalDependencies": {
    "@img/sharp-darwin-arm64": "^0.34.2",
    "@img/sharp-darwin-x64": "^0.34.2",
    "@img/sharp-linux-arm": "^0.34.2",
    "@img/sharp-linux-arm64": "^0.34.2",
    "@img/sharp-linux-x64": "^0.34.2",
    "@img/sharp-linuxmusl-arm64": "^0.34.2",
    "@img/sharp-linuxmusl-x64": "^0.34.2",
    "@img/sharp-win32-arm64": "^0.34.2",
    "@img/sharp-win32-x64": "^0.34.2"
  }
}
```

Zero declared dependencies. The entire app ships as a self-contained bundle.

### 7.4 Build Metadata

Inlined as a repeated object literal throughout the bundle:

```js
{
  ISSUES_EXPLAINER: "report the issue at https://github.com/anthropics/claude-code/issues",
  PACKAGE_URL: "@anthropic-ai/claude-code",
  README_URL: "https://code.claude.com/docs/en/overview",
  VERSION: "2.1.75",
  FEEDBACK_CHANNEL: "https://github.com/anthropics/claude-code/issues",
  BUILD_TIME: "2026-03-13T15:49:35Z"
}
```

This object is repeated ~20+ times inline (no constant extraction), likely because esbuild inlines `process.env`-style build constants at each usage site.

---

## 8. Binary / Native Addon Loading

### 8.1 Ripgrep

Loaded at line ~108. Platform resolution:

```js
// C81 = memoized function to get ripgrep config
C81 = _8(() => {
  if (hz(process.env.USE_BUILTIN_RIPGREP)) {
    let { cmd: Y } = G11("rg", []);
    // use system rg
  }
  let q = Kr.resolve(vOK, "vendor", "ripgrep");
  return {
    mode: "builtin",
    command: process.platform === "win32"
      ? Kr.resolve(q, `${process.arch}-win32`, "rg.exe")
      : Kr.resolve(q, `${process.arch}-${process.platform}`, "rg"),
    args: []
  };
});
```

Path pattern: `vendor/ripgrep/{arch}-{platform}/rg[.exe]`

On macOS, quarantine attributes are removed:
```js
// xattr -d com.apple.quarantine on the rg binary
```

An availability test runs on first use (`NOK` function), checking `rg --version` returns "ripgrep ".

### 8.2 Tree-sitter-bash

Native `.node` addon loaded for bash command parsing (security analysis). Located at:
```
vendor/tree-sitter-bash/{arch}-{platform}/tree-sitter-bash.node
```

Used by the bash tool's command security analyzer (line ~1745-1755) to parse shell commands into ASTs for detecting dangerous patterns (pipes, redirections, etc.).

Loaded via `u6` (createRequire) since `.node` files need `require()`.

### 8.3 Sharp (Image Processing)

Platform binaries installed via npm `optionalDependencies`:
```
node_modules/@img/sharp-darwin-arm64/
node_modules/@img/sharp-libvips-darwin-arm64/
```

Used for image resizing/processing (screenshots, image tool inputs). Referenced at lines ~1265-1268.

### 8.4 resvg (WASM)

The `resvg.wasm` file (2.4 MB) provides SVG-to-PNG rendering. Loaded via `WebAssembly.compile()` at line ~149. Used for QR code rendering (remote control feature) and potentially SVG screenshot processing.

---

## 9. Telemetry Architecture

The bundle contains a comprehensive telemetry system:

- **738 unique event names** prefixed with `tengu_` (1,107 total occurrences)
- Events use `d()` for telemetry dispatch and `d1()` for structured logging
- Categories include: `tengu_init`, `tengu_api`, `tengu_bridge_*`, `tengu_session_*`, `tengu_tool_*`, `tengu_startup_*`
- **GrowthBook** integration for feature flags (line ~108)
- **OpenTelemetry** for distributed tracing
- **Sentry** for error reporting (lines ~2924, ~7086)

---

## 10. Key Architectural Patterns

### 10.1 Memoization via `_8()`

A custom memoization helper wraps expensive computations:
```js
GO = _8((A = false) => {
  // compute memory files — cached across calls
});
```

### 10.2 Feature Flags

Feature flags use the pattern `M8("tengu_flag_name", defaultValue)`:
```js
if (M8("tengu_coral_fern", false)) return [];
if (M8("tengu_paper_halyard", false)) { /* ... */ }
```

All flags are prefixed with `tengu_` and default to `false`.

### 10.3 State Management

Global state uses a store pattern with `n1()` (state updater) and `X1()` (state reader), resembling zustand:
```js
n1((A) => ({ ...A, hasCompletedOnboarding: true }));
let _ = X1();  // read current state
```

### 10.4 React/Ink UI Pattern

UI components are rendered via Ink (React for terminals):
```js
A.render(rw.default.createElement(Lz, { getFpsMetrics, stats },
  rw.default.createElement(p8, { ...props, initialMessages })
));
_t8();  // start deferred prefetches
await A.waitUntilExit();
```

Frame timing is tracked with an FPS metrics recorder for performance monitoring.

---

## 11. CLI Subcommands

From the Commander configuration at line ~14800+:

| Command | Description |
|---------|-------------|
| `claude` (default) | Interactive REPL or `-p`/`--print` mode |
| `claude mcp serve` | Start MCP server |
| `claude mcp add-json` | Add MCP server config |
| `claude mcp remove` | Remove MCP server |
| `claude mcp list` | List MCP servers |
| `claude mcp get` | Get MCP server details |
| `claude mcp add-from-claude-desktop` | Import from Claude Desktop |
| `claude mcp reset-project-choices` | Reset .mcp.json approvals |
| `claude auth login` | Sign in |
| `claude auth status` | Check auth |
| `claude auth logout` | Sign out |
| `claude plugin validate` | Validate plugin |
| `claude plugin list` | List plugins |
| `claude plugin install` | Install plugin |
| `claude plugin uninstall` | Uninstall plugin |
| `claude plugin enable/disable` | Toggle plugin |
| `claude plugin update` | Update plugin |
| `claude plugin marketplace *` | Manage marketplaces |
| `claude agents` | List agents |
| `claude auto-mode defaults/config` | Inspect auto mode |
| `claude remote-control` | Bridge mode (claude.ai/code) |
| `claude setup-token` | Long-lived auth token |
| `claude doctor` | Health check |
| `claude update` | Check for updates |
| `claude install` | Native build install |

---

## 12. Summary

Claude Code v2.1.75 ships as a **single-file ESM bundle** produced by **esbuild**, containing:

- **~2,450 modules** (431 ESM lazy + 2,021 CJS wrappers)
- **Zero npm runtime dependencies** (everything bundled except sharp platform binaries)
- **40+ third-party libraries** inlined (React, Ink, Zod, Axios, Commander, Chalk, etc.)
- **Native binaries** for ripgrep (6 platforms) and tree-sitter-bash (6 platforms) in `vendor/`
- **WASM** module (resvg) for SVG rendering
- **~85% of line count** is embedded documentation/prompts (SDK docs for 6+ languages)
- **738 unique telemetry events** with GrowthBook feature flags and OpenTelemetry tracing
- **Bun-aware** — detects and uses Bun APIs when available
- The architecture is designed for **fast startup** via lazy initialization (`E()` thunks) and **deferred loading** (116 dynamic import sites)
