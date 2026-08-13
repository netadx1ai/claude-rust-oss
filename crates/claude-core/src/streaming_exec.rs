//! Streaming tool execution (Pi6 equivalent).
//!
//! When the model streams back multiple tool_use blocks, we can start executing
//! concurrency-safe tools as soon as their `content_block_stop` event arrives,
//! rather than waiting for the entire `message_stop`. This significantly reduces
//! latency on multi-tool turns.
//!
//! # How it works
//!
//! 1. During SSE streaming, each `ContentBlockStop` for a tool_use block is fed
//!    to [`StreamingToolExecutor::on_tool_complete`].
//! 2. If the tool is concurrency-safe, it is immediately spawned as a background
//!    `tokio::task`.
//! 3. Non-concurrent tools are deferred to a `pending` queue.
//! 4. After `message_stop`, [`StreamingToolExecutor::finish`] collects results
//!    from in-progress tasks and executes pending (sequential) tools.
//! 5. On model fallback, [`StreamingToolExecutor::discard`] aborts all
//!    in-progress tasks and drops pending work.

use std::collections::HashMap;
use std::sync::Arc;

use claude_api::types::{ContentBlock, ToolResultBlock, ToolResultContent, ToolUseBlock};
use claude_tools::ToolRegistry;
use tokio::task::JoinHandle;
use tracing::{debug, error, warn};

use crate::agent_loop::AgentLoop;

/// Manages tool execution that starts during SSE streaming.
///
/// Tools that are concurrency-safe begin executing immediately when their
/// `content_block_stop` event arrives. Sequential tools are queued and
/// executed after the stream completes.
pub struct StreamingToolExecutor {
    /// Handles for tools that were spawned during streaming.
    /// Maps (original_index -> join_handle).
    in_progress: Vec<(usize, JoinHandle<ContentBlock>)>,

    /// Tools that are not concurrency-safe, queued for post-stream execution.
    /// Stored as (original_index, tool_use_block).
    pending: Vec<(usize, ToolUseBlock)>,

    /// Tool registry for looking up tool metadata.
    tool_registry: Arc<ToolRegistry>,

    /// Total number of tool_use blocks seen (for ordering results).
    tool_count: usize,
}

impl StreamingToolExecutor {
    /// Create a new streaming executor.
    pub fn new(tool_registry: Arc<ToolRegistry>) -> Self {
        Self {
            in_progress: Vec::new(),
            pending: Vec::new(),
            tool_registry,
            tool_count: 0,
        }
    }

    /// Called when a `ContentBlockStop` event arrives for a tool_use block
    /// during streaming.
    ///
    /// If the tool is concurrency-safe, it is spawned immediately and this
    /// method returns `true`. Otherwise, the tool is queued for later
    /// execution and this method returns `false`.
    pub fn on_tool_complete(
        &mut self,
        tool_use: ToolUseBlock,
        agent_loop: &AgentLoop,
    ) -> bool {
        let index = self.tool_count;
        self.tool_count += 1;

        let tool = match self.tool_registry.get(&tool_use.name) {
            Some(t) => t,
            None => {
                // Unknown tool — queue it so execute_single_tool handles the error.
                self.pending.push((index, tool_use));
                return false;
            }
        };

        if !tool.is_concurrency_safe(&tool_use.input) {
            debug!(
                "Tool {} is not concurrency-safe, deferring to post-stream",
                tool_use.name
            );
            self.pending.push((index, tool_use));
            return false;
        }

        debug!(
            "Tool {} is concurrency-safe, spawning immediately during stream",
            tool_use.name
        );

        // Build a self-contained context for the spawned task.
        let ctx = agent_loop.build_tool_context();
        let tool_registry = self.tool_registry.clone();
        let hook_runner = agent_loop.hook_runner_arc();
        let abort = agent_loop.abort_signal();

        let tu_id = tool_use.id.clone();
        let tu_name = tool_use.name.clone();
        let tu_input = tool_use.input.clone();

        let handle = tokio::spawn(async move {
            // Check abort before starting.
            if abort.load(std::sync::atomic::Ordering::Relaxed) {
                return make_error_result(&tu_id, "Aborted");
            }

            let tool = match tool_registry.get(&tu_name) {
                Some(t) => t,
                None => {
                    return make_error_result(&tu_id, &format!("Tool not found: {}", tu_name));
                }
            };

            // Run pre-tool hooks.
            {
                let mut pre_env = HashMap::new();
                pre_env.insert("TOOL_NAME".to_string(), tu_name.clone());
                pre_env.insert("TOOL_INPUT".to_string(), tu_input.to_string());

                let pre_results = hook_runner.run_tool_hooks(
                    &claude_skills::hooks::HookType::PreToolUse,
                    &tu_name,
                    &pre_env,
                );

                for result in &pre_results {
                    if let Some(ref blocking_msg) = result.blocking_error {
                        warn!(
                            "PreToolUse hook blocked tool {}: {}",
                            tu_name, blocking_msg
                        );
                        return make_error_result(
                            &tu_id,
                            &format!("Blocked by pre-tool-use hook: {blocking_msg}"),
                        );
                    }
                }
            }

            // Validate input.
            let mut task_ctx = ctx;
            if let Err(e) = tool.validate_input(&tu_input, &task_ctx).await {
                return make_error_result(&tu_id, &format!("Validation error: {e}"));
            }

            // Execute.
            match tool.execute(tu_input.clone(), &mut task_ctx).await {
                Ok(result) => {
                    let tools_block = tool.format_result(&result, &tu_id);
                    convert_tool_result_block(tools_block)
                }
                Err(e) => {
                    error!("Tool {} execution error: {}", tu_name, e);
                    make_error_result(&tu_id, &format!("Error: {e}"))
                }
            }
        });

        self.in_progress.push((index, handle));
        true
    }

