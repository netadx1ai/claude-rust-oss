//! ToolDispatcher — orchestrates tool execution.
//!
//! Features:
//! - Dispatch tool uses by name to registered tools
//! - Concurrent execution for concurrency-safe tools (up to 10 in parallel)
//! - Sequential fallback for non-concurrent tools
//! - Abort signal propagation
//! - Result collection and ordering

use crate::{Tool, ToolContext, ToolResultBlock};
use std::sync::Arc;
use tokio::sync::Semaphore;
use tracing::{debug, warn};

/// Get the maximum number of concurrent tool executions.
/// Can be overridden via CLAUDE_CODE_MAX_TOOL_USE_CONCURRENCY env var.
fn get_max_concurrency() -> usize {
    std::env::var("CLAUDE_CODE_MAX_TOOL_USE_CONCURRENCY")
        .ok()
        .and_then(|val| val.parse().ok())
        .unwrap_or(10)
}

/// A tool use request to be dispatched.
#[derive(Debug, Clone)]
pub struct ToolUse {
    /// Unique identifier for this tool use.
    pub id: String,
    /// The name of the tool to invoke.
    pub name: String,
    /// The JSON input to pass to the tool.
    pub input: serde_json::Value,
}

/// A group of tool uses for execution — either concurrent or sequential.
enum ToolGroup<'a> {
    /// Tools that can run in parallel (consecutive concurrency-safe tools).
    Concurrent(Vec<(usize, &'a ToolUse)>),
    /// Tools that must run sequentially (each breaks the concurrent batch).
    Sequential(Vec<(usize, &'a ToolUse)>),
}

/// Orchestrates execution of tool uses against registered tools.
pub struct ToolDispatcher {
    tools: Vec<Box<dyn Tool>>,
}

impl ToolDispatcher {
    /// Create a new dispatcher from a list of tools.
    pub fn new(tools: Vec<Box<dyn Tool>>) -> Self {
        Self { tools }
    }

    /// Look up a tool by name (case-insensitive, checks aliases).
    fn find_tool(&self, name: &str) -> Option<&dyn Tool> {
        let name_lower = name.to_lowercase();
        self.tools.iter().find_map(|t| {
            if t.name().to_lowercase() == name_lower {
                return Some(t.as_ref());
            }
            if t.aliases()
                .iter()
                .any(|a| a.to_lowercase() == name_lower)
            {
                return Some(t.as_ref());
            }
            None
        })
    }

    /// Dispatch a batch of tool uses, running concurrency-safe tools in
    /// parallel and non-concurrent tools sequentially.
    ///
    /// Uses the JS qbY algorithm: groups consecutive concurrency-safe tools
    /// into batches, with each sequential tool breaking the batch.
    /// This preserves interleaving: [Read, Edit, Read] becomes
    /// [[Read], [Edit], [Read]] not [[Read, Read], [Edit]].
    ///
    /// Results are returned in the same order as the input `tool_uses`.
    pub async fn dispatch(
        &self,
        tool_uses: Vec<ToolUse>,
        ctx: &mut ToolContext,
    ) -> Vec<ToolResultBlock> {
        if tool_uses.is_empty() {
            return Vec::new();
        }

        // Group consecutive concurrent-safe tools into batches (JS qbY algorithm).
        // Each sequential tool breaks the current batch.
        let mut groups: Vec<ToolGroup> = Vec::new();
        let mut current_concurrent: Vec<(usize, &ToolUse)> = Vec::new();

        for (idx, tu) in tool_uses.iter().enumerate() {
            if ctx.is_aborted() {
                break;
            }

            let is_concurrent = match self.find_tool(&tu.name) {
                Some(tool) => tool.is_concurrency_safe(&tu.input),
                None => false,
            };

            if is_concurrent {
                current_concurrent.push((idx, tu));
            } else {
                // Flush current concurrent batch
                if !current_concurrent.is_empty() {
                    groups.push(ToolGroup::Concurrent(current_concurrent));
                    current_concurrent = Vec::new();
                }
                // Add sequential tool as its own group
                groups.push(ToolGroup::Sequential(vec![(idx, tu)]));
            }
        }

        // Flush any remaining concurrent tools
        if !current_concurrent.is_empty() {
            groups.push(ToolGroup::Concurrent(current_concurrent));
        }

        let total = tool_uses.len();
        let mut results: Vec<Option<ToolResultBlock>> = vec![None; total];

        // Process groups in order (preserves interleaving of concurrent/sequential)
        for group in groups {
            if ctx.is_aborted() {
                break;
            }

            match group {
                ToolGroup::Concurrent(items) => {
                    debug!("Dispatching {} concurrent tool uses", items.len());

                    let semaphore = Arc::new(Semaphore::new(get_max_concurrency()));

                    for (idx, tu) in &items {
                        let sem = semaphore.clone();
                        let tool_use_id = tu.id.clone();
                        let tool_name = tu.name.clone();
                        let tool_input = tu.input.clone();
                        let mut task_ctx = ctx.clone();
                        let idx = *idx;

                        let tool_ref = self.find_tool(&tool_name);
                        let validate_result = if let Some(tool) = tool_ref {
                            tool.validate_input(&tool_input, &task_ctx).await
                        } else {
                            Err(anyhow::anyhow!("Tool not found: {tool_name}"))
                        };

                        if let Err(e) = validate_result {
                            results[idx] = Some(ToolResultBlock {
                                tool_use_id: tool_use_id.clone(),
                                content: vec![crate::ContentBlock::Text {
                                    text: format!("Validation error: {e}"),
                                }],
                                is_error: true,
                            });
                            continue;
                        }

                        let _permit = sem.acquire().await;
                        if task_ctx.is_aborted() {
                            results[idx] = Some(ToolResultBlock {
                                tool_use_id: tool_use_id.clone(),
                                content: vec![crate::ContentBlock::Text {
                                    text: "Aborted".to_string(),
                                }],
                                is_error: true,
                            });
                            continue;
                        }

                        if let Some(tool) = self.find_tool(&tool_name) {
                            match tool.execute(tool_input, &mut task_ctx).await {
                                Ok(result) => {
                                    let block = tool.format_result(&result, &tool_use_id);
                                    results[idx] = Some(block);
                                }
                                Err(e) => {
                                    results[idx] = Some(ToolResultBlock {
                                        tool_use_id: tool_use_id.clone(),
                                        content: vec![crate::ContentBlock::Text {
                                            text: format!("Error: {e}"),
                                        }],
                                        is_error: true,
                                    });
                                }
                            }
                        }
                        drop(_permit);
                    }
                }
                ToolGroup::Sequential(items) => {
                    for (idx, tu) in &items {
                        if ctx.is_aborted() {
                            results[*idx] = Some(ToolResultBlock {
                                tool_use_id: tu.id.clone(),
                                content: vec![crate::ContentBlock::Text {
                                    text: "Aborted".to_string(),
                                }],
                                is_error: true,
                            });
                            continue;
                        }

                        let tool = self.find_tool(&tu.name);
                        match tool {
                            None => {
                                warn!("Tool not found: {}", tu.name);
                                results[*idx] = Some(ToolResultBlock {
                                    tool_use_id: tu.id.clone(),
                                    content: vec![crate::ContentBlock::Text {
                                        text: format!("Tool not found: {}", tu.name),
                                    }],
                                    is_error: true,
                                });
                            }
                            Some(tool) => {
                                // Validate.
                                if let Err(e) = tool.validate_input(&tu.input, ctx).await {
                                    results[*idx] = Some(ToolResultBlock {
                                        tool_use_id: tu.id.clone(),
                                        content: vec![crate::ContentBlock::Text {
                                            text: format!("Validation error: {e}"),
                                        }],
                                        is_error: true,
                                    });
                                    continue;
                                }

                                // Execute.
                                match tool.execute(tu.input.clone(), ctx).await {
                                    Ok(result) => {
                                        let block = tool.format_result(&result, &tu.id);
                                        results[*idx] = Some(block);
                                    }
                                    Err(e) => {
                                        results[*idx] = Some(ToolResultBlock {
                                            tool_use_id: tu.id.clone(),
                                            content: vec![crate::ContentBlock::Text {
                                                text: format!("Error: {e}"),
                                            }],
                                            is_error: true,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // Collect in original order, filling any gaps with error blocks.
        results
            .into_iter()
            .enumerate()
            .map(|(i, opt)| {
                opt.unwrap_or_else(|| ToolResultBlock {
                    tool_use_id: tool_uses[i].id.clone(),
                    content: vec![crate::ContentBlock::Text {
                        text: "Tool execution was skipped".to_string(),
                    }],
                    is_error: true,
                })
            })
            .collect()
    }

    /// Dispatch a single tool use.
    pub async fn dispatch_one(
        &self,
        tool_use: ToolUse,
        ctx: &mut ToolContext,
    ) -> ToolResultBlock {
        let mut results = self.dispatch(vec![tool_use], ctx).await;
        results.pop().unwrap()
    }

    /// Get a reference to the tools in this dispatcher.
    pub fn tools(&self) -> &[Box<dyn Tool>] {
        &self.tools
    }
}
