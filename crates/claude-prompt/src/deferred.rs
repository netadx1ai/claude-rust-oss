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

#[cfg(test)]
mod tests {
    use super::*;

    // --- build_deferred_tools_block ---

    #[test]
    fn build_deferred_tools_block_returns_none_for_empty_list() {
        let result = build_deferred_tools_block(&[]);
        assert!(result.is_none(), "empty list should return None");
    }

    #[test]
    fn build_deferred_tools_block_wraps_in_xml_tags() {
        let tools = vec![DeferredTool { name: "MyTool".to_string(), search_hint: None }];
        let result = build_deferred_tools_block(&tools).unwrap();
        assert!(result.contains("<available-deferred-tools>"), "should open with tag");
        assert!(result.contains("</available-deferred-tools>"), "should close with tag");
    }

    #[test]
    fn build_deferred_tools_block_includes_tool_names() {
        let tools = vec![
            DeferredTool { name: "ToolA".to_string(), search_hint: None },
            DeferredTool { name: "ToolB".to_string(), search_hint: None },
        ];
        let result = build_deferred_tools_block(&tools).unwrap();
        assert!(result.contains("ToolA"), "should include ToolA");
        assert!(result.contains("ToolB"), "should include ToolB");
    }

    #[test]
    fn build_deferred_tools_block_one_tool_per_line() {
        let tools = vec![
            DeferredTool { name: "ToolA".to_string(), search_hint: None },
            DeferredTool { name: "ToolB".to_string(), search_hint: None },
        ];
        let result = build_deferred_tools_block(&tools).unwrap();
        // Each tool name should be on its own line
        let lines: Vec<&str> = result.lines().collect();
        assert!(lines.contains(&"ToolA"), "ToolA should be on its own line");
        assert!(lines.contains(&"ToolB"), "ToolB should be on its own line");
    }

    // --- format_search_hint ---

    #[test]
    fn format_search_hint_with_description_combines_them() {
        let result = format_search_hint("MyTool", "Find things quickly");
        assert_eq!(result, "MyTool - Find things quickly");
    }

    #[test]
    fn format_search_hint_empty_description_returns_tool_name() {
        let result = format_search_hint("MyTool", "");
        assert_eq!(result, "MyTool", "empty description should return just the tool name");
    }

    #[test]
    fn format_search_hint_non_empty_description_includes_separator() {
        let result = format_search_hint("Grep", "Search file contents");
        assert!(result.contains(" - "), "should have separator between name and description");
    }

    // --- partition_tools ---

    #[test]
    fn partition_tools_below_threshold_all_are_immediate() {
        let tools = vec!["Bash".to_string(), "Read".to_string()];
        let (immediate, deferred) = partition_tools(&tools, &["Bash"], 5);
        assert_eq!(immediate.len(), 2, "all tools should be immediate below threshold");
        assert!(deferred.is_empty(), "no tools should be deferred below threshold");
    }

    #[test]
    fn partition_tools_above_threshold_core_tools_are_immediate() {
        let tools: Vec<String> = (0..10).map(|i| format!("Tool{}", i)).collect();
        let core = vec!["Tool0", "Tool1"];
        let (immediate, deferred) = partition_tools(&tools, &core, 5);
        assert!(immediate.contains(&"Tool0".to_string()), "core tool should be immediate");
        assert!(immediate.contains(&"Tool1".to_string()), "core tool should be immediate");
    }

    #[test]
    fn partition_tools_above_threshold_non_core_are_deferred() {
        let tools: Vec<String> = (0..10).map(|i| format!("Tool{}", i)).collect();
        let core = vec!["Tool0"];
        let (_, deferred) = partition_tools(&tools, &core, 5);
        let deferred_names: Vec<&str> = deferred.iter().map(|d| d.name.as_str()).collect();
        assert!(deferred_names.contains(&"Tool1"), "non-core tools should be deferred");
        assert!(deferred_names.contains(&"Tool9"), "non-core tools should be deferred");
        assert!(!deferred_names.contains(&"Tool0"), "core tool should NOT be deferred");
    }

    #[test]
    fn partition_tools_at_threshold_all_immediate() {
        let tools = vec!["A".to_string(), "B".to_string(), "C".to_string()];
        let (immediate, deferred) = partition_tools(&tools, &[], 3);
        assert_eq!(immediate.len(), 3, "at threshold all should be immediate");
        assert!(deferred.is_empty());
    }

    #[test]
    fn deferred_tool_has_correct_name() {
        let tool = DeferredTool { name: "SearchTool".to_string(), search_hint: Some("hint".to_string()) };
        assert_eq!(tool.name, "SearchTool");
        assert_eq!(tool.search_hint.as_deref(), Some("hint"));
    }
}
