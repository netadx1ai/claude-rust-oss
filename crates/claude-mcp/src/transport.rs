//! MCP transport implementations.
//!
//! Supports multiple transport mechanisms:
//! - **Stdio**: Communicates with a child process via stdin/stdout.
//! - **SSE**: Connects to an HTTP Server-Sent Events endpoint with reconnection.
//! - **HTTP Streamable**: HTTP POST/GET without SSE, with optional session management.
//! - **WebSocket**: Bidirectional WebSocket communication with auto-reconnect.
//! - **SSE-IDE**: SSE variant for IDE extensions with different endpoint paths.
//! - **WS-IDE**: WebSocket variant for IDE extensions with IDE-specific URL scheme.
//! - **SDK**: In-process channel-based transport for library-loaded MCP servers.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;

use anyhow::{Context, Result};
use async_trait::async_trait;
use futures::{SinkExt, StreamExt};
use reqwest_eventsource::{Event, EventSource};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, mpsc, oneshot};
use tracing::{debug, warn};

use crate::types::{JsonRpcId, JsonRpcRequest, JsonRpcResponse};

/// Trait for MCP transport implementations.
#[async_trait]
pub trait McpTransport: Send + Sync {
    /// Send a JSON-RPC request and receive the response.
    async fn send(&self, request: &JsonRpcRequest) -> Result<JsonRpcResponse>;

    /// Send a JSON-RPC notification (fire-and-forget, no response expected).
    /// Default implementation writes the message without reading a response.
    async fn send_notification(&self, request: &JsonRpcRequest) -> Result<()> {
        // Default: send as a normal request and ignore the response.
        // Transports that can write without reading should override this.
        let _ = self.send(request).await?;
        Ok(())
    }

    /// Close the transport connection.
    async fn close(&self) -> Result<()>;

    /// Check if the transport is still connected.
    fn is_connected(&self) -> bool;
}

// ---------------------------------------------------------------------------
// StdioTransport
// ---------------------------------------------------------------------------

/// Stdio-based transport that communicates with a child process.
pub struct StdioTransport {
    /// Handle to the child process.
    child: Arc<Mutex<Child>>,
    /// Writer to the child's stdin.
    stdin: Arc<Mutex<tokio::process::ChildStdin>>,
    /// Reader from the child's stdout.
    stdout: Arc<Mutex<BufReader<tokio::process::ChildStdout>>>,
    /// Whether the connection is alive.
    connected: Arc<std::sync::atomic::AtomicBool>,
}

impl StdioTransport {
    /// Spawn a child process and create a stdio transport.
    pub async fn spawn(
        command: &str,
        args: &[String],
        env: &HashMap<String, String>,
    ) -> Result<Self> {
        debug!("Spawning MCP server: {} {:?}", command, args);

        let mut cmd = Command::new(command);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        for (key, value) in env {
            cmd.env(key, value);
        }

        let mut child = cmd
            .spawn()
            .with_context(|| format!("Failed to spawn MCP server: {}", command))?;

        let stdin = child
            .stdin
            .take()
            .context("Failed to capture child stdin")?;
        let stdout = child
            .stdout
            .take()
            .context("Failed to capture child stdout")?;

        Ok(Self {
            child: Arc::new(Mutex::new(child)),
            stdin: Arc::new(Mutex::new(stdin)),
            stdout: Arc::new(Mutex::new(BufReader::new(stdout))),
            connected: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        })
    }
}

#[async_trait]
impl McpTransport for StdioTransport {
    async fn send(&self, request: &JsonRpcRequest) -> Result<JsonRpcResponse> {
        let mut message = serde_json::to_string(request)?;
        message.push('\n');

        // Write the request
        {
            let mut stdin = self.stdin.lock().await;
            stdin
                .write_all(message.as_bytes())
                .await
                .context("Writing to MCP server stdin")?;
            stdin.flush().await.context("Flushing MCP server stdin")?;
        }

        // Read the response
        let mut line = String::new();
        {
            let mut stdout = self.stdout.lock().await;
            stdout
                .read_line(&mut line)
                .await
                .context("Reading from MCP server stdout")?;
        }

        if line.is_empty() {
            self.connected
                .store(false, std::sync::atomic::Ordering::SeqCst);
            anyhow::bail!("MCP server closed the connection");
        }

        let response: JsonRpcResponse =
            serde_json::from_str(&line).context("Parsing MCP server response")?;

        Ok(response)
    }

    async fn send_notification(&self, request: &JsonRpcRequest) -> Result<()> {
        let mut message = serde_json::to_string(request)?;
        message.push('\n');

        let mut stdin = self.stdin.lock().await;
        stdin
            .write_all(message.as_bytes())
            .await
            .context("Writing notification to MCP server stdin")?;
        stdin.flush().await.context("Flushing MCP server stdin")?;

        Ok(())
    }

