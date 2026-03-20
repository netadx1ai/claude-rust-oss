//! Event handling for the TUI.
//!
//! A dedicated tokio task reads crossterm events and forwards them through an
//! [`mpsc`] channel together with periodic ticks and agent-originated events.

use std::time::Duration;

use crossterm::event::{self, Event as CrosstermEvent, KeyEvent, MouseEvent};
use tokio::sync::mpsc;

/// Events originating from the agent / core layer, sent into the TUI over a
/// channel.
#[derive(Debug, Clone)]
pub enum AgentEvent {
    /// A chunk of assistant text arrived (streaming).
    AssistantText(String),
    /// The assistant finished its current turn.
    AssistantDone,
    /// A chunk of thinking text arrived (streaming).
    ThinkingText(String),
    /// Thinking is complete.
    ThinkingDone,
    /// A tool invocation is about to happen.
    ToolUse {
        tool_id: String,
        tool_name: String,
        description: String,
        /// Full JSON input for the tool (used to render diffs for edit/write).
        input_json: Option<String>,
    },
    /// A tool produced a result.
    ToolResult {
        tool_id: String,
        tool_name: String,
        output: String,
        is_error: bool,
    },
    /// A file edit proposal for diff review before applying.
    FileEditProposal {
        file_path: String,
        old_content: String,
        new_content: String,
    },
    /// Permission is required before a tool can run.
    PermissionRequest {
        tool_id: String,
        tool_name: String,
        description: String,
        command: Option<String>,
        file_path: Option<String>,
    },
    /// The AskUserQuestion tool needs user input.
    UserQuestionRequest {
        question: String,
        options: Option<Vec<String>>,
    },
    /// Token usage / cost update.
    UsageUpdate {
        input_tokens: u64,
        output_tokens: u64,
        cost_usd: f64,
    },
    /// The model name has been resolved.
    ModelInfo(String),
    /// An error occurred in the agent layer.
    Error(String),
    /// An inline image to display (base64-encoded).
    Image {
        media_type: String,
        data: String,
    },
    /// The user's diff decision (true = accept, false = reject).
    DiffResponse(bool),
}

/// Unified event type consumed by the main TUI loop.
#[derive(Debug)]
pub enum UiEvent {
    /// A key press.
    Key(KeyEvent),
    /// A mouse event.
    Mouse(MouseEvent),
    /// A terminal resize.
    Resize(u16, u16),
    /// Periodic tick for animations / spinners.
    Tick,
    /// An event from the agent.
    Agent(AgentEvent),
}

/// Tick rate for the UI refresh timer (~30 FPS, matching JS version).
const TICK_RATE: Duration = Duration::from_millis(33);

/// Spawns a background task that reads crossterm events and sends them as
/// [`UiEvent`] values, interleaved with tick events.
///
/// The returned [`mpsc::Receiver`] is consumed by the main event loop.
///
/// An optional `agent_rx` channel is merged in so that agent events arrive
/// through the same unified stream.
pub fn spawn_event_reader(
    mut agent_rx: mpsc::UnboundedReceiver<AgentEvent>,
) -> mpsc::UnboundedReceiver<UiEvent> {
    let (tx, rx) = mpsc::unbounded_channel();

    // Crossterm + tick reader.
    let tx_input = tx.clone();
    tokio::spawn(async move {
        loop {
            // `event::poll` is blocking — run inside `spawn_blocking`.
            let tick_rate = TICK_RATE;
            let maybe_event = tokio::task::spawn_blocking(move || {
                if event::poll(tick_rate).unwrap_or(false) {
                    event::read().ok()
                } else {
                    None
                }
            })
            .await;

            match maybe_event {
                Ok(Some(CrosstermEvent::Key(key))) => {
                    if tx_input.send(UiEvent::Key(key)).is_err() {
                        break;
                    }
                }
                Ok(Some(CrosstermEvent::Mouse(mouse))) => {
                    if tx_input.send(UiEvent::Mouse(mouse)).is_err() {
                        break;
                    }
                }
                Ok(Some(CrosstermEvent::Resize(w, h))) => {
                    if tx_input.send(UiEvent::Resize(w, h)).is_err() {
                        break;
                    }
                }
                Ok(Some(_)) => { /* ignore paste / focus events */ }
                Ok(None) => {
                    // Tick — no crossterm event within the poll window.
                    if tx_input.send(UiEvent::Tick).is_err() {
                        break;
                    }
                }
                Err(_) => break, // spawn_blocking panicked
            }
        }
    });

    // Agent event forwarder.
    let tx_agent = tx;
    tokio::spawn(async move {
        while let Some(evt) = agent_rx.recv().await {
            if tx_agent.send(UiEvent::Agent(evt)).is_err() {
                break;
            }
        }
    });

    rx
}
