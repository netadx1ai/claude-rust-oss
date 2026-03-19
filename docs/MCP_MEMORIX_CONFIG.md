# MCP Memorix Configuration

## Server Configuration

**Location:** `~/.claude/.mcp.json`

```json
{
  "mcpServers": {
    "memorix": {
      "command": "/Users/hoangiso/bin/memorix-proxy",
      "args": ["--port", "8420"]
    }
  }
}
```

## Connection Details

| Property | Value |
|----------|-------|
| Server Name | `memorix` |
| Transport | stdio (stdin/stdout) |
| Port | 8420 |
| Command | `/Users/hoangiso/bin/memorix-proxy` |
| Args | `--port 8420` |

## API Endpoints

Memorix exposes these HTTP endpoints via the proxy:

| Method | Endpoint | Description |
|--------|----------|-------------|
| `GET` | `/context` | Recall memory/context (raw) |
| `POST` | `/session` | Create/update session tracking |
| `POST` | `/ingest` | Store new memory content |

## Tool Names

Tools are namespaced as `mcp__memorix__<tool>`:

- `mcp__memorix__recall` - Retrieve relevant context
- `mcp__memorix__remember` - Store new information
- `mcp__memorix__session` - Manage session state

## Architecture

```
┌─────────────┐     stdio      ┌──────────────────┐     HTTP      ┌──────────────┐
│ Claude Code │ ◄────────────► │ memorix-proxy    │ ◄──────────►  │ Memorix API  │
│ (clauderust) │  (MCP JSON-RPC) │ (:8420)          │  (REST)       │ (PostgreSQL) │
└─────────────┘                └──────────────────┘               └──────────────┘
```

## Storage Backend

- **Database:** PostgreSQL
- **Embeddings:** Vector embeddings for semantic search
- **Session Tracking:** JSONL files for session metadata

## Configuration in Rust

The MCP config is loaded via `claude-mcp` crate:

```rust
use claude_mcp::config::{discover_configs, McpServerConfig};

// Discover all MCP configs from standard locations
let configs = discover_configs()?;

// Get memorix config
let memorix_config = configs.get("memorix");
```

## Permissions

Memorix tools are auto-allowed via the `mcp__*` permission pattern in `~/.claude/settings.json`:

```json
{
  "permissions": {
    "allow": [
      "mcp__*"
    ]
  }
}
```

## Usage in Prompts

When Memorix is available, context is injected via:

```xml
<memorix-context>
  <!-- Retrieved relevant memories -->
</memorix-context>
```

## Troubleshooting

### Check if Memorix is running

```bash
# Check if proxy is listening
lsof -i :8420

# Test HTTP endpoint
curl http://localhost:8420/context?query=test
```

### Restart Memorix

```bash
# Kill existing proxy
pkill memorix-proxy

# Restart
/Users/hoangiso/bin/memorix-proxy --port 8420 &
```

### Verify MCP Connection

```bash
# List connected MCP servers
clauderust mcp list

# Check memorix tools
clauderust mcp tools | grep memorix
```

## Related Files

- Config: `~/.claude/.mcp.json`
- Settings: `~/.claude/settings.json`
- Binary: `/Users/hoangiso/bin/memorix-proxy`
- Rust crate: `crates/claude-mcp/`

## References

- [MCP Protocol Spec](https://modelcontextprotocol.io/)
- [Claude Code MCP Docs](https://code.claude.com/docs/en/mcp)
- [Memorix HTTP API](docs/memorix-api.md)
