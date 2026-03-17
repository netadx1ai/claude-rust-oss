# JS vs Rust Core Gaps Analysis

Comparison of the actual JS agent loop implementation against the Rust port,
covering the agent loop, SSE streaming, tool dispatch, compaction, and retry
logic.

---

## 1. Agent Loop Exit Conditions

| Exit reason (JS)          | JS location (VuY)                | Rust `ExitReason`         | Status |
|---------------------------|----------------------------------|---------------------------|--------|
| `completed`               | Line 376131 (no tool_use, stop hooks pass) | `Completed`              | OK |
| `aborted_streaming`       | Line 376035 (abort signal during stream) | `AbortedStreaming`       | OK |
| `aborted_tools`           | Line 376201 (abort signal during tool exec) | `AbortedTools`           | PARTIAL -- Rust returns `AbortedStreaming` from the top-of-loop abort check but does NOT have a dedicated `aborted_tools` path after tool execution. The `execute_tools` silently skips aborted tools rather than returning a distinct exit reason. |
| `max_turns`               | Line 376268 (turnCount > maxTurns) | `MaxTurns`               | OK |
| `blocking_limit`          | Line 376891 (token estimate >= blocking limit) | `BlockingLimit`          | OK |
| `stop_hook_prevented`     | Line 376111 (Wqq returns preventContinuation) | `StopHookPrevented`      | OK |
| `model_error`             | Line 376021 (catch block)        | `ModelError(String)`      | OK |
| `prompt_too_long`         | Line 376079 (reactive compact fails) | `PromptTooLong`          | OK |
| `hook_stopped`            | Line 376204 (hook_stopped_continuation during tool dispatch) | `HookStopped(String)`    | PARTIAL -- Rust fires `HookStopped` only from the `EndTurn` stop-hook path, not from tool dispatch hooks. |
| **`image_error`**         | Line 376017 (`C06` or `Sd` exception) | **MISSING**              | GAP -- Rust has no `ImageError` exit reason. Image/PDF errors are lumped into `ModelError`. |

### Summary
- **9/10** exit reasons present.
- `image_error` is missing as a distinct variant.
- `aborted_tools` vs `aborted_streaming` distinction is blurred in Rust.

---

## 2. Agent Loop Continue Conditions

| Continue reason (JS)                  | JS location       | Rust handling          | Status |
|---------------------------------------|--------------------|------------------------|--------|
| `next_turn` (tool use -> continue)    | Line 376282        | Implicit loop continue after `ToolUse` match arm | OK |
| `reactive_compact_retry`              | Line 376072        | `continue` after reactive compaction in stream error handler | OK |
| `max_output_tokens_recovery`          | Line 376098        | `MaxOutputTruncated` arm with recovery counter and continue | OK |
| `stop_hook_blocking`                  | Line 376125 (blocking errors injected, loop continues) | **MISSING** | GAP -- Rust treats stop-hook blocking as a terminal `HookStopped` exit. The JS injects the blocking errors as messages and continues the loop, giving the model a chance to address the hook's objections. |

### Summary
- **3/4** continue conditions present.
- `stop_hook_blocking` continue (re-query with blocking errors) is missing -- this is a significant behavioral difference.

---

## 3. Max Output Recovery: Resume Message

**JS (line 376084):**
```
"Output token limit hit. Resume directly -- no apology, no recap of what you were doing. Pick up mid-thought if that is where the cut happened. Break remaining work into smaller pieces."
```

**Rust (agent_loop.rs line 430-432):**
```
"Your response was cut off because it reached the maximum output length. Please continue exactly where you left off."
```

**Status: DIFFERENT** -- The Rust message is much weaker. The JS version explicitly tells the model:
1. No apology / no recap
2. Pick up mid-thought
3. Break remaining work into smaller pieces

The JS also marks it as `isMeta: true` (synthetic, not shown in transcript), while Rust uses `push_synthetic` which is correct.

**JS recovery limit:** `vuY = 3` (line 376289)
**Rust recovery limit:** `MAX_OUTPUT_RECOVERY_LIMIT = 3` -- OK, matches.

---

## 4. Stop Hooks (Wqq equivalent)

