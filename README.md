# clauderust

Rust implementation of Claude Code — Anthropic's CLI for Claude.

**v0.17.35** -- Full parity with JS Claude Code v2.1.81

## Features

- Terminal UI with flexbox layout, streaming markdown, and syntax highlighting
- Agent swarm for parallel task execution across multiple workers
- MCP (Model Context Protocol) server and client integration with Channels push notifications
- Built-in tools: file read/write/edit, grep, glob, bash, notebook, RemoteTrigger
- Auto-Dream background memory consolidation between sessions
- Skills system for persistent, reusable agent capabilities
- Permission system with allow/deny rules and sandbox enforcement
- A2A and AG-UI protocol support for agent-to-agent communication
- Multi-model support including Claude and Qwen backends
- Session management with conversation history and resumption
- Non-streaming API fallback and time-based micro-compaction
- Configurable via CLAUDE.md project files and global settings

## Quick Start

```
git clone https://github.com/netadx1ai/claude-rust.git
cd claude-rust
cargo build --release -p claude-cli
```

Run the CLI:

```
./target/release/clauderust
```

## Architecture

The workspace contains 13 crates:

| Crate | Purpose |
|---|---|
| `claude-cli` | CLI binary and entry point |
| `claude-core` | Core types, session, and orchestration |
| `claude-api` | Anthropic API client and streaming |
| `claude-tools` | Tool definitions and execution |
| `claude-permissions` | Permission rules and sandbox |
| `claude-prompt` | System prompt construction |
| `claude-config` | Configuration loading and CLAUDE.md |
| `claude-mcp` | MCP server/client protocol |
| `claude-tui-v2` | Terminal UI with taffy layout engine |
| `claude-skills` | Persistent skills and memory |
| `claude-ui` | Shared UI abstractions |
| `claude-agent` | Agent swarm and parallel execution |
| `claude-qwen` | Qwen model backend |

## Build

```
cargo build --release -p claude-cli
```

Requires Rust 1.85+ (edition 2024).

## License

MIT
