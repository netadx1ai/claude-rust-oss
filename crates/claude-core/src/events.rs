//! Agent events for UI consumption.
//!
//! The agent loop communicates with the UI layer (TUI, CLI, or headless) by
//! emitting [`AgentEvent`] values through a `tokio::sync::mpsc` channel.
//! Events cover the full lifecycle: turn boundaries, streaming content,
//! tool use, compaction, errors, and final completion.

use chrono::{DateTime, Utc};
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

    /// The AskUserQuestion tool needs user input.
    /// The UI should display the question and send the response back
    /// via the user_question channel.
    UserQuestionNeeded {
        /// The question to display.
        question: String,
        /// Optional structured choices (serialized JSON).
        options: Option<Value>,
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

// ---------------------------------------------------------------------------
// Relay wire types
// ---------------------------------------------------------------------------

/// Envelope wrapping every event sent over the relay wire.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayEnvelope {
    pub seq: u64,
    pub ts: DateTime<Utc>,
    #[serde(flatten)]
    pub event: RelayEvent,
}

/// All relay-level event types (including wrapped AgentEvent).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RelayEvent {
    Agent {
        #[serde(flatten)]
        inner: AgentEvent,
    },
    SessionEnding {
        countdown_secs: u64,
    },
    ControlRequest {
        viewer_id: String,
    },
    ControlGranted {
        viewer_id: String,
    },
    ControlRevoked,
    ViewerKicked {
        reason: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_loop::ExitReason;
    use claude_api::types::{ToolResultBlock, ToolResultContent, Usage};
    use serde_json::json;

    // -----------------------------------------------------------------------
    // AgentEvent serde round-trips
    // -----------------------------------------------------------------------

    #[test]
    fn agent_event_turn_started_round_trip() {
        let event = AgentEvent::TurnStarted { turn: 3 };
        let json = serde_json::to_string(&event).unwrap();
        let back: AgentEvent = serde_json::from_str(&json).unwrap();
        match back {
            AgentEvent::TurnStarted { turn } => assert_eq!(turn, 3),
            _ => panic!("wrong variant"),
        }
        // Ensure the "type" discriminant is present in JSON.
        assert!(json.contains("\"type\""));
        assert!(json.contains("turn_started"));
    }

    #[test]
    fn agent_event_streaming_text_round_trip() {
        let event = AgentEvent::StreamingText { text: "hello world".to_string() };
        let json = serde_json::to_string(&event).unwrap();
        let back: AgentEvent = serde_json::from_str(&json).unwrap();
        match back {
            AgentEvent::StreamingText { text } => assert_eq!(text, "hello world"),
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn agent_event_tool_use_started_round_trip() {
        let event = AgentEvent::ToolUseStarted {
            id: "tool-1".to_string(),
            name: "bash".to_string(),
            input: json!({"command": "ls"}),
        };
        let json = serde_json::to_string(&event).unwrap();
        let back: AgentEvent = serde_json::from_str(&json).unwrap();
        match back {
            AgentEvent::ToolUseStarted { id, name, input } => {
                assert_eq!(id, "tool-1");
                assert_eq!(name, "bash");
                assert_eq!(input["command"], "ls");
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn agent_event_tool_use_completed_round_trip() {
        let result = ToolResultBlock {
            tool_use_id: "tool-1".to_string(),
            content: ToolResultContent::Text("output".to_string()),
            is_error: false,
            cache_control: None,
            result_was_truncated: false,
        };
        let event = AgentEvent::ToolUseCompleted {
            id: "tool-1".to_string(),
            name: "bash".to_string(),
            result,
        };
        let json = serde_json::to_string(&event).unwrap();
        let back: AgentEvent = serde_json::from_str(&json).unwrap();
        match back {
            AgentEvent::ToolUseCompleted { id, name, .. } => {
                assert_eq!(id, "tool-1");
                assert_eq!(name, "bash");
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn agent_event_error_round_trip() {
        let event = AgentEvent::Error { message: "something went wrong".to_string() };
        let json = serde_json::to_string(&event).unwrap();
        let back: AgentEvent = serde_json::from_str(&json).unwrap();
        match back {
            AgentEvent::Error { message } => assert_eq!(message, "something went wrong"),
            _ => panic!("wrong variant"),
        }
        assert!(json.contains("\"type\":\"error\""));
    }

    #[test]
    fn agent_event_completed_round_trip() {
        let event = AgentEvent::Completed { reason: ExitReason::Completed };
        let json = serde_json::to_string(&event).unwrap();
        let back: AgentEvent = serde_json::from_str(&json).unwrap();
        match back {
            AgentEvent::Completed { reason } => assert_eq!(reason, ExitReason::Completed),
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn agent_event_usage_update_round_trip() {
        let usage = Usage {
            input_tokens: 100,
            output_tokens: 50,
            ..Default::default()
        };
        let event = AgentEvent::UsageUpdate { usage };
        let json = serde_json::to_string(&event).unwrap();
        let back: AgentEvent = serde_json::from_str(&json).unwrap();
        match back {
            AgentEvent::UsageUpdate { usage } => {
                assert_eq!(usage.input_tokens, 100);
                assert_eq!(usage.output_tokens, 50);
            }
            _ => panic!("wrong variant"),
        }
    }

    // -----------------------------------------------------------------------
    // event_channel
    // -----------------------------------------------------------------------

    #[tokio::test]
    async fn event_channel_sends_and_receives() {
        let (tx, mut rx) = event_channel();
        tx.send(AgentEvent::TurnStarted { turn: 1 }).unwrap();
        let event = rx.recv().await.unwrap();
        match event {
            AgentEvent::TurnStarted { turn } => assert_eq!(turn, 1),
            _ => panic!("wrong event"),
        }
    }

    #[test]
    fn agent_event_sender_is_clone() {
        let (tx, _rx) = event_channel();
        let tx2 = tx.clone();
        // Both ends are live — send from the clone.
        tx2.send(AgentEvent::Compacting).unwrap();
    }

    // -----------------------------------------------------------------------
    // RelayEnvelope / RelayEvent serde round-trips
    // -----------------------------------------------------------------------

    #[test]
    fn relay_envelope_session_ending_round_trip() {
        let envelope = RelayEnvelope {
            seq: 42,
            ts: Utc::now(),
            event: RelayEvent::SessionEnding { countdown_secs: 60 },
        };
        let json = serde_json::to_string(&envelope).unwrap();
        let back: RelayEnvelope = serde_json::from_str(&json).unwrap();
        assert_eq!(back.seq, 42);
        match back.event {
            RelayEvent::SessionEnding { countdown_secs } => assert_eq!(countdown_secs, 60),
            _ => panic!("wrong relay event variant"),
        }
    }

    #[test]
    fn relay_event_agent_flattens_inner_type() {
        // When wrapping an AgentEvent in RelayEvent::Agent, the "type" field of
        // the inner AgentEvent should appear directly in the serialized JSON
        // (due to #[serde(flatten)]).
        let inner = AgentEvent::StreamingText { text: "chunk".to_string() };
        let relay = RelayEvent::Agent { inner };
        let json = serde_json::to_string(&relay).unwrap();
        // The outer tag "agent" and inner "streaming_text" both appear.
        assert!(json.contains("\"type\":\"agent\"") || json.contains("\"type\": \"agent\""),
            "expected agent type tag, got: {}", json);
        assert!(json.contains("streaming_text"),
            "expected inner type streaming_text, got: {}", json);
    }

    #[test]
    fn relay_event_control_request_round_trip() {
        let event = RelayEvent::ControlRequest { viewer_id: "viewer-abc".to_string() };
        let json = serde_json::to_string(&event).unwrap();
        let back: RelayEvent = serde_json::from_str(&json).unwrap();
        match back {
            RelayEvent::ControlRequest { viewer_id } => assert_eq!(viewer_id, "viewer-abc"),
            _ => panic!("wrong variant"),
        }
    }
}
