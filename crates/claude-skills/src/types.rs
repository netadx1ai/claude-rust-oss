//! Skill type definitions.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// The source from which a skill was loaded.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum SkillSource {
    /// Built-in skill shipped with Claude Code.
    Builtin,
    /// User-defined skill from ~/.claude/skills/.
    User,
    /// Project-defined skill from .claude/skills/.
    Project,
    /// Managed skill from a managed directory.
    Managed,
    /// Plugin-provided skill.
    Plugin,
}

/// The type of skill implementation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum SkillType {
    /// A prompt-based skill (Markdown with instructions).
    Prompt,
    /// A local executable skill.
    Local,
    /// A local JSX component skill.
    LocalJsx,
}

/// YAML frontmatter parsed from a SKILL.md file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SkillFrontmatter {
    /// Human-readable name override.
    #[serde(default)]
    pub name: Option<String>,
    /// Description of what the skill does.
    #[serde(default)]
    pub description: Option<String>,
    /// Tools the skill is allowed to use.
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    /// Hint shown for expected arguments.
    #[serde(default)]
    pub argument_hint: Option<String>,
    /// When this skill should be suggested.
    #[serde(default)]
    pub when_to_use: Option<String>,
    /// Model override for this skill.
    #[serde(default)]
    pub model: Option<String>,
    /// Whether the user can invoke this skill directly.
    #[serde(default)]
    pub user_invocable: Option<bool>,
    /// File path globs that activate this skill.
    #[serde(default)]
    pub paths: Vec<String>,
    /// Environment variables to set.
    #[serde(default)]
    pub env: HashMap<String, String>,
}

/// A loaded skill ready for execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Skill {
    /// The skill's unique name (used as /command).
    pub name: String,
    /// Human-readable description.
    pub description: String,
    /// Tools the skill is allowed to use.
    pub allowed_tools: Vec<String>,
    /// Hint for expected arguments.
    pub argument_hint: Option<String>,
    /// When to suggest this skill.
    pub when_to_use: Option<String>,
    /// Model override.
    pub model: Option<String>,
    /// Whether the user can invoke this skill directly.
    pub user_invocable: bool,
    /// Where this skill was loaded from.
    pub source: SkillSource,
    /// The skill type.
    pub skill_type: SkillType,
    /// Whether this skill is currently enabled.
    pub is_enabled: bool,
    /// The prompt template text.
    pub prompt: String,
    /// File path globs that activate this skill.
    pub paths: Vec<String>,
}

impl Skill {
    /// Returns the prompt text with argument substitution applied.
    pub fn get_prompt(&self, args: &str) -> String {
        let mut result = self.prompt.clone();

        // Replace $ARGUMENTS with the full argument string
        result = result.replace("$ARGUMENTS", args);

        // Replace positional arguments $1, $2, etc.
        let parts: Vec<&str> = args.split_whitespace().collect();
        for (i, part) in parts.iter().enumerate() {
            let placeholder = format!("${}", i + 1);
            result = result.replace(&placeholder, part);
        }

        result
    }
}
