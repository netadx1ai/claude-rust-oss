//! Context window management — compaction strategies to keep conversations
//! within the model's context window.
//!
//! Three compaction strategies:
//! - **Microcompact**: Trim old tool results to reduce token usage.
//! - **Autocompact**: Threshold-based automatic compaction using a summarizer.
//! - **Reactive compact**: Triggered when the API returns prompt_too_long.
//!
//! When autocompact or reactive compact fires, we call the Anthropic API to
//! generate a real summary of the dropped messages (mirroring the JS `TG6()`
//! behaviour). If the API call fails, we fall back to a simple placeholder.

use claude_api::request::{MessageParam, MessagesRequestBuilder, SystemPrompt};
use claude_api::types::{ContentBlock, Message, Role, TextBlock, ToolResultBlock, ToolResultContent};
use claude_api::{AnthropicClient, AnyClient};
use serde::{Deserialize, Serialize};
use tracing::{debug, error, info, warn};

/// The result of a compaction operation.
#[derive(Debug, Clone)]
pub struct CompactionResult {
    /// The compacted messages.
    pub messages: Vec<Message>,
    /// Number of tokens saved (estimated).
    pub tokens_saved: u64,
    /// The strategy that was applied.
    pub strategy: CompactionStrategy,
}

/// Which compaction strategy was applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompactionStrategy {
    /// Trimmed old tool results.
    Micro,
    /// Full summarization-based compaction.
    Auto,
    /// Emergency compaction triggered by prompt_too_long.
    Reactive,
}

/// Configuration for compaction thresholds.
#[derive(Debug, Clone)]
pub struct CompactionConfig {
    /// The model's maximum context window in tokens.
    pub context_window: u64,
    /// Reserved tokens for the model's output.
    pub reserved_output: u64,
    /// Buffer tokens to keep below the threshold.
    pub buffer: u64,
    /// Extra margin for the blocking limit.
    pub blocking_margin: u64,
    /// The model name to use for summarization requests.
    pub summarization_model: String,
    /// Number of recent messages to keep verbatim (tail).
    pub keep_tail: usize,
    /// Optional custom instructions for summarization (e.g., from `/compact <instructions>`).
    pub custom_instructions: Option<String>,
}

impl Default for CompactionConfig {
    fn default() -> Self {
        Self {
            context_window: 200_000,
            reserved_output: 16_000,
            buffer: 13_000,
            blocking_margin: 3_000,
            summarization_model: "claude-sonnet-4-20250514".to_string(),
            keep_tail: 8,
            custom_instructions: None,
        }
    }
}

impl CompactionConfig {
    /// The threshold above which autocompact triggers.
    ///
    /// `context_window - reserved_output - buffer`
    pub fn auto_threshold(&self) -> u64 {
        self.context_window
            .saturating_sub(self.reserved_output)
            .saturating_sub(self.buffer)
    }

    /// The hard limit at which we block new messages.
    ///
    /// `effective_window - blocking_margin`
    pub fn blocking_limit(&self) -> u64 {
        let effective = self.context_window.saturating_sub(self.reserved_output);
        effective.saturating_sub(self.blocking_margin)
    }

    /// Create a config for a specific model's context window.
    pub fn for_model(context_window: u64, max_output: u64) -> Self {
        Self {
            context_window,
            reserved_output: max_output,
            buffer: 13_000,
            blocking_margin: 3_000,
            ..Default::default()
        }
    }
}

// ---------------------------------------------------------------------------
// Summarization prompt construction
// ---------------------------------------------------------------------------

/// The system prompt used when asking the LLM to summarize conversation history.
///
/// This mirrors the JS `TG6()` function's approach: ask the model to produce a
/// condensed summary that preserves the information an AI assistant would need
/// to continue the conversation without losing context.
const SUMMARIZATION_SYSTEM_PROMPT: &str = "\
You are a conversation summarizer. Your job is to produce a concise yet thorough \
summary of the conversation provided. The summary will replace the original \
messages in the context window, so it MUST preserve all information that is \
needed to continue the work.\n\n\
You MUST preserve:\n\
- Key decisions made and their rationale\n\
- All file paths mentioned (absolute paths, relative paths, module paths)\n\
- Code changes made: what was changed, in which files, and why\n\
- Errors encountered and how they were resolved\n\
- The current state of the task (what's done, what remains)\n\
- Any environment details, configuration, or dependency information\n\
- Names of functions, types, variables, and modules that were discussed\n\n\
Format the summary as a structured, compact document. Use bullet points.\n\
Do NOT include pleasantries or meta-commentary — just the factual summary.";