**JS behavior (Wqq, line 375512):**
1. Runs after model returns with no `tool_use` blocks
2. Calls `BF8()` which runs Stop hooks in the configured permission mode
3. If a hook returns a blocking error: creates a meta message with the error and returns `blockingErrors` array
4. The caller then injects these errors into messages and continues the loop (`stop_hook_blocking`)
5. If `preventContinuation` is set: returns `stop_hook_prevented`
6. Also handles non-blocking hook output (stdout/stderr) as attachments

**Rust behavior (agent_loop.rs lines 349-369):**
1. Runs `hook_runner.run_hooks(HookType::Stop, ...)` after `EndTurn`
2. If any result `is_blocking()`: immediately returns `HookStopped`
3. Otherwise returns `Completed`

**Gaps:**
- **No `stop_hook_blocking` continue path** -- JS gives the model a chance to fix whatever the hook objected to; Rust terminates immediately.
- **No `preventContinuation` vs `blockingErrors` distinction** -- JS differentiates between "prevent completely" and "give feedback for retry".
- **No hook output forwarding** -- JS yields hook stdout/stderr as attachment messages; Rust discards hook output.
- **No `stopHookActive` tracking** -- JS tracks whether stop hooks are active to avoid re-triggering them recursively.

---

## 5. Streaming Tool Execution (Pi6)

**JS behavior (Pi6, line 375131):**
- When `streamingToolExecution` gate is enabled, tools start executing during streaming (before `message_stop`)
- `Pi6.addTool()` is called as each `tool_use` content block completes during the stream
- Tools that are concurrency-safe execute immediately in parallel
- Sequential tools wait for prior tools to finish
- `getCompletedResults()` yields results during streaming
- `getRemainingResults()` collects anything left after streaming ends
- Has sibling abort controller so one tool failure can cancel others
- Tracks `hasErrored` state and creates synthetic error messages for canceled siblings

**Rust behavior:**
- **MISSING** -- No streaming tool execution at all.
- Tools only execute after the entire stream completes (in the `ToolUse` match arm).
- This is a significant performance gap -- the JS version can start executing Read, Grep, Glob etc. as soon as each tool_use block finishes streaming, while the Rust version waits for the entire response.

---

## 6. Tool Dispatch Concurrency Grouping (qbY algorithm)

**JS (qbY, line 370587):**
```js
// Groups consecutive concurrency-safe tools into batches.
// A sequential tool breaks the current batch.
// Uses reduce to build [{isConcurrencySafe: bool, blocks: [...]}]
A.reduce((K, Y) => {
    let isSafe = tool.isConcurrencySafe(parsedInput);
    if (isSafe && K[K.length-1]?.isConcurrencySafe)
        K[K.length-1].blocks.push(Y);  // extend current concurrent batch
    else
        K.push({isConcurrencySafe: isSafe, blocks: [Y]});
    return K;
}, [])
```

**Rust dispatch.rs `group_tool_uses()` (line 148):**
```rust
// Groups consecutive concurrent-safe tools; each sequential tool
// becomes its own Sequential group.
for tu in tool_uses {
    if is_concurrent(name, input) {
        current_concurrent.push(tu);
    } else {
        if !current_concurrent.is_empty() {
            groups.push(Concurrent(take(&mut current_concurrent)));
        }
        groups.push(Sequential(vec![tu]));
    }
}
```

**Status: CORRECT** -- The Rust algorithm correctly mirrors the JS grouping logic: consecutive concurrent-safe tools are batched, each sequential tool breaks the batch. One minor difference: JS uses `isConcurrencySafe` from validated/parsed input, while Rust calls `is_concurrency_safe()` on the raw JSON input.

**Rust agent_loop.rs `execute_tools()` (line 496):**
This is a SECOND implementation that does NOT use dispatch.rs's `group_tool_uses()`. Instead it does a simple concurrent/sequential partition (not preserving consecutive grouping). This means:
- If tools come in order [Read, Bash, Read], the dispatch.rs version correctly runs: `[Read] concurrent`, then `[Bash] sequential`, then `[Read] concurrent`.
- But agent_loop.rs's `execute_tools()` would run: `[Read, Read] concurrent`, then `[Bash] sequential` -- **incorrect ordering**.

**GAP:** `agent_loop.rs` has its own tool execution that doesn't use `dispatch.rs` and has incorrect grouping. The dispatch.rs file exists but isn't wired into the main loop.

