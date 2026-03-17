//! Agent events for UI consumption.
//!
//! The agent loop communicates with the UI layer (TUI, CLI, or headless) by
//! emitting [`AgentEvent`] values through a `tokio::sync::mpsc` channel.
//! Events cover the full lifecycle: turn boundaries, streaming content,
//! tool use, compaction, errors, and final completion.

use claude_api::types::{Usage, ToolResultBlock};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent_loop::ExitReason;

/// An event emitted by the agent loop for UI consumption.
///
/// The UI layer receives these through a `tokio::sync::mpsc::UnboundedReceiver<AgentEvent>`
/// and renders them accordingly. Events are ordered chronologically within a turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    /// A new turn has started.
    TurnStarted {
        /// The 1-based turn number.
        turn: u32,
    },

    /// Streaming text content from the model.
    StreamingText {
        /// The text fragment (delta).
        text: String,
    },

    /// Streaming extended thinking content from the model.
    StreamingThinking {
        /// The thinking text fragment (delta).
        thinking: String,
    },

    /// The model has requested a tool use.
    ToolUseStarted {
        /// The tool_use block ID.
        id: String,
        /// The tool name.
        name: String,
        /// The JSON input to the tool.
        input: Value,
    },

    /// A tool execution has completed.
    ToolUseCompleted {
        /// The tool_use block ID.
        id: String,
        /// The tool name.
        name: String,
        /// The tool result block ready for the API.
        result: ToolResultBlock,
    },

    /// A tool requires user permission before execution.
    ToolUsePermissionNeeded {
        /// The tool_use block ID.
        id: String,
        /// The tool name.
        name: String,
        /// The JSON input to the tool.
        input: Value,
    },

    /// A turn has completed (model response fully processed).
    TurnCompleted {
        /// The 1-based turn number.
        turn: u32,
    },

    /// Context compaction is starting.
    Compacting,

    /// Context compaction has finished.
    CompactionDone,

    /// An error occurred during the agent loop.
    Error {
        /// Human-readable error message.
        message: String,
    },

    /// Updated usage information from the latest API response.
    UsageUpdate {
        /// The usage data from this turn.
        usage: Usage,
    },

    /// The agent loop has finished.
    Completed {
        /// The reason the agent loop exited.
        reason: ExitReason,
    },
}

/// Convenience type for the event sender used by the agent loop.
pub type AgentEventSender = tokio::sync::mpsc::UnboundedSender<AgentEvent>;

/// Convenience type for the event receiver consumed by the UI.
pub type AgentEventReceiver = tokio::sync::mpsc::UnboundedReceiver<AgentEvent>;

/// Create a new event channel pair.
pub fn event_channel() -> (AgentEventSender, AgentEventReceiver) {
    tokio::sync::mpsc::unbounded_channel()
}