/// Build the summarization prompt for a slice of conversation messages that are
/// about to be dropped.
///
/// Returns `(system_prompt, user_messages)` ready to be sent to the API.
fn build_summarization_request(
    messages_to_summarize: &[Message],
    custom_instructions: Option<&str>,
) -> (String, Vec<MessageParam>) {
    // Build the system prompt, optionally appending custom instructions.
    let system = if let Some(instructions) = custom_instructions {
        format!(
            "{}\n\nAdditional summarization instructions from the user:\n{}",
            SUMMARIZATION_SYSTEM_PROMPT, instructions
        )
    } else {
        SUMMARIZATION_SYSTEM_PROMPT.to_string()
    };

    // Serialize the conversation into a single user message for the summarizer.
    let mut conversation_text = String::with_capacity(4096);
    conversation_text.push_str("Summarize the following conversation:\n\n");

    for msg in messages_to_summarize {
        let role_label = match msg.role {
            Role::User => "User",
            Role::Assistant => "Assistant",
        };
        conversation_text.push_str("### ");
        conversation_text.push_str(role_label);
        conversation_text.push('\n');

        for block in &msg.content {
            match block {
                ContentBlock::Text(t) => {
                    conversation_text.push_str(&t.text);
                    conversation_text.push('\n');
                }
                ContentBlock::ToolUse(tu) => {
                    conversation_text.push_str(&format!(
                        "[Tool call: {} (id: {})]\n",
                        tu.name, tu.id
                    ));
                    // Include a truncated version of the input to keep context.
                    let input_str = tu.input.to_string();
                    if input_str.len() > 500 {
                        conversation_text
                            .push_str(&format!("Input: {}...\n", &input_str[..500]));
                    } else {
                        conversation_text.push_str(&format!("Input: {}\n", input_str));
                    }
                }
                ContentBlock::ToolResult(tr) => {
                    let content_preview = match &tr.content {
                        ToolResultContent::Text(t) => {
                            if t.len() > 500 {
                                format!("{}...", &t[..500])
                            } else {
                                t.clone()
                            }
                        }
                        ToolResultContent::Blocks(_) => "[structured result]".to_string(),
                    };
                    let err_marker = if tr.is_error { " (ERROR)" } else { "" };
                    conversation_text.push_str(&format!(
                        "[Tool result for {}{}]: {}\n",
                        tr.tool_use_id, err_marker, content_preview
                    ));
                }
                ContentBlock::Thinking(th) => {
                    // Include a brief note that thinking occurred, but don't
                    // dump the full chain-of-thought.
                    let preview = if th.thinking.len() > 200 {
                        format!("{}...", &th.thinking[..200])
                    } else {
                        th.thinking.clone()
                    };
                    conversation_text.push_str(&format!("[Thinking]: {}\n", preview));
                }
                ContentBlock::Image(_) => {
                    conversation_text.push_str("[Image content]\n");
                }
                ContentBlock::ServerToolUse(_) => {
                    conversation_text.push_str("[Server tool use]\n");
                }
                ContentBlock::ServerToolResult(_) => {
                    conversation_text.push_str("[Server tool result]\n");
                }
            }
        }
        conversation_text.push('\n');
    }

    let user_msg = MessageParam {
        role: "user".to_string(),
        content: vec![ContentBlock::Text(TextBlock {
            text: conversation_text,
            cache_control: None,
            citations: Vec::new(),
        })],
    };

    (system, vec![user_msg])
}

