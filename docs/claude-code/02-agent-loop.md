# Claude Code v2.1.75 -- Agent Loop Deep Dive

> Reverse-engineered from the minified ESM bundle `cli.js` (12 MB, ~14,814 lines).
> Build: 2026-03-13T15:49:35Z. Internal codename: **Tengu**.

---

## Table of Contents

1. [Architecture Overview](#1-architecture-overview)
2. [Main Conversation Loop](#2-main-conversation-loop)
3. [API Call Construction](#3-api-call-construction)
4. [SSE Stream Processing](#4-sse-stream-processing)
5. [Tool Use Cycle](#5-tool-use-cycle)
6. [Turn Management](#6-turn-management)
7. [Error Handling and Retries](#7-error-handling-and-retries)
8. [Token Tracking](#8-token-tracking)
9. [Context Window Management](#9-context-window-management)

---

## 1. Architecture Overview

The agent loop is a **generator-based, iterative while(true) loop** that yields messages
to a React/Ink UI renderer. It is NOT recursive -- it uses a state object `J` that is
reassigned at the end of each iteration to carry forward the next turn's parameters.

```
                    +---------------------+
                    |   User Prompt (UI)  |
                    +----------+----------+
                               |
                               v
                    +----------+----------+
                    |     aR() wrapper    |  Entry point: tracks queued commands
                    +----------+----------+
                               |
                               v
                    +----------+----------+
                    |   VuY() main loop   |  The core while(true) agent loop
                    |   (async generator) |
                    +----------+----------+
                               |
              +----------------+----------------+
              |                |                |
              v                v                v
     +--------+------+ +------+-------+ +------+-------+
     | Microcompact  | | Autocompact  | | API Call     |
     | (bg)          | | (Aqq)        | | (HT6/GZq)   |
     +---------------+ +--------------+ +------+-------+
                                               |
                                     +---------+---------+
                                     |                   |
                                     v                   v
                              +------+------+    +-------+-------+
                              | SSE Stream  |    | Non-streaming |
                              | Processing  |    | Fallback      |
                              +------+------+    +-------+-------+
                                     |
                        +------------+------------+
                        |            |            |
                        v            v            v
                   +----+---+  +----+---+  +-----+----+
                   | text   |  | think  |  | tool_use |
                   | blocks |  | blocks |  | blocks   |
                   +--------+  +--------+  +-----+----+
                                                 |
                                                 v
                                          +------+------+
                                          | Tool Exec   |
                                          | (Qk1/ol6)   |
                                          +------+------+
                                                 |
                                                 v
                                          +------+------+
                                          | tool_result |
                                          | messages    |
                                          +------+------+
                                                 |
                                                 v
                                          +------+------+
                                          | Attachments |
                                          | (FbY/OG6)  |
                                          +------+------+
                                                 |
                                    +------------+
                                    | Next turn via J reassignment
                                    v
                              (back to top of while loop)
```

### Key Identifiers (Minified -> Meaning)

| Minified | Meaning |
|----------|---------|
| `VuY` | Main agent loop (async generator) |
| `aR` | Entry wrapper that tracks queued commands |
| `HT6` | `callModel` -- streams API call via `GZq` |
| `GZq` | Core API request construction + streaming |
| `Ff8` | VCR/recording wrapper around streaming |
| `WZq` | Non-streaming fallback API call |
| `Qk1` | Tool dispatch -- iterates tool_use blocks, calls `ol6` per tool |
| `ol6` | Single tool execution with hooks |
| `Wqq` | Stop hook executor (runs after assistant turn completes) |
| `FbY` | Attachment collector (system reminders, file changes, etc.) |
| `OG6` | Attachment yielder (async generator wrapper) |
| `Aqq` | Autocompact function |
| `bg` | Microcompact function |
| `Bg6` | Cost calculation per API call |
| `h21` | Token/cost accumulator |
| `Lz6` | Usage merger (combines message_start + message_delta usage) |
| `gZ` | Initial zero-usage object |
| `Pi6` | Streaming tool executor (concurrent tool execution) |
| `BF8` | Stop hook runner (async generator) |
| `gX1` | Retry wrapper with 529/overload handling |
| `KI` | Anthropic client constructor |
| `Y4` | `APIError` class |
| `VB` | Retry wrapper error (wraps original + retry context) |
| `f56` | Model fallback error |
| `oY` | Abort/cancel error |

---

## 2. Main Conversation Loop

### Entry Point: `aR()` (line ~4044)

```javascript
// Simplified from bundle
async function* aR(A) {
  let q = [];                           // queued command UUIDs
  let K = yield* VuY(A, q);            // delegate to main loop
  for (let Y of q) Ib(Y, "completed"); // mark queued commands done
  return K;
}
```

### The Core Loop: `VuY()` (line ~4044)

The main loop is a **`while(!0)` (while true)** loop that uses a mutable state object `J`
which is reassigned at the end of each iteration to set up the next turn.

**State object `J` fields:**

| Field | Type | Purpose |
|-------|------|---------|
| `messages` | Array | Full conversation history |
| `toolUseContext` | Object | Permission state, tools, abort controller |
| `autoCompactTracking` | Object/undefined | Tracks if compaction happened, turn counter |
| `maxOutputTokensRecoveryCount` | number | How many times max_output_tokens recovery was attempted (max 3) |
| `hasAttemptedReactiveCompact` | boolean | Whether reactive compaction was tried |
| `turnCount` | number | Incremented each iteration |
| `pendingToolUseSummary` | Promise/undefined | Async tool use summary generation |
| `stopHookActive` | boolean/undefined | Whether stop hooks injected blocking errors |
| `transition` | Object/undefined | Reason for continuing (`next_turn`, `reactive_compact_retry`, etc.) |

**Simplified loop structure:**

```javascript
async function* VuY(A, q) {
  let J = {
    messages: A.messages,
    turnCount: 1,
    // ... initial state
  };

  while (true) {
    let { messages: P, turnCount: N, ... } = J;

    // 1. Prefetch skill discovery, relevant memories
    let L = $4q(P, X);   // async memory search

    // 2. Microcompact messages (trim old tool results, etc.)
    I = (await j.microcompact(I, X, O)).messages;

    // 3. Autocompact if over threshold
    let { compactionResult: U } = await j.autocompact(I, X, ...);
    if (U) { /* yield compacted messages, reset tracking */ }

    // 4. Check blocking limit (context window nearly full)
    if (isAtBlockingLimit) return yield errorMessage;

    // 5. Stream API call
    try {
      while (n) {   // inner retry loop for model fallback
        n = false;
        for await (let y6 of j.callModel({ messages, systemPrompt, ... })) {
          // Process each streamed message
          if (y6.type === "assistant") {
            i.push(y6);  // collect assistant messages
            // Extract tool_use blocks
            let toolUses = y6.message.content.filter(b => b.type === "tool_use");
            if (toolUses.length > 0) e.push(...toolUses), j6 = true;
          }
          yield y6;  // pass to UI
        }
      }
    } catch (Z6) {
      // Error handling (see Section 7)
    }

    // 6. If NO tool_use blocks -> check stop conditions
    if (!j6) {
      // Run stop hooks (Wqq)
      let L6 = yield* Wqq(I, i, K, Y, z, X, O, V);
      if (L6.preventContinuation) return { reason: "stop_hook_prevented" };
      if (L6.blockingErrors.length > 0) {
        J = { messages: [...I, ...i, ...L6.blockingErrors], ... };
        continue;  // re-enter loop with blocking error context
      }
      return { reason: "completed" };  // EXIT: model chose to stop
    }

    // 7. Execute tools (Qk1)
    let r = K6 ? K6.getRemainingResults() : Qk1(e, i, _, X);
    for await (let Z6 of r) {
      Y6.push(...userMessages);  // collect tool_result messages
    }

    // 8. Collect attachments for next turn
    for await (let Z6 of OG6(null, t, null, q6, [...I, ...i, ...Y6], O)) {
      yield Z6;
      Y6.push(Z6);
    }

    // 9. Check maxTurns limit
    if ($ && N + 1 > $) return { reason: "max_turns" };

    // 10. Set up next iteration
    J = {
      messages: [...I, ...i, ...Y6],  // full history + new messages
      turnCount: N + 1,
      transition: { reason: "next_turn" },
      // reset recovery counters
    };
  }  // back to while(true)
}
```

### Loop Exit Conditions

The loop exits via `return` statements:

| Exit Reason | Trigger |
|-------------|---------|
| `"completed"` | Model returns `end_turn` stop_reason, no tool_use blocks |
| `"stop_hook_prevented"` | A Stop hook set `preventContinuation: true` |
| `"max_turns"` | Turn count exceeds `maxTurns` parameter |
| `"aborted_streaming"` | User pressed Ctrl+C during API streaming |
| `"aborted_tools"` | User pressed Ctrl+C during tool execution |
| `"hook_stopped"` | A tool hook stopped continuation |
| `"blocking_limit"` | Context window blocking limit exceeded |
| `"model_error"` | Unrecoverable API error |
| `"image_error"` | Image processing error |
| `"prompt_too_long"` | Prompt too long, reactive compact failed |

The loop **continues** (does not exit) when:

| Continue Reason | Trigger |
|-----------------|---------|
| `"next_turn"` | Tools were executed, need another API call |
| `"reactive_compact_retry"` | Reactive compaction succeeded, retry with smaller context |
| `"max_output_tokens_recovery"` | Model hit output limit, injecting "resume" message (up to 3x) |
| `"stop_hook_blocking"` | Stop hook returned blocking errors to feed back |

---

## 3. API Call Construction

### Function Chain

```
HT6() -> Ff8() -> GZq()
  callModel    VCR wrap   actual request builder
```

### `GZq()` -- Request Builder (line ~6342)

This is the core function that builds the Messages API request. It is an async generator.

**Steps:**

1. **Tool schema preparation** -- filters deferred/active tools, builds JSON schemas
2. **Dynamic tool loading** -- if tool search is enabled, only includes tools the model referenced
3. **Message normalization** -- converts internal message format to API format via `lM()`
4. **Beta headers** -- assembles `betas` array based on features
5. **Cache control** -- adds `cache_control: { type: "ephemeral" }` to messages/system
6. **Request body construction** via `M6()` helper

**Request body fields (from `M6()` function):**

```javascript
{
  model: gg(_.model),              // normalized model string
  messages: UKz(V, ...),           // normalized + cache-annotated messages
  system: u,                       // system prompt array
  tools: [...v, ...extraSchemas],  // tool definitions
  tool_choice: _.toolChoice,       // usually undefined (auto)
  betas: y6,                       // beta feature flags
  metadata: Jt(),                  // { user_id: "user_{hash}_account_{uuid}_session_{id}" }
  max_tokens: b6,                  // from Oi6() or env override
  thinking: l6,                    // { type: "enabled", budget_tokens } or { type: "adaptive" } or { type: "disabled" }
  temperature: O1,                 // 1 when thinking disabled, undefined otherwise
  stream: true,                    // always streaming (added in actual .create() call)
  speed: T6,                       // "fast" when fast mode enabled
  context_management: V6,          // when context management beta enabled
  output_config: X6,               // effort level, output format
  ...oR1(L6),                      // CLAUDE_CODE_EXTRA_BODY env var merge
}
```

**System prompt** is built as an array of `{ type: "text", text, cache_control }` blocks:

```javascript
let Q = xq(Lqq(K, z));  // K = systemPrompt, z = systemContext
```

**Beta headers** assembled include:
- Tool search beta (deferred tools)
- Global cache beta (`HR6`)
- Extended thinking betas
- Output format beta (`Hr`)
- Fast mode beta (`jyA`)
- Auto-mode / token-efficient beta (`Zn1`)
- Cached microcompact beta

**The actual API call** (inside the streaming code path):

```javascript
let w6 = await T6.beta.messages.create(
  { ...O1, stream: true },
  { signal: z }
).withResponse();
```

Where `T6` is the Anthropic SDK client created by `KI()` with `maxRetries: 0`
(retries are handled by the custom `gX1` wrapper).

---

## 4. SSE Stream Processing

### Stream Source

The Anthropic SDK's `mf` class (SSE stream) handles the raw HTTP response:

```javascript
// mf.fromSSEResponse() -- line ~525
async function* _() {
  for await (let O of ry5(A, q)) {     // ry5 = line-by-line SSE parser
    if (O.event === "message_start" ||
        O.event === "message_delta" ||
        O.event === "message_stop" ||
        O.event === "content_block_start" ||
        O.event === "content_block_delta" ||
        O.event === "content_block_stop") {
      yield JSON.parse(O.data);
    }
    if (O.event === "ping") continue;
    if (O.event === "error") throw new Y4(...);
  }
}
```

### SSE Line Parser

The `Wa` class (SSE line parser, line ~525) accumulates lines:
- Lines starting with `event:` set the event type
- Lines starting with `data:` accumulate data
- Empty lines flush the event

### Event Processing in GZq (the streaming code)

The main streaming code processes events in a `switch` statement:

```javascript
for await (let x6 of j6) {  // j6 = the SSE stream
  switch (x6.type) {

    case "message_start":
      t = x6.message;           // store partial message
      o = Date.now() - i;       // TTFT (time to first token)
      l = Lz6(l, x6.message?.usage);  // merge input token counts
      break;

    case "content_block_start":
      switch (x6.content_block.type) {
        case "tool_use":        r[x6.index] = { ...x6.content_block, input: "" };
        case "server_tool_use": r[x6.index] = { ...x6.content_block, input: "" };
        case "text":            r[x6.index] = { ...x6.content_block, text: "" };
        case "thinking":        r[x6.index] = { ...x6.content_block, thinking: "", signature: "" };
      }
      break;

    case "content_block_delta":
      switch (x6.delta.type) {
        case "input_json_delta":  m6.input += x6.delta.partial_json;
        case "text_delta":        m6.text += x6.delta.text;
        case "thinking_delta":    m6.thinking += x6.delta.thinking;
        case "signature_delta":   m6.signature = x6.delta.signature;
        case "citations_delta":   /* ignored */
      }
      break;

    case "content_block_stop":
      // Create assistant message from accumulated content block
      let i6 = {
        message: { ...t, content: wh1([m6], Y, _.agentId) },
        requestId: P6,
        type: "assistant",
        uuid: Gi8(),
        timestamp: new Date().toISOString(),
      };
      n.push(i6);
      yield i6;    // yield to UI immediately
      break;

    case "message_delta":
      l = Lz6(l, x6.usage);          // merge output token counts
      q6 = x6.delta.stop_reason;      // capture stop_reason
      // Update last message's usage and stop_reason
      let i6 = Bg6(O, l);             // calculate cost
      h21(i6, l, _.model);            // accumulate tokens
      // Handle max_tokens stop reason
      if (q6 === "max_tokens") yield error_message;
      if (q6 === "model_context_window_exceeded") yield error_message;
      break;

    case "message_stop":
      break;  // no-op, handled by loop exit
  }

  // Also yield raw stream events for progress tracking
  yield { type: "stream_event", event: x6 };
}
```

### Stream Watchdog

When `CLAUDE_ENABLE_STREAM_WATCHDOG` is set:
- **Warning** after 30 seconds of no chunks
- **Timeout abort** after 60 seconds of no chunks
- **Stall detection**: logs when gaps between events exceed 30 seconds

---

## 5. Tool Use Cycle

### Overview

```
Assistant response with tool_use blocks
        |
        v
+-------+--------+
| Collect blocks  |  e.push(...toolUses) in streaming loop
+-------+--------+
        |
        v
+-------+--------+
| Qk1() dispatch |  Groups by concurrency safety, dispatches
+-------+--------+
        |
  +-----+------+
  |            |
  v            v
Sequential  Concurrent (YbY)
(KbY)       max 10 parallel (CLAUDE_CODE_MAX_TOOL_USE_CONCURRENCY)
  |            |
  v            v
+-------+--------+
| ol6() per tool |  Single tool execution
+-------+--------+
        |
        v
+-------+--------+
| Pre-hooks      |  S7q() -> Qg8() PreToolUse hooks
+-------+--------+
        |
        v
+-------+--------+
| Permission     |  canUseTool() check
+-------+--------+
        |
        v
+-------+--------+
| tool.call()    |  Actual tool execution
+-------+--------+
        |
        v
+-------+--------+
| Post-hooks     |  R7q() -> Ug8() PostToolUse hooks
+-------+--------+
        |
        v
+-------+--------+
| tool_result    |  U1() creates user message with tool_result
+-------+--------+
```

### Tool Dispatch: `Qk1()` (line ~3787+)

```javascript
async function* Qk1(toolUseBlocks, assistantMessages, canUseTool, context) {
  let z = context;
  for (let { isConcurrencySafe, blocks } of qbY(toolUseBlocks, z)) {
    if (isConcurrencySafe) {
      // Run all blocks in parallel (up to 10 concurrent)
      for await (let $ of YbY(blocks, assistantMessages, canUseTool, z)) {
        yield { message: $.message, newContext: z };
      }
    } else {
      // Run sequentially
      for await (let O of KbY(blocks, assistantMessages, canUseTool, z)) {
        yield { message: O.message, newContext: z };
      }
    }
  }
}
```

**Concurrency grouping** (`qbY`): Groups consecutive tool_use blocks by whether
`tool.isConcurrencySafe(input)` returns true. Sequential tools break the group.

### Single Tool Execution: `ol6()` -> `eIY()`

1. **Find tool definition** by name from `options.tools`
2. **Parse input** with Zod schema (`tool.inputSchema.safeParse(input)`)
3. **Apply input aliases** (`Fk1`) -- renames params via `inputParamAliases`
4. **Run PreToolUse hooks** (`S7q`) -- can allow, deny, ask, or modify input
5. **Permission check** (`canUseTool`) -- UI permission prompt if needed
6. **Execute tool** (`tool.call(input, context, canUseTool, assistantMsg, progress)`)
7. **Run PostToolUse hooks** (`R7q`) -- can modify output for MCP tools
8. **Build tool_result message** with `U1()`

### Streaming Tool Execution: `Pi6`

When the `tengu_streaming_tool_execution2` gate is enabled, tools begin executing
as soon as their `content_block_stop` event arrives, rather than waiting for the
full `message_stop`. The `Pi6` class manages this:

```javascript
class Pi6 {
  addTool(toolUse, assistantMsg)  // start executing immediately
  getCompletedResults()           // yield results that finished during streaming
  getRemainingResults()           // yield results still pending after stream ends
  discard()                       // cancel on model fallback
}
```

---

## 6. Turn Management

### How the Loop Decides to Continue vs Stop

After the streaming API call completes, the loop checks:

```
Did the model produce any tool_use blocks?
  |
  +-- NO (j6 === false):
  |     |
  |     +-- Is it a prompt_too_long error? -> Try reactive compact, or exit
  |     +-- Is it max_output_tokens? -> Inject resume message (up to 3x), continue
  |     +-- Run stop hooks (Wqq)
  |     |     |
  |     |     +-- preventContinuation? -> EXIT "stop_hook_prevented"
  |     |     +-- blockingErrors? -> Inject errors, CONTINUE
  |     |     +-- Otherwise -> EXIT "completed"
  |     |
  |     +-- EXIT "completed"
  |
  +-- YES (j6 === true):
        |
        +-- Execute all tool_use blocks (Qk1)
        +-- Collect attachments for next turn (OG6)
        +-- Check maxTurns limit
        +-- Set J.transition = { reason: "next_turn" }
        +-- CONTINUE (back to while loop top)
```

### Max Output Tokens Recovery

When `stop_reason === "max_tokens"` and no tool_use blocks, the loop injects:

```
"Output token limit hit. Resume directly -- no apology, no recap of what you were doing.
Pick up mid-thought if that is where the cut happened. Break remaining work into smaller pieces."
```

This is attempted up to **3 times** (`vuY = 3`), tracked by `maxOutputTokensRecoveryCount`.

### Stop Hooks

After the model finishes (no tool_use), `Wqq()` runs registered Stop hooks:
- Checks `Stop` and `SubagentStop` hook events
- Also runs `TaskCompleted` hooks for in-progress tasks
- Also runs `TeammateIdle` hooks
- Each hook can: produce blocking errors, prevent continuation, or produce suggestions

---

## 7. Error Handling and Retries

### Retry Wrapper: `gX1()`

The retry wrapper is used for all API calls. It creates the Anthropic client with
`maxRetries: 0` and handles retries itself:

```javascript
let Z6 = gX1(
  () => KI({ maxRetries: 0, model: _.model, fetchOverride: _.fetchOverride, source: _.querySource }),
  async (T6, p6, o6) => {
    // T6 = client, p6 = attempt number, o6 = config (may change on retry)
    let O1 = M6(o6);  // build request params
    let w6 = await T6.beta.messages.create({ ...O1, stream: true }, { signal: z }).withResponse();
    return w6.data;
  },
  {
    model: _.model,
    fallbackModel: _.fallbackModel,
    thinkingConfig: K,
    fastMode: B,
    signal: z,
    initialConsecutive529Errors: 0,
  }
);
```

The wrapper handles:
- **529 (Overloaded)** errors: tracks consecutive 529s, applies backoff
- **Model fallback**: if `fallbackModel` is set and model fails, switches to fallback
- Yields `{ type: "system" }` messages for retry status updates to UI

### Streaming Error Fallback

When the streaming connection fails mid-stream:

1. **First**: try non-streaming fallback via `WZq()` (which uses `gX1` + `.create()` without `stream: true`)
2. **404 on stream**: also falls back to non-streaming
3. If disabled via `tengu_disable_streaming_to_non_streaming_fallback` flag: throw directly

### Error Classification

```javascript
function cF8({ error, model, messageCount, ... }) {
  // Logged to telemetry as "tengu_api_error"
  // Classifies:
  //   - Y4 (APIError) -> extracts status code, error message
  //   - VB (RetryWrapperError) -> unwraps originalError
  //   - Connection errors -> detects SSL errors, timeouts
  //   - Gateway detection via response headers
}
```

### Error Types and Their Handling

| Error | Status | Handling |
|-------|--------|----------|
| `Y4` (APIError) | any | Log, yield error message to UI |
| Overloaded | 529 | Retry with backoff via `gX1` |
| Rate limited | 429 | Retry via SDK (but maxRetries=0, so `gX1` handles it) |
| Model fallback (`f56`) | - | Switch to `fallbackModel`, rethrow to outer loop |
| Abort (`oY`) | - | Clean up, return `"aborted_streaming"` |
| Image error (`C06`, `Sd`) | - | Yield error message, return `"image_error"` |
| Connection error | - | Detect via `h06()`, log details |

### User Abort Handling

When the user presses Ctrl+C:

1. During **streaming**: `abortController.signal` fires, stream ends
2. The loop checks `X.abortController.signal.aborted`
3. If reason is `"interrupt"`: yields pending tool results as "Interrupted by user"
4. Returns `{ reason: "aborted_streaming" }` or `{ reason: "aborted_tools" }`

---

## 8. Token Tracking

### Usage Accumulation Object: `gZ`

```javascript
var gZ = {
  input_tokens: 0,
  cache_creation_input_tokens: 0,
  cache_read_input_tokens: 0,
  output_tokens: 0,
  server_tool_use: { web_search_requests: 0, web_fetch_requests: 0 },
  service_tier: "standard",
  cache_creation: { ephemeral_1h_input_tokens: 0, ephemeral_5m_input_tokens: 0 },
  inference_geo: "",
  iterations: [],
  speed: "standard",
};
```

### Usage Merging: `Lz6()`

Called on both `message_start` (for input tokens) and `message_delta` (for output tokens):

```javascript
function Lz6(A, q) {
  if (!q) return { ...A };
  return {
    input_tokens: q.input_tokens > 0 ? q.input_tokens : A.input_tokens,
    cache_creation_input_tokens: q.cache_creation_input_tokens > 0 ? q.cache_creation_input_tokens : A.cache_creation_input_tokens,
    cache_read_input_tokens: q.cache_read_input_tokens > 0 ? q.cache_read_input_tokens : A.cache_read_input_tokens,
    output_tokens: q.output_tokens ?? A.output_tokens,
    server_tool_use: { web_search_requests: q.server_tool_use?.web_search_requests ?? A.server_tool_use.web_search_requests, ... },
    ...
  };
}
```

### Cost Calculation: `Bg6()`

Called in `message_delta` handler. Uses model-specific pricing to compute `costUSD`.

### Per-Model Accumulator: `h21()`

```javascript
function h21(costUSD, usage, model) {
  let Y = Ju5(costUSD, usage, model);  // adds to per-model stats
  Xx1(costUSD, Y, model);              // updates global state
  // Also reports to OpenTelemetry metrics:
  ux1()?.add(costUSD, { model });
  Zw6()?.add(usage.input_tokens, { model, type: "input" });
  Zw6()?.add(usage.output_tokens, { model, type: "output" });
  Zw6()?.add(usage.cache_read_input_tokens, { model, type: "cacheRead" });
  Zw6()?.add(usage.cache_creation_input_tokens, { model, type: "cacheCreation" });
}
```

### Per-Model Stats Object: `Ju5()`

```javascript
function Ju5(costUSD, usage, model) {
  let Y = hx1(model) ?? {
    inputTokens: 0, outputTokens: 0,
    cacheReadInputTokens: 0, cacheCreationInputTokens: 0,
    webSearchRequests: 0, costUSD: 0,
    contextWindow: 0, maxOutputTokens: 0,
  };
  Y.inputTokens += usage.input_tokens;
  Y.outputTokens += usage.output_tokens;
  Y.cacheReadInputTokens += usage.cache_read_input_tokens ?? 0;
  Y.cacheCreationInputTokens += usage.cache_creation_input_tokens ?? 0;
  Y.webSearchRequests += usage.server_tool_use?.web_search_requests ?? 0;
  Y.costUSD += costUSD;
  Y.contextWindow = mM(model, Wj());
  Y.maxOutputTokens = Ba(model).default;
  return Y;
}
```

### Telemetry on Success: `Cqq()` / `EuY()`

After each successful API call, detailed telemetry is emitted:

```javascript
d("tengu_api_success", {
  model, preNormalizedModel, messageCount, messageTokens,
  inputTokens: usage.input_tokens,
  outputTokens: usage.output_tokens,
  cachedInputTokens: usage.cache_read_input_tokens,
  uncachedInputTokens: usage.cache_creation_input_tokens,
  durationMs, durationMsIncludingRetries, attempt, ttftMs,
  provider, requestId, stop_reason, costUSD,
  didFallBackToNonStreaming, isNonInteractiveSession,
  querySource, gateway, permissionMode,
  textContentLength, thinkingContentLength, toolUseContentLengths,
  fastMode, previousRequestId,
});
```

---

## 9. Context Window Management

### Three-Level Compaction Strategy

```
+--------------------------------------------------+
|              Context Window                       |
|                                                   |
| |<-- used tokens -->|<-- remaining -->|           |
|                                                   |
| Thresholds:                                       |
|   autoCompactThreshold  (window - 13000)          |
|   warningThreshold      (window - 20000)          |
|   errorThreshold        (window - 20000)          |
|   blockingLimit         (window - 3000)           |
+--------------------------------------------------+
```

### 1. Microcompact: `bg()` (runs every turn)

Called before each API request. Trims old tool results, removes redundant content.
Fast, synchronous-ish operation.

### 2. Autocompact: `Aqq()` (runs when threshold exceeded)

**Threshold calculation:**

```javascript
function Cc6(model) {
  let q = AF(model);          // effective window = contextWindow - reservedOutput(20000)
  let K = q - kF8;            // kF8 = 13000 (buffer)
  // Or use CLAUDE_AUTOCOMPACT_PCT_OVERRIDE env var
  return K;
}

function AF(model) {
  let q = Math.min(Oi6(model), $uY);  // $uY = 20000 (max output reserve)
  let K = mM(model, Wj());            // context window size
  return K - q;
}
```

**Autocompact flow:**

```javascript
async function Aqq(messages, context, cacheSafeParams, querySource, tracking, snipFreed) {
  if (DISABLE_COMPACT || DISABLE_AUTO_COMPACT) return { wasCompacted: false };

  let w = context.options.mainLoopModel;
  if (!await JuY(messages, w, querySource, snipFreed)) return { wasCompacted: false };

  // Try session memory compact first (DE1)
  let H = await DE1(messages, context.agentId, autoCompactThreshold);
  if (H) return { wasCompacted: true, compactionResult: H };

  // Fall back to standard compaction (TG6)
  let j = await TG6(messages, context, cacheSafeParams, true, undefined, true, trackingInfo);
  return { wasCompacted: true, compactionResult: j };
}
```

**When autocompact fires**, the loop:
1. Replaces messages with compacted summary + kept messages
2. Resets `autoCompactTracking` with new `turnId` and `turnCounter: 0`
3. Calls `Ig()` (clears caches) and `Ll()` (resets various state)

### 3. Reactive Compact (on prompt_too_long error)

When the API returns a `prompt_too_long` error (detected by `pT8()`):

```javascript
if (Zi6?.isReactiveCompactEnabled()) {
  let h6 = await Zi6.tryReactiveCompact({
    hasAttempted: f,
    querySource: O,
    aborted: X.abortController.signal.aborted,
    messages: I,
    cacheSafeParams: { systemPrompt, userContext, systemContext, ... },
  });
  if (h6) {
    // Success: replace messages, continue loop
    J = { messages: compactedMessages, hasAttemptedReactiveCompact: true, ... };
    continue;
  }
  // Failed: return error to user
  return { reason: "prompt_too_long" };
}
```

Reactive compact is attempted **at most once** per turn (`hasAttemptedReactiveCompact` flag).

### Blocking Limit

Before making each API call, the loop checks if context is dangerously full:

```javascript
let { isAtBlockingLimit } = Vz6(AZ(I) - B, X.options.mainLoopModel);
if (isAtBlockingLimit) {
  return yield _Y({ content: GB, error: "invalid_request" });
  // GB = the "context window full" error message
}
```

The blocking limit is `effectiveWindow - 3000` tokens (configurable via
`CLAUDE_CODE_BLOCKING_LIMIT_OVERRIDE` env var).

### Token Counting

Token counting uses `AZ()` which counts tokens across all messages.
The function `Of7()` also counts normalized message tokens for telemetry.

---

## Appendix: Environment Variables Affecting the Loop

| Variable | Effect |
|----------|--------|
| `CLAUDE_CODE_MAX_OUTPUT_TOKENS` | Override max output tokens |
| `CLAUDE_CODE_MAX_TOOL_USE_CONCURRENCY` | Max parallel tool executions (default 10) |
| `CLAUDE_CODE_EXTRA_BODY` | JSON merged into every API request body |
| `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE` | Override autocompact threshold as % of window |
| `CLAUDE_CODE_AUTO_COMPACT_WINDOW` | Override effective context window size |
| `CLAUDE_CODE_BLOCKING_LIMIT_OVERRIDE` | Override blocking limit token count |
| `DISABLE_COMPACT` | Disable all compaction |
| `DISABLE_AUTO_COMPACT` | Disable autocompact only |
| `DISABLE_PROMPT_CACHING` | Disable prompt caching |
| `CLAUDE_CODE_DISABLE_THINKING` | Disable extended thinking |
| `CLAUDE_CODE_DISABLE_ADAPTIVE_THINKING` | Disable adaptive thinking mode |
| `CLAUDE_CODE_DISABLE_FAST_MODE` | Disable fast mode |
| `CLAUDE_CODE_SIMPLE` | Disable attachments and hooks |
| `CLAUDE_ENABLE_STREAM_WATCHDOG` | Enable idle stream detection |
| `ANTHROPIC_MODEL` | Override model selection |
| `ANTHROPIC_BASE_URL` | Override API base URL |

---

## Appendix: Telemetry Event Names

Key telemetry events emitted during the loop (prefix `tengu_`):

| Event | When |
|-------|------|
| `tengu_api_query` | Before each API call |
| `tengu_api_success` | After successful API response |
| `tengu_api_error` | On API call failure |
| `tengu_query_error` | On unrecoverable query error |
| `tengu_auto_compact_succeeded` | After successful autocompact |
| `tengu_streaming_fallback_to_non_streaming` | When streaming fails |
| `tengu_streaming_stall` | When stream stalls > 30s |
| `tengu_streaming_idle_timeout` | When stream times out (60s) |
| `tengu_max_tokens_reached` | When output hits max_tokens |
| `tengu_context_window_exceeded` | When model reports context exceeded |
| `tengu_model_fallback_triggered` | When fallback model is used |
| `tengu_tool_use_success` | After successful tool execution |
| `tengu_tool_use_error` | On tool execution failure |
| `tengu_streaming_tool_execution_used` | When streaming tool exec is active |
| `tengu_stop_hook_error` | When stop hook fails |
| `tengu_attachments` | When attachments are computed |
| `tengu_orphaned_messages_tombstoned` | When streaming fallback discards messages |
| `tengu_post_autocompact_turn` | Each turn after autocompact |
