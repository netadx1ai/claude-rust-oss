# Requirements: MCP Server Mode (`claude mcp serve`)

## Overview

When invoked as `claude mcp serve`, Claude Code should run as an MCP server over stdio, exposing its built-in tools to any MCP-compliant client. This is a standard JS Claude Code feature that currently exits with an error.

## User Stories

### US-1: Run as MCP server

**As a** developer using another MCP client,
**I want** to connect to Claude Code as an MCP server via stdio,
**So that** I can use Claude Code's tools (Bash, Read, Edit, Glob, Grep, etc.) from my own agent.

**Acceptance Criteria:**
- [ ] AC-1.1: `claude mcp serve` reads JSON-RPC messages from stdin and writes responses to stdout
- [ ] AC-1.2: Responds to `initialize` with server info and capabilities
- [ ] AC-1.3: Responds to `tools/list` with all built-in tool definitions (name, description, inputSchema)
- [ ] AC-1.4: Responds to `tools/call` by executing the named tool and returning its result
- [ ] AC-1.5: Responds to `ping` with an empty result
- [ ] AC-1.6: Responds to `resources/list` with an empty list (no resources exposed)
- [ ] AC-1.7: Handles unknown methods with a `MethodNotFound` JSON-RPC error (-32601)
- [ ] AC-1.8: Loop exits cleanly when stdin is closed (EOF)

### US-2: Tool execution in server mode

**As a** MCP client calling `tools/call`,
**I want** the tool to execute with the correct working directory and permissions,
**So that** file operations work relative to the server's cwd.

**Acceptance Criteria:**
- [ ] AC-2.1: Tools execute with `cwd = std::env::current_dir()`
- [ ] AC-2.2: Tool errors are returned as `isError: true` content blocks (not JSON-RPC errors)
- [ ] AC-2.3: Tool output (text, mixed) is returned as MCP content array

## Out of Scope

- Resources/subscriptions (not part of standard tool-only server)
- OAuth/authentication for the server itself
- WebSocket or SSE transport (stdio only for `mcp serve`)
- Streaming/partial tool results

## Constraints

- Must use JSON-RPC 2.0 framing with Content-Length headers (same as LSP)
- Server name: "claude-code", version from `CARGO_PKG_VERSION`
- ToolContext must be constructed with `PermissionMode::Auto` (non-interactive)
