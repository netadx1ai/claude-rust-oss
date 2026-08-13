//! Memory tools for Memorix backend integration.
//!
//! These tools are registered only when a Memorix backend is active (not in
//! file-based auto-memory mode). When Memorix runs as an MCP server, these
//! tools are not registered because the MCP tools handle it.

use anyhow::{bail, Result};
use async_trait::async_trait;
use serde_json::json;

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};

fn require_backend(ctx: &ToolContext) -> anyhow::Result<&std::sync::Arc<claude_memory::MemoryBackendWrapper>> {
    ctx.memory_backend.as_ref().ok_or_else(|| anyhow::anyhow!("Memory backend not available"))
}

// ---------------------------------------------------------------------------
// MemoryStore
// ---------------------------------------------------------------------------

pub struct MemoryStoreTool;

#[async_trait]
impl Tool for MemoryStoreTool {
    fn name(&self) -> &str {
        "MemoryStore"
    }

    fn description(&self) -> &str {
        "Store a memory for cross-session persistence"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Store a memory entry for cross-session persistence.\n\
         Fields: title (short label), text (content), memory_type (user|feedback|project|reference|rule|plan|lesson), \
         topic_key (grouping key, e.g. \"auth-system\"), tags (list of strings).\n\
         Returns the stored memory ID."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "required": ["title", "text"],
            "properties": {
                "title": {
                    "description": "Short title for the memory",
                    "type": "string"
                },
                "text": {
                    "description": "Memory content",
                    "type": "string"
                },
                "memory_type": {
                    "description": "Type of memory: user, feedback, project, reference, rule, plan, lesson",
                    "type": "string"
                },
                "topic_key": {
                    "description": "Grouping key for related memories (e.g. 'auth-system', 'deployment')",
                    "type": "string"
                },
                "tags": {
                    "description": "Freeform tags for categorization",
                    "type": "array",
                    "items": { "type": "string" }
                }
            }
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        false
    }

    fn should_defer(&self) -> bool { true }

    fn is_concurrency_safe(&self, _input: &serde_json::Value) -> bool {
        true
    }

    async fn validate_input(&self, input: &serde_json::Value, ctx: &ToolContext) -> Result<()> {
        if input.get("title").and_then(|v| v.as_str()).is_none() {
            bail!("title is required");
        }
        if input.get("text").and_then(|v| v.as_str()).is_none() {
            bail!("text is required");
        }
        require_backend(ctx)?;
        Ok(())
    }

    async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        let backend = require_backend(ctx)?;
        let title = input["title"].as_str().unwrap_or_default();
        let text = input["text"].as_str().unwrap_or_default();
        let memory_type = input
            .get("memory_type")
            .and_then(|v| v.as_str())
            .unwrap_or("project");
        let topic_key = input.get("topic_key").and_then(|v| v.as_str());
        let tags: Vec<String> = input
            .get("tags")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();

        let entry = claude_memory::MemoryEntry {
            title: Some(title.to_string()),
            text: text.to_string(),
            memory_type: memory_type.to_string(),
            topic_key: topic_key.map(|s| s.to_string()),
            tags,
            ..Default::default()
        };

        match backend.store_with_error(entry).await {
            Ok(id) => Ok(ToolResult::Text(format!("Memory stored (id: {id})"))),
            Err(e) => Ok(ToolResult::Text(format!("Memory store failed: {e}"))),
        }
    }
}

// ---------------------------------------------------------------------------
// MemorySearch
// ---------------------------------------------------------------------------

pub struct MemorySearchTool;

#[async_trait]
impl Tool for MemorySearchTool {
    fn name(&self) -> &str {
        "MemorySearch"
    }

