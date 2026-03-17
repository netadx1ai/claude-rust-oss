//! Deferred tools block construction.
//!
//! Deferred tools are tools that are listed by name in the system prompt
//! but whose full schemas are not loaded until the model requests them.
//! This reduces initial prompt size.

use serde::{Deserialize, Serialize};

/// A deferred tool definition (name only, schema loaded on demand).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeferredTool {
    /// The tool's name.
    pub name: String,
    /// Optional search hint for the tool.
    pub search_hint: Option<String>,
}

/// Build the `<available-deferred-tools>` block for the system prompt.
///
/// Returns `None` if there are no deferred tools.
pub fn build_deferred_tools_block(tools: &[DeferredTool]) -> Option<String> {
    if tools.is_empty() {
        return None;
    }

    let mut lines = Vec::with_capacity(tools.len() + 2);
    lines.push("<available-deferred-tools>".to_string());

    for tool in tools {
        lines.push(tool.name.clone());
    }

    lines.push("</available-deferred-tools>".to_string());

    Some(lines.join("\n"))
}

/// Format a search hint for a deferred tool.
///
/// Search hints help the model find the right tool when using
/// the ToolSearch facility.
pub fn format_search_hint(tool_name: &str, description: &str) -> String {
    if description.is_empty() {
        tool_name.to_string()
    } else {
        format!("{} - {}", tool_name, description)
    }
}

/// Partition tools into immediate and deferred based on a threshold.
///
/// Tools are deferred if the total count exceeds the threshold.
/// Built-in core tools are never deferred.
pub fn partition_tools(
    all_tool_names: &[String],
    core_tools: &[&str],
    defer_threshold: usize,
) -> (Vec<String>, Vec<DeferredTool>) {
    if all_tool_names.len() <= defer_threshold {
        // Everything is immediate
        return (all_tool_names.to_vec(), vec![]);
    }

    let mut immediate = Vec::new();
    let mut deferred = Vec::new();

    for name in all_tool_names {
        if core_tools.contains(&name.as_str()) {
            immediate.push(name.clone());
        } else {
            deferred.push(DeferredTool {
                name: name.clone(),
                search_hint: None,
            });
        }
    }

    (immediate, deferred)
}
