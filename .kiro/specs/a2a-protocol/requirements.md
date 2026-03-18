# Requirements: A2A Protocol Support

> Feature: `a2a-protocol`
> Version: 0.11.0

## Background

Google's Agent-to-Agent (A2A) protocol defines a standard HTTP/JSON-RPC 2.0 interface that lets any orchestrator discover and invoke an agent as a first-class participant in multi-agent workflows. Implementing A2A makes claude-rust callable from LangGraph, Google ADK, and any A2A-compatible orchestration framework.

---

## User Stories

### US-1: Start A2A Server
As a developer, I want to run `clauderust a2a [--port PORT]` to start an A2A-compatible HTTP server, so that external orchestrators can invoke claude-rust as an agent.

**Acceptance Criteria:**
- AC-1.1: `clauderust a2a` starts an HTTP server on port 8080 by default
- AC-1.2: `--port N` overrides the port
- AC-1.3: `--host ADDR` overrides the bind address (default `127.0.0.1`)
- AC-1.4: Server prints `A2A agent listening on http://HOST:PORT` to stderr on startup
- AC-1.5: SIGINT/SIGTERM triggers graceful shutdown (drain in-flight tasks, max 10s)
- AC-1.6: Port-in-use produces a clear error message

### US-2: Agent Card Discovery
As an orchestrator, I want to `GET /.well-known/agent.json` to discover claude-rust's capabilities, so I can build workflows that use it correctly.

**Acceptance Criteria:**
- AC-2.1: Response is valid JSON conforming to A2A AgentCard schema
- AC-2.2: Card includes `name`, `description`, `url`, `version`, `capabilities`
- AC-2.3: `capabilities.streaming` is `true`
- AC-2.4: `capabilities.pushNotifications` is `false`
- AC-2.5: Card lists at least one skill (`code-assistance`)
- AC-2.6: `authentication.schemes` reflects configured auth (empty array if no auth token set)
- AC-2.7: Card's `url` matches the server's actual bound address

### US-3: Send Task (blocking)
As an orchestrator, I want to POST `tasks/send` with a user message and receive the completed result synchronously, so I can use claude-rust in request/response workflows.

**Acceptance Criteria:**
- AC-3.1: `tasks/send` accepts a JSON-RPC 2.0 request with `params.id` and `params.message`
- AC-3.2: Message must have `role: "user"` and at least one `TextPart`
- AC-3.3: Response is a `Task` object with `state: "completed"` and `artifacts` array
- AC-3.4: Artifacts contain a `TextPart` with the assistant's full response
- AC-3.5: If the agent produces an error, task `state` is `"failed"` with `error.message`
- AC-3.6: Task `id` in response matches the `id` in the request
- AC-3.7: Invalid JSON-RPC → error code -32700; missing params → -32602

### US-4: Send Task with Streaming
As an orchestrator, I want to POST `tasks/sendSubscribe` and receive SSE updates, so I can display streaming output in real time.

**Acceptance Criteria:**
- AC-4.1: `tasks/sendSubscribe` returns `Content-Type: text/event-stream`
- AC-4.2: Each SSE event is a JSON-encoded `TaskStatusUpdateEvent` or `TaskArtifactUpdateEvent`
- AC-4.3: Status transitions emitted: `submitted` → `working` → `completed`
- AC-4.4: Streaming text chunks emitted as `TaskArtifactUpdateEvent` with `append: true`
- AC-4.5: Final event has `TaskStatusUpdateEvent` with `state: "completed"` and `final: true`
- AC-4.6: On agent error: status event with `state: "failed"` and `final: true`
- AC-4.7: SSE connection closed after `final: true` event

### US-5: Get Task Status
As an orchestrator, I want to `tasks/get` a previously submitted task, so I can poll status or retrieve results after the fact.

**Acceptance Criteria:**
- AC-5.1: `tasks/get` with valid `id` returns the `Task` object
- AC-5.2: Unknown task id → JSON-RPC error code -32001 (`TaskNotFound`)
- AC-5.3: Completed task artifacts are preserved in memory for at least the session duration

### US-6: Cancel Task
As an orchestrator, I want to `tasks/cancel` a running task, so I can stop long-running operations.

**Acceptance Criteria:**
- AC-6.1: `tasks/cancel` sets task state to `"canceled"` and signals abort
- AC-6.2: Canceling an already-completed task returns the task unchanged (idempotent)
- AC-6.3: Canceling an unknown task id → -32001 error

### US-7: Authentication
As a developer, I want to protect the A2A server with a Bearer token, so unauthorized callers cannot invoke the agent.

**Acceptance Criteria:**
- AC-7.1: If `CC_A2A_AUTH_TOKEN` env var is set, all requests (except `/.well-known/agent.json`) must include `Authorization: Bearer <token>`
- AC-7.2: Missing or wrong token → HTTP 401 with JSON-RPC error -32001
- AC-7.3: `/.well-known/agent.json` is always public (no auth required)
- AC-7.4: When no token is configured, all requests are permitted

### US-8: Multi-turn Conversations
As an orchestrator, I want to send follow-up messages to an existing task session, so I can conduct multi-turn conversations.

**Acceptance Criteria:**
- AC-8.1: `tasks/send` with an existing `id` and `sessionId` appends to that session's conversation
- AC-8.2: New `id` always starts a fresh session
- AC-8.3: Session state is maintained across multiple `tasks/send` calls with the same `sessionId`

### US-9: Configuration
As a developer, I want A2A server settings in `~/.claude/a2a.toml` with env-var overrides, so I can configure without CLI flags every time.

**Acceptance Criteria:**
- AC-9.1: `~/.claude/a2a.toml` is loaded on startup if present
- AC-9.2: Env vars override file: `CC_A2A_PORT`, `CC_A2A_HOST`, `CC_A2A_AUTH_TOKEN`, `CC_A2A_MAX_TASKS`
- AC-9.3: `--config PATH` flag loads a custom config file
- AC-9.4: Default max concurrent tasks: 10

### US-10: Health Endpoint
As an operator, I want `GET /health` to return server status, so I can probe liveness from orchestration infrastructure.

**Acceptance Criteria:**
- AC-10.1: `GET /health` returns HTTP 200 with `{"status":"ok","tasks":N}` where N is active task count
- AC-10.2: No auth required for `/health`

---

## Out of Scope

- Push notifications (A2A optional feature — `capabilities.pushNotifications: false`)
- `tasks/resubscribe` (re-attach SSE to existing task) — deferred
- File/data parts (only TextPart implemented; FilePart/DataPart → future)
- Agent-to-agent delegation (claude-rust calling other A2A agents)
- TLS (use a reverse proxy; same policy as relay server)
- Persistent task storage across restarts
