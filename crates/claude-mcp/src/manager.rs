//! MCP connection manager for coordinating multiple servers.

use std::collections::HashMap;

use anyhow::{Context, Result};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use tracing::{debug, info, warn};

use crate::client::McpClient;
use crate::config::{self, McpServerConfig};
use crate::naming::mcp_tool_name;
use crate::types::{McpPromptDefinition, McpToolDefinition};

/// A tool definition with its server provenance.
#[derive(Debug, Clone)]
pub struct McpToolWithServer {
    /// The namespaced tool name (mcp__server__tool).
    pub namespaced_name: String,
    /// The original tool definition from the server.
    pub definition: McpToolDefinition,
    /// The server that provides this tool.
    pub server_name: String,
}

/// A prompt definition with its server provenance.
#[derive(Debug, Clone)]
pub struct McpPromptWithServer {
    /// The namespaced prompt name (mcp__server__prompt).
    pub namespaced_name: String,
    /// The original prompt definition from the server.
    pub definition: McpPromptDefinition,
    /// The server that provides this prompt.
    pub server_name: String,
}

/// Manages connections to all configured MCP servers.
pub struct McpManager {
    /// Connected clients indexed by server name.
    clients: HashMap<String, McpClient>,
    /// Cached tool list across all servers.
    tools: Vec<McpToolWithServer>,
    /// Cached prompt list across all servers.
    prompts: Vec<McpPromptWithServer>,
    /// Aggregated instructions from all servers.
    instructions: Vec<String>,
}

impl McpManager {
    /// Create an empty manager with no connections.
    pub fn new() -> Self {
        Self {
            clients: HashMap::new(),
            tools: Vec::new(),
            prompts: Vec::new(),
            instructions: Vec::new(),
        }
    }

    /// Discover MCP servers from config files and connect to all of them.
    pub async fn discover_and_connect() -> Result<Self> {
        let configs = config::discover_configs()?;
        let mut manager = Self::new();

        for (name, config) in &configs {
            match McpClient::connect(name, config).await {
                Ok(client) => {
                    info!("Connected to MCP server: {}", name);
                    manager.clients.insert(name.clone(), client);
                }
                Err(e) => {
                    warn!("Failed to connect to MCP server '{}': {}", name, e);
                }
            }
        }

        // Collect tools and prompts from all connected servers
        manager.refresh_tools().await?;
        let _ = manager.refresh_prompts().await; // prompts are optional, don't fail on error

        Ok(manager)
    }

    /// Connect to a specific MCP server and add it to the manager.
    pub async fn connect_server(
        &mut self,
        name: &str,
        config: &McpServerConfig,
    ) -> Result<()> {
        let client = McpClient::connect(name, config)
            .await
            .with_context(|| format!("Connecting to MCP server: {}", name))?;

        self.clients.insert(name.to_string(), client);

        // Refresh the tools and prompts lists
        self.refresh_tools().await?;
        let _ = self.refresh_prompts().await;

        Ok(())
    }

    /// Refresh the cached tool list from all connected servers.
    pub async fn refresh_tools(&mut self) -> Result<()> {
        let mut all_tools = Vec::new();

        for (server_name, client) in &self.clients {
            match client.list_tools().await {
                Ok(tools) => {
                    for tool in tools {
                        let namespaced = mcp_tool_name(server_name, &tool.name);
                        all_tools.push(McpToolWithServer {
                            namespaced_name: namespaced,
                            definition: tool,
                            server_name: server_name.clone(),
                        });
                    }
                }
                Err(e) => {
                    warn!(
                        "Failed to list tools from MCP server '{}': {}",
                        server_name, e
                    );
                }
            }
        }

        debug!("Collected {} tools from {} MCP servers", all_tools.len(), self.clients.len());
        self.tools = all_tools;
        Ok(())
    }

    /// Get all available tools across all connected servers.
    pub fn tools(&self) -> &[McpToolWithServer] {
        &self.tools
    }

