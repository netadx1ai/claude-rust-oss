//! Custom agent definition loading from `.claude/agents/` directory.
//!
//! Supports markdown files with YAML frontmatter and plain YAML files.

use std::path::Path;

use serde::Deserialize;
use tracing::{debug, warn};

/// A custom agent definition loaded from `.claude/agents/`.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentDefinition {
    /// The agent name (used to match `subagent_type`).
    pub name: String,
    /// Human-readable description.
    pub description: String,
    /// Model override (None = use parent's model).
    pub model: Option<String>,
    /// List of allowed tool names.
    pub tools: Vec<String>,
    /// System prompt for the agent (the markdown body, or an explicit field).
    pub system_prompt: Option<String>,
    /// Maximum number of turns.
    pub max_turns: u32,
}

/// YAML frontmatter (or full YAML file) structure.
#[derive(Debug, Deserialize)]
struct RawDefinition {
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    tools: Vec<String>,
    #[serde(default)]
    system_prompt: Option<String>,
    #[serde(default = "default_max_turns")]
    max_turns: u32,
}

fn default_max_turns() -> u32 {
    10
}

/// Load all agent definitions from `.claude/agents/` relative to the given
/// working directory. Returns an empty vec if the directory doesn't exist.
pub fn load_agent_definitions(cwd: &Path) -> Vec<AgentDefinition> {
    let agents_dir = cwd.join(".claude").join("agents");
    if !agents_dir.is_dir() {
        return Vec::new();
    }

    let entries = match std::fs::read_dir(&agents_dir) {
        Ok(e) => e,
        Err(err) => {
            warn!("Failed to read .claude/agents/ directory: {}", err);
            return Vec::new();
        }
    };

    let mut definitions = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        match ext {
            "md" | "markdown" => {
                if let Some(def) = parse_markdown_definition(&path) {
                    debug!("Loaded custom agent definition: {}", def.name);
                    definitions.push(def);
                }
            }
            "yml" | "yaml" => {
                if let Some(def) = parse_yaml_definition(&path) {
                    debug!("Loaded custom agent definition: {}", def.name);
                    definitions.push(def);
                }
            }
            _ => {}
        }
    }

    definitions
}

/// Parse a markdown file with YAML frontmatter.
///
/// Format:
/// ```text
/// ---
/// name: my-agent
/// description: Does things
/// model: claude-sonnet-4-20250514
/// tools: [Read, Glob, Grep]
/// max_turns: 5
/// ---
/// You are a specialized agent that...
/// ```
fn parse_markdown_definition(path: &Path) -> Option<AgentDefinition> {
    let content = match std::fs::read_to_string(path) {
        Ok(c) => c,
        Err(err) => {
            warn!("Failed to read {}: {}", path.display(), err);
            return None;
        }
    };

    // Extract YAML frontmatter between --- delimiters.
    let trimmed = content.trim_start();
    if !trimmed.starts_with("---") {
        warn!("{}: missing YAML frontmatter delimiter", path.display());
        return None;
    }

    // Find closing ---
    let after_first = &trimmed[3..];
    let closing_idx = after_first.find("\n---")?;
    let yaml_str = &after_first[..closing_idx];
    let body = after_first[closing_idx + 4..].trim();

    let raw: RawDefinition = match serde_yaml::from_str(yaml_str) {
        Ok(r) => r,
        Err(err) => {
            warn!(
                "{}: failed to parse YAML frontmatter: {}",
                path.display(),
                err
            );
            return None;
        }
    };

    // Derive name from the frontmatter or from the filename.
    let file_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown")
        .to_string();
    let name = raw.name.unwrap_or(file_stem);

    // Use the body as the system prompt if not set in frontmatter.
    let system_prompt = raw.system_prompt.or_else(|| {
        if body.is_empty() {
            None
        } else {
            Some(body.to_string())
        }
    });

    Some(AgentDefinition {
        name,
        description: raw.description.unwrap_or_default(),
        model: raw.model,
        tools: raw.tools,
        system_prompt,
        max_turns: raw.max_turns,
    })
}

/// Parse a plain YAML definition file.
fn parse_yaml_definition(path: &Path) -> Option<AgentDefinition> {
    let content = match std::fs::read_to_string(path) {
        Ok(c) => c,
        Err(err) => {
            warn!("Failed to read {}: {}", path.display(), err);
            return None;
        }
    };

    let raw: RawDefinition = match serde_yaml::from_str(&content) {
        Ok(r) => r,
        Err(err) => {
            warn!("{}: failed to parse YAML: {}", path.display(), err);
            return None;
        }
    };

    let file_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown")
        .to_string();
    let name = raw.name.unwrap_or(file_stem);

    Some(AgentDefinition {
        name,
        description: raw.description.unwrap_or_default(),
        model: raw.model,
        tools: raw.tools,
        system_prompt: raw.system_prompt,
        max_turns: raw.max_turns,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_markdown_definition() {
        let dir = tempfile::tempdir().unwrap();
        let agents_dir = dir.path().join(".claude").join("agents");
        std::fs::create_dir_all(&agents_dir).unwrap();

        let md = r#"---
name: code-review
description: Reviews code changes
model: claude-sonnet-4-20250514
tools:
  - Read
  - Glob
  - Grep
max_turns: 8
---
You are a code review agent. Analyze the code for bugs, style issues, and suggest improvements."#;

        std::fs::write(agents_dir.join("code-review.md"), md).unwrap();

        let defs = load_agent_definitions(dir.path());
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].name, "code-review");
        assert_eq!(defs[0].description, "Reviews code changes");
        assert_eq!(defs[0].model, Some("claude-sonnet-4-20250514".to_string()));
        assert_eq!(defs[0].tools, vec!["Read", "Glob", "Grep"]);
        assert_eq!(defs[0].max_turns, 8);
        assert!(defs[0]
            .system_prompt
            .as_ref()
            .unwrap()
            .contains("code review agent"));
    }

    #[test]
    fn test_parse_yaml_definition() {
        let dir = tempfile::tempdir().unwrap();
        let agents_dir = dir.path().join(".claude").join("agents");
        std::fs::create_dir_all(&agents_dir).unwrap();

        let yml = r#"
name: test-agent
description: A test agent
tools:
  - Bash
  - Read
max_turns: 5
system_prompt: You are a test agent.
"#;
        std::fs::write(agents_dir.join("test-agent.yml"), yml).unwrap();

        let defs = load_agent_definitions(dir.path());
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].name, "test-agent");
        assert_eq!(defs[0].max_turns, 5);
    }

    #[test]
    fn test_load_no_agents_dir() {
        let dir = tempfile::tempdir().unwrap();
        let defs = load_agent_definitions(dir.path());
        assert!(defs.is_empty());
    }

    #[test]
    fn test_name_from_filename() {
        let dir = tempfile::tempdir().unwrap();
        let agents_dir = dir.path().join(".claude").join("agents");
        std::fs::create_dir_all(&agents_dir).unwrap();

        let md = r#"---
description: No name field
tools: [Read]
---
System prompt body."#;
        std::fs::write(agents_dir.join("my-agent.md"), md).unwrap();

        let defs = load_agent_definitions(dir.path());
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].name, "my-agent");
    }
}
