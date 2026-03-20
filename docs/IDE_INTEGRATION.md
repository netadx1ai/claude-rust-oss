# IDE Integration Protocol

**Version:** 1.0  
**Date:** 2026-03-20

---

## Overview

Claude Code supports IDE integrations via socket-based JSON-RPC communication. This allows IDEs like VS Code and JetBrains to communicate with the Claude Code agent for enhanced coding assistance.

---

## Architecture

```
┌─────────────┐     JSON-RPC      ┌─────────────┐     WebSocket     ┌─────────────┐
│   VS Code   │◄─────────────────►│  Socket     │◄─────────────────►│   Claude    │
│  Extension  │    HTTP/WS        │   Server    │    IPC            │   Agent     │
└─────────────┘                   └─────────────┘                   └─────────────┘
     :8080                              :8080
┌─────────────┐     JSON-RPC      ┌─────────────┐
│  JetBrains  │◄─────────────────►│  Socket     │
│   Plugin    │    HTTP           │   Server    │
└─────────────┘                   └─────────────┘
     :8081                              :8081
```

---

## Socket Server

### Starting the Server

```bash
# VS Code socket (WebSocket)
clauderust relay --port 8080 --protocol ws

# JetBrains socket (HTTP)
clauderust relay --port 8081 --protocol http

# Both sockets simultaneously
clauderust relay --vscode-port 8080 --jetbrains-port 8081
```

### Configuration

Socket settings can be configured in `~/.claude/settings.json`:

```json
{
  "ide": {
    "vscode": {
      "enabled": true,
      "port": 8080,
      "host": "localhost"
    },
    "jetbrains": {
      "enabled": true,
      "port": 8081,
      "host": "localhost"
    }
  }
}
```

---

## JSON-RPC Protocol

### Message Format

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "string",
  "params": {}
}
```

### Response Format

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {},
  "error": null
}
```

---

## VS Code Commands

### ide:connect

Initialize connection from VS Code extension.

**Request:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "ide:connect",
  "params": {
    "editor": "vscode",
    "version": "1.85.0",
    "workspace": "/path/to/workspace"
  }
}
```

**Response:**
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "result": {
    "status": "connected",
    "sessionId": "uuid-here"
  }
}
```

### ide:open

Open a file in the editor.

**Request:**
```json
{
  "method": "ide:open",
  "params": {
    "file": "/path/to/file.ts",
    "line": 42,
    "column": 10
  }
}
```

### ide:edit

Apply edits to the current file.

**Request:**
```json
{
  "method": "ide:edit",
  "params": {
    "file": "/path/to/file.ts",
    "edits": [
      {
        "range": {"start": {"line": 10, "col": 0}, "end": {"line": 12, "col": 0}},
        "text": "new content"
      }
    ]
  }
}
```

### ide:select

Select text in the editor.

**Request:**
```json
{
  "method": "ide:select",
  "params": {
    "start": {"line": 10, "col": 0},
    "end": {"line": 20, "col": 0}
  }
}
```

### ide:run

Run a command in the integrated terminal.

**Request:**
```json
{
  "method": "ide:run",
  "params": {
    "command": "npm test",
    "terminal": "new"
  }
}
```

---

## JetBrains Commands

### ide:connect

Initialize connection from JetBrains plugin.

**Request:**
```json
{
  "method": "ide:connect",
  "params": {
    "editor": "jetbrains",
    "product": "IntelliJ IDEA",
    "version": "2024.1",
    "project": "/path/to/project"
  }
}
```

### ide:navigate

Navigate to a symbol or file.

**Request:**
```json
{
  "method": "ide:navigate",
  "params": {
    "symbol": "MyClass",
    "file": "/path/to/MyClass.java",
    "line": 42
  }
}
```

### ide:refactor

Apply refactoring operations.

**Request:**
```json
{
  "method": "ide:refactor",
  "params": {
    "type": "rename",
    "file": "/path/to/File.java",
    "oldName": "oldMethod",
    "newName": "newMethod"
  }
}
```