---

## 7. SSE Streaming

### Event Types

| SSE event type        | JS handler | Rust `StreamEvent` variant | Status |
|-----------------------|------------|---------------------------|--------|
| `message_start`       | Yes        | `MessageStart`            | OK |
| `content_block_start` | Yes        | `ContentBlockStart`       | OK |
| `content_block_delta` | Yes        | `ContentBlockDelta`       | OK |
| `content_block_stop`  | Yes        | `ContentBlockStop`        | OK |
| `message_delta`       | Yes        | `MessageDelta`            | OK |
| `message_stop`        | Yes        | `MessageStop`             | OK |
| `ping`                | Yes        | `Ping`                    | OK |
| `error`               | Yes        | `Error`                   | OK |

All 8 event types handled. Unknown events gracefully degrade to `Ping`.

### Delta Types

| Delta type         | JS handler | Rust `Delta` variant     | Status |
|--------------------|------------|--------------------------|--------|
| `text_delta`       | Yes        | `TextDelta`              | OK |
| `input_json_delta` | Yes        | `InputJsonDelta`         | OK |
| `thinking_delta`   | Yes        | `ThinkingDelta`          | OK |
| `signature_delta`  | Yes        | `SignatureDelta`         | OK |
| **`citations_delta`** | Yes     | **MISSING**              | GAP |

**GAP:** `citations_delta` is handled in JS (line 133946, 134025, etc.) but is not present in the Rust `Delta` enum. If the API returns citations, Rust will hit the `_ => trace!("Mismatched delta type")` fallback and silently drop citation data.

### Usage Merging

**JS:** Merges `message_start.usage` (input_tokens, cache tokens) with `message_delta.usage` (output_tokens).

**Rust (`ContentBlockAccumulator`):**
- Line 509: `self.usage = message.usage.clone()` on `MessageStart`
- Line 590: `self.usage.output_tokens = usage.output_tokens` on `MessageDelta`
- Also has a separate `UsageAccumulator` used in `turn.rs`

**Status: OK** -- The Rust approach correctly initializes from `message_start` and updates `output_tokens` from `message_delta`.

### TTFT (Time to First Token) Tracking

**JS:** Tracks TTFT with timestamps in the streaming handler.

**Rust:** **MISSING** -- No TTFT tracking anywhere in the streaming or turn processing code.

### Stream Watchdog

**JS:** Has idle warning (default ~20s) and idle timeout (default ~60s) with telemetry.

**Rust:** Has 30s warning and 60s timeout in `SseParserState`. **OK but timing differs** (JS uses 20s warning, Rust uses 30s).

---

## 8. Retry Logic

### Retryable Status Codes

| Code | JS behavior | Rust behavior | Status |
|------|-------------|---------------|--------|
| 429  | Retryable   | Retryable     | OK |
| 500  | Retryable   | Retryable     | OK |
| 503  | Retryable   | Retryable     | OK |
| 529  | Retryable   | Retryable     | OK |

### 529 Overload Handling with Consecutive Tracking

**JS:**
- Tracks `initialConsecutive529Errors` passed into the call
- After N consecutive 529s, throws `f56` (ModelFallbackError) which triggers model fallback
- Has "Repeated 529 Overloaded errors" as a specific error message (`QT8`)
- Has separate "capacity off switch" message (`J56`)
- Exposes `repeated_529` error classification

**Rust:**
- `RetryWrapper` tracks `consecutive_failures` locally within a single `create_message_stream` call
- After `fallback_after_failures` (default 2), switches to fallback model
- **No `consecutive_529` tracking across calls** -- the counter resets each invocation
- **No distinction between 529 and other retryable errors** in consecutive tracking

**GAP:** JS tracks 529s specifically and across calls (via `initialConsecutive529Errors`). Rust lumps all failures together and resets per-call.

### Model Fallback After N Consecutive 529s

**JS:**
- `f56` (ModelFallbackError) thrown after repeated 529s
- Caught in VuY loop (line 375991): resets state, switches model, continues
- Emits `tengu_model_fallback_triggered` telemetry

**Rust:**
- Model fallback is in `RetryWrapper` (line 199-214)
- Switches `request.model` to `config.model_fallback` after `fallback_after_failures` consecutive failures
- Emits `RetryStatus::FallingBackToModel`