    /// Returns the number of tools that have been submitted (both in-progress
    /// and pending).
    pub fn tool_count(&self) -> usize {
        self.tool_count
    }

    /// Returns the number of tools that were started during streaming.
    pub fn in_progress_count(&self) -> usize {
        self.in_progress.len()
    }

    /// Called after `message_stop`. Collects results from in-progress tools,
    /// executes pending (sequential) tools, and returns all results in the
    /// original tool order.
    pub async fn finish(self, agent_loop: &AgentLoop) -> Vec<ContentBlock> {
        let total = self.tool_count;
        let mut results: Vec<Option<ContentBlock>> = vec![None; total];

        // Collect results from in-progress (streaming-started) tools.
        for (index, handle) in self.in_progress {
            match handle.await {
                Ok(block) => {
                    results[index] = Some(block);
                }
                Err(e) => {
                    warn!("Streaming tool task panicked: {}", e);
                    // We don't have the tool_use_id here easily, so produce a
                    // generic error that will be filled in below.
                    results[index] = Some(ContentBlock::ToolResult(ToolResultBlock {
                        tool_use_id: format!("unknown-{}", index),
                        content: ToolResultContent::Text(format!("Task panicked: {e}")),
                        is_error: true,
                        cache_control: None,
                        result_was_truncated: false,
                    }));
                }
            }
        }

        // Execute pending (sequential) tools.
        let mut ctx = agent_loop.build_tool_context();
        for (index, tu) in self.pending {
            let block = agent_loop.execute_single_tool(&tu, &mut ctx).await;
            results[index] = Some(block);
        }

        // Assemble results in original order — any missing slots get an error.
        results
            .into_iter()
            .enumerate()
            .map(|(i, opt)| {
                opt.unwrap_or_else(|| {
                    ContentBlock::ToolResult(ToolResultBlock {
                        tool_use_id: format!("unknown-{}", i),
                        content: ToolResultContent::Text(
                            "Tool execution was skipped".to_string(),
                        ),
                        is_error: true,
                        cache_control: None,
                        result_was_truncated: false,
                    })
                })
            })
            .collect()
    }

    /// Called when the model triggers a fallback (e.g., stream error leading
    /// to non-streaming retry). Aborts all in-progress tasks and drops
    /// pending work.
    pub fn discard(&mut self) {
        debug!(
            "Discarding streaming executor: {} in-progress, {} pending",
            self.in_progress.len(),
            self.pending.len()
        );
        for (_, handle) in self.in_progress.drain(..) {
            handle.abort();
        }
        self.pending.clear();
        self.tool_count = 0;
    }
}

/// Create an error tool result content block.
fn make_error_result(tool_use_id: &str, message: &str) -> ContentBlock {
    ContentBlock::ToolResult(ToolResultBlock {
        tool_use_id: tool_use_id.to_string(),
        content: ToolResultContent::Text(message.to_string()),
        is_error: true,
        cache_control: None,
        result_was_truncated: false,
    })
}

/// Convert a `claude_tools::ToolResultBlock` into an API `ContentBlock::ToolResult`.
fn convert_tool_result_block(block: claude_tools::ToolResultBlock) -> ContentBlock {
    let content = if block.content.len() == 1 {
        match &block.content[0] {
            claude_tools::ContentBlock::Text { text } => ToolResultContent::Text(text.clone()),
            _ => convert_blocks_to_api(&block.content),
        }
    } else if block.content.is_empty() {
        ToolResultContent::Text(String::new())
    } else {
        convert_blocks_to_api(&block.content)
    };

    ContentBlock::ToolResult(ToolResultBlock {
        tool_use_id: block.tool_use_id,
        content,
        is_error: block.is_error,
        cache_control: None,
        result_was_truncated: false,
    })
}

/// Convert a slice of `claude_tools::ContentBlock` into `ToolResultContent::Blocks`.
fn convert_blocks_to_api(blocks: &[claude_tools::ContentBlock]) -> ToolResultContent {
    let api_blocks: Vec<ContentBlock> = blocks
        .iter()
        .filter_map(|b| match b {
            claude_tools::ContentBlock::Text { text } => {
                Some(ContentBlock::Text(claude_api::types::TextBlock {
                    text: text.clone(),
                    cache_control: None,
                    citations: Vec::new(),
                }))
            }
            claude_tools::ContentBlock::Image { source } => {
                Some(ContentBlock::Text(claude_api::types::TextBlock {
                    text: format!("[Image: {}]", source.media_type),
                    cache_control: None,
                    citations: Vec::new(),
                }))
            }
            claude_tools::ContentBlock::ToolReference { tool_name, .. } => {
                Some(ContentBlock::Text(claude_api::types::TextBlock {
                    text: format!("[Tool reference: {}]", tool_name),
                    cache_control: None,
                    citations: Vec::new(),
                }))
            }
        })
        .collect();
    ToolResultContent::Blocks(api_blocks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new_executor_is_empty() {
        let registry = Arc::new(ToolRegistry::new());
        let exec = StreamingToolExecutor::new(registry);
        assert_eq!(exec.tool_count(), 0);
        assert_eq!(exec.in_progress_count(), 0);
    }

    #[test]
    fn test_discard_is_safe_when_empty() {
        let registry = Arc::new(ToolRegistry::new());
        let mut exec = StreamingToolExecutor::new(registry);
        exec.discard(); // Should not panic.
        assert_eq!(exec.tool_count(), 0);
    }
}