    /// Refresh the cached prompt list from all connected servers.
    pub async fn refresh_prompts(&mut self) -> Result<()> {
        let mut all_prompts = Vec::new();

        for (server_name, client) in &self.clients {
            match client.list_prompts().await {
                Ok(prompts) => {
                    for prompt in prompts {
                        let namespaced = mcp_tool_name(server_name, &prompt.name);
                        all_prompts.push(McpPromptWithServer {
                            namespaced_name: namespaced,
                            definition: prompt,
                            server_name: server_name.clone(),
                        });
                    }
                }
                Err(e) => {
                    debug!(
                        "Failed to list prompts from MCP server '{}': {}",
                        server_name, e
                    );
                }
            }
        }

        debug!("Collected {} prompts from {} MCP servers", all_prompts.len(), self.clients.len());
        self.prompts = all_prompts;
        Ok(())
    }

    /// Get all available prompts across all connected servers.
    pub fn prompts(&self) -> &[McpPromptWithServer] {
        &self.prompts
    }

    /// Get a specific prompt by namespaced name with optional arguments.
    pub async fn get_prompt(
        &self,
        namespaced_name: &str,
        arguments: Option<serde_json::Value>,
    ) -> Result<Vec<crate::types::McpPromptMessage>> {
        let prompt = self
            .prompts
            .iter()
            .find(|p| p.namespaced_name == namespaced_name)
            .with_context(|| format!("Unknown MCP prompt: {}", namespaced_name))?;

        let client = self
            .clients
            .get(&prompt.server_name)
            .with_context(|| {
                format!(
                    "MCP server '{}' not connected (for prompt {})",
                    prompt.server_name, namespaced_name
                )
            })?;

        client.get_prompt(&prompt.definition.name, arguments).await
    }

    /// Get all aggregated instructions.
    pub fn instructions(&self) -> &[String] {
        &self.instructions
    }

