# Lessons Learned: Claude Code Rust Parity Sprint

**Date:** 2026-03-18

## What worked well

### Parallel agent swarms
- 5 agents running simultaneously cut wall time by ~5x vs sequential
- Non-overlapping file assignment is critical — plan it before launching
- `isolation: "worktree"` parameter prevents git conflicts between agents
- Agents write to absolute paths in the main repo regardless of worktree isolation — changes land in master working tree automatically

### Spec-driven development
- Requirements → Design → Tasks decomposition forced clear scope boundaries
- `.kiro/specs/` directory as single source of truth for each feature domain
- Master plan with scope boundaries table prevented agents from stepping on each other

### Pre-flight git commit
- Must have a HEAD commit before using `isolation: "worktree"` — fails with "git rev-parse failed" otherwise
- Stage and commit everything before launching a swarm

## What to improve

### Agent output file paths
- Agents don't self-report their worktree branch in their result text
- Future: instruct agents to print their branch name at the end of their response

### Dependency conflicts
- Multiple agents adding overlapping fields (e.g. `token_saver`, `mcp_manager`) to the same struct caused minor collision — one agent fixed the other's work
- Solution: pre-allocate struct fields before launching agents, or assign one "struct owner" per struct

---

## Sprint v0.12.0: AG-UI Protocol + Dioxus Frontend (2026-03-18)

### What worked well

#### WASM/native type boundary
- Creating a separate `crates/claude-ui/src/types.rs` that mirrors `ag_ui_types.rs` is the correct pattern for sharing types between a native crate (claude-core with axum/TLS) and a WASM crate (claude-ui)
- Never import native-only crates into WASM targets — axum, tokio full, TLS crates all fail to compile for `wasm32-unknown-unknown`

#### Dioxus 0.6 signal patterns
- `Signal<T>` requires `T: Clone + PartialEq` for component props — always add `#[derive(Clone, PartialEq)]` to state structs passed as props
- Closures that mutate state must be declared `let mut closure = move || {}` — cannot call immutable closures in event handlers

#### uuid + chrono WASM
- `uuid` requires `features = ["v4", "js"]` for WASM randomness via `getrandom`
- `chrono` requires `features = ["wasmbind"]` for WASM time via `js-sys`
- `getrandom` requires `features = ["js"]` explicitly as a transitive dep

### What to improve

#### Rust 2024 edition unsafe env var mutation
- `std::env::set_var` and `std::env::remove_var` are `unsafe` in Rust edition 2024 — all test code using them must wrap in `unsafe {}` blocks
- This is a footgun when copying tests from older Rust code — check edition in `Cargo.toml` before writing env mutation tests

#### Agent worktree file drift
- Agent C (Dioxus) wrote files to its own worktree branch, not the main repo — discovered only when reviewing "remaining tasks"
- Fix: always check `git status` after collecting agent results; manually `cp` files from agent worktrees that weren't auto-applied

#### SSE + axum streaming
- Use `tokio::sync::mpsc::unbounded_channel` for the SSE sender/receiver pair — bounded channels risk deadlock if the consumer is slow
- `axum::response::sse::Sse::new()` takes a `Stream` — wrap with `tokio_stream::wrappers::UnboundedReceiverStream`

### Build verification per agent
- Each agent ran `cargo build` in its worktree, but those builds may not reflect changes from other agents
- Final `cargo build` in master is the real gate — always run it after merging all worktrees

### Memorix not always available
- MCP server tools (memorix) may not be available in all sessions
- Fall back to file-based memory (`/Users/.../.claude/projects/.../memory/`) when MCP is unavailable

## Key technical discoveries

