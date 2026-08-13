//! Turn processing helpers.
//!
//! Each "turn" is one round-trip: send messages to the API, receive a streamed
//! response, and decide what to do next (exit, continue with tool results,
//! recover from max-output truncation, or compact).

use claude_api::streaming::{ContentBlockAccumulator, Delta, StreamEvent};
use claude_api::types::{ContentBlock, Message, StopReason, ToolUseBlock, Usage};
use claude_api::UsageAccumulator;
use tracing::{debug, warn};

use crate::events::{AgentEvent, AgentEventSender};

// ---------------------------------------------------------------------------
// TurnOutcome
// ---------------------------------------------------------------------------

/// The outcome of processing a single turn's API response.
#[derive(Debug, Clone)]
pub enum TurnOutcome {
    /// The model finished with an end_turn stop reason and no tool use.
    /// The conversation is complete (from the model's perspective).
    EndTurn {
        /// The assembled assistant message.
        message: Message,
        /// Usage for this turn.
        usage: Usage,
        /// Time to first token (elapsed from stream start to first ContentBlockDelta).
        ttft: Option<std::time::Duration>,
    },

    /// The model requested one or more tool uses.
    ToolUse {
        /// The assembled assistant message (contains both text and tool_use blocks).
        message: Message,
        /// The tool use blocks extracted from the message.
        tool_uses: Vec<ToolUseBlock>,
        /// Usage for this turn.
        usage: Usage,
        /// Time to first token (elapsed from stream start to first ContentBlockDelta).
        ttft: Option<std::time::Duration>,
    },

    /// The model hit max_tokens — may need recovery.
    MaxOutputTruncated {
        /// The assembled (truncated) assistant message.
        message: Message,
        /// Usage for this turn.
        usage: Usage,
        /// Time to first token (elapsed from stream start to first ContentBlockDelta).
        ttft: Option<std::time::Duration>,
    },

    /// The API returned an error during streaming.
    StreamError {
        /// Human-readable error description.
        error: String,
        /// Partial usage accumulated before the error.
        usage: Usage,
    },
}

// ---------------------------------------------------------------------------
// Stream processing
// ---------------------------------------------------------------------------

/// Process a stream of SSE events into a [`TurnOutcome`].
///
/// This function drives the streaming response from a single API call,
/// emitting [`AgentEvent`]s for the UI and accumulating content blocks
/// into a final [`Message`].
///
/// # Arguments
///
/// * `stream` - The SSE stream from the API client.
/// * `event_tx` - Channel for emitting UI events.
/// * `abort` - Shared abort flag; when set, streaming stops early.
pub async fn process_stream(
    mut stream: claude_api::SseStream,
    event_tx: &AgentEventSender,
    abort: &std::sync::atomic::AtomicBool,
) -> TurnOutcome {
    use futures::StreamExt;
    use std::sync::atomic::Ordering;

    let mut accumulator = ContentBlockAccumulator::new();
    let mut usage_acc = UsageAccumulator::new();

    // TTFT tracking: record when the stream starts.
    let stream_start = std::time::Instant::now();
    let mut ttft: Option<std::time::Duration> = None;

    while let Some(event_result) = stream.next().await {
        // Check abort before processing each event.
        if abort.load(Ordering::Relaxed) {
            debug!("stream processing aborted by signal");
            let _message = accumulator.into_message();
            return TurnOutcome::StreamError {
                error: "Aborted by user".into(),
                usage: usage_acc.into_usage(),
            };
        }

        let event = match event_result {
            Ok(ev) => ev,
            Err(e) => {
                warn!("stream error: {e}");
                let usage = usage_acc.into_usage();
                return TurnOutcome::StreamError {
                    error: e.to_string(),
                    usage,
                };
            }
        };

        // Apply to accumulator.
        accumulator.apply(&event);

        // Emit UI events for interesting stream events.
        match &event {
            StreamEvent::MessageStart { message } => {
                usage_acc.set_initial(&message.usage);
            }
            StreamEvent::ContentBlockDelta { delta, .. } => {
                // Record TTFT on the first ContentBlockDelta.
                if ttft.is_none() {
                    ttft = Some(stream_start.elapsed());
                    debug!("TTFT: {:?}", ttft.unwrap());
                }
                match delta {
                    Delta::TextDelta { text } => {
                        let _ = event_tx.send(AgentEvent::StreamingText {
                            text: text.clone(),
                        });
                    }
                    Delta::ThinkingDelta { thinking } => {
                        let _ = event_tx.send(AgentEvent::StreamingThinking {
                            thinking: thinking.clone(),
                        });
                    }
                    _ => {}
                }
            },
            StreamEvent::MessageDelta { usage, .. } => {
                usage_acc.update_from_delta(usage);
            }
            StreamEvent::Error { error } => {
                let usage = usage_acc.into_usage();
                return TurnOutcome::StreamError {
                    error: error.message.clone(),
                    usage,
                };
            }
            _ => {}
        }
    }

    // Stream completed — assemble the final message and classify the outcome.
    let message = accumulator.into_message();
    let usage = usage_acc.into_usage();

    // Emit usage update.
    let _ = event_tx.send(AgentEvent::UsageUpdate {
        usage: usage.clone(),
    });

    classify_turn_outcome(message, usage, ttft)
}