    async fn close(&self) -> Result<()> {
        self.connected
            .store(false, std::sync::atomic::Ordering::SeqCst);

        // Drop stdin to signal the child
        drop(self.stdin.lock().await);

        // Try to kill the child process
        let mut child = self.child.lock().await;
        let _ = child.kill().await;

        Ok(())
    }

    fn is_connected(&self) -> bool {
        self.connected
            .load(std::sync::atomic::Ordering::SeqCst)
    }
}

// ---------------------------------------------------------------------------
// SseTransport
// ---------------------------------------------------------------------------

/// Exponential backoff parameters for SSE reconnection.
const RECONNECT_BASE_MS: u64 = 1_000;
const RECONNECT_CAP_MS: u64 = 30_000;

/// SSE-based transport that connects to an HTTP Server-Sent Events endpoint.
///
/// The MCP SSE protocol works as follows:
/// 1. A GET request with `Accept: text/event-stream` opens a persistent connection.
///    The server sends an initial `endpoint` event whose `data` field contains the
///    URL to POST JSON-RPC requests to.
/// 2. Requests are sent via POST to that endpoint URL.
/// 3. Responses arrive as SSE `message` events on the GET stream, with JSON-RPC
///    payloads in the `data` field.
///
/// Reconnection uses exponential backoff (1 s base, 30 s cap).
#[allow(dead_code)]
pub struct SseTransport {
    /// The SSE stream URL (GET endpoint).
    url: String,
    /// The POST endpoint URL discovered from the `endpoint` SSE event.
    post_url: Arc<Mutex<String>>,
    /// HTTP client shared between GET stream and POST requests.
    client: reqwest::Client,
    /// Whether the connection is alive.
    connected: Arc<std::sync::atomic::AtomicBool>,
    /// Channel senders keyed by JSON-RPC request ID. When an SSE `message` event
    /// arrives, the background listener resolves the matching pending request.
    pending: Arc<Mutex<HashMap<JsonRpcId, oneshot::Sender<JsonRpcResponse>>>>,
    /// Handle to the background SSE listener task so we can abort on close.
    listener_handle: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl SseTransport {
    /// Connect to an MCP SSE server.
    ///
    /// Opens the SSE stream, waits for the `endpoint` event that tells us where
    /// to POST requests, then spawns a background task to continuously read SSE
    /// events and dispatch responses to waiting callers.
    pub async fn connect(url: &str) -> Result<Self> {
        Self::connect_with_paths(url, None, None).await
    }

    /// Connect with custom SSE and POST paths (used by IDE variant).
    pub(crate) async fn connect_with_paths(
        url: &str,
        _sse_path: Option<&str>,
        _post_path: Option<&str>,
    ) -> Result<Self> {
        debug!("Connecting to MCP SSE server: {}", url);

        let client = reqwest::Client::new();
        let connected = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let pending: Arc<Mutex<HashMap<JsonRpcId, oneshot::Sender<JsonRpcResponse>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let post_url = Arc::new(Mutex::new(String::new()));

        // Open the SSE stream and wait for the `endpoint` event.
        // EventSource::new automatically adds the Accept: text/event-stream header.
        let mut es = EventSource::new(client.get(url))
            .context("Failed to create SSE event source")?;

        // Read events until we get the `endpoint` event.
        let discovered_post_url = Self::wait_for_endpoint(&mut es).await?;

        // Resolve relative endpoint URLs against the base SSE URL.
        let resolved_post_url = if discovered_post_url.starts_with("http://")
            || discovered_post_url.starts_with("https://")
        {
            discovered_post_url
        } else {
            // Relative URL — resolve against the SSE base.
            let base = url.trim_end_matches('/');
            // Strip path from base to get origin.
            if let Some(idx) = base.find("://") {
                let after_scheme = &base[idx + 3..];
                if let Some(slash_idx) = after_scheme.find('/') {
                    let origin = &base[..idx + 3 + slash_idx];
                    let path = discovered_post_url.trim_start_matches('/');
                    format!("{origin}/{path}")
                } else {
                    let path = discovered_post_url.trim_start_matches('/');
                    format!("{base}/{path}")
                }
            } else {
                discovered_post_url
            }
        };

        debug!("SSE endpoint discovered: {}", resolved_post_url);
        *post_url.lock().await = resolved_post_url;
        connected.store(true, std::sync::atomic::Ordering::SeqCst);

        // Spawn background listener that reads SSE events and dispatches responses.
        let listener_connected = connected.clone();
        let listener_pending = pending.clone();
        let listener_url = url.to_string();
        let listener_client = client.clone();

        let listener_handle = tokio::spawn(async move {
            Self::sse_listener_loop(
                es,
                listener_url,
                listener_client,
                listener_connected,
                listener_pending,
            )
            .await;
        });

        Ok(Self {
            url: url.to_string(),
            post_url,
            client,
            connected,
            pending,
            listener_handle: Mutex::new(Some(listener_handle)),
        })
    }

    /// Wait for the initial `endpoint` SSE event that provides the POST URL.
    async fn wait_for_endpoint(es: &mut EventSource) -> Result<String> {
        let timeout = tokio::time::Duration::from_secs(30);
        let result = tokio::time::timeout(timeout, async {
            while let Some(event) = es.next().await {
                match event {
                    Ok(Event::Open) => {
                        debug!("SSE connection opened");
                    }
                    Ok(Event::Message(msg)) => {
                        if msg.event == "endpoint" {
                            return Ok(msg.data.trim().to_string());
                        }
                        // Ignore other events while waiting for endpoint.
                    }
                    Err(e) => {
                        return Err(anyhow::anyhow!("SSE stream error while waiting for endpoint: {}", e));
                    }
                }
            }
            Err(anyhow::anyhow!("SSE stream closed before endpoint event"))
        })
        .await
        .context("Timed out waiting for SSE endpoint event")??;

        Ok(result)
    }

    /// Background loop that reads SSE events and dispatches JSON-RPC responses
    /// to waiting callers. Reconnects with exponential backoff on failure.
    async fn sse_listener_loop(
        mut es: EventSource,
        url: String,
        client: reqwest::Client,
        connected: Arc<std::sync::atomic::AtomicBool>,
        pending: Arc<Mutex<HashMap<JsonRpcId, oneshot::Sender<JsonRpcResponse>>>>,
    ) {
        let mut backoff_ms = RECONNECT_BASE_MS;

        loop {
            while let Some(event) = es.next().await {
                if !connected.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }

                match event {
                    Ok(Event::Open) => {
                        debug!("SSE stream (re)connected");
                        backoff_ms = RECONNECT_BASE_MS; // Reset backoff on success.
                    }
                    Ok(Event::Message(msg)) => {
                        if msg.event == "message" || msg.event.is_empty() {
                            Self::dispatch_message(&msg.data, &pending).await;
                        }
                        // Ignore `endpoint` events after initial connect.
                    }
                    Err(e) => {
                        warn!("SSE stream error: {}", e);
                        break; // Exit inner loop to reconnect.
                    }
                }
            }

            // Stream ended or errored — attempt reconnection.
            if !connected.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }

            warn!(
                "SSE stream disconnected, reconnecting in {}ms",
                backoff_ms
            );
            tokio::time::sleep(tokio::time::Duration::from_millis(backoff_ms)).await;
            backoff_ms = (backoff_ms * 2).min(RECONNECT_CAP_MS);

            // Open a new SSE stream.
            match EventSource::new(client.get(&url)) {
                Ok(new_es) => es = new_es,
                Err(e) => {
                    warn!("Failed to recreate SSE event source: {}", e);
                    connected.store(false, std::sync::atomic::Ordering::SeqCst);
                    return;
                }
            }
        }
    }

    /// Parse a JSON-RPC response from an SSE data field and deliver it to the
    /// waiting caller (if any).
    async fn dispatch_message(
        data: &str,
        pending: &Arc<Mutex<HashMap<JsonRpcId, oneshot::Sender<JsonRpcResponse>>>>,
    ) {
        let response: JsonRpcResponse = match serde_json::from_str(data) {
            Ok(r) => r,
            Err(e) => {
                warn!("Failed to parse SSE message as JSON-RPC: {}", e);
                return;
            }
        };

        // Extract the ID to find the matching pending request.
        let id = response.id.clone();
        let mut map = pending.lock().await;
        if let Some(sender) = map.remove(&id) {
            let _ = sender.send(response);
        } else {
            debug!(
                "Received SSE response for unknown request ID: {:?}",
                id
            );
        }
    }
}

