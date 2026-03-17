//! ToolSearchTool — deferred tool schema loading.
//!
//! Features:
//! - Deferred tool schema loading
//! - Query parsing: "select:Tool1,Tool2", keyword search, "+required keyword"
//! - Scoring algorithm (name parts +10, partial +5, description +2, hint +4)
//! - Returns tool_reference content blocks

use crate::{Tool, ToolContext, ToolPromptContext, ToolResult};
use anyhow::{bail, Result};
use async_trait::async_trait;

/// Maximum results to return by default.
const DEFAULT_MAX_RESULTS: usize = 5;

pub struct ToolSearchTool;

#[async_trait]
impl Tool for ToolSearchTool {
    fn name(&self) -> &str {
        "ToolSearch"
    }

    fn description(&self) -> &str {
        "Search for deferred tool schemas"
    }

    fn prompt(&self, _ctx: &ToolPromptContext) -> String {
        "Fetch full schema definitions for deferred tools.\n\
         Query forms:\n\
         - \"select:Read,Edit,Grep\" — exact tools by name\n\
         - \"notebook jupyter\" — keyword search\n\
         - \"+slack send\" — require 'slack' in name"
            .to_string()
    }

    fn input_schema(&self) -> serde_json::Value {
        serde_json::json!({
            "type": "object",
            "required": ["query"],
            "properties": {
                "query": {
                    "type": "string",
                    "description": "Query to find deferred tools"
                },
                "max_results": {
                    "type": "number",
                    "description": "Maximum number of results (default: 5)",
                    "default": 5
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

    async fn validate_input(&self, input: &serde_json::Value, _ctx: &ToolContext) -> Result<()> {
        let query = input
            .get("query")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if query.is_empty() {
            bail!("query is required");
        }
        Ok(())
    }

    async fn execute(
        &self,
        input: serde_json::Value,
        _ctx: &mut ToolContext,
    ) -> Result<ToolResult> {
        let query = input["query"].as_str().unwrap_or("").to_string();
        let max_results = input
            .get("max_results")
            .and_then(|v| v.as_u64())
            .unwrap_or(DEFAULT_MAX_RESULTS as u64) as usize;

        // Parse query into search mode.
        let search = parse_query(&query);

        // In a real implementation, this would look up tools from a deferred
        // tool registry. Here we return the parsed search as a structured request
        // that the host application intercepts.
        let request = serde_json::json!({
            "type": "tool_search_request",
            "search": {
                "mode": search.mode_name(),
                "terms": search.terms,
                "required_in_name": search.required_in_name,
                "select_names": search.select_names,
            },
            "max_results": max_results,
        });

        Ok(ToolResult::Text(
            serde_json::to_string_pretty(&request).unwrap_or_default(),
        ))
    }

}

/// Parsed search query.
#[derive(Debug)]
pub struct SearchQuery {
    /// Free-text search terms.
    terms: Vec<String>,
    /// Terms prefixed with +, must appear in the tool name.
    required_in_name: Vec<String>,
    /// Exact tool names from "select:A,B,C" syntax.
    select_names: Vec<String>,
    /// Whether this is a select-by-name query.
    is_select: bool,
}

impl SearchQuery {
    fn mode_name(&self) -> &str {
        if self.is_select {
            "select"
        } else if !self.required_in_name.is_empty() {
            "required_name"
        } else {
            "keyword"
        }
    }
}

/// Parse a query string into a SearchQuery.
fn parse_query(query: &str) -> SearchQuery {
    let trimmed = query.trim();

    // Check for "select:Name1,Name2" syntax.
    if let Some(rest) = trimmed.strip_prefix("select:") {
        let names: Vec<String> = rest
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        return SearchQuery {
            terms: vec![],
            required_in_name: vec![],
            select_names: names,
            is_select: true,
        };
    }

    // Parse terms: +term means required in name, plain term is keyword.
    let mut terms = Vec::new();
    let mut required = Vec::new();

    for word in trimmed.split_whitespace() {
        if let Some(stripped) = word.strip_prefix('+') {
            if !stripped.is_empty() {
                required.push(stripped.to_lowercase());
            }
        } else {
            terms.push(word.to_lowercase());
        }
    }

    SearchQuery {
        terms,
        required_in_name: required,
        select_names: vec![],
        is_select: false,
    }
}

/// Score a tool against a search query.
///
/// Scoring:
/// - Exact name part match: +10
/// - Partial name match: +5
/// - Description keyword match: +2
/// - Required-in-name match: +4 (tool is excluded if not present)
pub fn score_tool(
    tool_name: &str,
    tool_description: &str,
    query: &SearchQuery,
) -> Option<i32> {
    let name_lower = tool_name.to_lowercase();
    let desc_lower = tool_description.to_lowercase();

    // Check required_in_name constraints — must all be present.
    for req in &query.required_in_name {
        if !name_lower.contains(req.as_str()) {
            return None; // Excluded.
        }
    }

    let mut score: i32 = 0;

    // Score required_in_name matches.
    score += (query.required_in_name.len() as i32) * 4;

    // Score free-text terms.
    for term in &query.terms {
        // Split tool name on non-alphanumeric for part matching.
        let name_parts: Vec<&str> = name_lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| !s.is_empty())
            .collect();

        if name_parts.iter().any(|part| *part == term.as_str()) {
            score += 10; // Exact name part match.
        } else if name_lower.contains(term.as_str()) {
            score += 5; // Partial name match.
        } else if desc_lower.contains(term.as_str()) {
            score += 2; // Description match.
        }
    }

    if score > 0 || (query.terms.is_empty() && !query.required_in_name.is_empty()) {
        Some(score)
    } else {
        None
    }
}