/// Process a stream with streaming tool execution (Pi6 equivalent).
///
/// Like [`process_stream`], but when a `ContentBlockStop` event arrives for a
/// tool_use block, the completed [`ToolUseBlock`] is immediately fed to the
/// provided [`StreamingToolExecutor`] so that concurrency-safe tools can begin
/// executing before the stream finishes.
///
/// The executor is returned alongside the [`TurnOutcome`] so the caller can
/// call [`StreamingToolExecutor::finish`] to collect results. On stream errors,
/// the caller should call [`StreamingToolExecutor::discard`] instead.
pub async fn process_stream_with_executor(
    mut stream: claude_api::SseStream,
    event_tx: &AgentEventSender,
    abort: &std::sync::atomic::AtomicBool,
    streaming_executor: &mut crate::streaming_exec::StreamingToolExecutor,
    agent_loop: &crate::agent_loop::AgentLoop,
) -> TurnOutcome {
    use futures::StreamExt;
    use std::sync::atomic::Ordering;

    let mut accumulator = ContentBlockAccumulator::new();
    let mut usage_acc = UsageAccumulator::new();

    // TTFT tracking: record when the stream starts.
    let stream_start = std::time::Instant::now();
    let mut ttft: Option<std::time::Duration> = None;

    while let Some(event_result) = stream.next().await {
        // Check abort before processing each event.
        if abort.load(Ordering::Relaxed) {
            debug!("stream processing aborted by signal");
            let _message = accumulator.into_message();
            return TurnOutcome::StreamError {
                error: "Aborted by user".into(),
                usage: usage_acc.into_usage(),
            };
        }

        let event = match event_result {
            Ok(ev) => ev,
            Err(e) => {
                warn!("stream error: {e}");
                let usage = usage_acc.into_usage();
                return TurnOutcome::StreamError {
                    error: e.to_string(),
                    usage,
                };
            }
        };

        // Apply to accumulator.
        accumulator.apply(&event);

        // Emit UI events and handle streaming tool execution.
        match &event {
            StreamEvent::MessageStart { message } => {
                usage_acc.set_initial(&message.usage);
            }
            StreamEvent::ContentBlockDelta { delta, .. } => {
                // Record TTFT on the first ContentBlockDelta.
                if ttft.is_none() {
                    ttft = Some(stream_start.elapsed());
                    debug!("TTFT: {:?}", ttft.unwrap());
                }
                match delta {
                    Delta::TextDelta { text } => {
                        let _ = event_tx.send(AgentEvent::StreamingText {
                            text: text.clone(),
                        });
                    }
                    Delta::ThinkingDelta { thinking } => {
                        let _ = event_tx.send(AgentEvent::StreamingThinking {
                            thinking: thinking.clone(),
                        });
                    }
                    _ => {}
                }
            },
            StreamEvent::ContentBlockStop { index } => {
                // If this block is a tool_use, extract it and feed to the
                // streaming executor so it can start executing immediately.
                if let Some(tool_use) = accumulator.get_tool_use_block(*index as usize) {
                    debug!(
                        "ContentBlockStop for tool_use {} (index {}), feeding to streaming executor",
                        tool_use.name, index
                    );
                    let _ = streaming_executor.on_tool_complete(tool_use, agent_loop);
                }
            }
            StreamEvent::MessageDelta { usage, .. } => {
                usage_acc.update_from_delta(usage);
            }
            StreamEvent::Error { error } => {
                let usage = usage_acc.into_usage();
                return TurnOutcome::StreamError {
                    error: error.message.clone(),
                    usage,
                };
            }
            _ => {}
        }
    }

    // Stream completed — assemble the final message and classify the outcome.
    let message = accumulator.into_message();
    let usage = usage_acc.into_usage();

    // Emit usage update.
    let _ = event_tx.send(AgentEvent::UsageUpdate {
        usage: usage.clone(),
    });

    classify_turn_outcome(message, usage, ttft)
}

