//! # claude-core
//!
//! The agent loop — the central orchestration engine of Claude Code.
//!
//! This crate contains:
//! - [`agent_loop::AgentLoop`] — the main while-loop that drives conversation turns
//! - [`turn`] — turn processing (content blocks, stop conditions, max-output recovery)
//! - [`dispatch`] — tool dispatch with concurrency grouping and parallel execution
//! - [`streaming_exec`] — streaming tool execution (Pi6): start tools during SSE streaming
//! - [`compaction`] — context window management (micro, auto, reactive compaction)
//! - [`attachments`] — system reminder injection and file change notifications
//! - [`conversation`] — conversation state, message history, fork/resume

pub mod a2a;
pub mod a2a_types;
pub mod acp;
pub mod acp_types;
pub mod ag_ui;
pub mod ag_ui_types;
pub mod agent_loop;
pub mod attachments;
pub mod checkpoints;
pub mod compaction;
pub mod conversation;
pub mod dispatch;
pub mod dream;
pub mod events;
pub mod relay;
pub mod relay_config;
pub mod remote;
pub mod streaming_exec;
pub mod turn;

pub use agent_loop::{AgentLoop, AgentLoopConfig, AgentLoopResult, ExitReason, PermissionResponseAction};
pub use claude_agent::{AgentHandle, SubagentKind};
pub use conversation::Conversation;
pub use dispatch::ToolDispatchResult;
pub use events::{AgentEvent, AgentEventReceiver, AgentEventSender, event_channel};
pub use relay::RelayServer;
pub use relay_config::RelayConfig;
pub use remote::start_remote_host;
pub use streaming_exec::StreamingToolExecutor;
pub use turn::TurnOutcome;
