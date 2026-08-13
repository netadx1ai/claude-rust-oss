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
    #[serde(default, alias = "user-invocable")]
    pub user_invocable: Option<bool>,
    /// File path globs that activate this skill.
    #[serde(default)]
    pub paths: Vec<String>,
    /// Environment variables to set.
    #[serde(default)]
    pub env: HashMap<String, String>,
    /// If true, the model cannot auto-invoke this skill.
    #[serde(default, rename = "disable-model-invocation")]
    pub disable_model_invocation: Option<bool>,
    /// Per-skill lifecycle hooks (JSON value).
    #[serde(default)]
    pub hooks: Option<serde_json::Value>,
    /// Context mode: "fork" creates new context, "inherit" shares parent.
    #[serde(default)]
    pub context: Option<String>,
    /// Agent type for skill execution (general, explore, plan).
    #[serde(default)]
    pub agent: Option<String>,
    /// Skill version string.
    #[serde(default)]
    pub version: Option<String>,
    /// Token budget limit per tool invocation within this skill.
    #[serde(default, rename = "tool-budget-tokens")]
    pub tool_budget_tokens: Option<u32>,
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
    /// The directory where this skill was loaded from (for ${CLAUDE_SKILL_DIR}).
    /// Only populated for user/project skills, not builtin skills.
    #[serde(default)]
    pub source_dir: Option<String>,
    /// If true, the model cannot auto-invoke this skill.
    #[serde(default)]
    pub disable_model_invocation: bool,
    /// Per-skill lifecycle hooks.
    #[serde(default)]
    pub hooks: Option<serde_json::Value>,
    /// Context mode: "fork" or "inherit".
    #[serde(default)]
    pub context: Option<String>,
    /// Agent type for skill execution.
    #[serde(default)]
    pub agent: Option<String>,
    /// Skill version string.
    #[serde(default)]
    pub version: Option<String>,
    /// Token budget limit per tool invocation.
    #[serde(default)]
    pub tool_budget_tokens: Option<u32>,
    /// Content hash for deduplication (SHA-256 of prompt).
    #[serde(default)]
    pub content_hash: Option<String>,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn make_skill(name: &str, description: &str, prompt: &str, user_invocable: bool) -> Skill {
        Skill {
            name: name.to_string(),
            description: description.to_string(),
            allowed_tools: vec![],
            argument_hint: None,
            when_to_use: None,
            model: None,
            user_invocable,
            source: SkillSource::Builtin,
            skill_type: SkillType::Prompt,
            is_enabled: true,
            prompt: prompt.to_string(),
            paths: vec![],
            source_dir: None,
            disable_model_invocation: false,
            hooks: None,
            context: None,
            agent: None,
            version: None,
            tool_budget_tokens: None,
            content_hash: None,
        }
    }

    // --- SkillSource ---

    #[test]
    fn skill_source_builtin_variant() {
        let s = SkillSource::Builtin;
        assert_eq!(s, SkillSource::Builtin);
    }

    #[test]
    fn skill_source_user_variant() {
        let s = SkillSource::User;
        assert_eq!(s, SkillSource::User);
    }

    #[test]
    fn skill_source_project_variant() {
        let s = SkillSource::Project;
        assert_eq!(s, SkillSource::Project);
    }

    #[test]
    fn skill_source_managed_and_plugin_variants() {
        assert_eq!(SkillSource::Managed, SkillSource::Managed);
        assert_eq!(SkillSource::Plugin, SkillSource::Plugin);
        assert_ne!(SkillSource::Managed, SkillSource::Plugin);
    }

    #[test]
    fn skill_source_serde_round_trip() {
        let original = SkillSource::Project;
        let serialized = serde_json::to_string(&original).expect("serialize");
        let deserialized: SkillSource = serde_json::from_str(&serialized).expect("deserialize");
        assert_eq!(original, deserialized);
    }

    // --- SkillType ---

    #[test]
    fn skill_type_variants_accessible() {
        assert_eq!(SkillType::Prompt, SkillType::Prompt);
        assert_eq!(SkillType::Local, SkillType::Local);
        assert_eq!(SkillType::LocalJsx, SkillType::LocalJsx);
        assert_ne!(SkillType::Prompt, SkillType::Local);
    }

    #[test]
    fn skill_type_serde_round_trip() {
        let original = SkillType::Local;
        let serialized = serde_json::to_string(&original).expect("serialize");
        let deserialized: SkillType = serde_json::from_str(&serialized).expect("deserialize");
        assert_eq!(original, deserialized);
    }

    // --- Skill struct ---

    #[test]
    fn skill_fields_accessible() {
        let skill = make_skill("my-skill", "Does something", "Do $ARGUMENTS", true);
        assert_eq!(skill.name, "my-skill");
        assert_eq!(skill.description, "Does something");
        assert!(skill.user_invocable);
        assert!(skill.is_enabled);
        assert_eq!(skill.source, SkillSource::Builtin);
        assert_eq!(skill.skill_type, SkillType::Prompt);
    }

    #[test]
    fn skill_is_invocable_true_when_user_invocable() {
        let skill = make_skill("test", "Test skill", "Do $ARGUMENTS", true);
        assert!(skill.user_invocable);
    }

    #[test]
    fn skill_is_invocable_false_when_not_user_invocable() {
        let skill = make_skill("hidden", "Hidden skill", "Internal task", false);
        assert!(!skill.user_invocable);
    }

    #[test]
    fn skill_get_prompt_substitutes_arguments() {
        let skill = make_skill("s", "d", "Run $ARGUMENTS now", true);
        let result = skill.get_prompt("test input");
        assert_eq!(result, "Run test input now");
    }

    #[test]
    fn skill_get_prompt_empty_args() {
        let skill = make_skill("s", "d", "Run $ARGUMENTS now", true);
        let result = skill.get_prompt("");
        assert_eq!(result, "Run  now");
    }

    #[test]
    fn skill_get_prompt_positional_substitution() {
        let skill = make_skill("s", "d", "First: $1, Second: $2", true);
        let result = skill.get_prompt("foo bar");
        assert_eq!(result, "First: foo, Second: bar");
    }

    #[test]
    fn skill_get_prompt_no_placeholder_unchanged() {
        let skill = make_skill("s", "d", "Static prompt text", true);
        let result = skill.get_prompt("ignored");
        assert_eq!(result, "Static prompt text");
    }

    #[test]
    fn skill_serde_round_trip() {
        let skill = make_skill("round-trip", "Test", "Prompt $ARGUMENTS", true);
        let serialized = serde_json::to_string(&skill).expect("serialize");
        let deserialized: Skill = serde_json::from_str(&serialized).expect("deserialize");
        assert_eq!(deserialized.name, skill.name);
        assert_eq!(deserialized.description, skill.description);
        assert_eq!(deserialized.prompt, skill.prompt);
    }

    // --- SkillFrontmatter ---

    #[test]
    fn skill_frontmatter_default_is_empty() {
        let fm = SkillFrontmatter::default();
        assert!(fm.name.is_none());
        assert!(fm.description.is_none());
        assert!(fm.allowed_tools.is_empty());
        assert!(fm.argument_hint.is_none());
        assert!(fm.user_invocable.is_none());
        assert!(fm.paths.is_empty());
        assert!(fm.env.is_empty());
    }
}