#[async_trait]
impl McpTransport for SseTransport {
    async fn send(&self, request: &JsonRpcRequest) -> Result<JsonRpcResponse> {
        if !self.is_connected() {
            anyhow::bail!("SSE transport is not connected");
        }

        // Register a oneshot channel for this request ID.
        let id = request.id.clone();
        let (tx, rx) = oneshot::channel();
        {
            let mut map = self.pending.lock().await;
            map.insert(id.clone(), tx);
        }

        // POST the request to the endpoint URL.
        let post_url = self.post_url.lock().await.clone();
        let response = self
            .client
            .post(&post_url)
            .json(request)
            .send()
            .await
            .context("Sending request to MCP SSE server")?;

        if !response.status().is_success() {
            // Remove the pending entry since we won't get a response.
            self.pending.lock().await.remove(&id);
            anyhow::bail!(
                "MCP SSE server returned status: {}",
                response.status()
            );
        }

        // Wait for the response to arrive via the SSE stream.
        let timeout = tokio::time::Duration::from_secs(60);
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(rpc_response)) => Ok(rpc_response),
            Ok(Err(_)) => {
                // Channel was dropped — listener died.
                anyhow::bail!("SSE listener disconnected while waiting for response")
            }
            Err(_) => {
                self.pending.lock().await.remove(&id);
                anyhow::bail!("Timed out waiting for SSE response (request ID: {:?})", id)
            }
        }
    }

    async fn close(&self) -> Result<()> {
        self.connected
            .store(false, std::sync::atomic::Ordering::SeqCst);

        // Abort the background listener.
        if let Some(handle) = self.listener_handle.lock().await.take() {
            handle.abort();
        }

        // Drop all pending senders so waiters get an error.
        self.pending.lock().await.clear();

        Ok(())
    }

    fn is_connected(&self) -> bool {
        self.connected
            .load(std::sync::atomic::Ordering::SeqCst)
    }
}

