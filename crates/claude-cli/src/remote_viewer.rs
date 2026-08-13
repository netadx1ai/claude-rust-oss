//! Remote session viewer.
//!
//! Connects to a running relay server via WebSocket, receives [`RelayEnvelope`]
//! events, maps them to TUI events, and renders them using the same TUI as the
//! local REPL.  User input and permission responses are forwarded back to the
//! relay server via HTTP POST.

use std::sync::{Arc, atomic::AtomicBool};
use std::time::Duration;

use anyhow::{Context, Result};
use futures::StreamExt;
use tokio::sync::mpsc;
use tokio_tungstenite::{connect_async, tungstenite::Message as WsMessage};
use tracing::{debug, error, info, warn};

use claude_api::types::ToolResultContent;
use claude_core::events::{AgentEvent as CoreAgentEvent, RelayEnvelope, RelayEvent};
use claude_tui::app::App;
use claude_tui::events::AgentEvent as TuiAgentEvent;
use claude_tui::permission::PermissionResponse;
use claude_tui::theme::Theme;

// ---------------------------------------------------------------------------
// Public config & entry point
// ---------------------------------------------------------------------------

/// Configuration for the remote session viewer.
pub struct RemoteViewerConfig {
    /// Full WebSocket URL, e.g. `ws://127.0.0.1:9000/v1/session/abc/stream`.
    ///
    /// Any `?token=<value>` query parameter in the URL is used as a fallback
    /// auth token if [`auth_token`] is `None`.
    pub ws_url: String,
    /// Bearer authentication token.  When `None` the viewer falls back to a
    /// `token=` query parameter embedded in `ws_url`, if present.
    pub auth_token: Option<String>,
    /// When `true`, the TUI is read-only: user input and permission forwarding
    /// are disabled.
    pub readonly: bool,
    /// Optional human-readable session name displayed in the status bar.
    pub session_name: Option<String>,
}

/// Run the remote session viewer.
///
/// This function sets up the TUI, spawns background tasks for WebSocket
/// reception and (optionally) input/permission forwarding, and then drives the
/// TUI event loop until the user quits or the session ends.
pub async fn run(config: RemoteViewerConfig) -> Result<()> {
    // -- 1. Parse WS URL to derive http_base and session_id ------------------
    let (http_base, session_id) = parse_ws_url(&config.ws_url);

    // Resolve auth token: explicit config field wins over URL query param.
    let auth_token: Option<String> = config.auth_token.clone().or_else(|| {
        config
            .ws_url
            .split('?')
            .nth(1)
            .and_then(|qs| {
                qs.split('&').find_map(|pair| {
                    let (k, v) = pair.split_once('=')?;
                    if k == "token" { Some(v.to_string()) } else { None }
                })
            })
    });

    info!(
        session_id = %session_id,
        http_base = %http_base,
        readonly = config.readonly,
        "starting remote viewer"
    );

    // -- 2. Set up TUI channels ----------------------------------------------
    let (user_tx, user_rx) = mpsc::unbounded_channel::<claude_tui::slash::UserMessage>();
    let (tui_tx, tui_rx) = mpsc::unbounded_channel::<TuiAgentEvent>();
    let (perm_tx, perm_rx) = mpsc::unbounded_channel::<(String, PermissionResponse)>();

    // -- 3. Initialise TUI ---------------------------------------------------
    let terminal = App::setup_terminal().context("failed to initialise terminal")?;

    let abort = Arc::new(AtomicBool::new(false));
    let mut app = App::new_with_abort(
        Theme::default(),
        /* vim_mode */ false,
        user_tx,
        perm_tx,
        /* notifications_enabled */ false,
        abort,
    );

    // Show session name (or "remote") in the status model field.
    app.status.model = config
        .session_name
        .as_deref()
        .unwrap_or("remote")
        .to_string();

    // Display connection banner in the output area.
    app.active_tab_mut().output.push(claude_tui::output::Message::System(
        "Connecting to remote session...".to_string(),
    ));

    if config.readonly {
        // Readonly mode - no input forwarding
    }

    // -- 4. Spawn WS receiver task -------------------------------------------
    {
        let ws_url = config.ws_url.clone();
        let token = auth_token.clone();
        let tx = tui_tx.clone();

        tokio::spawn(async move {
            ws_receiver_loop(ws_url, token, tx).await;
        });
    }

    // -- 5. Spawn input forwarder (writable sessions only) -------------------
    if !config.readonly {
        let base = http_base.clone();
        let sid = session_id.clone();
        let token = auth_token.clone();

        tokio::spawn(async move {
            input_forwarder(base, sid, token, user_rx).await;
        });
    } else {
        // Drop the receiver so the unbounded channel closes gracefully.
        drop(user_rx);
    }

    // -- 6. Spawn permission forwarder (writable sessions only) --------------
    if !config.readonly {
        let base = http_base.clone();
        let sid = session_id.clone();
        let token = auth_token.clone();

        tokio::spawn(async move {
            perm_forwarder(base, sid, token, perm_rx).await;
        });
    } else {
        drop(perm_rx);
    }

    // -- 7. Run the TUI event loop (blocks until user quits) -----------------
    app.run(terminal, tui_rx).await?;

    info!("remote viewer exited cleanly");
    Ok(())
}