    fn description(&self) -> &str {
        "Search stored memories by semantic query"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Search stored memories using semantic similarity.\n\
         Parameters: query (search text), limit (max results, default 5), \
         type_filter (optional: user|feedback|project|reference|rule|plan|lesson).\n\
         Returns matching memories ranked by relevance."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "required": ["query"],
            "properties": {
                "query": {
                    "description": "Semantic search query",
                    "type": "string"
                },
                "limit": {
                    "description": "Maximum number of results (default: 5)",
                    "type": "number"
                },
                "type_filter": {
                    "description": "Filter by memory type",
                    "type": "string"
                }
            }
        })
    }

    fn is_read_only(&self, _input: &serde_json::Value) -> bool {
        true
    }

    fn is_concurrency_safe(&self, _input: &serde_json::Value) -> bool {
        true
    }

    async fn validate_input(&self, input: &serde_json::Value, ctx: &ToolContext) -> Result<()> {
        if input.get("query").and_then(|v| v.as_str()).is_none() {
            bail!("query is required");
        }
        require_backend(ctx)?;
        Ok(())
    }

    async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        let backend = require_backend(ctx)?;
        let query = input["query"].as_str().unwrap_or_default();
        let limit = input
            .get("limit")
            .and_then(|v| v.as_u64())
            .unwrap_or(5) as usize;
        let type_filter = input.get("type_filter").and_then(|v| v.as_str());

        let results = backend.search(query, limit, type_filter).await;

        if results.is_empty() {
            return Ok(ToolResult::Text("No matching memories found.".to_string()));
        }

        let mut output = format!("Found {} memories:\n\n", results.len());
        for (i, m) in results.iter().enumerate() {
            output.push_str(&format!(
                "{}. [{}] {} (score: {:.2})\n   {}\n\n",
                i + 1,
                m.memory_type,
                m.title,
                m.score,
                m.preview
            ));
        }

        Ok(ToolResult::Text(output))
    }
}

// ---------------------------------------------------------------------------
// MemoryGc
// ---------------------------------------------------------------------------

pub struct MemoryGcTool;

#[async_trait]
impl Tool for MemoryGcTool {
    fn name(&self) -> &str {
        "MemoryGc"
    }

    fn description(&self) -> &str {
        "Garbage-collect stale memories"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Garbage-collect stale memories: prune old entries and consolidate duplicates.\n\
         Parameters: max_age_days (default: 90), dry_run (default: true).\n\
         Use dry_run=true first to preview what would be deleted."
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "max_age_days": {
                    "description": "Maximum age in days before pruning (default: 90)",
                    "type": "number"
                },
                "dry_run": {
                    "description": "Preview mode — show what would be deleted without deleting (default: true)",
                    "type": "boolean"
                }
            }
        })
    }

    fn is_read_only(&self, input: &serde_json::Value) -> bool {
        input
            .get("dry_run")
            .and_then(|v| v.as_bool())
            .unwrap_or(true)
    }

    fn should_defer(&self) -> bool { true }

    fn is_concurrency_safe(&self, _input: &serde_json::Value) -> bool {
        false
    }

    async fn validate_input(&self, _input: &serde_json::Value, ctx: &ToolContext) -> Result<()> {
        require_backend(ctx)?;
        Ok(())
    }

    async fn execute(&self, input: serde_json::Value, ctx: &mut ToolContext) -> Result<ToolResult> {
        let backend = require_backend(ctx)?;
        let max_age_days = input
            .get("max_age_days")
            .and_then(|v| v.as_u64())
            .unwrap_or(90);
        let dry_run = input
            .get("dry_run")
            .and_then(|v| v.as_bool())
            .unwrap_or(true);

        match backend.backend() {
            Some(inner) => match inner.gc(max_age_days, dry_run).await {
                Ok(result) => {
                    let mode = if result.dry_run { "DRY RUN" } else { "EXECUTED" };
                    Ok(ToolResult::Text(format!(
                        "Memory GC ({mode}): deleted={}, consolidated={}",
                        result.deleted_count, result.consolidated_count
                    )))
                }
                Err(e) => Ok(ToolResult::Text(format!("Memory GC error: {e}"))),
            },
            None => Ok(ToolResult::Text(
                "Memory backend degraded — GC not available".to_string(),
            )),
        }
    }
}