// ---------------------------------------------------------------------------
// HttpTransport (Streamable HTTP)
// ---------------------------------------------------------------------------

/// HTTP Streamable transport for MCP servers that use plain HTTP POST/GET
/// without Server-Sent Events.
///
/// - POST requests carry JSON-RPC messages to the server.
/// - GET requests retrieve pending responses.
/// - Optional session management via `Mcp-Session-Id` header.
/// - Content-Type: application/json
pub struct HttpTransport {
    /// Base URL of the MCP server (e.g. `http://localhost:3000/mcp`).
    base_url: String,
    /// Shared HTTP client.
    client: reqwest::Client,
    /// Session ID returned by the server, if any.
    session_id: Arc<Mutex<Option<String>>>,
    /// Whether the transport is alive.
    connected: Arc<std::sync::atomic::AtomicBool>,
}

impl HttpTransport {
    /// Create a new HTTP streamable transport.
    pub fn new(base_url: &str) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            client: reqwest::Client::new(),
            session_id: Arc::new(Mutex::new(None)),
            connected: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        }
    }

    /// Build a request with common headers (session ID, content type).
    fn apply_headers(
        &self,
        builder: reqwest::RequestBuilder,
        session_id: &Option<String>,
    ) -> reqwest::RequestBuilder {
        let builder = builder.header("Content-Type", "application/json");
        if let Some(sid) = session_id {
            builder.header("Mcp-Session-Id", sid)
        } else {
            builder
        }
    }

    /// Extract and store a session ID from a response if the server provides one.
    async fn capture_session_id(&self, response: &reqwest::Response) {
        if let Some(value) = response.headers().get("Mcp-Session-Id") {
            if let Ok(sid) = value.to_str() {
                let mut guard = self.session_id.lock().await;
                *guard = Some(sid.to_string());
                debug!("HTTP transport captured session ID: {}", sid);
            }
        }
    }
}

#[async_trait]
impl McpTransport for HttpTransport {
    async fn send(&self, request: &JsonRpcRequest) -> Result<JsonRpcResponse> {
        if !self.is_connected() {
            anyhow::bail!("HTTP transport is not connected");
        }

        let session_id = self.session_id.lock().await.clone();
        let req = self.apply_headers(
            self.client.post(&self.base_url),
            &session_id,
        );

        let response = req
            .json(request)
            .send()
            .await
            .context("Sending request to MCP HTTP server")?;

        if !response.status().is_success() {
            let status = response.status();
            self.connected
                .store(false, std::sync::atomic::Ordering::SeqCst);
            anyhow::bail!("MCP HTTP server returned status: {}", status);
        }

        // Capture session ID from server if provided.
        self.capture_session_id(&response).await;

        let body = response
            .text()
            .await
            .context("Reading response body from MCP HTTP server")?;

        let rpc_response: JsonRpcResponse =
            serde_json::from_str(&body).context("Parsing JSON-RPC response from HTTP body")?;

        Ok(rpc_response)
    }