// ---------------------------------------------------------------------------
// WebSocket receiver loop (with exponential-backoff auto-reconnect)
// ---------------------------------------------------------------------------

const MAX_RECONNECT_ATTEMPTS: u32 = 10;

/// Exponential back-off delays in seconds (values beyond index 4 are capped at 30 s).
const BACKOFF_DELAYS_SECS: &[u64] = &[1, 2, 4, 8, 16, 30, 30, 30, 30, 30];

/// Long-running task that maintains a WebSocket connection to the relay server,
/// parses incoming [`RelayEnvelope`] messages, and forwards the appropriate
/// [`TuiAgentEvent`]s over `tui_tx`.
///
/// On connection loss the function automatically reconnects with exponential
/// back-off.  After [`MAX_RECONNECT_ATTEMPTS`] failures it sends a terminal
/// error event and returns.
async fn ws_receiver_loop(
    ws_url: String,
    auth_token: Option<String>,
    tui_tx: mpsc::UnboundedSender<TuiAgentEvent>,
) {
    let mut last_seq: u64 = 0;
    let mut attempts: u32 = 0;

    loop {
        let connect_url = build_ws_url(&ws_url, &auth_token, last_seq);
        debug!(url = %connect_url, attempt = attempts + 1, "connecting to relay WebSocket");

        match connect_async(&connect_url).await {
            Ok((ws_stream, _)) => {
                // Successful connection — reset attempt counter.
                attempts = 0;

                let connected_msg = if last_seq == 0 {
                    "Connected to remote session".to_string()
                } else {
                    "Reconnected".to_string()
                };
                let _ = tui_tx.send(TuiAgentEvent::ModelInfo(connected_msg));

                let (_, mut read) = ws_stream.split();
                let mut kicked = false;

                while let Some(msg) = read.next().await {
                    match msg {
                        Ok(WsMessage::Text(text)) => {
                            let text_str = text.to_string();
                            match serde_json::from_str::<RelayEnvelope>(&text_str) {
                                Ok(envelope) => {
                                    last_seq = envelope.seq;
                                    if handle_relay_event(envelope.event, &tui_tx) {
                                        kicked = true;
                                        break;
                                    }
                                }
                                Err(e) => {
                                    warn!("failed to parse RelayEnvelope: {e}: {text_str}");
                                }
                            }
                        }
                        Ok(WsMessage::Binary(data)) => {
                            if let Ok(text_str) = std::str::from_utf8(&data) {
                                if let Ok(envelope) =
                                    serde_json::from_str::<RelayEnvelope>(text_str)
                                {
                                    last_seq = envelope.seq;
                                    if handle_relay_event(envelope.event, &tui_tx) {
                                        kicked = true;
                                        break;
                                    }
                                }
                            }
                        }
                        Ok(WsMessage::Close(_)) => {
                            debug!("WebSocket closed by server");
                            break;
                        }
                        Ok(_) => {
                            // Ping / pong / continuation frames — ignore.
                        }
                        Err(e) => {
                            warn!("WebSocket read error: {e}");
                            break;
                        }
                    }
                }

                if kicked {
                    // ViewerKicked was received — do NOT reconnect.
                    return;
                }
            }
            Err(e) => {
                error!("WebSocket connect failed: {e}");
            }
        }

        // Connection dropped — apply back-off before retrying.
        attempts += 1;
        if attempts >= MAX_RECONNECT_ATTEMPTS {
            let _ = tui_tx.send(TuiAgentEvent::Error(
                "Disconnected: max reconnect attempts reached".to_string(),
            ));
            return;
        }

        let delay_secs = BACKOFF_DELAYS_SECS
            .get(attempts as usize - 1)
            .copied()
            .unwrap_or(30);

        info!(
            delay_secs,
            attempt = attempts,
            "reconnecting in {}s",
            delay_secs
        );
        let _ = tui_tx.send(TuiAgentEvent::ModelInfo(format!(
            "Disconnected — reconnecting in {}s\u{2026} (attempt {}/{})",
            delay_secs, attempts, MAX_RECONNECT_ATTEMPTS
        )));

        tokio::time::sleep(Duration::from_secs(delay_secs)).await;
    }
}

