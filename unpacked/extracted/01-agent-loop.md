# Agent Loop Implementation - Claude Code CLI

Extracted from `/Volumes/T7Shield/Work2026/claude-rust/unpacked/cli.beautified.js` (513K lines).

---

## Table of Contents

1. [Architecture Overview](#1-architecture-overview)
2. [The Main While-Loop (Turn Loop)](#2-the-main-while-loop)
3. [SSE Streaming to Claude API](#3-sse-streaming-to-claude-api)
4. [Parsing tool_use Blocks from Response](#4-parsing-tool_use-blocks)
5. [Tool Dispatch and Execution](#5-tool-dispatch-and-execution)
6. [Feeding Tool Results Back](#6-feeding-tool-results-back)
7. [Context Window Management / Compaction](#7-context-window-management)
8. [Token Counting and Budget Management](#8-token-counting-and-budget)
9. [Error Handling and Retry Logic](#9-error-handling-and-retry)

---

## 1. Architecture Overview

The agent loop is structured as a chain of async generators:

```
User prompt
    |
    v
rR()           -- outer agent wrapper (line 329662)
    |
    v
aR()           -- thin wrapper that tracks task UUIDs (line 375759)
    |
    v
VuY()          -- THE CORE TURN LOOP (line 375765)
    |            while(true) {
    |              microcompact messages
    |              autocompact if needed
    |              callModel (HT6 -> GZq -> SSE stream)
    |              parse tool_use blocks
    |              dispatch tools (Qk1 / Pi6)
    |              collect tool_result messages
    |              append everything, loop
    |            }
    v
Messages yielded back to caller (inProcessRunner or REPL)
```

### Entry Point: `rR()` -- Agent Runner (line 329662)

```js
// line 329662
async function* rR({
    agentDefinition: A,
    promptMessages: q,
    toolUseContext: K,
    canUseTool: Y,
    isAsync: z,
    canShowPermissionPrompts: _,
    forkContextMessages: w,
    querySource: O,
    override: $,
    model: H,
    maxTurns: j,
    preserveToolUseResults: J,
    availableTools: M,
    allowedTools: D,
    onCacheSafeParams: X,
    useExactTools: P,
    worktreePath: W,
    transcriptSubdir: Z,
    onQueryProgress: f
}) {
```

This function:
- Resolves the model to use (`H01()`)
- Builds the system prompt from agent definition
- Resolves tools (including MCP tools)
- Creates a `toolUseContext` (`k6`) with options, messages, readFileState, abortController
- Delegates to `aR()` (line 329844):

```js
// line 329844
for await (let n of aR({
    messages: u,
    systemPrompt: i,
    userContext: g,
    systemContext: B,
    canUseTool: Y,
    toolUseContext: k6,
    querySource: O,
    maxTurns: j ?? A.maxTurns
})) {
    // yields stream_event, attachment, or conversation messages
}
```

### Caller: inProcessRunner (line 332630)

The in-process teammate runner calls `rR()` in a `while` loop, waiting for new messages between turns:

```js
// line 332683
while (!$.signal.aborted && !V) {
    // ...
    for await (let a of rR({
        agentDefinition: i,
        promptMessages: h,
        toolUseContext: O,
        canUseTool: cTY(q, N, ...),
        isAsync: !0,
        // ...
    })) {
        // collect messages, update state
        b.push(a), f.push(a);
    }
    // wait for next message (oTY)
    let K6 = await oTY(q, $, K, O.getAppState, X, q.parentSessionId);
}
```

---

## 2. The Main While-Loop (Turn Loop)

**Function: `VuY()`** (line 375765) -- This is the core conversation loop.

### State Object

```js
// line 375775-375786
let J = {
    messages: A.messages,
    toolUseContext: A.toolUseContext,
    maxOutputTokensOverride: A.maxOutputTokensOverride,
    autoCompactTracking: void 0,
    stopHookActive: void 0,
    maxOutputTokensRecoveryCount: 0,
    hasAttemptedReactiveCompact: !1,
    turnCount: 1,
    pendingToolUseSummary: void 0,
    transition: void 0
};
```

### The Loop

```js
// line 375787
while (!0) {
    // 1. DESTRUCTURE STATE
    let { toolUseContext: X } = J;
    let { messages: P, autoCompactTracking: W, ... } = J;

    // 2. MICROCOMPACT (line 375819)
    I = (await j.microcompact(I, X, O)).messages;

    // 3. AUTOCOMPACT if needed (line 375826)
    let { compactionResult: U } = await j.autocompact(I, X, cacheSafeParams, O, g, B);
    // If compacted, yield summary messages and reset I

    // 4. CHECK BLOCKING LIMIT (line 375882-375891)
    let { isAtBlockingLimit: Z6 } = Vz6(AZ(I) - B, X.options.mainLoopModel);
    if (Z6) return yield errorMessage, { reason: "blocking_limit" };

    // 5. CALL THE MODEL (line 375896-376003)
    while (n) {  // retry loop for model fallback
        for await (let y6 of j.callModel({
            messages: TE1(I, Y),
            systemPrompt: Q,
            thinkingConfig: ...,
            tools: ...,
            signal: ...,
            options: { model, toolChoice, querySource, ... }
        })) {
            // Process streaming chunks (see Section 4)
            // Collect assistant messages into `i`
            // Collect tool_use blocks into `e`
        }
    }

    // 6. IF NO TOOL USE -> check stop hooks, return (line 376041)
    if (!j6) {  // j6 = hasToolUse flag
        // Handle max_output_tokens recovery (up to vuY=3 attempts)
        // Handle reactive compaction
        // Handle stop hooks
        return { reason: "completed" };
    }

    // 7. EXECUTE TOOLS (line 376134-376157)
    let r = K6 ? K6.getRemainingResults() : Qk1(e, i, _, X);
    for await (let Z6 of r) {
        if (Z6.message) yield Z6.message;
        // Collect tool results into Y6
    }

    // 8. COLLECT ATTACHMENTS (line 376221)
    for await (let Z6 of OG6(null, t, null, q6, [...I, ...i, ...Y6], O))
        yield Z6, Y6.push(Z6);

    // 9. CHECK MAX TURNS (line 376263)
    if ($ && G6 > $) return { reason: "max_turns" };

    // 10. SET UP NEXT ITERATION (line 376271-376284)
    J = {
        messages: [...I, ...i, ...Y6],  // previous + assistant + tool results
        toolUseContext: N6,
        autoCompactTracking: g,
        turnCount: G6,
        maxOutputTokensRecoveryCount: 0,
        hasAttemptedReactiveCompact: !1,
        pendingToolUseSummary: l,
        maxOutputTokensOverride: void 0,
        stopHookActive: V,
        transition: { reason: "next_turn" }
    };
}
```

### Turn Continuation Reasons

The loop continues (`J = { ... }; continue`) for these reasons:
- `"next_turn"` -- normal tool-use continuation (line 376282)
- `"reactive_compact_retry"` -- reactive compaction after prompt-too-long error (line 376072)
- `"max_output_tokens_recovery"` -- Claude hit output token limit, retry up to 3 times (line 376098)
- `"stop_hook_blocking"` -- stop hook returned blocking errors (line 376125)

### Turn Termination Reasons

The loop returns for:
- `"completed"` -- no tool use, natural end (line 376131)
- `"blocking_limit"` -- context window full (line 375890)
- `"max_turns"` -- hit the turn limit (line 376268)
- `"aborted_streaming"` -- user abort during streaming (line 376034)
- `"aborted_tools"` -- user abort during tool execution (line 376200)
- `"hook_stopped"` -- hook prevented continuation (line 376204)
- `"model_error"` / `"image_error"` / `"prompt_too_long"` -- errors (lines 376013-376078)
- `"stop_hook_prevented"` -- stop hook explicitly prevented continuation (line 376111)

---

## 3. SSE Streaming to Claude API

### Call Chain

```
HT6() -> Ff8() -> GZq() -> gX1() [retry wrapper] -> SDK .create({stream: true})
```

**`HT6()`** (line 437814) -- Entry point for model calls:

```js
async function* HT6({
    messages: A, systemPrompt: q, thinkingConfig: K,
    tools: Y, signal: z, options: _
}) {
    return yield* Ff8(A, async function*() {
        yield* GZq(A, q, K, Y, z, _)
    })
}
```

`Ff8()` (line 215329) wraps the call with caching logic (`oM1`).

**`GZq()`** (line 437920) -- The actual streaming implementation:

1. **Builds API parameters** (lines 438030-438099):
   - Model name, messages, system prompt, tools schema
   - Betas (thinking, fast mode, cache editing, etc.)
   - `max_tokens`, `thinking` config, `temperature`
   - `tool_choice`, `context_management`, `output_config`

2. **Creates streaming request** via retry wrapper `gX1()` (line 438154):

```js
// line 438163
let w6 = await T6.beta.messages.create({
    ...O1,
    stream: !0
}, {
    signal: z
}).withResponse();
```

3. **Processes SSE events** (lines 438196-438364):

```js
for await (let x6 of j6) {
    switch (x6.type) {
        case "message_start":
            // Initialize partial message, record TTFT
            t = x6.message;
            o = Date.now() - i;  // time-to-first-token
            l = Lz6(l, x6.message?.usage);
            break;

        case "content_block_start":
            // Initialize content block (tool_use, text, thinking, etc.)
            // tool_use: { ...x6.content_block, input: "" }
            // text: { ...x6.content_block, text: "" }
            // thinking: { ...x6.content_block, thinking: "", signature: "" }
            break;

        case "content_block_delta":
            // Append deltas to content blocks
            // input_json_delta -> m6.input += x6.delta.partial_json
            // text_delta -> m6.text += x6.delta.text
            // thinking_delta -> m6.thinking += x6.delta.thinking
            // signature_delta -> m6.signature = x6.delta.signature
            break;

        case "content_block_stop":
            // Finalize block, yield assistant message
            let i6 = {
                message: { ...t, content: wh1([m6], Y, _.agentId) },
                requestId: P6,
                type: "assistant",
                uuid: Gi8(),
                timestamp: new Date().toISOString()
            };
            n.push(i6);
            yield i6;
            break;

        case "message_delta":
            // Update usage, stop_reason
            l = Lz6(l, x6.usage);
            q6 = x6.delta.stop_reason;
            // Handle "max_tokens" and "model_context_window_exceeded"
            break;

        case "message_stop":
            break;
    }
    // Also yield raw stream_event for TTFT tracking
    yield { type: "stream_event", event: x6 };
}
```

### Streaming Watchdog (lines 438183-438151)

- **Idle warning** at 30 seconds with no chunks
- **Idle timeout** at 60 seconds, aborts the stream
- **Stall detection**: logs when gaps between events exceed 30 seconds

### Non-Streaming Fallback (lines 438382-438499)

If streaming fails (connection error, timeout, 404), falls back to `WZq()` which calls `client.beta.messages.create()` without `stream: true`. This uses the same `gX1()` retry wrapper.

---

## 4. Parsing tool_use Blocks from Response

Tool use blocks are accumulated during SSE streaming in the content blocks array `r[]`:

```js
// line 438222-438227 (content_block_start)
case "tool_use":
    r[x6.index] = {
        ...x6.content_block,  // { type: "tool_use", id, name }
        input: ""             // JSON input accumulated as string
    };
    break;

// line 438265-438276 (content_block_delta)
case "input_json_delta":
    m6.input += x6.delta.partial_json;
    break;
```

After `content_block_stop`, the block is emitted as an assistant message. Back in `VuY()`, tool_use blocks are collected:

```js
// line 375977-375982
if (y6.type === "assistant") {
    i.push(y6);  // all assistant messages
    let X6 = y6.message.content.filter((b6) => b6.type === "tool_use");
    if (X6.length > 0) e.push(...X6), j6 = !0;  // e = tool_use blocks, j6 = hasToolUse
}
```

The JSON input string accumulated during streaming is parsed when the tool is actually dispatched (in `eIY()` via Zod schema parsing at line 369975).

---

## 5. Tool Dispatch and Execution

### Dispatch: `Qk1()` (line 370546)

Sequential/concurrent tool execution dispatcher:

```js
async function* Qk1(A, q, K, Y) {
    // A = tool_use blocks, q = assistant messages, K = canUseTool, Y = toolUseContext
    let z = Y;
    for (let { isConcurrencySafe, blocks } of qbY(A, z))  // group by concurrency safety
        if (isConcurrencySafe) {
            // YbY: Execute concurrently via sP1 (parallel async iterator merge)
            for await (let $ of YbY(blocks, q, K, z)) { yield ...; }
        } else {
            // KbY: Execute sequentially
            for await (let O of KbY(blocks, q, K, z)) { yield ...; }
        }
}
```

### Concurrency Grouping: `qbY()` (line 370587)

Groups consecutive tool_use blocks by their `isConcurrencySafe` property:

```js
function qbY(A, q) {
    return A.reduce((K, Y) => {
        let z = dK(q.options.tools, Y.name);     // look up tool definition
        Y.input = Fk1(z, Y.input);               // coerce input types
        let _ = z?.inputSchema.safeParse(Y.input);
        let w = _?.success ? Boolean(z?.isConcurrencySafe(_.data)) : !1;
        // Group consecutive concurrency-safe tools together
        if (w && K[K.length - 1]?.isConcurrencySafe) K[K.length - 1].blocks.push(Y);
        else K.push({ isConcurrencySafe: w, blocks: [Y] });
        return K;
    }, []);
}
```

### Single Tool Execution: `ol6()` (line 369828)

```js
async function* ol6(A, q, K, Y) {
    // A = tool_use block, q = parent assistant message, K = canUseTool fn, Y = toolUseContext
    let z = A.name;
    let _ = dK(Y.options.tools, z);  // look up tool definition

    if (!_) {
        // Unknown tool -> yield error tool_result
        yield { message: U1({ content: [{ type: "tool_result", content: "Error: No such tool", is_error: true, tool_use_id: A.id }] }) };
        return;
    }

    if (Y.abortController.signal.aborted) {
        // Aborted -> yield cancelled tool_result
        yield { message: U1({ content: [cancelledToolResult] }) };
        return;
    }

    // Delegate to tIY -> eIY for actual execution
    for await (let J of tIY(_, A.id, j, Y, K, q, w, O, $, H)) yield J;
}
```

### Tool Execution Pipeline: `eIY()` (line 369974)

1. **Input validation** via Zod schema (`A.inputSchema.safeParse(K)`) -- line 369975
2. **Custom input validation** (`A.validateInput?.(J.data, Y)`) -- line 370015
3. **Pre-tool hooks** (`S7q()`) -- line 370069
   - Can modify input, deny execution, or add context
4. **Permission check** (`canUseTool` / hook decision) -- lines 370118-370127
   - Hook can `allow`, `deny`, or `ask`
   - If denied, returns error tool_result
5. **Actual tool call** (continues after line 370202 in code not shown, calls `A.call(X, Y)`)
6. **Post-tool hooks** and result formatting

### Streaming Tool Execution: `Pi6` class

When `streamingToolExecution` gate is enabled, tools begin executing _while the model is still streaming_:

```js
// line 375871
let K6 = D.gates.streamingToolExecution ? new Pi6(X.options.tools, _, X) : null;

// line 375981-375982 (during streaming)
if (K6 && !X.abortController.signal.aborted)
    for (let b6 of X6) K6.addTool(b6, y6);  // start executing as tool_use blocks arrive

// line 375984-375986 (during streaming)
for (let X6 of K6.getCompletedResults())
    if (X6.message) yield X6.message;  // yield results that finished during streaming
```

After streaming completes, remaining results are collected:

```js
// line 376146
let r = K6 ? K6.getRemainingResults() : Qk1(e, i, _, X);
```

---

## 6. Feeding Tool Results Back into the Conversation

Tool results are collected in `Y6` (user messages containing `tool_result` blocks):

```js
// line 376148-376150
for await (let Z6 of r) {
    if (Z6.message) {
        yield Z6.message;
        Y6.push(...lM([Z6.message], X.options.tools).filter((y6) => y6.type === "user"));
    }
}
```

After tool execution and attachment collection, the next turn's messages are assembled:

```js
// line 376271-376284
J = {
    messages: [...I, ...i, ...Y6],
    //         ^^^^   ^^^   ^^^^
    //         |      |     +-- tool_result user messages + attachments
    //         |      +-- assistant messages (with tool_use blocks)
    //         +-- previous conversation history
    toolUseContext: N6,
    turnCount: G6,
    transition: { reason: "next_turn" }
};
// Loop continues -> microcompact -> autocompact -> callModel -> ...
```

### Tool Result Format

Tool results are wrapped as user messages via `U1()`:

```js
// e.g., line 369864-369874
U1({
    content: [{
        type: "tool_result",
        content: "Error: No such tool available: toolName",
        is_error: true,
        tool_use_id: A.id
    }],
    toolUseResult: "Error: ...",
    sourceToolAssistantUUID: q.uuid
})
```

Successful results follow the same pattern with `is_error: false` (or omitted) and actual content.

### Message Normalization: `lM()` (line 444998)

Before sending to the API, messages are normalized:
- Progress messages are filtered out
- System messages are merged into user messages
- Deferred tool references are cleaned up
- Image/document blocks are filtered based on tool availability
- Meta messages may have content trimmed

---

## 7. Context Window Management / Compaction

### Key Constants (line 374920-374924)

```js
var $uY = 20000;   // max output tokens cap for effective window calculation
var kF8 = 13000;   // autocompact threshold offset (window - 13000)
var HuY = 20000;   // warning threshold offset
var juY = 20000;   // error threshold offset
var EF8 = 3000;    // blocking limit offset
```

### Effective Window Size: `AF()` (line 374822)

```js
function AF(A) {
    let q = Math.min(Oi6(A), $uY);     // min(maxOutputTokens, 20000)
    let K = mM(A, Wj());               // model's full context window
    // Allow override via CLAUDE_CODE_AUTO_COMPACT_WINDOW env var
    return K - q;  // effective input token budget
}
```

### Autocompact Threshold: `Cc6()` (line 374833)

```js
function Cc6(A) {
    let q = AF(A);          // effective window
    let K = q - kF8;        // threshold = effective_window - 13000
    // Allow override via CLAUDE_AUTOCOMPACT_PCT_OVERRIDE env var
    return K;
}
```

### Context Status: `Vz6()` (line 374847)

Returns thresholds for the current token count:

```js
function Vz6(A, q) {
    let K = Cc6(q);                    // autocompact threshold
    let Y = Oh() ? K : AF(q);         // effective limit (with or without autocompact)
    return {
        percentLeft: Math.max(0, Math.round((Y - A) / Y * 100)),
        isAboveWarningThreshold: A >= Y - 20000,
        isAboveErrorThreshold: A >= Y - 20000,
        isAboveAutoCompactThreshold: Oh() && A >= K,
        isAtBlockingLimit: A >= AF(q) - 3000   // hard block, cannot send
    };
}
```

### Autocompact: `Aqq()` (line 374887)

Called at the start of each turn in `VuY()`:

```js
async function Aqq(A, q, K, Y, z, _) {
    if (process.env.DISABLE_COMPACT) return { wasCompacted: false };
    if (!await JuY(A, w, Y, _)) return { wasCompacted: false };  // check threshold
    // Try cached compaction first
    let H = await DE1(A, q.agentId, $.autoCompactThreshold);
    if (H) return { wasCompacted: true, compactionResult: H };
    // Full compaction
    let j = await TG6(A, q, K, true, void 0, true, $);
    return { wasCompacted: true, compactionResult: j };
}
```

### Full Compaction: `TG6()` (line 373800)

```js
async function TG6(A, q, K, Y, z, _ = false, w) {
    // A = messages, q = context, K = cacheSafeParams, Y = isAutoCompact
    let O = AZ(A);  // current token count

    // 1. Run pre-compact hooks
    let J = await gT6({ trigger: _ ? "auto" : "manual", customInstructions: z ?? null }, ...);

    // 2. Build summary request and call LLM to summarize
    let W = await V4q({
        messages: A,
        summaryRequest: P,
        appState: j,
        context: q,
        preCompactTokenCount: O,
        cacheSafeParams: K
    });
    let Z = wE1(W);  // extract summary text

    // 3. Clear read file state, rebuild attachments
    q.readFileState.clear();
    let [G, v] = await Promise.all([N4q(f, q, f4q), y4q(q)]);
    // Re-add file references, session start hooks, etc.

    // 4. Return compaction result
    return {
        boundaryMarker: u,
        summaryMessages: g,        // compacted summary as user message
        attachments: V,            // re-read files, context, etc.
        hookResults: R,            // session start hooks
        preCompactTokenCount: O,
        postCompactTokenCount: B,
        truePostCompactTokenCount: b,
        compactionUsage: p         // tokens used for compaction itself
    };
}
```

### Reactive Compaction (line 376044-376076)

If the model returns a prompt-too-long error after a turn (no tool use), the loop attempts reactive compaction:

```js
if (Zi6?.isReactiveCompactEnabled() && ...) {
    let h6 = await Zi6.tryReactiveCompact({
        hasAttempted: f,
        querySource: O,
        messages: I,
        cacheSafeParams: { ... }
    });
    if (h6) {
        // Replace messages with compacted version
        J = { messages: tc(h6), ..., transition: { reason: "reactive_compact_retry" } };
        continue;  // retry the turn
    }
}
```

### Microcompact: `bg()` (line 329092)

Currently a no-op stub that returns messages unchanged:

```js
async function bg(A, q, K) {
    return nd4(), { messages: A };
}
```

(The actual microcompact logic appears to be gated/disabled at this point.)

---

## 8. Token Counting and Budget Management

### Token Counter: `AZ()` (line 219423)

Estimates token count from the most recent message with API usage data:

```js
function AZ(A) {
    let q = A.length - 1;
    while (q >= 0) {
        let K = A[q], Y = K ? fd(K) : void 0;  // fd() extracts usage from message
        if (K && Y) {
            let z = W14(K);  // check for request chain grouping
            // Walk back to find earliest message with same chain
            return KF6(Y) + qF6(A.slice(q + 1));
            //     ^^^^^^^^^   ^^^^^^^^^^^^^^^^^
            //     usage.input_tokens + estimate for messages after
        }
        q--;
    }
    return qF6(A);  // fallback: estimate all messages
}
```

### Usage Accumulation: `Lz6()` (line 438218, 438330)

Usage is accumulated during streaming:

```js
// message_start
l = Lz6(l, x6.message?.usage);

// message_delta
l = Lz6(l, x6.usage);
```

### Max Output Tokens: `Oi6()` (referenced at line 374823)

Per-model max output token limits. Capped at `$uY = 20000` for effective window calculation.

### Max Output Tokens Recovery (line 376082-376103)

If Claude hits the output token limit (`max_tokens` stop reason) without completing tool calls, up to `vuY = 3` recovery attempts are made:

```js
if (Z < vuY) {  // vuY = 3
    let h6 = U1({
        content: "Output token limit hit. Resume directly -- no apology, no recap. " +
                 "Pick up mid-thought if that is where the cut happened. " +
                 "Break remaining work into smaller pieces.",
        isMeta: !0
    });
    J = {
        messages: [...I, ...i, h6],
        maxOutputTokensRecoveryCount: Z + 1,
        transition: { reason: "max_output_tokens_recovery" }
    };
    continue;
}
```

### Context Overflow Adjustment (line 230633-230648)

If the API returns a 400 error about input + max_tokens exceeding context limit, the retry logic adjusts `max_tokens` downward:

```js
let { inputTokens: P, contextLimit: W } = X;
let f = Math.max(0, W - P - 1000);
if (f < Bv8) throw ...;  // Bv8 = 3000 floor
z.maxTokensOverride = Math.max(Bv8, f, thinkingBudget + 1);
```

---

## 9. Error Handling and Retry Logic

### Retry Wrapper: `gX1()` (line 230573)

All API calls go through this retry wrapper:

```js
async function* gX1(A, q, K) {
    // A = client factory, q = request function, K = config
    let Y = kI9(K);  // max retries (default WI9 = 10, overridable via CLAUDE_CODE_MAX_RETRIES)
    let w = K.initialConsecutive529Errors ?? 0;

    for (let $ = 1; $ <= Y + 1; $++) {
        if (K.signal?.aborted) throw new oY;  // AbortError

        try {
            // Re-create client on auth errors
            if (_ === null || O instanceof Y4 && O.status === 401 || ...) {
                _ = await A();
            }
            return await q(_, $, z);
        } catch (j) {
            // FAST MODE HANDLING: rate limit or overloaded -> disable fast mode
            if (H && j instanceof Y4 && (j.status === 429 || hF6(j))) {
                // Check retry-after header; if short enough, just wait
                // Otherwise disable fast mode and continue
            }

            // 529 OVERLOADED: track consecutive errors
            if (hF6(j)) {
                w++;
                if (w >= ZI9) {  // ZI9 = 3 consecutive 529s
                    // Trigger model fallback (e.g., Opus -> Sonnet)
                    throw new f56(K.model, K.fallbackModel);
                }
            }

            // MAX RETRIES EXCEEDED
            if ($ > Y) throw new VB(j, z);

            // RETRYABLE CHECK
            if (!(TI9(j) || VI9(j)) && (!(j instanceof Y4) || !NI9(j)))
                throw new VB(j, z);  // Not retryable

            // CONTEXT OVERFLOW -> adjust max_tokens
            if (j instanceof Y4) {
                let X = EK4(j);  // parse "input length and max_tokens exceed context limit"
                if (X) { z.maxTokensOverride = ...; continue; }
            }

            // EXPONENTIAL BACKOFF
            let D = DI($, retryAfterHeader);  // base = 500ms * 2^attempt, max 32s + jitter
            await yk(D, K.signal);
        }
    }
}
```

### Retry Constants (line 230784-230790)

```js
var WI9 = 10;       // default max retries
var Bv8 = 3000;     // floor output tokens (minimum max_tokens)
var ZI9 = 3;        // consecutive 529 errors before fallback
var fI9 = 500;      // base retry delay (ms)
var EI9 = 1800000;  // 30 min -- default rate limit pause for fast mode
var yI9 = 20000;    // 20s -- max retry-after for fast mode before pausing
var LI9 = 600000;   // 10 min -- minimum rate limit pause for fast mode
```

### Backoff Calculation: `DI()` (line 230670)

```js
function DI(A, q) {
    if (q) {
        let z = parseInt(q, 10);
        if (!isNaN(z)) return z * 1000;  // use retry-after header
    }
    let K = Math.min(fI9 * Math.pow(2, A - 1), 32000);  // 500ms, 1s, 2s, 4s, 8s, 16s, 32s
    let Y = Math.random() * 0.25 * K;                     // 0-25% jitter
    return K + Y;
}
```

### Retryable Error Classification: `NI9()` (line 230746)

```js
function NI9(A) {
    if (k84(A)) return !1;          // explicit non-retryable
    if (overloaded) return !0;       // 529
    let q = A.headers?.get("x-should-retry");
    if (q === "true") return !0;
    if (q === "false") return !1;
    if (A instanceof BW) return !0;  // connection error
    if (A.status === 408) return !0; // timeout
    if (A.status === 409) return !0; // conflict
    if (A.status === 429) return !tA(); // rate limit (not in test)
    if (A.status === 401) return !0; // auth (will refresh)
    if (A.status >= 500) return !0;  // server errors
    return !1;
}
```

### Model Fallback (line 375991-376000)

In the outer turn loop, if `gX1()` throws `f56` (model fallback error):

```js
catch (Z6) {
    if (Z6 instanceof f56 && w) {  // w = fallbackModel
        W6 = w;  // switch model
        n = !0;  // retry the API call
        yield* pF8(i, "Model fallback triggered");  // error-fill pending tool uses
        // Reset all accumulated state
        X.options.mainLoopModel = w;
        yield qH(`Model fallback triggered: switching from ${Z6.originalModel} to ${Z6.fallbackModel}`, "info");
        continue;
    }
    throw Z6;
}
```

### Streaming-to-Non-Streaming Fallback (line 438400-438436)

If streaming fails mid-stream:

```js
// line 438400-438411
if (streamingFailed) {
    O6 = !0;  // mark as fell back
    _.onStreamingFallback?.();
    // Call WZq (non-streaming) instead
    let o6 = yield* WZq({ model, source }, config, paramsBuilder, ...);
    // Wrap as assistant message and yield
}
```

---

## Summary of Key Functions

| Function | Line | Role |
|----------|------|------|
| `rR()` | 329662 | Agent runner -- sets up context, delegates to `aR()` |
| `aR()` | 375759 | Thin wrapper, tracks task UUIDs |
| `VuY()` | 375765 | **Core turn loop** -- the main `while(true)` |
| `HT6()` | 437814 | Entry point for calling the model |
| `GZq()` | 437920 | SSE streaming implementation |
| `gX1()` | 230573 | Retry wrapper with exponential backoff |
| `WZq()` | 437832 | Non-streaming fallback |
| `Qk1()` | 370546 | Tool dispatch (sequential/concurrent) |
| `ol6()` | 369828 | Single tool execution |
| `eIY()` | 369974 | Tool validation, hooks, permission, execution |
| `TG6()` | 373800 | Full compaction (summarize conversation) |
| `Aqq()` | 374887 | Autocompact check and trigger |
| `Cc6()` | 374833 | Autocompact threshold calculation |
| `AF()` | 374822 | Effective context window size |
| `Vz6()` | 374847 | Context window status (warning/error/blocking) |
| `AZ()` | 219423 | Token count estimation from messages |
| `lM()` | 444998 | Message normalization for API |
| `OG6()` | 373197 | Attachment collection (file changes, etc.) |
| `bg()` | 329092 | Microcompact (currently no-op) |
| `DI()` | 230670 | Backoff delay calculation |
| `NI9()` | 230746 | Retryable error classification |