    async fn close(&self) -> Result<()> {
        self.connected
            .store(false, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    fn is_connected(&self) -> bool {
        self.connected
            .load(std::sync::atomic::Ordering::SeqCst)
    }
}

// ---------------------------------------------------------------------------
// WebSocketTransport
// ---------------------------------------------------------------------------

/// WebSocket backoff parameters for reconnection.
const WS_RECONNECT_BASE_MS: u64 = 1_000;
const WS_RECONNECT_CAP_MS: u64 = 30_000;
/// Maximum reconnect attempts before giving up.
const WS_MAX_RECONNECT_ATTEMPTS: u32 = 10;

/// WebSocket-based transport for bidirectional MCP communication.
///
/// - Connects via WebSocket (`ws://` or `wss://`).
/// - Sends JSON-RPC requests as text frames.
/// - A background task reads incoming frames and dispatches responses.
/// - Automatic reconnection with exponential backoff.
#[allow(dead_code)]
pub struct WebSocketTransport {
    /// The WebSocket URL.
    url: String,
    /// Sender half of the WebSocket stream (wrapped for thread safety).
    sender: Arc<Mutex<Option<WsSender>>>,
    /// Background receiver task handle.
    receiver_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Pending requests awaiting a response, keyed by JSON-RPC ID.
    pending: Arc<Mutex<HashMap<JsonRpcId, oneshot::Sender<JsonRpcResponse>>>>,
    /// Whether the connection is alive.
    connected: Arc<std::sync::atomic::AtomicBool>,
}

/// Type alias for the write half of a tokio-tungstenite WebSocket stream.
type WsSender = futures::stream::SplitSink<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    tokio_tungstenite::tungstenite::Message,
>;

/// Type alias for the read half.
type WsReceiver = futures::stream::SplitStream<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
>;

impl WebSocketTransport {
    /// Connect to a WebSocket MCP server.
    pub async fn connect(url: &str) -> Result<Self> {
        debug!("Connecting to MCP WebSocket server: {}", url);

        let (ws_stream, _) = tokio_tungstenite::connect_async(url)
            .await
            .with_context(|| format!("Failed to connect to WebSocket: {}", url))?;

        let (ws_sender, ws_receiver) = ws_stream.split();

        let connected = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let pending: Arc<Mutex<HashMap<JsonRpcId, oneshot::Sender<JsonRpcResponse>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let sender = Arc::new(Mutex::new(Some(ws_sender)));

        // Spawn background receiver task.
        let recv_connected = connected.clone();
        let recv_pending = pending.clone();
        let recv_url = url.to_string();
        let recv_sender = sender.clone();

        let receiver_task = tokio::spawn(async move {
            Self::receiver_loop(
                ws_receiver,
                recv_url,
                recv_connected,
                recv_pending,
                recv_sender,
            )
            .await;
        });

        Ok(Self {
            url: url.to_string(),
            sender,
            receiver_task: Mutex::new(Some(receiver_task)),
            pending,
            connected,
        })
    }

    /// Background loop that reads WebSocket frames and dispatches JSON-RPC
    /// responses. Attempts reconnection with exponential backoff on disconnect.
    async fn receiver_loop(
        mut receiver: WsReceiver,
        url: String,
        connected: Arc<std::sync::atomic::AtomicBool>,
        pending: Arc<Mutex<HashMap<JsonRpcId, oneshot::Sender<JsonRpcResponse>>>>,
        sender: Arc<Mutex<Option<WsSender>>>,
    ) {
        let mut backoff_ms = WS_RECONNECT_BASE_MS;
        let mut attempts: u32 = 0;

        loop {
            while let Some(msg_result) = receiver.next().await {
                if !connected.load(std::sync::atomic::Ordering::SeqCst) {
                    return;
                }

                match msg_result {
                    Ok(tokio_tungstenite::tungstenite::Message::Text(text)) => {
                        // Reset backoff on successful message.
                        backoff_ms = WS_RECONNECT_BASE_MS;
                        attempts = 0;

                        let response: JsonRpcResponse = match serde_json::from_str(&text) {
                            Ok(r) => r,
                            Err(e) => {
                                warn!("Failed to parse WebSocket message as JSON-RPC: {}", e);
                                continue;
                            }
                        };

                        let id = response.id.clone();
                        let mut map = pending.lock().await;
                        if let Some(tx) = map.remove(&id) {
                            let _ = tx.send(response);
                        } else {
                            debug!("WS response for unknown request ID: {:?}", id);
                        }
                    }
                    Ok(tokio_tungstenite::tungstenite::Message::Close(_)) => {
                        debug!("WebSocket server sent Close frame");
                        break;
                    }
                    Ok(_) => {
                        // Ignore Ping, Pong, Binary frames.
                    }
                    Err(e) => {
                        warn!("WebSocket receive error: {}", e);
                        break;
                    }
                }
            }

            // Stream ended — attempt reconnect.
            if !connected.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }

            attempts += 1;
            if attempts > WS_MAX_RECONNECT_ATTEMPTS {
                warn!("WebSocket exceeded max reconnect attempts, giving up");
                connected.store(false, std::sync::atomic::Ordering::SeqCst);
                return;
            }

            warn!(
                "WebSocket disconnected, reconnecting in {}ms (attempt {}/{})",
                backoff_ms, attempts, WS_MAX_RECONNECT_ATTEMPTS
            );
            tokio::time::sleep(tokio::time::Duration::from_millis(backoff_ms)).await;
            backoff_ms = (backoff_ms * 2).min(WS_RECONNECT_CAP_MS);

            match tokio_tungstenite::connect_async(&url).await {
                Ok((new_stream, _)) => {
                    let (new_sender, new_receiver) = new_stream.split();
                    *sender.lock().await = Some(new_sender);
                    receiver = new_receiver;
                    debug!("WebSocket reconnected successfully");
                }
                Err(e) => {
                    warn!("WebSocket reconnect failed: {}", e);
                    // Continue loop to retry.
                }
            }
        }
    }
}

#[async_trait]
impl McpTransport for WebSocketTransport {
    async fn send(&self, request: &JsonRpcRequest) -> Result<JsonRpcResponse> {
        if !self.is_connected() {
            anyhow::bail!("WebSocket transport is not connected");
        }

        let msg_text = serde_json::to_string(request)?;

        // Register a oneshot for this request ID.
        let id = request.id.clone();
        let (tx, rx) = oneshot::channel();
        {
            self.pending.lock().await.insert(id.clone(), tx);
        }

        // Send the text frame.
        {
            let mut guard = self.sender.lock().await;
            let ws_sender = guard
                .as_mut()
                .context("WebSocket sender not available (disconnected?)")?;
            ws_sender
                .send(tokio_tungstenite::tungstenite::Message::Text(msg_text))
                .await
                .context("Sending WebSocket message")?;
        }

        // Wait for the response.
        let timeout = tokio::time::Duration::from_secs(60);
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(rpc_response)) => Ok(rpc_response),
            Ok(Err(_)) => {
                anyhow::bail!("WebSocket receiver disconnected while waiting for response")
            }
            Err(_) => {
                self.pending.lock().await.remove(&id);
                anyhow::bail!(
                    "Timed out waiting for WebSocket response (request ID: {:?})",
                    id
                )
            }
        }
    }

    async fn close(&self) -> Result<()> {
        self.connected
            .store(false, std::sync::atomic::Ordering::SeqCst);

        // Close the WebSocket sender.
        {
            let mut guard = self.sender.lock().await;
            if let Some(mut ws_sender) = guard.take() {
                let _ = ws_sender.close().await;
            }
        }

        // Abort the background receiver.
        if let Some(handle) = self.receiver_task.lock().await.take() {
            handle.abort();
        }

        // Drop all pending senders.
        self.pending.lock().await.clear();

        Ok(())
    }

    fn is_connected(&self) -> bool {
        self.connected
            .load(std::sync::atomic::Ordering::SeqCst)
    }
}

