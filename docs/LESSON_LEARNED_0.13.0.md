# Lesson Learned - v0.13.0 TUI Fix

## Problem
Agent responses caused TUI to freeze with spinner running forever. Second+ conversation turns didn't render.

## Root Cause
Event bridge in `repl.rs` was filtering out `AgentEvent::TurnCompleted`:
```rust
// BEFORE (broken):
AgentEvent::TurnCompleted { .. } => continue,  // Filtered out!
AgentEvent::Completed { .. } => TuiAgentEvent::AssistantDone,  // Never reached
```

The agent sends `TurnCompleted` after each turn, but we were only handling `Completed` (which is sent at session end). This meant:
- `AssistantDone` never sent to TUI
- Spinner kept spinning
- Mode stayed in `Streaming`
- Input frozen

## Solution
```rust
// AFTER (fixed):
AgentEvent::TurnCompleted { .. } | AgentEvent::Completed { .. } => {
    let _ = bridge_tui_tx.send(TuiAgentEvent::AssistantDone);
    continue;
}
```

## Key Insights

### 1. Event Flow Matters
- Agent → Bridge → TUI event chain must be complete
- Filtering events silently breaks UI state machines
- Always trace full event path when debugging UI freezes

### 2. State Machine Reset
TUI needs explicit state reset:
```rust
AgentEvent::AssistantDone => {
    self.mode = AppMode::Input;  // Reset mode
    self.status.mode = AppMode::Input;
    self.output.scroll_to_bottom();  // Reset scroll
    self.output.finish_streaming();  // Finalize message
}
```

### 3. Test Multiple Turns
- First turn worked (lucky - initial state)
- Second+ turns failed (state corruption)
- Always test conversation flow, not just single exchanges

### 4. Version Commands Are Essential
- Users need to verify they have latest build
- `/version` + `/status` should be first commands implemented
- Include in smoke tests

## Prevention

### For Future Event Handling
1. Log filtered events at debug level
2. Add TUI state machine diagram
3. Write integration test: "multiple conversation turns"
4. Add timeout warning: "no AssistantDone after 30s"

### For Event Bridge Patterns
```rust
// Template for event bridging:
match event {
    // Forward to TUI
    Event::X => TuiEvent::Y,
    
    // Signal completion (don't filter!)
    Event::Done => {
        tx.send(TuiEvent::Done);
        continue;
    }
    
    // Internal only (log for debugging)
    Event::Internal => {
        debug!("internal event: {:?}", event);
        continue;
    }
}
```

## Time Spent
- Debugging: 45 min
- Fixing: 15 min
- Testing: 20 min
- Total: ~80 min

## Impact
- Blocking bug fixed
- User experience restored
- Version tracking added