/// Build a WebSocket connection URL appending `since=<seq>` and optionally
/// `token=<auth>` as query parameters.
fn build_ws_url(base_url: &str, auth_token: &Option<String>, since: u64) -> String {
    let url_no_query = base_url.split('?').next().unwrap_or(base_url);
    let mut params = format!("since={since}");
    if let Some(token) = auth_token {
        params.push_str(&format!("&token={token}"));
    }
    format!("{url_no_query}?{params}")
}

/// Dispatch a [`RelayEvent`] to the appropriate [`TuiAgentEvent`](s).
///
/// Returns `true` if the viewer was kicked and the caller should stop
/// reconnecting.
fn handle_relay_event(
    event: RelayEvent,
    tui_tx: &mpsc::UnboundedSender<TuiAgentEvent>,
) -> bool {
    match event {
        RelayEvent::Agent { inner } => {
            if let Some(tui_event) = map_core_event(inner) {
                let _ = tui_tx.send(tui_event);
            }
        }
        RelayEvent::SessionEnding { countdown_secs } => {
            let _ = tui_tx.send(TuiAgentEvent::Error(format!(
                "Session ending in {}s",
                countdown_secs
            )));
        }
        RelayEvent::ViewerKicked { reason } => {
            let _ = tui_tx.send(TuiAgentEvent::Error(format!("Kicked: {}", reason)));
            return true;
        }
        RelayEvent::ControlGranted { .. } => {
            let _ = tui_tx.send(TuiAgentEvent::ModelInfo("Control granted".to_string()));
        }
        RelayEvent::ControlRevoked => {
            let _ = tui_tx.send(TuiAgentEvent::ModelInfo("Control revoked".to_string()));
        }
        RelayEvent::ControlRequest { .. } => {
            // The viewer does not handle control requests from other viewers.
        }
    }
    false
}

