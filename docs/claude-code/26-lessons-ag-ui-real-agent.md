# Lessons Learned: AG-UI Real Agent Loop

**Date:** 2026-03-19

## 1. SSE streams never complete — `.text().await` hangs forever

gloo-net's `.text().await` waits for the entire response body. SSE streams send keepalive pings (`:`) indefinitely so the response never ends. Must use `ReadableStream` + `ReadableStreamDefaultReader` to process chunks incrementally.

## 2. ReadableStreamDefaultReader leaks if not cancelled

Dropping the Rust wrapper does NOT call `reader.cancel()` on the JS object. The stream lock is held until GC. Use a RAII guard (`impl Drop { fn drop { reader.cancel() } }`) to ensure cleanup on all exit paths.

## 3. OAuth tokens require Claude Code system prompt prefix

The Anthropic API returns 404 for model calls with OAuth tokens unless the system prompt starts with "You are Claude Code, Anthropic's official CLI for Claude." — this is validated server-side.

## 4. Model IDs change — never hardcode

`claude-sonnet-4-5-20250514` returned 404 because the actual ID is `claude-sonnet-4-5-20250929`. Always check the Anthropic docs for current model IDs.

## 5. Don't hold Mutex across agent_loop.run().await

The agent loop runs for the duration of the entire conversation turn (seconds to minutes). Holding a Mutex guard blocks all other access to the session. Extract the conversation before running, put it back after.

## 6. Buffer reallocation in SSE line parsing is O(n²)

`buffer = buffer[pos..].to_string()` per line creates a new String each time. Track a cursor offset and do a single `buffer.drain(..consumed)` after processing all lines in the chunk.

## 7. CORS is required for cross-origin SSE

Frontend on `:8090` calling backend on `:8081` is cross-origin. `tower-http::CorsLayer` with `allow_origin(Any)` fixes it. Without it, the browser blocks the fetch silently.