### ide:debug

Start debugging session.

**Request:**
```json
{
  "method": "ide:debug",
  "params": {
    "action": "start",
    "config": "Debug Tests"
  }
}
```

---

## Events

### From IDE to Claude

| Event | Description |
|-------|-------------|
| `file:opened` | User opened a file |
| `file:saved` | User saved a file |
| `selection:changed` | User changed selection |
| `cursor:moved` | User moved cursor |
| `terminal:output` | Terminal produced output |

### From Claude to IDE

| Event | Description |
|-------|-------------|
| `diagnostic:new` | New diagnostic available |
| `code:generated` | Code generation complete |
| `task:complete` | Task finished |
| `error:occurred` | Error occurred |

---

## Security

### Authentication

Socket connections require authentication via token:

```json
{
  "method": "auth:token",
  "params": {
    "token": "your-secret-token"
  }
}
```

### Allowed Origins

Configure allowed origins in settings:

```json
{
  "ide": {
    "allowedOrigins": [
      "vscode-file://",
      "intellij://",
      "webstorm://"
    ]
  }
}
```

---

## Error Codes

| Code | Message | Description |
|------|---------|-------------|
| -32600 | Invalid Request | JSON-RPC 2.0 invalid request |
| -32601 | Method Not Found | Unknown method |
| -32602 | Invalid Params | Invalid method parameters |
| -32000 | Server Error | Server-side error |
| -32001 | Connection Refused | IDE connection refused |
| -32002 | File Not Found | Specified file doesn't exist |
| -32003 | Permission Denied | Insufficient permissions |

---

## Examples

### Complete VS Code Session

```json
// 1. Connect
{"method": "ide:connect", "params": {"editor": "vscode"}}
→ {"result": {"status": "connected", "sessionId": "abc123"}}

// 2. Open file
{"method": "ide:open", "params": {"file": "/src/app.ts", "line": 1}}
→ {"result": {"success": true}}

// 3. Request code generation
{"method": "code:generate", "params": {"prompt": "Add error handling"}}
→ {"result": {"code": "try { ... } catch (e) { ... }"}}

// 4. Apply edits
{"method": "ide:edit", "params": {"file": "/src/app.ts", "edits": [...]}}
→ {"result": {"success": true}}
```

---

## Implementation Status

| Feature | VS Code | JetBrains | Status |
|---------|---------|-----------|--------|
| Connect | ✅ | ✅ | Implemented |
| Open File | ✅ | ✅ | Implemented |
| Edit | ✅ | ✅ | Implemented |
| Select | ✅ | ⏳ | VS Code only |
| Navigate | ⏳ | ✅ | JetBrains only |
| Refactor | ⏳ | ✅ | JetBrains only |
| Debug | ⏳ | ⏳ | Planned |
| Run | ✅ | ⏳ | VS Code only |

---

## Troubleshooting

### Connection Refused

1. Check socket server is running: `clauderust relay --status`
2. Verify port is not in use: `lsof -i :8080`
3. Check firewall settings

### Authentication Failed

1. Regenerate token: `clauderust ide:token --generate`
2. Update IDE extension settings
3. Restart socket server

### Commands Not Working

1. Verify IDE extension version
2. Check protocol version compatibility
3. Review socket server logs

---

## Future Enhancements

- [ ] Bi-directional streaming for real-time collaboration
- [ ] Multi-editor support (multiple IDEs simultaneously)
- [ ] Custom command registration from IDEs
- [ ] Event filtering and subscription management
- [ ] Encryption for sensitive operations

---

## References

- [JSON-RPC 2.0 Specification](https://www.jsonrpc.org/specification)
- [VS Code Extension API](https://code.visualstudio.com/api)
- [JetBrains IntelliJ Platform](https://plugins.jetbrains.com/docs/intellij/welcome.html)
