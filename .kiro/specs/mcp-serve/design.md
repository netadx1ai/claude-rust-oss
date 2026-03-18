# Design: MCP Server Mode

## Architecture

```
stdin ──► [read_mcp_message] ──► [dispatch] ──► [write_mcp_response] ──► stdout
                                     │
                              ┌──────┴──────┐
                              │ ToolRegistry │ (register_builtin_tools)
                              │ ToolContext  │ (cwd, PermissionMode::Auto)
                              └─────────────┘
```

## JSON-RPC Framing

Same as LSP: `Content-Length: N\r\n\r\n{body}`. Use `tokio::io` for async stdin/stdout.

## Key Functions

### `serve()` — main loop

```rust
async fn serve() -> Result<()> {
    let registry = register_builtin_tools();
    let mut ctx = build_tool_context();
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();
    let mut reader = BufReader::new(stdin);
    let stdout = Arc::new(Mutex::new(stdout));

    loop {
        match read_mcp_message(&mut reader).await {
            Ok(msg) => handle_message(msg, &registry, &mut ctx, &stdout).await,
            Err(e) if is_eof(&e) => break,
            Err(e) => { eprintln!("MCP read error: {e}"); break; }
        }
    }
    Ok(())
}
```

### `handle_message(msg, registry, ctx, stdout)`

Dispatch on `msg["method"]`:
- `"initialize"` → respond with `InitializeResult`
- `"notifications/initialized"` → no response (notification)
- `"ping"` → respond with `{}`
- `"tools/list"` → respond with `{tools: [...]}`
- `"tools/call"` → execute tool, respond with `{content: [...], isError: bool}`
- `"resources/list"` → respond with `{resources: []}`
- anything else → JSON-RPC error -32601 MethodNotFound

### `initialize_result()` → `serde_json::Value`

```json
{
  "protocolVersion": "2024-11-05",
  "serverInfo": {"name": "claude-code", "version": env!("CARGO_PKG_VERSION")},
  "capabilities": {"tools": {}}
}
```

### `tool_to_mcp(tool: &dyn Tool)` → `serde_json::Value`

```json
{"name": tool.name(), "description": tool.description(), "inputSchema": tool.input_schema()}
```

### `execute_tool_call(name, arguments, registry, ctx)` → `serde_json::Value`

1. Look up tool by name in registry (case-insensitive)
2. `validate_input` → if Err, return error content block
3. `execute(input, ctx)` → match `ToolResult`:
   - `Text(s)` → `[{"type":"text","text":s}]`, `isError: false`
   - `Error(s)` → `[{"type":"text","text":s}]`, `isError: true`
   - `Image{media_type,data}` → `[{"type":"image","source":{"type":"base64","mediaType":mt,"data":d}}]`
   - `Mixed(blocks)` → flatten each block

## Files

- `crates/claude-cli/src/commands/mcp.rs` — replace `serve()` with real implementation
- `crates/claude-core/src/mcp_server.rs` — (optional helper module, or inline in mcp.rs)

## Dependencies

`mcp.rs` can use `claude_tools::{register_builtin_tools, ToolContext, ToolResult}` which are already available via the workspace.

## Error Handling

- Unknown tool → `isError: true` content block (not a JSON-RPC error)
- Tool panic → `isError: true` with catch_unwind or anyhow error propagation
- EOF on stdin → clean exit