/// Call the Anthropic API (non-streaming) to generate a summary of the given
/// messages.
///
/// Returns the summary text on success, or `None` if the call fails (in which
/// case the caller should fall back to the placeholder strategy).
async fn generate_summary(
    client: &AnyClient,
    messages_to_summarize: &[Message],
    config: &CompactionConfig,
) -> Option<String> {
    let (system, api_messages) =
        build_summarization_request(messages_to_summarize, config.custom_instructions.as_deref());

    let request = MessagesRequestBuilder::new(&config.summarization_model, 4096)
        .messages(api_messages)
        .system(SystemPrompt::Text(system))
        .temperature(0.0)
        .build();

    let api_fut = client.messages(&request);
    let api_result = match tokio::time::timeout(std::time::Duration::from_secs(60), api_fut).await {
        Ok(r) => r,
        Err(_) => {
            warn!("summarization API timed out after 60s, falling back to placeholder");
            return None;
        }
    };
    match api_result {
        Ok(response) => {
            // Extract text from the response.
            let summary_text: String = response
                .content
                .iter()
                .filter_map(|block| match block {
                    ContentBlock::Text(t) => Some(t.text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n");

            if summary_text.is_empty() {
                warn!("summarization API returned empty text, falling back to placeholder");
                None
            } else {
                info!(
                    "generated compaction summary ({} chars)",
                    summary_text.len()
                );
                Some(summary_text)
            }
        }
        Err(e) => {
            error!("summarization API call failed: {}, falling back to placeholder", e);
            None
        }
    }
}

/// Build the placeholder summary text used when the API call fails or no
/// client is available.
fn placeholder_summary(dropped_count: usize) -> String {
    format!(
        "[Previous {} messages have been compacted to save context space. \
         The conversation continues below.]",
        dropped_count
    )
}

// ---------------------------------------------------------------------------
// Microcompact
// ---------------------------------------------------------------------------

/// Microcompact: trim old tool results to save tokens.
///
/// Replaces the content of tool_result blocks older than `keep_recent` turns with
/// a short summary like "[content trimmed — N chars]". Preserves the most recent
/// tool results so the model still has local context.
pub fn microcompact(messages: &[Message], keep_recent: usize) -> Vec<Message> {
    let total = messages.len();
    let trim_before = total.saturating_sub(keep_recent);

    messages
        .iter()
        .enumerate()
        .map(|(i, msg)| {
            if i >= trim_before || msg.role != Role::User {
                return msg.clone();
            }

            let new_content: Vec<ContentBlock> = msg
                .content
                .iter()
                .map(|block| match block {
                    ContentBlock::ToolResult(tr) => {
                        let original_len = match &tr.content {
                            ToolResultContent::Text(t) => t.len(),
                            ToolResultContent::Blocks(blocks) => {
                                serde_json::to_string(blocks)
                                    .map(|s| s.len())
                                    .unwrap_or(0)
                            }
                        };
                        if original_len > 200 {
                            ContentBlock::ToolResult(ToolResultBlock {
                                tool_use_id: tr.tool_use_id.clone(),
                                content: ToolResultContent::Text(format!(
                                    "[content trimmed -- {} chars]",
                                    original_len
                                )),
                                is_error: tr.is_error,
                                cache_control: None,
                                result_was_truncated: false,
                            })
                        } else {
                            block.clone()
                        }
                    }
                    _ => block.clone(),
                })
                .collect();

            Message {
                role: msg.role,
                content: new_content,
                model: msg.model.clone(),
                stop_reason: msg.stop_reason,
                id: msg.id.clone(),
                usage: msg.usage.clone(),
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Autocompact
// ---------------------------------------------------------------------------

/// Autocompact: check if the estimated token count exceeds the threshold and if
/// so, produce a compacted message list using LLM-generated summarization.
///
/// If `client` is `Some`, the dropped messages are sent to the API for
/// summarization. If `client` is `None` or the API call fails, we fall back to
/// a simple placeholder.
///
/// Returns `None` if the messages are within the threshold.
pub async fn autocompact(
    messages: &[Message],
    config: &CompactionConfig,
    estimated_tokens: u64,
    client: Option<&AnyClient>,
) -> Option<CompactionResult> {
    let threshold = config.auto_threshold();

    if estimated_tokens <= threshold {
        debug!(
            "autocompact: {} tokens <= {} threshold, skipping",
            estimated_tokens, threshold
        );
        return None;
    }

    info!(
        "autocompact: {} tokens > {} threshold, compacting",
        estimated_tokens, threshold
    );

    // First try microcompact.
    let micro_messages = microcompact(messages, 6);
    let micro_tokens = estimate_tokens(&micro_messages);

    if micro_tokens <= threshold {
        let saved = estimated_tokens.saturating_sub(micro_tokens);
        return Some(CompactionResult {
            messages: micro_messages,
            tokens_saved: saved,
            strategy: CompactionStrategy::Micro,
        });
    }

    // If microcompact isn't enough, do a more aggressive compaction:
    // Keep the first message (system context) and the last N messages,
    // replacing the middle with an LLM-generated summary.
    let keep_tail = config.keep_tail.min(messages.len());
    let keep_head = 1.min(messages.len());

    if messages.len() <= keep_head + keep_tail {
        // Not enough messages to compact further.
        return Some(CompactionResult {
            messages: micro_messages,
            tokens_saved: estimated_tokens.saturating_sub(micro_tokens),
            strategy: CompactionStrategy::Micro,
        });
    }

    let tail_start = messages.len() - keep_tail;
    let messages_to_summarize = &messages[keep_head..tail_start];
    let dropped_count = messages_to_summarize.len();

    // Generate a real summary via the API, or fall back to a placeholder.
    let summary_text = if let Some(api_client) = client {
        generate_summary(api_client, messages_to_summarize, config)
            .await
            .unwrap_or_else(|| placeholder_summary(dropped_count))
    } else {
        debug!("autocompact: no API client provided, using placeholder summary");
        placeholder_summary(dropped_count)
    };

    let mut compacted = Vec::with_capacity(keep_head + 2 + keep_tail);

    // Keep head messages.
    compacted.extend_from_slice(&messages[..keep_head]);

    // Insert the summary as a user message followed by an assistant
    // acknowledgement (to maintain the user/assistant alternation the API
    // requires).
    compacted.push(Message::user(format!(
        "[Conversation summary — {} messages compacted]\n\n{}",
        dropped_count, summary_text
    )));
    compacted.push(Message::assistant(
        "Understood. I have the conversation summary and will continue from where we left off."
            .to_string(),
    ));

    // Microcompact the tail.
    let tail = &messages[tail_start..];
    let micro_tail = microcompact(tail, keep_tail);
    compacted.extend(micro_tail);

    let new_tokens = estimate_tokens(&compacted);
    let saved = estimated_tokens.saturating_sub(new_tokens);

    Some(CompactionResult {
        messages: compacted,
        tokens_saved: saved,
        strategy: CompactionStrategy::Auto,
    })
}

// ---------------------------------------------------------------------------
// Reactive compact
// ---------------------------------------------------------------------------

/// Reactive compact: emergency compaction when the API returns prompt_too_long.
///
/// More aggressive than autocompact — keeps only the first and last few
/// messages, with an LLM-generated summary of everything in between.
///
/// If `client` is `Some`, the dropped messages are sent to the API for
/// summarization. If `client` is `None` or the API call fails, we fall back to
/// a simple placeholder.
pub async fn reactive_compact(
    messages: &[Message],
    config: &CompactionConfig,
    client: Option<&AnyClient>,
) -> Option<CompactionResult> {
    if messages.len() <= 4 {
        warn!("reactive_compact: too few messages to compact");
        return None;
    }

    let estimated_before = estimate_tokens(messages);

    let keep_tail = 4.min(messages.len() - 1);
    let tail_start = messages.len() - keep_tail;
    let messages_to_summarize = &messages[1..tail_start];
    let dropped_count = messages_to_summarize.len();

    // Generate a real summary via the API, or fall back to a placeholder.
    let summary_text = if dropped_count > 0 {
        if let Some(api_client) = client {
            generate_summary(api_client, messages_to_summarize, config)
                .await
                .unwrap_or_else(|| {
                    format!(
                        "[Conversation compacted: {} messages removed to fit context window.]",
                        dropped_count
                    )
                })
        } else {
            debug!("reactive_compact: no API client provided, using placeholder summary");
            format!(
                "[Conversation compacted: {} messages removed to fit context window.]",
                dropped_count
            )
        }
    } else {
        "[Conversation compacted to fit context window.]".to_string()
    };

    let mut compacted = Vec::with_capacity(3 + keep_tail);

    // Keep the very first message.
    compacted.push(messages[0].clone());

    // Insert the summary.
    compacted.push(Message::user(format!(
        "[Emergency compaction — {} messages summarized]\n\n{}",
        dropped_count, summary_text
    )));
    compacted.push(Message::assistant(
        "Understood. I have the conversation summary and will continue from where we left off."
            .to_string(),
    ));

    // Keep the tail, microcompacted.
    let tail = microcompact(&messages[tail_start..], keep_tail);
    compacted.extend(tail);

    let new_tokens = estimate_tokens(&compacted);
    let saved = estimated_before.saturating_sub(new_tokens);

    Some(CompactionResult {
        messages: compacted,
        tokens_saved: saved,
        strategy: CompactionStrategy::Reactive,
    })
}

// ---------------------------------------------------------------------------
// Utilities
// ---------------------------------------------------------------------------

/// Rough token estimate: ~4 characters per token.
pub fn estimate_tokens(messages: &[Message]) -> u64 {
    let chars: u64 = messages
        .iter()
        .map(|m| {
            serde_json::to_string(m)
                .map(|s| s.len() as u64)
                .unwrap_or(0)
        })
        .sum();
    chars / 4
}

/// Check if the estimated token count exceeds the blocking limit.
pub fn is_at_blocking_limit(estimated_tokens: u64, config: &CompactionConfig) -> bool {
    estimated_tokens >= config.blocking_limit()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn microcompact_trims_old_tool_results() {
        // Build a conversation with tool results: 2 user messages with tool_result, then 1 recent.
        let long_content = "x".repeat(500);
        let messages = vec![
            Message {
                role: Role::User,
                content: vec![ContentBlock::ToolResult(ToolResultBlock {
                    tool_use_id: "old-1".to_string(),
                    content: ToolResultContent::Text(long_content.clone()),
                    is_error: false,
                    cache_control: None,
                    result_was_truncated: false,
                })],
                model: None,
                stop_reason: None,
                id: None,
                usage: None,
            },
            Message::assistant("ack 1".to_string()),
            Message {
                role: Role::User,
                content: vec![ContentBlock::ToolResult(ToolResultBlock {
                    tool_use_id: "recent-1".to_string(),
                    content: ToolResultContent::Text(long_content.clone()),
                    is_error: false,
                    cache_control: None,
                    result_was_truncated: false,
                })],
                model: None,
                stop_reason: None,
                id: None,
                usage: None,
            },
        ];

        let result = microcompact(&messages, 2);
        assert_eq!(result.len(), 3);

        // The first (old) tool result should be trimmed.
        match &result[0].content[0] {
            ContentBlock::ToolResult(tr) => {
                match &tr.content {
                    ToolResultContent::Text(t) => {
                        assert!(
                            t.contains("content trimmed"),
                            "old tool result should be trimmed, got: {}",
                            t
                        );
                    }
                    _ => panic!("expected text content"),
                }
            }
            _ => panic!("expected tool result block"),
        }

        // The recent tool result should be preserved.
        match &result[2].content[0] {
            ContentBlock::ToolResult(tr) => {
                match &tr.content {
                    ToolResultContent::Text(t) => {
                        assert_eq!(t.len(), 500, "recent tool result should be preserved");
                    }
                    _ => panic!("expected text content"),
                }
            }
            _ => panic!("expected tool result block"),
        }
    }

    #[test]
    fn microcompact_preserves_short_tool_results() {
        let messages = vec![Message {
            role: Role::User,
            content: vec![ContentBlock::ToolResult(ToolResultBlock {
                tool_use_id: "short-1".to_string(),
                content: ToolResultContent::Text("short".to_string()),
                is_error: false,
                cache_control: None,
                result_was_truncated: false,
            })],
            model: None,
            stop_reason: None,
            id: None,
            usage: None,
        }];

        let result = microcompact(&messages, 0);
        match &result[0].content[0] {
            ContentBlock::ToolResult(tr) => {
                match &tr.content {
                    ToolResultContent::Text(t) => {
                        assert_eq!(t, "short", "short content should not be trimmed");
                    }
                    _ => panic!("expected text content"),
                }
            }
            _ => panic!("expected tool result block"),
        }
    }

    #[test]
    fn estimate_tokens_approximation() {
        let messages = vec![Message::user("Hello world! This is a test.")];
        let tokens = estimate_tokens(&messages);
        // Rough check: "Hello world! This is a test." is ~28 chars + JSON overhead.
        // With JSON serialization overhead, expect something reasonable.
        assert!(tokens > 5, "should estimate some tokens, got {}", tokens);
        assert!(tokens < 500, "should not overestimate, got {}", tokens);
    }

    #[test]
    fn estimate_tokens_empty() {
        let messages: Vec<Message> = vec![];
        assert_eq!(estimate_tokens(&messages), 0);
    }

    #[test]
    fn compaction_config_thresholds() {
        let config = CompactionConfig::default();
        // auto_threshold = 200_000 - 16_000 - 13_000 = 171_000
        assert_eq!(config.auto_threshold(), 171_000);
        // blocking_limit = (200_000 - 16_000) - 3_000 = 181_000
        assert_eq!(config.blocking_limit(), 181_000);
    }

    #[test]
    fn compaction_config_for_model() {
        let config = CompactionConfig::for_model(128_000, 8_192);
        assert_eq!(config.context_window, 128_000);
        assert_eq!(config.reserved_output, 8_192);
        assert_eq!(config.auto_threshold(), 128_000 - 8_192 - 13_000);
    }

    #[test]
    fn is_at_blocking_limit_checks_correctly() {
        let config = CompactionConfig::default();
        let limit = config.blocking_limit();
        assert!(!is_at_blocking_limit(limit - 1, &config));
        assert!(is_at_blocking_limit(limit, &config));
        assert!(is_at_blocking_limit(limit + 1, &config));
    }

    #[test]
    fn placeholder_summary_includes_count() {
        let text = placeholder_summary(42);
        assert!(text.contains("42"));
    }

    // ------------------------------------------------------------------
    // Additional CompactionConfig tests
    // ------------------------------------------------------------------

    #[test]
    fn compaction_config_default_keep_tail() {
        let config = CompactionConfig::default();
        assert_eq!(config.keep_tail, 8);
        assert!(config.custom_instructions.is_none());
    }

    #[test]
    fn compaction_config_default_model_name() {
        let config = CompactionConfig::default();
        assert!(!config.summarization_model.is_empty());
    }

    #[test]
    fn compaction_config_blocking_limit_less_than_context_window() {
        let config = CompactionConfig::default();
        assert!(config.blocking_limit() < config.context_window);
    }

    #[test]
    fn compaction_config_auto_threshold_less_than_blocking_limit() {
        let config = CompactionConfig::default();
        assert!(config.auto_threshold() < config.blocking_limit());
    }

    // ------------------------------------------------------------------
    // Additional microcompact tests
    // ------------------------------------------------------------------

    #[test]
    fn microcompact_non_tool_result_blocks_unchanged() {
        let messages = vec![
            Message::user("plain text"),
            Message::assistant("response"),
        ];
        let result = microcompact(&messages, 0);
        assert_eq!(result.len(), 2);
        // Text blocks should not be altered.
        match &result[0].content[0] {
            ContentBlock::Text(tb) => assert_eq!(tb.text, "plain text"),
            _ => panic!("expected text block"),
        }
    }

    #[test]
    fn microcompact_preserves_message_count() {
        let messages: Vec<Message> = (0..10)
            .map(|i| Message::user(format!("msg {i}")))
            .collect();
        let result = microcompact(&messages, 3);
        assert_eq!(result.len(), 10, "microcompact should not remove messages");
    }

    // ------------------------------------------------------------------
    // CompactionStrategy serialization
    // ------------------------------------------------------------------

    #[test]
    fn compaction_strategy_serializes() {
        let micro = serde_json::to_string(&CompactionStrategy::Micro).unwrap();
        let auto = serde_json::to_string(&CompactionStrategy::Auto).unwrap();
        let reactive = serde_json::to_string(&CompactionStrategy::Reactive).unwrap();
        assert_eq!(micro, "\"Micro\"");
        assert_eq!(auto, "\"Auto\"");
        assert_eq!(reactive, "\"Reactive\"");
    }

    #[test]
    fn compaction_strategy_round_trip() {
        for strategy in [CompactionStrategy::Micro, CompactionStrategy::Auto, CompactionStrategy::Reactive] {
            let json = serde_json::to_string(&strategy).unwrap();
            let back: CompactionStrategy = serde_json::from_str(&json).unwrap();
            assert_eq!(back, strategy);
        }
    }

    // ------------------------------------------------------------------
    // is_at_blocking_limit edge cases
    // ------------------------------------------------------------------

    #[test]
    fn is_at_blocking_limit_zero_tokens() {
        let config = CompactionConfig::default();
        assert!(!is_at_blocking_limit(0, &config));
    }

    #[test]
    fn estimate_tokens_grows_with_more_messages() {
        let small = vec![Message::user("hi")];
        let large: Vec<Message> = (0..20).map(|_| Message::user("hello world")).collect();
        assert!(estimate_tokens(&large) > estimate_tokens(&small));
    }
}
