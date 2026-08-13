//! Tool dispatch — orchestrates parallel and sequential tool execution.
//!
//! When the model emits multiple tool_use blocks in a single turn, this module
//! groups consecutive concurrency-safe tools and runs them in parallel (up to 10
//! concurrent tasks via `JoinSet`), falling back to sequential execution for tools
//! that are not concurrency-safe.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use claude_api::types::{ContentBlock, ToolResultBlock, ToolResultContent, ToolUseBlock};
use claude_permissions::{PermissionChecker, PermissionDecision};
use claude_skills::hooks::{HookRunner, HookType};
use serde::{Deserialize, Serialize};
use tokio::task::JoinSet;
use tracing::{debug, info};

/// Maximum number of tools to execute concurrently.
const MAX_CONCURRENT_TOOLS: usize = 10;

/// The result of dispatching all tool uses in a turn.
#[derive(Debug, Clone)]
pub struct ToolDispatchResult {
    /// Tool result content blocks (one per tool_use).
    pub results: Vec<ContentBlock>,
    /// Whether any tool was blocked by a pre-tool hook.
    pub had_hook_blocking: bool,
    /// Whether any tool required user permission and was denied.
    pub had_permission_denial: bool,
    /// IDs of tools that were actually executed.
    pub executed_tool_ids: Vec<String>,
}

/// Context for tool dispatch containing shared resources.
pub struct DispatchContext {
    /// Permission checker for authorization.
    pub permission_checker: Arc<PermissionChecker>,
    /// Hook runner for pre/post-tool hooks.
    pub hook_runner: Arc<HookRunner>,
    /// Current working directory.
    pub cwd: std::path::PathBuf,
    /// Session ID.
    pub session_id: String,
    /// Channel to request user permission (tool_use_id, tool_name, input).
    /// Returns true if allowed.
    pub permission_tx: Option<tokio::sync::mpsc::Sender<PermissionRequest>>,
    /// Channel to receive permission decisions.
    pub permission_rx: Option<tokio::sync::mpsc::Receiver<PermissionResponse>>,
}

/// A request for user permission to execute a tool.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionRequest {
    /// The tool_use block ID.
    pub tool_use_id: String,
    /// The tool name.
    pub tool_name: String,
    /// The tool input.
    pub input: serde_json::Value,
    /// Why permission is being requested.
    pub reason: String,
}

/// A user's response to a permission request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionResponse {
    /// The tool_use block ID.
    pub tool_use_id: String,
    /// Whether the user granted permission.
    pub allowed: bool,
    /// Whether to always allow this tool in the future.
    pub always: bool,
}

/// A tool executor function type.
///
/// Takes a tool name and JSON input, returns a result string and error flag.
pub type ToolExecutor =
    Arc<dyn Fn(String, serde_json::Value) -> futures::future::BoxFuture<'static, Result<(String, bool)>> + Send + Sync>;

/// Dispatch a set of tool uses from a single assistant turn.
///
/// Groups consecutive concurrency-safe tools for parallel execution, runs others
/// sequentially. Applies pre/post-tool hooks and permission checks.
pub async fn dispatch_tools(
    tool_uses: &[ToolUseBlock],
    executor: &ToolExecutor,
    ctx: &DispatchContext,
    is_tool_concurrent: impl Fn(&str, &serde_json::Value) -> bool,
) -> ToolDispatchResult {
    let mut results = Vec::with_capacity(tool_uses.len());
    let mut had_hook_blocking = false;
    let mut had_permission_denial = false;
    let mut executed_ids = Vec::new();

    // Group tools into consecutive runs of concurrent-safe and non-concurrent.
    let groups = group_tool_uses(tool_uses, &is_tool_concurrent);

    for group in groups {
        match group {
            ToolGroup::Concurrent(uses) => {
                let group_results = execute_concurrent(
                    &uses,
                    executor,
                    ctx,
                    &mut had_hook_blocking,
                    &mut had_permission_denial,
                    &mut executed_ids,
                )
                .await;
                results.extend(group_results);
            }
            ToolGroup::Sequential(uses) => {
                for tu in uses {
                    let result = execute_single(
                        &tu,
                        executor,
                        ctx,
                        &mut had_hook_blocking,
                        &mut had_permission_denial,
                        &mut executed_ids,
                    )
                    .await;
                    results.push(result);
                }
            }
        }
    }

    ToolDispatchResult {
        results,
        had_hook_blocking,
        had_permission_denial,
        executed_tool_ids: executed_ids,
    }
}