    /// Call a tool by its namespaced name.
    pub async fn call_tool(
        &self,
        namespaced_name: &str,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value> {
        // Find the tool
        let tool = self
            .tools
            .iter()
            .find(|t| t.namespaced_name == namespaced_name)
            .with_context(|| format!("Unknown MCP tool: {}", namespaced_name))?;

        // Find the client
        let client = self
            .clients
            .get(&tool.server_name)
            .with_context(|| {
                format!(
                    "MCP server '{}' not connected (for tool {})",
                    tool.server_name, namespaced_name
                )
            })?;

        client
            .call_tool(&tool.definition.name, arguments)
            .await
    }

    /// Read a resource by URI from a specific server.
    pub async fn read_resource(
        &self,
        server_name: &str,
        uri: &str,
    ) -> Result<crate::types::McpResourceContent> {
        let client = self
            .clients
            .get(server_name)
            .with_context(|| format!("MCP server '{}' not connected", server_name))?;
        client.read_resource(uri).await
    }

    /// Subscribe to updates for a resource on a specific server.
    pub async fn subscribe_resource(
        &self,
        server_name: &str,
        uri: &str,
    ) -> Result<()> {
        let client = self
            .clients
            .get(server_name)
            .with_context(|| format!("MCP server '{}' not connected", server_name))?;
        client.subscribe_resource(uri).await
    }

    /// Unsubscribe from resource updates on a specific server.
    pub async fn unsubscribe_resource(
        &self,
        server_name: &str,
        uri: &str,
    ) -> Result<()> {
        let client = self
            .clients
            .get(server_name)
            .with_context(|| format!("MCP server '{}' not connected", server_name))?;
        client.unsubscribe_resource(uri).await
    }

    /// Check health of all connected servers.
    pub fn check_health(&self) -> HashMap<String, bool> {
        self.clients
            .iter()
            .map(|(name, client)| (name.clone(), client.is_connected()))
            .collect()
    }

    /// Get the list of connected server names.
    pub fn server_names(&self) -> Vec<&str> {
        self.clients.keys().map(|s| s.as_str()).collect()
    }

    /// Disconnect a specific server.
    pub async fn disconnect_server(&mut self, name: &str) -> Result<()> {
        if let Some(client) = self.clients.remove(name) {
            client.close().await?;
            // Refresh tools to remove the disconnected server's tools
            self.tools.retain(|t| t.server_name != name);
        }
        Ok(())
    }

    /// Disconnect all servers and clean up.
    pub async fn shutdown(self) -> Result<()> {
        for (name, client) in self.clients {
            debug!("Disconnecting MCP server: {}", name);
            if let Err(e) = client.close().await {
                warn!("Error closing MCP server '{}': {}", name, e);
            }
        }
        Ok(())
    }

    /// Begin an OAuth 2.0 PKCE flow for an MCP server given explicit endpoint URLs.
    ///
    /// This performs the full browser-redirect flow:
    /// 1. Generate PKCE code_verifier + S256 code_challenge.
    /// 2. Bind a local callback listener on a random port.
    /// 3. Open the browser to the authorization URL.
    /// 4. Wait up to 120 s for the redirect callback.
    /// 5. Verify the `state` parameter to guard against CSRF.
    /// 6. Exchange the authorization code for an access token.
    ///
    /// Returns the access token on success.
    pub async fn begin_oauth_flow_with_config(
        &self,
        server_name: &str,
        auth_url: &str,
        token_url: &str,
    ) -> Result<String> {
        // --- 1. Generate PKCE pair ---
        let (code_verifier, code_challenge) = generate_pkce_pair();

        // --- 2. Generate state ---
        let state = uuid::Uuid::new_v4().simple().to_string();

        // --- 3. Bind local callback listener on a random port ---
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let redirect_uri = format!("http://127.0.0.1:{port}/callback");
        debug!(port, "MCP OAuth callback listener bound");

        // --- 4. Build authorization URL ---
        let full_auth_url = format!(
            "{}?response_type=code&client_id={}&redirect_uri={}&\
             code_challenge={}&code_challenge_method=S256&state={}",
            auth_url,
            percent_encode("claude-code"),
            percent_encode(&redirect_uri),
            percent_encode(&code_challenge),
            percent_encode(&state),
        );

        // --- 5. Open browser ---
        info!(server = server_name, "Opening browser for MCP OAuth authorization");
        eprintln!("Opening browser for MCP OAuth authorization ({server_name})...");
        eprintln!("URL: {full_auth_url}");
        if let Err(e) = open::that(&full_auth_url) {
            eprintln!("Could not open browser automatically: {e}");
            eprintln!("Please open the URL above manually.");
        }

        // --- 6. Wait for callback ---
        eprintln!("Waiting for OAuth callback on http://127.0.0.1:{port}/callback ...");
        let (mut stream, _) = tokio::time::timeout(
            std::time::Duration::from_secs(120),
            listener.accept(),
        )
        .await
        .map_err(|_| anyhow::anyhow!("OAuth callback timed out after 120 s for '{server_name}'"))?
        .map_err(|e| anyhow::anyhow!("OAuth callback accept error for '{server_name}': {e}"))?;

        // Read the HTTP request line.
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut buf = vec![0u8; 4096];
        let n = stream
            .read(&mut buf)
            .await
            .context("failed to read OAuth callback request")?;
        let request = String::from_utf8_lossy(&buf[..n]);
        let first_line = request.lines().next().unwrap_or_default();
        // "GET /callback?code=XXX&state=YYY HTTP/1.1"
        let path = first_line.split_whitespace().nth(1).unwrap_or_default();

        // Parse query params.
        let query = path.split('?').nth(1).unwrap_or_default();
        let mut returned_code = String::new();
        let mut returned_state = String::new();
        for pair in query.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                match k {
                    "code" => returned_code = v.to_string(),
                    "state" => returned_state = v.to_string(),
                    _ => {}
                }
            }
        }