**Status: PARTIAL** -- Rust has model fallback but it operates at a different layer (inside retry wrapper vs. thrown up to the agent loop). The JS version resets all streaming state (messages, tool results, Pi6 streamer), while Rust just changes the model in the request.

### Non-Streaming Fallback on Stream Failure

**JS:**
- `onStreamingFallback` callback (line 375919): sets `Z6 = true`
- When set, tombstones all messages from the failed stream attempt
- Retries with the same model but the SDK internally falls back to non-streaming

**Rust:**
- `create_message_with_fallback()` (line 342): tries streaming, falls back to non-streaming on error
- `non_streaming_fallback` config flag controls this

**Status: OK** -- Both have non-streaming fallback, though the JS version's tombstoning of orphaned messages is more thorough.

### Abort Signal Respect

**JS:** Checks `signal.aborted` and `signal.reason` throughout, with specific handling for "interrupt" reason.

**Rust:** Uses `watch::Receiver<bool>` checked via `is_aborted()` before each attempt and during backoff via `tokio::select!`.

**Status: OK** -- Both properly respect abort signals during retry backoff.

---

## 9. Compaction

### Strategies

| Strategy | JS | Rust | Status |
|----------|-----|------|--------|
| Microcompact (trim tool results) | `TG6()` equivalent | `microcompact()` | OK |
| Autocompact (threshold-based) | Threshold check + LLM summarization | `autocompact()` | OK |
| Reactive compact (prompt_too_long) | `tryReactiveCompact()` | `reactive_compact()` | OK |

### LLM-Based Summarization

**JS:** Calls the API to summarize dropped messages (TG6 function).

**Rust:** Has `generate_summary()` (line 237) that calls the API with a dedicated summarization prompt. Falls back to placeholder on failure.

**Status: OK** -- Both use LLM summarization with placeholder fallback.

### Differences

1. **Rust summarization model** defaults to `claude-sonnet-4-20250514` (hardcoded in `CompactionConfig::default()`). JS uses whatever model the compaction module is configured with.
2. **Rust `microcompact`** trims tool results > 200 chars. JS threshold may differ.
3. **Rust `autocompact`** tries microcompact first, then full LLM summarization. This matches JS.
4. **Custom instructions** for `/compact <instructions>` are supported in Rust via `custom_instructions` field.

---

## 10. Critical Gap Summary

### High Priority

| # | Gap | Impact |
|---|-----|--------|
| 1 | **No streaming tool execution (Pi6)** | Performance: tools wait for full response before starting. On multi-tool turns with slow tools, this adds significant latency. |
| 2 | **Wrong tool grouping in `agent_loop.rs`** | Correctness: `execute_tools()` partitions rather than groups consecutively, breaking execution order guarantees. Should use `dispatch.rs`'s `group_tool_uses()`. |
| 3 | **Missing `stop_hook_blocking` continue** | Correctness: Stop hooks that return blocking errors should inject feedback and re-query, not terminate. |
| 4 | **Wrong max-output resume message** | Quality: The weaker message causes models to apologize/recap, wasting tokens. |
| 5 | **Missing `citations_delta`** | Correctness: Citation data silently dropped during streaming. |

### Medium Priority

| # | Gap | Impact |
|---|-----|--------|
| 6 | Missing `image_error` exit reason | Error UX: image/PDF errors not distinguished from general API errors. |
| 7 | No TTFT tracking | Observability: cannot measure time-to-first-token for latency monitoring. |
| 8 | No consecutive 529 tracking across calls | Reliability: model fallback may not trigger correctly for persistent overload. |
| 9 | No hook output forwarding (stdout/stderr as attachments) | UX: users don't see hook diagnostic output. |
| 10 | `aborted_tools` not distinct from `aborted_streaming` | Telemetry: cannot distinguish where abort happened. |

### Low Priority

| # | Gap | Impact |
|---|-----|--------|
| 11 | Stream watchdog timing differs (30s vs 20s warning) | Minor: slightly different idle warning threshold. |
| 12 | Non-streaming fallback doesn't tombstone orphaned messages | Minor: state cleanup on fallback less thorough. |
| 13 | `dispatch.rs` exists but isn't wired into the main loop | Code hygiene: dead code / duplicate implementation. |
