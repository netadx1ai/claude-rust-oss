# Tasks: MCP OAuth PKCE Flow

## T1 — Add `begin_oauth_flow` implementation in `crates/claude-mcp/src/manager.rs`

Replace the bail stub with a real OAuth 2.0 PKCE flow.

The function signature becomes async:
```rust
pub async fn begin_oauth_flow(&self, server_name: &str) -> Result<String>
```

Implementation:
1. Look up the server config for `server_name`; get its `oauth_metadata_url` or derive from base URL
2. Generate PKCE code_verifier (43-128 random URL-safe chars) and code_challenge (SHA-256 base64url)
3. Generate state (random 16 bytes, hex encoded)
4. Construct authorization URL with: `response_type=code`, `client_id=claude-code`, `code_challenge`, `code_challenge_method=S256`, `state`, `redirect_uri=http://localhost:PORT`
5. Open URL in browser via `open::that()` (use `open` crate) or print for manual copy
6. Spin up a local HTTP server on a random port to receive the callback
7. Wait for callback with `code` + `state` params; verify state matches
8. Exchange code for tokens: POST to token endpoint with `grant_type=authorization_code`, `code`, `code_verifier`, `client_id`, `redirect_uri`
9. Store tokens in memory (or return them)
10. Return the access token

Use the `sha2` crate (already in workspace) for PKCE challenge.
Use `base64 = "0.22"` (already in workspace) for encoding.
Use `tokio::net::TcpListener` for callback server (no new deps).

## T2 — Add `open` crate to workspace if needed
Check if `open` crate is already available. If not, add `open = "5"` to workspace Cargo.toml and `open = { workspace = true }` to `claude-mcp/Cargo.toml`.

## T3 — Verify build passes
Run `cargo build` from workspace root and fix any compilation errors.
