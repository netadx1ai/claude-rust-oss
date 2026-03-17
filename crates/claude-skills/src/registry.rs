//! Skill registry for managing loaded skills.

use std::collections::HashMap;

use crate::builtin;
use crate::types::Skill;

/// Central registry holding all loaded skills.
#[derive(Debug, Clone)]
pub struct SkillRegistry {
    /// Skills indexed by name.
    skills: HashMap<String, Skill>,
    /// Alias mappings (alias -> canonical name).
    aliases: HashMap<String, String>,
}

impl SkillRegistry {
    /// Create a new empty registry.
    pub fn new() -> Self {
        Self {
            skills: HashMap::new(),
            aliases: HashMap::new(),
        }
    }

    /// Register a skill in the registry.
    pub fn register(&mut self, skill: Skill) {
        self.skills.insert(skill.name.clone(), skill);
    }

    /// Register an alias for a skill name.
    pub fn register_alias(&mut self, alias: impl Into<String>, target: impl Into<String>) {
        self.aliases.insert(alias.into(), target.into());
    }

    /// Look up a skill by name or alias.
    pub fn get(&self, name: &str) -> Option<&Skill> {
        self.skills
            .get(name)
            .or_else(|| self.aliases.get(name).and_then(|target| self.skills.get(target)))
    }

    /// List all available skills.
    pub fn list(&self) -> Vec<&Skill> {
        self.skills.values().collect()
    }

    /// List only user-invocable skills.
    pub fn list_invocable(&self) -> Vec<&Skill> {
        self.skills
            .values()
            .filter(|s| s.user_invocable && s.is_enabled)
            .collect()
    }

    /// Check if a skill exists by name or alias.
    pub fn contains(&self, name: &str) -> bool {
        self.skills.contains_key(name) || self.aliases.contains_key(name)
    }

    /// Remove a skill by name.
    pub fn remove(&mut self, name: &str) -> Option<Skill> {
        self.skills.remove(name)
    }

    /// Number of registered skills.
    pub fn len(&self) -> usize {
        self.skills.len()
    }

    /// Whether the registry is empty.
    pub fn is_empty(&self) -> bool {
        self.skills.is_empty()
    }
}

impl Default for SkillRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Register all built-in skills and return a populated registry.
pub fn register_builtin_skills() -> SkillRegistry {
    let mut registry = SkillRegistry::new();

    registry.register(builtin::commit_skill());
    registry.register(builtin::simplify_skill());
    registry.register(builtin::batch_skill());
    registry.register(builtin::loop_skill());
    registry.register(builtin::claude_api_skill());
    registry.register(builtin::commit_push_pr_skill());
    registry.register(builtin::init_verifiers_skill());
    registry.register(builtin::insights_skill());
    registry.register(builtin::debug_skill());
    registry.register(builtin::keybindings_help_skill());
    registry.register(builtin::claude_in_chrome_skill());
    registry.register(builtin::compact_skill());

    // Register common aliases
    registry.register_alias("ci", "commit");
    registry.register_alias("review", "simplify");
    registry.register_alias("parallel", "batch");
    registry.register_alias("api", "claude-api");
    registry.register_alias("cpr", "commit-push-pr");
    registry.register_alias("pr", "commit-push-pr");
    registry.register_alias("verifiers", "init-verifiers");
    registry.register_alias("stats", "insights");
    registry.register_alias("chrome", "claude-in-chrome");
    registry.register_alias("browser", "claude-in-chrome");

    registry
}