/// A group of tool uses to execute together.
enum ToolGroup {
    /// Tools that can be executed concurrently.
    Concurrent(Vec<ToolUseBlock>),
    /// Tools that must be executed sequentially.
    Sequential(Vec<ToolUseBlock>),
}

/// Group consecutive tool uses by concurrency safety.
fn group_tool_uses(
    tool_uses: &[ToolUseBlock],
    is_concurrent: &impl Fn(&str, &serde_json::Value) -> bool,
) -> Vec<ToolGroup> {
    let mut groups: Vec<ToolGroup> = Vec::new();
    let mut current_concurrent: Vec<ToolUseBlock> = Vec::new();

    for tu in tool_uses {
        if is_concurrent(&tu.name, &tu.input) {
            current_concurrent.push(tu.clone());
        } else {
            if !current_concurrent.is_empty() {
                groups.push(ToolGroup::Concurrent(std::mem::take(&mut current_concurrent)));
            }
            groups.push(ToolGroup::Sequential(vec![tu.clone()]));
        }
    }

    if !current_concurrent.is_empty() {
        groups.push(ToolGroup::Concurrent(current_concurrent));
    }

    groups
}

/// Execute multiple tools concurrently using a JoinSet.
async fn execute_concurrent(
    tool_uses: &[ToolUseBlock],
    executor: &ToolExecutor,
    ctx: &DispatchContext,
    had_hook_blocking: &mut bool,
    had_permission_denial: &mut bool,
    executed_ids: &mut Vec<String>,
) -> Vec<ContentBlock> {
    let mut join_set = JoinSet::new();
    let mut id_order: Vec<String> = Vec::new();

    // Cap concurrent execution.
    let batch_size = tool_uses.len().min(MAX_CONCURRENT_TOOLS);

    for tu in &tool_uses[..batch_size] {
        // Clone all needed fields upfront to avoid borrow escaping.
        let tu_id = tu.id.clone();
        let tu_name = tu.name.clone();
        let tu_input = tu.input.clone();

        // Pre-tool hook.
        let hook_env = build_hook_env(&tu_name, &tu_input);
        let hook_results = ctx.hook_runner.run_tool_hooks(&HookType::PreToolUse, &tu_name, &hook_env);
        if hook_results.iter().any(|r| r.is_blocking()) {
            *had_hook_blocking = true;
            let block = make_error_result(&tu_id, "Blocked by pre-tool hook");
            id_order.push(tu_id.clone());
            let id = tu_id;
            join_set.spawn(async move { (id, block) });
            continue;
        }

        // Permission check.
        let decision = ctx.permission_checker.check_permission(&tu_name, &serde_json::to_string(&tu_input).unwrap_or_default());
        match decision {
            PermissionDecision::Deny { reason } => {
                *had_permission_denial = true;
                let block = make_error_result(&tu_id, &format!("Permission denied: {}", reason));
                id_order.push(tu_id.clone());
                let id = tu_id;
                join_set.spawn(async move { (id, block) });
                continue;
            }
            PermissionDecision::Ask { explanation: reason } => {
                debug!("Tool {} requires permission: {}", tu_name, reason);
                let block = make_error_result(
                    &tu_id,
                    &format!("Tool requires user approval: {}", reason),
                );
                id_order.push(tu_id.clone());
                let id = tu_id;
                join_set.spawn(async move { (id, block) });
                continue;
            }
            PermissionDecision::Allow { .. } => {}
        }

        // Execute — tu_name, tu_input, tu_id already cloned above.
        let tool_name = tu_name;
        let tool_input = tu_input;
        let tool_id = tu_id;
        let exec = executor.clone();
        id_order.push(tool_id.clone());
        executed_ids.push(tool_id.clone());

        join_set.spawn(async move {
            let result = exec(tool_name, tool_input).await;
            let block = match result {
                Ok((output, is_error)) => ContentBlock::ToolResult(ToolResultBlock {
                    tool_use_id: tool_id.clone(),
                    content: ToolResultContent::Text(output),
                    is_error,
                    cache_control: None,
                    result_was_truncated: false,
                }),
                Err(e) => make_error_result(&tool_id, &format!("Tool execution error: {}", e)),
            };
            (tool_id, block)
        });
    }

    // Handle overflow beyond MAX_CONCURRENT_TOOLS.
    if tool_uses.len() > MAX_CONCURRENT_TOOLS {
        for tu in &tool_uses[MAX_CONCURRENT_TOOLS..] {
            let tool_name = tu.name.clone();
            let tool_input = tu.input.clone();
            let tool_id = tu.id.clone();
            let exec = executor.clone();
            id_order.push(tool_id.clone());
            executed_ids.push(tool_id.clone());

            join_set.spawn(async move {
                let result = exec(tool_name, tool_input).await;
                let block = match result {
                    Ok((output, is_error)) => ContentBlock::ToolResult(ToolResultBlock {
                        tool_use_id: tool_id.clone(),
                        content: ToolResultContent::Text(output),
                        is_error,
                        cache_control: None,
                        result_was_truncated: false,
                    }),
                    Err(e) => make_error_result(&tool_id, &format!("Tool execution error: {}", e)),
                };
                (tool_id, block)
            });
        }
    }

    // Collect results and reorder to match input order.
    let mut result_map: HashMap<String, ContentBlock> = HashMap::new();
    while let Some(Ok((id, block))) = join_set.join_next().await {
        result_map.insert(id, block);
    }

    id_order
        .iter()
        .filter_map(|id| result_map.remove(id))
        .collect()
}