/// Map a core [`CoreAgentEvent`] to a [`TuiAgentEvent`].
///
/// Returns `None` for events that have no TUI representation (e.g. internal
/// lifecycle events).
fn map_core_event(event: CoreAgentEvent) -> Option<TuiAgentEvent> {
    match event {
        CoreAgentEvent::StreamingText { text } => Some(TuiAgentEvent::AssistantText(text)),
        CoreAgentEvent::StreamingThinking { thinking: _ } => {
            // Ignore thinking events - we just show quotes and timer
            None
        },

        CoreAgentEvent::ToolUseStarted { id, name, input } => {
            let desc = crate::repl::tool_description(&name, &input);
            let input_json = serde_json::to_string(&input).ok();
            Some(TuiAgentEvent::ToolUse {
                tool_id: id,
                tool_name: name,
                description: desc,
                input_json,
            })
        }

        CoreAgentEvent::ToolUseCompleted { id, name, result } => {
            let output = match &result.content {
                ToolResultContent::Text(t) => t.chars().take(2000).collect::<String>(),
                ToolResultContent::Blocks(blocks) => {
                    format!("[{} content blocks]", blocks.len())
                }
            };
            Some(TuiAgentEvent::ToolResult {
                tool_id: id,
                tool_name: name,
                output,
                is_error: result.is_error,
            })
        }

        CoreAgentEvent::ToolUsePermissionNeeded { id, name, input } => {
            Some(TuiAgentEvent::PermissionRequest {
                tool_id: id,
                tool_name: name.clone(),
                description: format!("Tool {} needs permission", name),
                command: input
                    .get("command")
                    .and_then(|v| v.as_str())
                    .map(String::from),
                file_path: input
                    .get("file_path")
                    .and_then(|v| v.as_str())
                    .map(String::from),
            })
        }

        CoreAgentEvent::UsageUpdate { usage } => Some(TuiAgentEvent::UsageUpdate {
            input_tokens: usage.input_tokens,
            output_tokens: usage.output_tokens,
            cost_usd: 0.0,
        }),

        CoreAgentEvent::Error { message } => Some(TuiAgentEvent::Error(message)),

        CoreAgentEvent::Completed { .. } | CoreAgentEvent::TurnCompleted { .. } => {
            Some(TuiAgentEvent::AssistantDone)
        }

        // Internal lifecycle events — no TUI representation needed.
        CoreAgentEvent::TurnStarted { .. }
        | CoreAgentEvent::Compacting
        | CoreAgentEvent::CompactionDone
        | CoreAgentEvent::UserQuestionNeeded { .. } => None,
    }
}

// ---------------------------------------------------------------------------
// Input forwarder
// ---------------------------------------------------------------------------