        // Send success response to browser.
        let response = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n\
            <html><body><h1>Authorization successful!</h1>\
            <p>You may close this tab and return to the terminal.</p></body></html>";
        if let Err(e) = stream.write_all(response.as_bytes()).await {
            tracing::warn!("failed to send OAuth callback response: {e}");
        }
        if let Err(e) = stream.shutdown().await {
            tracing::warn!("failed to shutdown OAuth callback stream: {e}");
        }

        // --- 7. Verify state ---
        if returned_state != state {
            anyhow::bail!(
                "OAuth state mismatch for '{}' — possible CSRF attack (got '{}', expected '{}')",
                server_name,
                returned_state,
                state,
            );
        }
        if returned_code.is_empty() {
            anyhow::bail!(
                "OAuth callback for '{}' did not include an authorization code",
                server_name
            );
        }

        // --- 8. Exchange authorization code for access token ---
        let http_client = reqwest::Client::new();
        let token_resp = http_client
            .post(token_url)
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", &returned_code),
                ("redirect_uri", &redirect_uri),
                ("client_id", "claude-code"),
                ("code_verifier", &code_verifier),
            ])
            .send()
            .await
            .with_context(|| format!("token exchange request failed for '{server_name}'"))?;

        if !token_resp.status().is_success() {
            let status = token_resp.status();
            let body = token_resp.text().await.unwrap_or_default();
            anyhow::bail!(
                "token exchange failed for '{}' (HTTP {status}): {body}",
                server_name
            );
        }

        let token_json: serde_json::Value = token_resp
            .json()
            .await
            .with_context(|| format!("invalid token response JSON from '{server_name}'"))?;

        let access_token = token_json["access_token"]
            .as_str()
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "Token response from '{}' missing 'access_token': {token_json}",
                    server_name
                )
            })?
            .to_string();

        info!(server = server_name, "MCP OAuth flow complete; access token obtained");
        eprintln!("OAuth flow complete for '{server_name}'. Access token obtained.");

        Ok(access_token)
    }

    /// Begin an OAuth flow for a server that requires it.
    ///
    /// This shim exists for backward compatibility.  Because OAuth endpoint
    /// URLs are not stored inside `McpManager`, callers that know the
    /// authorization and token endpoint URLs should use
    /// [`begin_oauth_flow_with_config`](Self::begin_oauth_flow_with_config)
    /// directly.
    pub async fn begin_oauth_flow(&self, server_name: &str) -> Result<String> {
        anyhow::bail!(
            "OAuth endpoints for '{}' are not known to McpManager.  \
             Call begin_oauth_flow_with_config(name, auth_url, token_url) instead, \
             supplying the authorization and token endpoint URLs from the server's \
             OAuth metadata.",
            server_name
        )
    }
}

/// Generate a PKCE (code_verifier, code_challenge) pair.
///
/// The verifier is 64 URL-safe characters derived from two UUIDs.
/// The challenge is the S256 (SHA-256 + base64url) of the verifier.
fn generate_pkce_pair() -> (String, String) {
    let raw = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple(),
    );
    // UUIDs without hyphens are 32 hex chars each → 64 total, all URL-safe.
    let code_verifier = raw[..64].to_string();

    let digest = Sha256::digest(code_verifier.as_bytes());
    let code_challenge = URL_SAFE_NO_PAD.encode(digest);

    (code_verifier, code_challenge)
}

/// Percent-encode a string for use in a URL query parameter value.
///
/// Only unreserved characters (RFC 3986 §2.3) are left as-is; all other
/// bytes are `%XX`-encoded.
fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push_str(&format!("{b:02X}"));
            }
        }
    }
    out
}