- `read.rs`, `edit.rs` already had binary detection and CRLF — re-verified rather than re-implemented
- `events.rs` already had `TurnStarted` — TTFT agent only needed to wire up timing
- `ignore` crate was already in workspace deps (used by grep) — no new dep needed for glob
- P-256 / DPoP: use `p256::elliptic_curve::rand_core::OsRng` directly to avoid `rand_core` version mismatch with workspace `rand = "0.9"`
- `tracing-subscriber` `with_writer(file)` works with a plain `std::fs::File` (blanket `MakeWriter` impl for `Write + 'static`) — useful for redirecting logs away from raw-terminal TUI
- tmux `capture-pane` includes scrollback history by default — old corrupted terminal content persists until the session is killed; use `kill-session` + fresh session for a clean baseline
- ratatui only redraws its own owned area — text written to stderr before or during the TUI lingers in the terminal scrollback and is visible in `capture-pane` output even after the TUI re-renders
- axum `extract::ws` (server-side WS) does not depend on `tokio-tungstenite`; use `tokio-tungstenite` only on the client (viewer) side — no version conflict
- `broadcast::channel` capacity should be `buffer_size * 2` to reduce lag for slow viewers — standard rxed pattern
- Circular dependency avoidance: `claude-core` must not depend on `claude-tui`; define shared enums (e.g. `PermissionResponse`) in the lower crate and convert at the CLI boundary
- `serde(flatten)` + `serde(tag)` on nested enums produces duplicate `"type"` keys on the wire — integration tests should check raw JSON strings rather than attempting typed deserialization of flattened relay envelopes
- Port 0 in `TcpListener::bind` → OS assigns a free port; essential for parallel integration tests that would otherwise race on a fixed port
- Simultaneous sequential + parallel agent runs on the same repo both converged to the same correct output — agents are largely idempotent when file ownership is clean

## A2A + Bundle Sprint (2026-03-18)

### Worktree isolation: files go to worktree, not main repo
- Agents with `isolation: "worktree"` write to their own git branch — changes do NOT auto-land in the main working tree
- Must manually `cp` key files from each worktree after the swarm completes
- Lesson: always note the `worktreePath` from each agent result and copy selectively

### Stub vs full implementation ownership
- When Agent A creates a stub and Agent B replaces it, Agent B's worktree has the full version — copy Agent B's file, not the main repo stub
- Check `wc -l` on both versions before deciding which to copy

### Cross-crate deps: prefer existing patterns over new crates
- `dirs::home_dir()` required adding `dirs = "5"` to workspace, but `claude_config::dirs::claude_dir()` already exists and does the same thing — zero new dep needed
- Always `grep -r` existing crates before adding a new dependency

### cargo-zigbuild for cross-compilation
- `cargo zigbuild` produces musl-static Linux binaries and Windows GNU binaries from macOS without Docker
- Requires `brew install zig` + `cargo install cargo-zigbuild`; both were already present
- `aarch64-pc-windows-gnullvm` is the correct target for arm64 Windows with zigbuild (not `msvc`)

### lipo for macOS universal binary
- `lipo -create arm64_bin x86_64_bin -output universal_bin` — one command, no flags needed
- Build both targets first with `cargo build --release --target`, then lipo at the end
- Universal binary is roughly the sum of both architectures in size

## TUI Stability Fix (2026-03-18)

### Ratatui `Wrap` vs line count mismatch
- `Paragraph` with `Wrap { trim: false }` renders more visual lines than `lines.len()` — each long logical line wraps to multiple screen rows
- Using logical line count for scroll clamping means `max_scroll` is too small → user cannot scroll to see all content → TUI appears "stuck"
- Fix: compute wrapped line count using `unicode_width::UnicodeWidthStr::width()` per span, dividing by viewport width
- This is an approximation (ratatui does word-boundary wrapping) but close enough for scroll bounds

### u16 scroll overflow
- `scroll_offset: u16` maxes at 65535 — easily exceeded in long conversations with tool output
- Upgrade to `u32` is trivial since ratatui's `.scroll()` still takes `u16` but we clamp before passing

### Streaming watchdog pattern
- If `AssistantDone` event never arrives (network drop, agent crash), TUI stays in `Streaming` mode forever with no user feedback
- Track `last_agent_event: Option<Instant>` and check elapsed time on each tick — show flash hint after 30s of silence
- Reset timestamp on every agent event; clear on `AssistantDone`