/// Reads user messages from `user_rx` and POSTs each prompt to the relay
/// server's `/v1/session/{id}/input` endpoint. Control commands are ignored.
async fn input_forwarder(
    http_base: String,
    session_id: String,
    auth_token: Option<String>,
    mut user_rx: mpsc::UnboundedReceiver<claude_tui::slash::UserMessage>,
) {
    let client = reqwest::Client::new();
    let url = format!("{http_base}/v1/session/{session_id}/input");

    while let Some(msg) = user_rx.recv().await {
        let text = match msg {
            claude_tui::slash::UserMessage::Prompt(t) => t,
            claude_tui::slash::UserMessage::Control(_)
            | claude_tui::slash::UserMessage::DiffResponse(_)
            | claude_tui::slash::UserMessage::ImagePaste { .. } => continue,
        };
        let body = serde_json::json!({ "text": text });
        let mut req = client.post(&url).json(&body);
        if let Some(ref token) = auth_token {
            req = req.bearer_auth(token);
        }
        match req.send().await {
            Ok(resp) if resp.status().is_success() => {
                debug!("forwarded user input to relay");
            }
            Ok(resp) => {
                warn!(status = %resp.status(), "relay /input returned non-2xx");
            }
            Err(e) => {
                error!("failed to POST user input to relay: {e}");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Permission forwarder
// ---------------------------------------------------------------------------

/// Reads permission responses from `perm_rx` and POSTs them to the relay
/// server's `/v1/session/{id}/perm` endpoint.
async fn perm_forwarder(
    http_base: String,
    session_id: String,
    auth_token: Option<String>,
    mut perm_rx: mpsc::UnboundedReceiver<(String, PermissionResponse)>,
) {
    let client = reqwest::Client::new();
    let url = format!("{http_base}/v1/session/{session_id}/perm");

    while let Some((tool_id, response)) = perm_rx.recv().await {
        // The relay server expects {"tool_id": "...", "response": "<variant>"}
        // where <variant> is one of: allow_once, allow_always, deny, deny_always.
        let response_str = match response {
            PermissionResponse::AllowOnce => "allow_once",
            PermissionResponse::AllowAlways => "allow_always",
            PermissionResponse::Deny => "deny",
            PermissionResponse::DenyAlways => "deny_always",
        };
        let body = serde_json::json!({ "tool_id": tool_id, "response": response_str });
        let mut req = client.post(&url).json(&body);
        if let Some(ref token) = auth_token {
            req = req.bearer_auth(token);
        }
        match req.send().await {
            Ok(resp) if resp.status().is_success() => {
                debug!(tool_id = %tool_id, response = response_str, "forwarded permission response");
            }
            Ok(resp) => {
                warn!(status = %resp.status(), "relay /perm returned non-2xx");
            }
            Err(e) => {
                error!("failed to POST permission response to relay: {e}");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// URL parsing helper
// ---------------------------------------------------------------------------

/// Parse a WebSocket URL and return `(http_base, session_id)`.
///
/// - `http_base` — scheme+host+port with `ws://` swapped to `http://` (and
///   `wss://` to `https://`), no path or query string.
/// - `session_id` — extracted from the path segment `/v1/session/{id}/`.
pub fn parse_ws_url(ws_url: &str) -> (String, String) {
    let http_url = ws_url
        .replace("wss://", "https://")
        .replace("ws://", "http://");

    // Strip everything from `/v1/` onward to get the authority-only base.
    let base = if let Some(idx) = http_url.find("/v1/") {
        http_url[..idx].to_string()
    } else {
        // Fallback: strip any path/query after the host.
        let after_scheme = http_url.find("://").map(|i| i + 3).unwrap_or(0);
        http_url[after_scheme..]
            .find('/')
            .map(|i| http_url[..after_scheme + i].to_string())
            .unwrap_or_else(|| http_url.clone())
    };

    // Extract session ID from `/v1/session/{id}/stream` (or `.../session/{id}`).
    let session_id = ws_url
        .split("/v1/session/")
        .nth(1)
        .and_then(|s| s.split('/').next())
        .and_then(|s| s.split('?').next())
        .unwrap_or("unknown")
        .to_string();

    (base, session_id)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::{build_ws_url, parse_ws_url};

    // -- parse_ws_url ---------------------------------------------------------

    #[test]
    fn test_parse_ws_plain() {
        let (base, sid) = parse_ws_url("ws://127.0.0.1:9000/v1/session/abc123/stream");
        assert_eq!(base, "http://127.0.0.1:9000");
        assert_eq!(sid, "abc123");
    }

    #[test]
    fn test_parse_wss_with_token() {
        let (base, sid) =
            parse_ws_url("wss://relay.example.com/v1/session/xyz/stream?token=secret");
        assert_eq!(base, "https://relay.example.com");
        assert_eq!(sid, "xyz");
    }

    #[test]
    fn test_parse_unknown_path() {
        let (base, sid) = parse_ws_url("ws://host:8080/other/path");
        assert_eq!(base, "http://host:8080");
        assert_eq!(sid, "unknown");
    }

    #[test]
    fn test_parse_ws_no_path() {
        let (base, sid) = parse_ws_url("ws://localhost:3000");
        assert_eq!(base, "http://localhost:3000");
        assert_eq!(sid, "unknown");
    }

    #[test]
    fn test_parse_ws_session_id_no_trailing_path() {
        let (base, sid) = parse_ws_url("ws://host:9000/v1/session/myid");
        assert_eq!(base, "http://host:9000");
        assert_eq!(sid, "myid");
    }

    // -- build_ws_url ---------------------------------------------------------

    #[test]
    fn build_ws_url_no_token_since_zero() {
        let url = build_ws_url("ws://host:9000/v1/session/abc/stream", &None, 0);
        assert_eq!(url, "ws://host:9000/v1/session/abc/stream?since=0");
    }

    #[test]
    fn build_ws_url_with_token_and_since() {
        let url = build_ws_url(
            "ws://host:9000/v1/session/abc/stream",
            &Some("mytoken".to_string()),
            42,
        );
        assert_eq!(
            url,
            "ws://host:9000/v1/session/abc/stream?since=42&token=mytoken"
        );
    }

    #[test]
    fn build_ws_url_strips_existing_query_params() {
        let url = build_ws_url(
            "ws://host:9000/v1/session/abc/stream?token=old",
            &Some("new".to_string()),
            10,
        );
        // The old ?token=old should be stripped and replaced
        assert_eq!(
            url,
            "ws://host:9000/v1/session/abc/stream?since=10&token=new"
        );
    }
}
