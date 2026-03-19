# Release Summary v0.12.13

## 5W1H Summary

### What
Fixed 6 critical TUI issues affecting response rendering, keyboard input, autocomplete, and tool output display.

### Why
- Response rendering was stuck because `AgentEvent::Completed` was filtered out in the bridge task
- Users couldn't type during long-running tool execution
- Slash command autocomplete only worked with Tab, not Enter
- Tool read showed full content instead of just line count
- Tool edit/write lacked visual diff with colors

### When
2026-03-20

### Where
- `crates/claude-cli/src/repl.rs` - bridge event forwarding
- `crates/claude-tui/src/app.rs` - keybinding handling
- `crates/claude-tui/src/keybindings.rs` - streaming mode bindings
- `crates/claude-tui/src/output.rs` - diff rendering

### Who
Developer fixing TUI usability issues for clauderust v0.12.13

### How
1. Forward `AgentEvent::Completed` as `TuiAgentEvent::AssistantDone` in bridge
2. Add 50ms delay before bridge abort to flush pending events
3. Add `i` key binding for input mode during `ToolExecution`
4. Add space after slash command insertion for argument typing
5. Implement `render_diff_text()` with colored unified diff
6. Filter tool read output to line count only

## Steps Taken

1. Identified root cause: `Completed` event filtered in bridge task
2. Fixed event forwarding in `repl.rs`
3. Added flush delay before bridge abort
4. Added keyboard input handling during tool execution
5. Fixed autocomplete Enter key and text input
6. Implemented colored diff view for edit/write tools
7. Built and tested macOS universal binary
8. Updated CHANGELOG.md
9. Created release branch, commit, PR

## Token Usage Estimate

| Phase | Tokens |
|-------|--------|
| Analysis | ~2,000 |
| Code fixes | ~8,000 |
| Build/test | ~1,000 |
| Documentation | ~500 |
| **Total** | **~11,500** |

## Lessons Learned

1. **Event forwarding matters**: Filtering events in bridge tasks can cause silent failures. Always verify end-to-end event flow.

2. **Race conditions in async**: Aborting tasks before flushing can lose events. Add explicit delays or use proper synchronization.

3. **TUI state management**: `dirty` flags must be set consistently across all state changes for proper rendering.

4. **User experience details**: Small things like Enter key support and space after autocomplete matter for usability.

5. **Visual feedback**: Colored diffs make tool operations much clearer than plain text output.

## Files Changed

- `crates/claude-cli/src/repl.rs` - bridge event forwarding + flush delay
- `crates/claude-tui/src/app.rs` - autocomplete space, tool execution input
- `crates/claude-tui/src/keybindings.rs` - streaming mode `i` key
- `crates/claude-tui/src/output.rs` - diff rendering implementation
- `CHANGELOG.md` - release notes

## Build Output

```
dist/mac/clauderust-v0.12.1-macos-universal.tar.gz (18MB)
SHA256: 85f988db007fe4e1528a0bf46899ddffc29aea39c6d946a0dbb118a42aa2c74e
```