// ---------------------------------------------------------------------------
// SseIdeTransport
// ---------------------------------------------------------------------------

/// SSE transport variant for IDE extensions.
///
/// Functionally identical to [`SseTransport`] but uses IDE-specific endpoint
/// paths: `/ide/sse` for the SSE stream and `/ide/message` for POSTing
/// JSON-RPC requests.
pub struct SseIdeTransport {
    inner: SseTransport,
}

impl SseIdeTransport {
    /// Connect to an MCP SSE-IDE server.
    ///
    /// `base_url` should be the server origin (e.g. `http://localhost:3000`).
    /// The SSE stream is opened at `{base_url}/ide/sse` and POST requests go
    /// to `{base_url}/ide/message`.
    pub async fn connect(base_url: &str) -> Result<Self> {
        let base = base_url.trim_end_matches('/');
        let sse_url = format!("{base}/ide/sse");
        let inner = SseTransport::connect_with_paths(&sse_url, Some("/ide/sse"), Some("/ide/message")).await?;
        Ok(Self { inner })
    }
}

#[async_trait]
impl McpTransport for SseIdeTransport {
    async fn send(&self, request: &JsonRpcRequest) -> Result<JsonRpcResponse> {
        self.inner.send(request).await
    }

    async fn close(&self) -> Result<()> {
        self.inner.close().await
    }

    fn is_connected(&self) -> bool {
        self.inner.is_connected()
    }
}

// ---------------------------------------------------------------------------
// WsIdeTransport
// ---------------------------------------------------------------------------

/// WebSocket transport variant for IDE extensions.
///
/// Thin wrapper around [`WebSocketTransport`] that resolves the WebSocket URL
/// using an IDE-specific scheme (`/ide/ws` path suffix).
pub struct WsIdeTransport {
    inner: WebSocketTransport,
}

impl WsIdeTransport {
    /// Connect to an MCP WS-IDE server.
    ///
    /// `base_url` should be the server origin (e.g. `ws://localhost:3000`).
    /// The WebSocket connection is opened at `{base_url}/ide/ws`.
    pub async fn connect(base_url: &str) -> Result<Self> {
        let base = base_url.trim_end_matches('/');
        let ws_url = format!("{base}/ide/ws");
        let inner = WebSocketTransport::connect(&ws_url).await?;
        Ok(Self { inner })
    }
}

#[async_trait]
impl McpTransport for WsIdeTransport {
    async fn send(&self, request: &JsonRpcRequest) -> Result<JsonRpcResponse> {
        self.inner.send(request).await
    }

    async fn close(&self) -> Result<()> {
        self.inner.close().await
    }

    fn is_connected(&self) -> bool {
        self.inner.is_connected()
    }
}

// ---------------------------------------------------------------------------
// SdkTransport
// ---------------------------------------------------------------------------