impl Default for McpManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};

    // --- McpManager basic construction ---

    #[test]
    fn manager_new_has_no_clients() {
        let manager = McpManager::new();
        assert!(manager.server_names().is_empty());
    }

    #[test]
    fn manager_new_has_no_tools() {
        let manager = McpManager::new();
        assert!(manager.tools().is_empty());
    }

    #[test]
    fn manager_new_has_no_instructions() {
        let manager = McpManager::new();
        assert!(manager.instructions().is_empty());
    }

    #[test]
    fn manager_default_equals_new() {
        let manager = McpManager::default();
        assert!(manager.server_names().is_empty());
        assert!(manager.tools().is_empty());
    }

    // --- check_health on empty manager ---

    #[test]
    fn manager_check_health_empty_returns_empty_map() {
        let manager = McpManager::new();
        let health = manager.check_health();
        assert!(health.is_empty());
    }

    // --- McpToolWithServer ---

    #[test]
    fn mcp_tool_with_server_fields() {
        let tool = McpToolWithServer {
            namespaced_name: "mcp__myserver_do_thing".to_string(),
            definition: crate::types::McpToolDefinition {
                name: "do_thing".to_string(),
                description: Some("Does a thing".to_string()),
                input_schema: serde_json::Value::Null,
            },
            server_name: "myserver".to_string(),
        };
        assert_eq!(tool.namespaced_name, "mcp__myserver_do_thing");
        assert_eq!(tool.server_name, "myserver");
        assert_eq!(tool.definition.name, "do_thing");
    }

    // --- begin_oauth_flow error path ---

    #[tokio::test]
    async fn begin_oauth_flow_returns_error_when_no_endpoints_known() {
        let manager = McpManager::new();
        let result = manager.begin_oauth_flow("my-server").await;
        assert!(result.is_err());
        let err_msg = format!("{}", result.unwrap_err());
        assert!(err_msg.contains("my-server"));
    }

    // --- PKCE pair generation (via percent_encode helper) ---

    #[test]
    fn percent_encode_unreserved_chars_unchanged() {
        let input = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_.~";
        let encoded = percent_encode(input);
        assert_eq!(encoded, input);
    }

    #[test]
    fn percent_encode_space_becomes_percent_20() {
        let encoded = percent_encode("hello world");
        assert_eq!(encoded, "hello%20world");
    }

    #[test]
    fn percent_encode_slash_encoded() {
        let encoded = percent_encode("http://example.com/path");
        assert!(encoded.contains("%3A"), "colon should be encoded");
        assert!(encoded.contains("%2F"), "slash should be encoded");
    }

    #[test]
    fn percent_encode_empty_string() {
        let encoded = percent_encode("");
        assert_eq!(encoded, "");
    }

    // --- generate_pkce_pair properties ---

    #[test]
    fn pkce_verifier_is_64_chars() {
        let (verifier, _) = generate_pkce_pair();
        assert_eq!(verifier.len(), 64, "code_verifier must be 64 chars");
    }

    #[test]
    fn pkce_verifier_is_url_safe() {
        let (verifier, _) = generate_pkce_pair();
        for ch in verifier.chars() {
            assert!(
                ch.is_ascii_alphanumeric(),
                "code_verifier must be alphanumeric, got '{}'",
                ch
            );
        }
    }

    #[test]
    fn pkce_challenge_matches_s256_of_verifier() {
        let (verifier, challenge) = generate_pkce_pair();
        let digest = Sha256::digest(verifier.as_bytes());
        let expected = URL_SAFE_NO_PAD.encode(digest);
        assert_eq!(challenge, expected, "challenge must be S256 of verifier");
    }

    #[test]
    fn pkce_pair_generates_unique_values() {
        let (v1, c1) = generate_pkce_pair();
        let (v2, c2) = generate_pkce_pair();
        assert_ne!(v1, v2, "verifiers should be unique");
        assert_ne!(c1, c2, "challenges should be unique");
    }
}