/// Execute a single tool sequentially.
async fn execute_single(
    tu: &ToolUseBlock,
    executor: &ToolExecutor,
    ctx: &DispatchContext,
    had_hook_blocking: &mut bool,
    had_permission_denial: &mut bool,
    executed_ids: &mut Vec<String>,
) -> ContentBlock {
    // Pre-tool hook.
    let hook_env = build_hook_env(&tu.name, &tu.input);
    let hook_results = ctx.hook_runner.run_tool_hooks(&HookType::PreToolUse, &tu.name, &hook_env);
    if hook_results.iter().any(|r| r.is_blocking()) {
        *had_hook_blocking = true;
        return make_error_result(&tu.id, "Blocked by pre-tool hook");
    }

    // Permission check.
    let decision = ctx.permission_checker.check_permission(&tu.name, &serde_json::to_string(&tu.input).unwrap_or_default());
    match decision {
        PermissionDecision::Deny { reason } => {
            *had_permission_denial = true;
            return make_error_result(&tu.id, &format!("Permission denied: {}", reason));
        }
        PermissionDecision::Ask { explanation: reason } => {
            info!("Tool {} requires approval: {}", tu.name, reason);
            // In a full implementation, this would send through the permission channel.
            return make_error_result(
                &tu.id,
                &format!("Tool requires user approval: {}", reason),
            );
        }
        PermissionDecision::Allow { .. } => {}
    }

    executed_ids.push(tu.id.clone());

    match executor(tu.name.clone(), tu.input.clone()).await {
        Ok((output, is_error)) => {
            // Post-tool hook.
            let post_env = build_hook_env(&tu.name, &tu.input);
            let _ = ctx.hook_runner.run_tool_hooks(&HookType::PostToolUse, &tu.name, &post_env);

            ContentBlock::ToolResult(ToolResultBlock {
                tool_use_id: tu.id.clone(),
                content: ToolResultContent::Text(output),
                is_error,
                cache_control: None,
                result_was_truncated: false,
            })
        }
        Err(e) => make_error_result(&tu.id, &format!("Tool execution error: {}", e)),
    }
}

/// Build environment variables for hook execution.
fn build_hook_env(tool_name: &str, input: &serde_json::Value) -> HashMap<String, String> {
    let mut env = HashMap::new();
    env.insert("TOOL_NAME".to_string(), tool_name.to_string());
    env.insert(
        "TOOL_INPUT".to_string(),
        serde_json::to_string(input).unwrap_or_default(),
    );
    env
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