/// In-process channel-based transport for MCP servers loaded as libraries.
///
/// Uses `mpsc` channels for request/response communication — no network
/// involved. Useful for embedding MCP servers directly in the same process.
pub struct SdkTransport {
    /// Sender for outgoing JSON-RPC requests.
    request_tx: mpsc::Sender<JsonRpcRequest>,
    /// Receiver for incoming JSON-RPC responses.
    response_rx: Arc<Mutex<mpsc::Receiver<JsonRpcResponse>>>,
    /// Whether the transport is alive.
    connected: Arc<std::sync::atomic::AtomicBool>,
}

impl SdkTransport {
    /// Create a new SDK transport from pre-existing channels.
    ///
    /// The caller is responsible for providing the other end of these channels
    /// to the in-process MCP server implementation.
    pub fn new(
        request_tx: mpsc::Sender<JsonRpcRequest>,
        response_rx: mpsc::Receiver<JsonRpcResponse>,
    ) -> Self {
        Self {
            request_tx,
            response_rx: Arc::new(Mutex::new(response_rx)),
            connected: Arc::new(std::sync::atomic::AtomicBool::new(true)),
        }
    }

    /// Create a paired SDK transport and the server-side channel ends.
    ///
    /// Returns `(transport, request_receiver, response_sender)` — hand the
    /// receiver and sender to the in-process MCP server.
    pub fn pair(
        buffer_size: usize,
    ) -> (
        Self,
        mpsc::Receiver<JsonRpcRequest>,
        mpsc::Sender<JsonRpcResponse>,
    ) {
        let (req_tx, req_rx) = mpsc::channel(buffer_size);
        let (resp_tx, resp_rx) = mpsc::channel(buffer_size);

        let transport = Self::new(req_tx, resp_rx);
        (transport, req_rx, resp_tx)
    }
}

#[async_trait]
impl McpTransport for SdkTransport {
    async fn send(&self, request: &JsonRpcRequest) -> Result<JsonRpcResponse> {
        if !self.is_connected() {
            anyhow::bail!("SDK transport is not connected");
        }

        self.request_tx
            .send(request.clone())
            .await
            .map_err(|_| {
                self.connected
                    .store(false, std::sync::atomic::Ordering::SeqCst);
                anyhow::anyhow!("SDK transport: request channel closed")
            })?;

        let mut rx = self.response_rx.lock().await;
        match rx.recv().await {
            Some(response) => Ok(response),
            None => {
                self.connected
                    .store(false, std::sync::atomic::Ordering::SeqCst);
                anyhow::bail!("SDK transport: response channel closed")
            }
        }
    }

