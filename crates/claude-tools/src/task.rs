//! Task tools — TodoWrite, TaskOutput, TaskStop.
//!
//! Features:
//! - TodoWriteTool: manage a todo list (content, status, activeForm)
//! - TaskOutputTool: read output from background tasks
//! - TaskStopTool: stop/kill background tasks

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;
use std::sync::atomic::Ordering;

// ---------------------------------------------------------------------------
// TodoWriteTool
// ---------------------------------------------------------------------------

pub struct TodoWriteTool;

#[async_trait]
impl Tool for TodoWriteTool {
    fn name(&self) -> &str {
        "TodoWrite"
    }

    fn aliases(&self) -> Vec<&str> {
        vec!["TodoRead"]
    }

    fn description(&self) -> &str {
        "Manage a structured todo list"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Manage a structured todo list for tracking work items.\n\
         Items have title, status (pending/in_progress/done/blocked), and priority."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["todos"],
            "properties": {
                "todos": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "id": { "type": "string" },
                            "title": { "type": "string" },
                            "status": {
                                "type": "string",
                                "enum": ["pending", "in_progress", "done", "blocked"]
                            },
                            "priority": {
                                "type": "string",
                                "enum": ["high", "medium", "low"]
                            },
                            "content": { "type": "string" }
                        }
                    },
                    "description": "The complete todo list"
                }
            }
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        false
    }

    fn should_defer(&self) -> bool { true }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        if input.get("todos").and_then(|v| v.as_array()).is_none() {
            bail!("todos array is required");
        }
        Ok(())
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let todos = input["todos"].as_array().cloned().unwrap_or_default();

        // When memory backend is active, delegate task storage to it.
        if let Some(backend) = &ctx.memory_backend {
            for todo in &todos {
                let title = todo.get("title").and_then(|v| v.as_str()).unwrap_or("(untitled)");
                let status = todo.get("status").and_then(|v| v.as_str()).unwrap_or("pending");
                let id = todo.get("id").and_then(|v| v.as_str());
                let priority = todo.get("priority").and_then(|v| v.as_str()).unwrap_or("medium");

                if let Some(existing_id) = id {
                    // Update existing task status.
                    backend.update_task(existing_id, status).await;
                } else {
                    // Create new task.
                    backend.create_task(title, priority).await;
                }
            }
        }

        // Always produce the formatted output (same for both modes).
        let mut output = String::new();
        output.push_str(&format!("Todo list updated ({} items):\n\n", todos.len()));

        for (i, todo) in todos.iter().enumerate() {
            let title = todo.get("title").and_then(|v| v.as_str()).unwrap_or("(untitled)");
            let status = todo.get("status").and_then(|v| v.as_str()).unwrap_or("pending");
            let priority = todo.get("priority").and_then(|v| v.as_str()).unwrap_or("medium");
            let status_icon = match status {
                "done" => "[x]",
                "in_progress" => "[-]",
                "blocked" => "[!]",
                _ => "[ ]",
            };
            output.push_str(&format!(
                "  {i}. {status_icon} [{priority}] {title}\n"
            ));
        }

        Ok(ToolResult::Text(output))
    }

}

// ---------------------------------------------------------------------------
// TaskOutputTool
// ---------------------------------------------------------------------------

pub struct TaskOutputTool;

#[async_trait]
impl Tool for TaskOutputTool {
    fn name(&self) -> &str {
        "TaskOutput"
    }

    fn description(&self) -> &str {
        "Read output from a background task"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Read the output of a background task by its ID.".to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["task_id"],
            "properties": {
                "task_id": {
                    "type": "string",
                    "description": "The ID of the background task"
                }
            }
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        true
    }

    fn should_defer(&self) -> bool { true }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let mut input = input.clone();
        normalize_task_output_input(&mut input);
        let task_id = input
            .get("task_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if task_id.is_empty() {
            bail!("task_id is required");
        }
        Ok(())
    }

    async fn execute(&self, mut input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        normalize_task_output_input(&mut input);
        let task_id = input["task_id"].as_str().unwrap_or("").to_string();

        let tasks = ctx.background_tasks.read().await;
        match tasks.get(&task_id) {
            Some(task) => {
                let is_completed = task.completed.load(Ordering::Acquire);
                let output = task.output.read().await;

                let status = if is_completed {
                    "completed"
                } else {
                    "running"
                };

                if output.is_empty() {
                    Ok(ToolResult::Text(format!(
                        "Task {task_id} ({status}): no output yet"
                    )))
                } else {
                    Ok(ToolResult::Text(format!(
                        "Task {task_id} ({status}):\n{output}"
                    )))
                }
            }
            None => Ok(ToolResult::Error(format!(
                "No background task with ID: {task_id}"
            ))),
        }
    }

}

// ---------------------------------------------------------------------------
// TaskStopTool
// ---------------------------------------------------------------------------

pub struct TaskStopTool;

#[async_trait]
impl Tool for TaskStopTool {
    fn name(&self) -> &str {
        "TaskStop"
    }

    fn description(&self) -> &str {
        "Stop a background task"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Stop a running background task by its ID.".to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["task_id"],
            "properties": {
                "task_id": {
                    "type": "string",
                    "description": "The ID of the background task to stop"
                }
            }
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        false
    }

    fn should_defer(&self) -> bool { true }

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let task_id = input
            .get("task_id")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if task_id.is_empty() {
            bail!("task_id is required");
        }
        Ok(())
    }

    async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        let task_id = input["task_id"].as_str().unwrap_or("").to_string();

        let mut tasks = ctx.background_tasks.write().await;
        match tasks.remove(&task_id) {
            Some(task) => {
                // Mark as completed so any running code can see it.
                task.completed.store(true, Ordering::Release);
                Ok(ToolResult::Text(format!(
                    "Task {task_id} stopped ({})",
                    task.description
                )))
            }
            None => Ok(ToolResult::Error(format!(
                "No background task with ID: {task_id}"
            ))),
        }
    }

}

// ---------------------------------------------------------------------------
// Input normalization helpers
// ---------------------------------------------------------------------------

/// Rename a camelCase or alternative key to the canonical snake_case key.
/// Only inserts if the target key is not already present.
fn normalize_alias(input: &mut serde_json::Value, from: &str, to: &str) {
    if let Some(val) = input.as_object_mut().and_then(|o| o.remove(from)) {
        input.as_object_mut().unwrap().entry(to).or_insert(val);
    }
}

/// Normalize all input parameter aliases for the TaskOutput tool.
///
/// - `agentId` → `task_id`
/// - `bash_id` → `task_id`
/// - `wait_up_to` → `timeout`
fn normalize_task_output_input(input: &mut serde_json::Value) {
    normalize_alias(input, "agentId", "task_id");
    normalize_alias(input, "bash_id", "task_id");
    normalize_alias(input, "wait_up_to", "timeout");
}