/// Classify a completed message into a [`TurnOutcome`].
///
/// `ttft` is the time-to-first-token duration measured during stream processing.
pub fn classify_turn_outcome(
    message: Message,
    usage: Usage,
    ttft: Option<std::time::Duration>,
) -> TurnOutcome {
    let stop_reason = message.stop_reason;

    // Extract tool_use blocks.
    let tool_uses: Vec<ToolUseBlock> = message
        .content
        .iter()
        .filter_map(|block| match block {
            ContentBlock::ToolUse(tu) => Some(tu.clone()),
            _ => None,
        })
        .collect();

    match stop_reason {
        Some(StopReason::MaxTokens) => {
            // If there are tool uses in progress, treat as tool use (the model
            // may have been interrupted mid-tool-call, but we still process
            // completed ones).
            if !tool_uses.is_empty() {
                debug!(
                    "max_tokens with {} tool_use blocks — treating as tool_use",
                    tool_uses.len()
                );
                TurnOutcome::ToolUse {
                    message,
                    tool_uses,
                    usage,
                    ttft,
                }
            } else {
                debug!("max_tokens with no tool_use — truncated output");
                TurnOutcome::MaxOutputTruncated { message, usage, ttft }
            }
        }
        Some(StopReason::ToolUse) | None if !tool_uses.is_empty() => {
            debug!("tool_use stop with {} tool calls", tool_uses.len());
            TurnOutcome::ToolUse {
                message,
                tool_uses,
                usage,
                ttft,
            }
        }
        _ => {
            debug!("end_turn (stop_reason={:?})", stop_reason);
            TurnOutcome::EndTurn { message, usage, ttft }
        }
    }
}

// ---------------------------------------------------------------------------
// CompactTracking
// ---------------------------------------------------------------------------

/// Default time-based micro-compaction interval (30 minutes).
const TIME_COMPACT_INTERVAL_SECS: u64 = 30 * 60;

/// Tracks auto-compaction state across turns.
#[derive(Debug, Clone)]
pub struct CompactTracking {
    /// The token threshold that triggers auto-compaction.
    pub threshold: u64,
    /// Total input tokens consumed so far (from API usage reports).
    pub total_input_tokens: u64,
    /// Whether auto-compaction has been triggered this cycle.
    pub compacted_this_cycle: bool,
    /// Timestamp of the last compaction (for time-based triggers).
    last_compact_time: std::time::Instant,
    /// Time interval after which micro-compaction fires regardless of tokens.
    time_compact_interval: std::time::Duration,
}

impl CompactTracking {
    /// Create a new tracking instance with the given threshold.
    pub fn new(threshold: u64) -> Self {
        Self {
            threshold,
            total_input_tokens: 0,
            compacted_this_cycle: false,
            last_compact_time: std::time::Instant::now(),
            time_compact_interval: std::time::Duration::from_secs(TIME_COMPACT_INTERVAL_SECS),
        }
    }