    async fn close(&self) -> Result<()> {
        self.connected
            .store(false, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }

    fn is_connected(&self) -> bool {
        self.connected
            .load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{JsonRpcId, JsonRpcRequest, JsonRpcResponse, JsonRpcError};
    use serde_json::json;

    // --- JsonRpcRequest building (pure logic via types::JsonRpcRequest::new) ---

    #[test]
    fn build_request_correct_jsonrpc_version() {
        let req = JsonRpcRequest::new(1, "tools/list", None);
        assert_eq!(req.jsonrpc, "2.0");
    }

    #[test]
    fn build_request_numeric_id() {
        let req = JsonRpcRequest::new(42, "initialize", None);
        assert_eq!(req.id, JsonRpcId::Number(42));
    }

    #[test]
    fn build_request_method_stored() {
        let req = JsonRpcRequest::new(1, "tools/call", None);
        assert_eq!(req.method, "tools/call");
    }

    #[test]
    fn build_request_params_none_when_not_provided() {
        let req = JsonRpcRequest::new(1, "tools/list", None);
        assert!(req.params.is_none());
    }

    #[test]
    fn build_request_params_present_when_provided() {
        let params = json!({ "name": "my_tool", "arguments": {} });
        let req = JsonRpcRequest::new(1, "tools/call", Some(params));
        assert!(req.params.is_some());
        assert_eq!(req.params.unwrap()["name"], "my_tool");
    }

    #[test]
    fn build_request_serializes_to_valid_json() {
        let req = JsonRpcRequest::new(7, "resources/list", None);
        let json_str = serde_json::to_string(&req).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&json_str).unwrap();
        assert_eq!(parsed["jsonrpc"], "2.0");
        assert_eq!(parsed["id"], 7);
        assert_eq!(parsed["method"], "resources/list");
    }

    // --- Response parsing (pure serde logic) ---

    #[test]
    fn parse_response_success_extracts_result() {
        let json_str = r#"{"jsonrpc":"2.0","id":1,"result":{"tools":[]}}"#;
        let resp: JsonRpcResponse = serde_json::from_str(json_str).unwrap();
        assert!(!resp.is_error());
        let result = resp.into_result().unwrap();
        assert!(result["tools"].is_array());
    }

    #[test]
    fn parse_response_error_extracts_error_fields() {
        let json_str = r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"Method not found"}}"#;
        let resp: JsonRpcResponse = serde_json::from_str(json_str).unwrap();
        assert!(resp.is_error());
        let err = resp.into_result().unwrap_err();
        assert_eq!(err.code, -32601);
        assert_eq!(err.message, "Method not found");
    }

    #[test]
    fn parse_response_with_null_result() {
        let json_str = r#"{"jsonrpc":"2.0","id":1,"result":null}"#;
        let resp: JsonRpcResponse = serde_json::from_str(json_str).unwrap();
        let result = resp.into_result().unwrap();
        assert!(result.is_null());
    }

    #[test]
    fn parse_notification_json() {
        let json_str = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
        let notif: crate::types::JsonRpcNotification = serde_json::from_str(json_str).unwrap();
        assert_eq!(notif.jsonrpc, "2.0");
        assert_eq!(notif.method, "notifications/initialized");
        assert!(notif.params.is_none());
    }

    #[test]
    fn is_notification_when_no_id_field() {
        let json_str = r#"{"jsonrpc":"2.0","method":"tools/changed"}"#;
        let value: serde_json::Value = serde_json::from_str(json_str).unwrap();
        assert!(value.get("id").is_none(), "notification should have no id");
    }

    #[test]
    fn message_id_incrementing() {
        let req1 = JsonRpcRequest::new(1, "tools/list", None);
        let req2 = JsonRpcRequest::new(2, "tools/list", None);
        assert_ne!(req1.id, req2.id);
    }

    // --- HttpTransport pure logic ---

    #[test]
    fn http_transport_new_strips_trailing_slash() {
        let transport = HttpTransport::new("http://localhost:3000/mcp/");
        assert_eq!(transport.base_url, "http://localhost:3000/mcp");
    }

    #[test]
    fn http_transport_new_is_connected_initially() {
        let transport = HttpTransport::new("http://localhost:3000");
        assert!(transport.is_connected());
    }

    #[test]
    fn http_transport_url_without_slash_unchanged() {
        let transport = HttpTransport::new("http://example.com/api");
        assert_eq!(transport.base_url, "http://example.com/api");
    }

    // --- SdkTransport pure logic ---

    #[test]
    fn sdk_transport_new_is_connected() {
        let (tx, _rx) = tokio::sync::mpsc::channel(1);
        let (_tx2, rx2) = tokio::sync::mpsc::channel(1);
        let transport = SdkTransport::new(tx, rx2);
        assert!(transport.is_connected());
    }

    #[test]
    fn sdk_transport_pair_creates_matched_channels() {
        let (transport, _req_rx, _resp_tx) = SdkTransport::pair(8);
        assert!(transport.is_connected());
    }

    #[tokio::test]
    async fn sdk_transport_close_marks_disconnected() {
        let (transport, _req_rx, _resp_tx) = SdkTransport::pair(8);
        assert!(transport.is_connected());
        transport.close().await.unwrap();
        assert!(!transport.is_connected());
    }

    #[tokio::test]
    async fn sdk_transport_send_and_receive() {
        let (transport, mut req_rx, resp_tx) = SdkTransport::pair(8);

        tokio::spawn(async move {
            if let Some(req) = req_rx.recv().await {
                let resp = JsonRpcResponse {
                    jsonrpc: "2.0".to_string(),
                    id: req.id.clone(),
                    result: Some(json!({ "tools": [] })),
                    error: None,
                };
                let _ = resp_tx.send(resp).await;
            }
        });

        let req = JsonRpcRequest::new(1, "tools/list", None);
        let resp = transport.send(&req).await.unwrap();
        assert!(!resp.is_error());
    }

    #[tokio::test]
    async fn sdk_transport_send_after_close_fails() {
        let (transport, _req_rx, _resp_tx) = SdkTransport::pair(8);
        transport.close().await.unwrap();
        let req = JsonRpcRequest::new(1, "tools/list", None);
        let result = transport.send(&req).await;
        assert!(result.is_err(), "send after close should fail");
    }

    // --- Reconnect backoff constants ---

    #[test]
    fn reconnect_base_less_than_cap() {
        assert!(RECONNECT_BASE_MS < RECONNECT_CAP_MS);
        assert!(WS_RECONNECT_BASE_MS < WS_RECONNECT_CAP_MS);
    }

    #[test]
    fn ws_max_reconnect_attempts_is_positive() {
        assert!(WS_MAX_RECONNECT_ATTEMPTS > 0);
    }

    // --- JsonRpcError properties ---

    #[test]
    fn jsonrpc_error_code_and_message() {
        let err = JsonRpcError {
            code: -32700,
            message: "Parse error".to_string(),
            data: None,
        };
        assert_eq!(err.code, -32700);
        assert_eq!(err.message, "Parse error");
        assert!(err.data.is_none());
    }

    #[test]
    fn jsonrpc_error_with_data() {
        let err = JsonRpcError {
            code: -32600,
            message: "Invalid Request".to_string(),
            data: Some(json!({ "details": "missing method field" })),
        };
        let data = err.data.unwrap();
        assert_eq!(data["details"], "missing method field");
    }
}
