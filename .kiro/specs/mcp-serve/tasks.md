# Tasks: MCP Server Mode

## T1 — Add Cargo dependencies to claude-cli
- Add `claude-tools = { workspace = true }` to `crates/claude-cli/Cargo.toml` if not present
- Add `claude-permissions = { workspace = true }` if not present

## T2 — Implement `serve()` in `crates/claude-cli/src/commands/mcp.rs`
Replace the stub with:
1. JSON-RPC framing helpers (`encode_mcp`, `read_mcp_message`)
2. `build_tool_context()` → constructs `ToolContext` with `cwd`, `PermissionMode::Auto`, no agent spawner
3. Main `serve()` loop: read → dispatch → write
4. `handle_message()`: match on method, call appropriate handler
5. `tools_list_response()`: iterate `registry.iter()`, map to MCP tool schema
6. `tools_call_response()`: validate + execute + format result

## T3 — Verify build passes
Run `cargo build` and fix any compilation errors.