    /// Update with new usage data and return whether compaction should trigger.
    ///
    /// Triggers if token threshold is exceeded OR if enough time has elapsed
    /// since the last compaction (and there are meaningful tokens to compact).
    pub fn should_compact(&mut self, input_tokens: u64) -> bool {
        self.total_input_tokens = input_tokens;

        // Token-based trigger.
        if self.total_input_tokens >= self.threshold && !self.compacted_this_cycle {
            self.compacted_this_cycle = true;
            self.last_compact_time = std::time::Instant::now();
            return true;
        }

        // Time-based trigger: fire micro-compaction if enough time has elapsed
        // and there's meaningful context to compact (at least 25% of threshold).
        if !self.compacted_this_cycle
            && self.total_input_tokens >= self.threshold / 4
            && self.last_compact_time.elapsed() >= self.time_compact_interval
        {
            self.compacted_this_cycle = true;
            self.last_compact_time = std::time::Instant::now();
            return true;
        }

        false
    }

    /// Reset the compaction flag for a new cycle.
    pub fn reset_cycle(&mut self) {
        self.compacted_this_cycle = false;
    }
}

#[cfg(test)]
mod tests_compact_tracking {
    use super::*;

    #[test]
    fn should_compact_triggers_at_threshold() {
        let mut tracker = CompactTracking::new(100);
        // Below threshold.
        assert!(!tracker.should_compact(50));
        assert!(!tracker.should_compact(99));
        // At threshold — should trigger.
        assert!(tracker.should_compact(100));
        // Already compacted this cycle — should not trigger again.
        assert!(!tracker.should_compact(200));
    }

    #[test]
    fn should_compact_resets_on_new_cycle() {
        let mut tracker = CompactTracking::new(100);
        assert!(tracker.should_compact(150));
        assert!(!tracker.should_compact(200));

        // Reset cycle.
        tracker.reset_cycle();
        assert!(tracker.should_compact(200));
    }

    #[test]
    fn should_compact_does_not_trigger_below_threshold() {
        let mut tracker = CompactTracking::new(1000);
        for i in 0..10 {
            assert!(!tracker.should_compact(i * 100));
        }
        assert!(tracker.should_compact(1000));
    }
}

#[cfg(test)]
mod tests_classify {
    use super::*;
    use claude_api::types::{Message, StopReason, ToolUseBlock, Usage, ContentBlock};
    use serde_json::json;

    fn default_usage() -> Usage {
        Usage::default()
    }

    // Helper: build a Message with a given stop reason and content.
    fn make_message(stop_reason: Option<StopReason>, content: Vec<ContentBlock>) -> Message {
        Message {
            role: claude_api::types::Role::Assistant,
            content,
            model: None,
            stop_reason,
            id: None,
            usage: None,
        }
    }

    fn tool_use_block(id: &str, name: &str) -> ContentBlock {
        ContentBlock::ToolUse(ToolUseBlock {
            id: id.to_string(),
            name: name.to_string(),
            input: json!({}),
            cache_control: None,
        })
    }

    // ------------------------------------------------------------------
    // EndTurn
    // ------------------------------------------------------------------

    #[test]
    fn end_turn_stop_reason_produces_end_turn_outcome() {
        let msg = make_message(
            Some(StopReason::EndTurn),
            vec![ContentBlock::Text(claude_api::types::TextBlock {
                text: "done".to_string(),
                cache_control: None,
                citations: vec![],
            })],
        );
        match classify_turn_outcome(msg, default_usage(), None) {
            TurnOutcome::EndTurn { .. } => {}
            other => panic!("expected EndTurn, got {:?}", other),
        }
    }

