# JS vs Rust Claude Code — Deep Gap Analysis (v2)

**Generated:** 2026-03-19 (revised after deep source inspection of all crates)  
**Analyzed by:** Claude Code (claude-sonnet-4-6)  
**Note:** v1 significantly underestimated the Rust implementation. This revision is based on
reading all source files — including `auth.rs`, `app.rs`, `print_mode.rs`, `commands/mcp.rs`,
`commands/update.rs`, `commands/login.rs`, and the full slash dispatch.

---

## What the Rust Version Has (Often Exceeds JS)

### Auth
| Feature | Status |
|---------|--------|
| API key auth | ✅ |
| OAuth2 PKCE browser flow (claude.ai login) | ✅ Full: PKCE, DPoP, keychain storage, token refresh |
| Bearer / session token | ✅ With anthropic-beta headers |

### CLI Flags
| Flag | Status |
|------|--------|
| `--output-format json / stream-json` | ✅ Full `print_mode.rs` |
| `--print` (non-interactive single-shot) | ✅ |
| `--fork` (conversation branching) | ✅ CLI flag wired |
| `--resume / --continue` | ✅ |
| `--permission-mode plan/auto/manual` | ✅ |
| `--add-dir` | ✅ CLI flag exists (TUI handler is stub — see gaps) |
| `--system-prompt / --system-prompt-file` | ✅ |
| `--dangerously-skip-permissions` | ✅ |
| `--max-turns` | ✅ |
| `--remote / --session-name / --readonly` | ✅ |
| `--tmux` | ✅ Real tmux relaunch |

### TUI Overlays (fully rendered ratatui widgets)
| Command | Status |
|---------|--------|
| `/config` | ✅ Full `SettingsState` ratatui panel |
| `/theme` | ✅ Full `ThemePickerState` modal |
| `/model` | ✅ Full `ModelPickerState` modal |
| `/tasks` | ✅ `TodoPanel` mode with real state |

### Slash Commands
| Command | Status |
|---------|--------|
| `/context` | ✅ Token usage bar (filled/empty blocks, %) |
| `/doctor` | ✅ Checks version, git, config dir |
| `/diff` | ✅ Runs `git diff --stat` |
| `/copy [N]` | ✅ Copies last N assistant messages to clipboard |
| `/export [file]` | ✅ Writes conversation to file |
| `/rename <name>` | ✅ Renames session |
| `/resume [id]` | ✅ Lists sessions + resumes by ID |
| `/init` | ✅ Creates CLAUDE.md template |
| `/clear` | ✅ |
| `/compact` | ✅ Triggers real compaction |
| `/cost` | ✅ Shows token usage + cost estimate |
| `/status` | ✅ |
| `/vim` | ✅ Toggles vim mode |
| `/fast` | ✅ Toggles fast mode |
| `/btw <q>` | ✅ Side question without polluting main context |
| `/release-notes` | ✅ Reads CHANGELOG.md |
| `/skills` | ✅ Lists loaded skills |
| `/feedback` | ✅ |
| `/help` | ✅ |

### MCP
| Feature | Status |
|---------|--------|
| MCP server management CLI (`mcp add/remove/list/start`) | ✅ Full `commands/mcp.rs` |
| `claude-mcp` client crate | ✅ |

### Rust-only features (not in JS)
- ✅ Vim mode input (hjkl, dd/yy, visual, undo/redo)
- ✅ LSP tool
- ✅ Cron/scheduling tools
- ✅ A2A server + AG-UI SSE server
- ✅ Remote relay / session sharing
- ✅ Team messaging tools, image resize tool
- ✅ Skills system with builtins: `/commit`, `/loop`, `/brief`, `/batch`, `/debug`, `/insights`, `/simplify`

---

## Actual Gaps (Revised — Much Shorter List)

### HIGH PRIORITY

| Gap | Details |
|-----|---------|
| **Bedrock / Vertex providers** | `base_url` hardcoded to `api.anthropic.com`. No provider enum or routing for AWS Bedrock or Google Vertex. Blocks enterprise / self-hosted users. |
| **`/effort` wiring** | Parses effort level but only flashes a message — does not change the model's thinking budget or inject `budget_tokens` into API params. |
| **Real conversation branching** | `--fork` CLI flag wires through, but the `/branch` TUI handler just sends a string as a prompt instead of creating a real checkpoint/fork of conversation history. |
| **`/rewind`** | Explicitly "not yet implemented" in dispatch — shows message to use `/clear` instead. |

### MEDIUM PRIORITY

| Gap | Details |
|-----|---------|
| **`/add-dir` in TUI** | `--add-dir` CLI flag exists, but `/add-dir` TUI dispatch says "not yet supported in the TUI". File context expansion does not happen at runtime. |
| **`/permissions` overlay** | No interactive permissions table — shows a text message redirecting to the CLI. |
| **`/mcp` in-TUI overlay** | Text redirect to CLI commands only. No live MCP server manager panel inside the TUI. |
| **`/memory` editor** | Shows config path only — no editor launch, no inline editing. |
| **`/hooks` editor** | Shows config path only — no editor launch, no inline JSON editor. |
| **Auto-update** | `commands/update.rs` exists but just prints current version — no download/self-replace logic. |

### LOW PRIORITY

| Gap | Details |
|-----|---------|
| **`/plan` mode** | Returns false (forwards to AI as plain text). No dedicated plan-mode agent config, guardrails, or separate system prompt. JS has a distinct plan mode with tool restrictions. |
| **`/ide` protocol** | Shows info text only. No real VS Code / JetBrains socket handshake. |
| **`/terminal-setup`** | Shows info text only. No shell keybinding injection (.zshrc, .bashrc). |
| **`/upgrade`, `/desktop`, `/voice`** | Stubs — open browser or show "not implemented". |
| **`/doctor` depth** | Checks git + config dir. Missing: API connectivity ping, auth validity probe, MCP server health checks. |
| **`/init` depth** | Creates a blank template. JS `/init` analyzes the project (package.json, Cargo.toml, etc.) and generates a pre-filled CLAUDE.md. |

---

## Summary

The Rust version is **far more complete than previously assessed**. The primary functional gap
blocking enterprise users is the absence of **Bedrock / Vertex provider support**.

All other gaps are quality / depth improvements rather than missing core features.

**Recommended next sprints:**

1. **Bedrock + Vertex routing** — add provider enum to `claude-api`, route `base_url` per provider
2. **Real `/plan` mode** — separate system prompt + no-tool-execution guardrails
3. **`/add-dir` TUI wiring** — CLI flag already exists, just needs TUI integration
4. **Conversation rewind** — snapshot + restore conversation history by index
5. **Auto-update** — download binary + self-replace from GitHub releases
6. **`/effort` wiring** — pass `budget_tokens` to API when effort level is set
7. **Richer `/init`** — project analysis to pre-filled CLAUDE.md
