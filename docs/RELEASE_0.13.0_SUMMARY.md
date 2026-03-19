# Release v0.13.0 Summary (5W1H)

## What
- Fixed TUI stuck loading/spinner issue after agent responses
- Added `/version` command for version info display
- Fixed agent turn completion event handling (`TurnCompleted` → `AssistantDone`)
- Improved `/status` command with version, model, session info
- Fixed autocomplete popup for slash commands
- Enabled multiple conversation turns

## Why
- Agent was stuck in loading state after first response
- Spinner kept spinning, UI became unresponsive
- Users couldn't see version info easily
- Slash command autocomplete wasn't showing dropdown
- Second+ conversation turns didn't render responses

## When
- 2026-03-20
- Development session: ~2 hours
- Build time: ~50s (release)

## Where
- `crates/claude-cli/src/repl.rs` - Event bridge fix
- `crates/claude-tui/src/app.rs` - AssistantDone handler
- `crates/claude-tui/src/slash.rs` - Version command
- `crates/claude-tui-v2/` - TUI v2 improvements (not bundled)

## Who
- Developer: hoangoiso
- Target users: claude-rust CLI users on macOS

## How
1. Identified `AgentEvent::TurnCompleted` wasn't bridged to TUI
2. Added explicit `AssistantDone` send on `TurnCompleted` and `Completed` events
3. Added `/version` slash command handler
4. Fixed TUI state reset in `handle_agent_event`
5. Built universal macOS binary (arm64 + x86_64)
6. Deployed to `~/bin/clauderust`

## Token Usage
- Estimated: ~50K tokens (analysis + fixes + testing)
- Model: claude-sonnet-4-6

## Files Changed
- `Cargo.toml` - Version bump 0.12.1 → 0.13.0
- `crates/claude-cli/src/repl.rs` - Event bridge fix
- `crates/claude-tui/src/app.rs` - AssistantDone handler
- `crates/claude-tui/src/slash.rs` - Version command
- `crates/claude-tui/src/output.rs` - Auto-scroll fix
- `crates/claude-tui-v2/*` - TUI v2 WIP (not bundled)

## Testing
- ✅ `/version` displays v0.13.0
- ✅ `/status` shows version, model, session
- ✅ Agent responses render correctly
- ✅ Spinner stops after response complete
- ✅ Multiple conversation turns work
- ✅ Autocomplete shows on `/` input