    #[test]
    fn none_stop_reason_without_tool_use_produces_end_turn() {
        let msg = make_message(None, vec![]);
        match classify_turn_outcome(msg, default_usage(), None) {
            TurnOutcome::EndTurn { .. } => {}
            other => panic!("expected EndTurn, got {:?}", other),
        }
    }

    // ------------------------------------------------------------------
    // ToolUse
    // ------------------------------------------------------------------

    #[test]
    fn tool_use_stop_reason_produces_tool_use_outcome() {
        let msg = make_message(
            Some(StopReason::ToolUse),
            vec![tool_use_block("id-1", "bash")],
        );
        match classify_turn_outcome(msg, default_usage(), None) {
            TurnOutcome::ToolUse { tool_uses, .. } => {
                assert_eq!(tool_uses.len(), 1);
                assert_eq!(tool_uses[0].name, "bash");
            }
            other => panic!("expected ToolUse, got {:?}", other),
        }
    }

    #[test]
    fn none_stop_reason_with_tool_use_produces_tool_use_outcome() {
        // Some models omit the stop_reason when using tools.
        let msg = make_message(None, vec![tool_use_block("id-2", "read")]);
        match classify_turn_outcome(msg, default_usage(), None) {
            TurnOutcome::ToolUse { tool_uses, .. } => {
                assert_eq!(tool_uses.len(), 1);
                assert_eq!(tool_uses[0].name, "read");
            }
            other => panic!("expected ToolUse, got {:?}", other),
        }
    }

    #[test]
    fn multiple_tool_uses_all_extracted() {
        let msg = make_message(
            Some(StopReason::ToolUse),
            vec![
                tool_use_block("id-a", "bash"),
                tool_use_block("id-b", "grep"),
                tool_use_block("id-c", "read"),
            ],
        );
        match classify_turn_outcome(msg, default_usage(), None) {
            TurnOutcome::ToolUse { tool_uses, .. } => {
                assert_eq!(tool_uses.len(), 3);
                assert_eq!(tool_uses[0].name, "bash");
                assert_eq!(tool_uses[1].name, "grep");
                assert_eq!(tool_uses[2].name, "read");
            }
            other => panic!("expected ToolUse, got {:?}", other),
        }
    }

    // ------------------------------------------------------------------
    // MaxOutputTruncated
    // ------------------------------------------------------------------

    #[test]
    fn max_tokens_without_tool_use_produces_max_output_truncated() {
        let msg = make_message(Some(StopReason::MaxTokens), vec![]);
        match classify_turn_outcome(msg, default_usage(), None) {
            TurnOutcome::MaxOutputTruncated { .. } => {}
            other => panic!("expected MaxOutputTruncated, got {:?}", other),
        }
    }

    #[test]
    fn max_tokens_with_tool_use_produces_tool_use() {
        // If max_tokens fires but there are completed tool_use blocks, treat as tool use.
        let msg = make_message(
            Some(StopReason::MaxTokens),
            vec![tool_use_block("id-z", "write")],
        );
        match classify_turn_outcome(msg, default_usage(), None) {
            TurnOutcome::ToolUse { .. } => {}
            other => panic!("expected ToolUse (max_tokens with tools), got {:?}", other),
        }
    }

    // ------------------------------------------------------------------
    // TTFT propagation
    // ------------------------------------------------------------------

    #[test]
    fn ttft_is_propagated_to_outcome() {
        let ttft = std::time::Duration::from_millis(150);
        let msg = make_message(Some(StopReason::EndTurn), vec![]);
        match classify_turn_outcome(msg, default_usage(), Some(ttft)) {
            TurnOutcome::EndTurn { ttft: t, .. } => {
                assert_eq!(t, Some(ttft));
            }
            other => panic!("expected EndTurn, got {:?}", other),
        }
    }

    #[test]
    fn empty_content_end_turn_produces_end_turn() {
        let msg = make_message(Some(StopReason::EndTurn), vec![]);
        match classify_turn_outcome(msg, default_usage(), None) {
            TurnOutcome::EndTurn { .. } => {}
            other => panic!("expected EndTurn, got {:?}", other),
        }
    }
}
