# TUI E2E Audit — Issues Report

**Date:** 2026-03-18
**Binary:** `target/debug/clauderust`
**Test session:** `tui-e2e-test` (tmux, 220×50)

---

## Phase A — Static Checks

| Check | Result |
|-------|--------|
| `cargo build` | PASS — zero errors, 1 pre-existing warning (`dead_code` in `claude-tui`) |
| `cargo test` | PASS — all 199 tests passed, 0 failed |
| `cargo clippy` | PASS — no errors; pre-existing `collapsible_if` warnings in other crates, none in changed files |

---

## Phase B — Code Audit

### Issue 1 — CRITICAL (FIXED): Autocomplete popup renders empty

**File:** `crates/claude-tui/src/autocomplete.rs`
**Status:** FIXED
**Root cause:**
`AutocompleteWidget::render()` used `(inner_h + 2).min(area.height)` to cap popup height. The `area` passed from `draw()` was `layout.input` (the input widget rect), which has `height = 3` (borders + 1 row). This made `popup_height = 3`, `inner = block.inner(popup)` had height 1, and `max_visible = 1/2 = 0`. Zero items were rendered.

**Fix:** Replaced `min(area.height)` with a fixed constant `MAX_POPUP_HEIGHT = 16` in `autocomplete.rs`. The popup can now grow to 16 rows regardless of the input widget height.

**Evidence:**
- Before fix: popup border showed but inner area was empty.
- After fix: popup shows up to 6 commands with command name + description.

---

### Issue 2 — CRITICAL (FIXED): Registry skills never shown in autocomplete

**Files:** `crates/claude-tui/src/autocomplete.rs`, `crates/claude-tui/src/app.rs`, `crates/claude-cli/src/repl.rs`
**Status:** FIXED
**Root cause:**
`AutocompleteState::new(&prefix)` only used the static `SLASH_COMMANDS` array. The `load_from_registry()` method existed but was never called from the live code path.

**Fix:**
1. Added `new_with_extra(prefix, extra: &[(String, String)])` constructor to `AutocompleteState`. Updated `filter_with_extra()` to merge static commands with registry skills (deduplicating).
2. Added `extra_commands: Vec<(String, String)>` field to `AutocompleteState` so that `update_filter()` retains the extra items.
3. Added `skill_items: Vec<(String, String)>` field to `App`.
4. Added `App::set_skill_items()` method to let the caller inject registry skills.
5. In `repl.rs`, after `App::new()`, called `register_builtin_skills()` and passed the invocable skill items to `app.set_skill_items()`.
6. Changed the autocomplete trigger in `handle_key()` to use `AutocompleteState::new_with_extra(&prefix, &self.skill_items)`.

**Evidence:** Autocomplete popup shows static commands with filtering, navigation (Up/Down arrows), and Tab/Enter selection all working.

---

## Phase C — Live tmux Testing

### Startup
- TUI renders correctly: header, welcome screen, status bar, input box.
- No errors in `stderr` log.

### Slash autocomplete (`/`)
- Before fix: popup appeared but contained no items.
- After fix: popup shows 6 items (compact, commit, commit-push-pr, simplify, batch, loop) with ▶ selection marker.

### Slash autocomplete filter (`/co`)
- Shows `/compact`, `/commit`, `/commit-push-pr`, `/config` — correct prefix filtering.

### Navigation (Down key)
- Selection moves from first item to third item after 2 Down presses — correct.

### Tab selection
- `/commit-push-pr` selected via Tab → input field updated to `/commit-push-pr`, popup dismissed — correct.

---

## Phase D — Other Audit Findings (no bugs found)

### `app.rs` — AppMode variants
All 11 `AppMode` variants have both `draw()` logic and event handler coverage:
- `Input`, `Streaming`, `PermissionPrompt`, `ToolExecution`, `Settings`, `ModelPicker`, `ThemePicker`, `HistorySearch`, `TodoPanel`, `DiffDialog`, `Transcript`, `Autocomplete` — all covered.

### State set/cleared correctly
- `mode = AppMode::Streaming` → cleared on `AssistantDone` or `Error` → `AppMode::Input`. ✓
- `mode = AppMode::ToolExecution` → cleared on next `AssistantDone` or `Error`. ✓
- `permission = Some(...)` → cleared in `resolve_permission()`. ✓
- `autocomplete = Some(...)` → cleared on Esc, Tab, Enter, or when filter yields no suggestions. ✓
- `diff_dialog = Some(...)` → cleared on accept/reject/close. ✓

### `input.rs` — vim mode, history navigation
- Vim normal/insert mode toggle (`Esc` to normal, `i`/`a`/`A`/`I` to insert). ✓
- History prev/next (Up/Down or Alt+Up/Down). ✓
- Backspace across lines. ✓
- All 10+ tests passing.

### `diff.rs` — diff display
- `FileDiff::widget()` uses `similar` crate for proper unified diff.
- Diff lines rendered with `+`/`-`/` ` prefix and color. ✓

### `permission.rs` — permission dialog
- 4-button dialog (Yes/No/Always/Deny always). ✓
- Tab/Left/Right navigation, Enter confirm, Esc deny. ✓
- Explanation panel (Ctrl+E) with tool JSON and matched rule. ✓

### `output.rs` — streaming rendering
- `append_streaming()` updates last Assistant message in place. ✓
- `finish_streaming()` clears buffer. ✓
- `tick_spinner()` advances `ToolProgress` spinner frames. ✓

### `status.rs` — status bar
- All 11 AppModes handled in the mode string match. ✓
- Flash message expiry via `Instant`. ✓
- 529 overload indicator. ✓

### `layout.rs` — layout correctness
- 5-zone layout: header(1), output(min 1), separator(1), status(1), input(dynamic). ✓
- Input height clamped to [3, 40% of terminal height]. ✓

### `keybindings.rs` — action coverage
- All `Action` enum variants (Submit, Cancel, Quit, Exit, …, PushToTalk) have keybinding entries in the default set.

---

## Blocked / Not Fixed

### DiffDialog accept/reject response not sent to agent
- When user accepts/rejects a diff, `diff_dialog.accepted` is set but **no channel message is sent back to the agent** to complete the file write. There is no `diff_approval_tx` channel.
- This is a pre-existing architectural gap — `FileEditProposal` is sent from agent to TUI, but there is no return path. The feature needs a new channel type added to `AgentEvent` / `repl.rs`. Documenting as blocked; needs agent-layer work.

---

## Regression Check

```
cargo build   → Finished dev [unoptimized + debuginfo]  — 0 errors
cargo test    → 199 tests, 0 failed
cargo clippy  → 0 errors
```

---

## Summary of Changes

| File | Change |
|------|--------|
| `crates/claude-tui/src/autocomplete.rs` | Fixed popup height cap; added `new_with_extra()`, `filter_with_extra()`, `extra_commands` field |
| `crates/claude-tui/src/app.rs` | Added `skill_items` field; `set_skill_items()` method; updated autocomplete trigger to use `new_with_extra()` |
| `crates/claude-cli/src/repl.rs` | Import `register_builtin_skills`; build skill list after `App::new()` and pass via `set_skill_items()` |
