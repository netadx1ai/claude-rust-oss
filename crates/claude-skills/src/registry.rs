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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{SkillSource, SkillType};

    fn make_skill(name: &str, user_invocable: bool, is_enabled: bool) -> Skill {
        Skill {
            name: name.to_string(),
            description: format!("{} description", name),
            allowed_tools: vec![],
            argument_hint: None,
            when_to_use: None,
            model: None,
            user_invocable,
            source: SkillSource::Builtin,
            skill_type: SkillType::Prompt,
            is_enabled,
            prompt: String::new(),
            paths: vec![],
        }
    }

    #[test]
    fn new_registry_is_empty() {
        let registry = SkillRegistry::new();
        assert!(registry.is_empty());
        assert_eq!(registry.len(), 0);
    }

    #[test]
    fn default_registry_is_empty() {
        let registry = SkillRegistry::default();
        assert!(registry.is_empty());
    }

    #[test]
    fn register_adds_skill() {
        let mut registry = SkillRegistry::new();
        registry.register(make_skill("alpha", true, true));
        assert_eq!(registry.len(), 1);
        assert!(!registry.is_empty());
    }

    #[test]
    fn get_returns_skill_by_name() {
        let mut registry = SkillRegistry::new();
        registry.register(make_skill("beta", true, true));
        let skill = registry.get("beta");
        assert!(skill.is_some());
        assert_eq!(skill.unwrap().name, "beta");
    }

    #[test]
    fn get_nonexistent_name_returns_none() {
        let registry = SkillRegistry::new();
        assert!(registry.get("nonexistent").is_none());
    }

    #[test]
    fn contains_returns_true_for_registered_skill() {
        let mut registry = SkillRegistry::new();
        registry.register(make_skill("gamma", true, true));
        assert!(registry.contains("gamma"));
    }

    #[test]
    fn contains_returns_false_for_unknown_skill() {
        let registry = SkillRegistry::new();
        assert!(!registry.contains("unknown"));
    }

    #[test]
    fn list_returns_all_skills() {
        let mut registry = SkillRegistry::new();
        registry.register(make_skill("s1", true, true));
        registry.register(make_skill("s2", false, true));
        let all = registry.list();
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn list_invocable_returns_only_user_invocable_and_enabled() {
        let mut registry = SkillRegistry::new();
        registry.register(make_skill("invocable", true, true));
        registry.register(make_skill("hidden", false, true));
        registry.register(make_skill("disabled", true, false));
        let invocable = registry.list_invocable();
        assert_eq!(invocable.len(), 1);
        assert_eq!(invocable[0].name, "invocable");
    }

    #[test]
    fn duplicate_registration_overwrites() {
        let mut registry = SkillRegistry::new();
        let mut skill_v1 = make_skill("dup", true, true);
        skill_v1.description = "version 1".to_string();
        registry.register(skill_v1);
        let mut skill_v2 = make_skill("dup", true, true);
        skill_v2.description = "version 2".to_string();
        registry.register(skill_v2);
        // Only one entry; description is the second one
        assert_eq!(registry.len(), 1);
        assert_eq!(registry.get("dup").unwrap().description, "version 2");
    }

    #[test]
    fn remove_deletes_skill() {
        let mut registry = SkillRegistry::new();
        registry.register(make_skill("removable", true, true));
        let removed = registry.remove("removable");
        assert!(removed.is_some());
        assert_eq!(registry.len(), 0);
    }

    #[test]
    fn remove_nonexistent_returns_none() {
        let mut registry = SkillRegistry::new();
        let result = registry.remove("ghost");
        assert!(result.is_none());
    }

    #[test]
    fn register_alias_resolves_to_target() {
        let mut registry = SkillRegistry::new();
        registry.register(make_skill("commit", true, true));
        registry.register_alias("ci", "commit");
        let via_alias = registry.get("ci");
        assert!(via_alias.is_some());
        assert_eq!(via_alias.unwrap().name, "commit");
    }

    #[test]
    fn contains_returns_true_for_alias() {
        let mut registry = SkillRegistry::new();
        registry.register(make_skill("commit", true, true));
        registry.register_alias("ci", "commit");
        assert!(registry.contains("ci"));
    }

    #[test]
    fn register_builtin_skills_is_non_empty() {
        let registry = register_builtin_skills();
        assert!(!registry.is_empty());
        assert!(registry.len() > 0);
    }

    #[test]
    fn register_builtin_skills_contains_commit() {
        let registry = register_builtin_skills();
        assert!(registry.get("commit").is_some());
    }

    #[test]
    fn register_builtin_skills_contains_compact() {
        let registry = register_builtin_skills();
        assert!(registry.get("compact").is_some());
    }

    #[test]
    fn register_builtin_skills_contains_expected_aliases() {
        let registry = register_builtin_skills();
        // "ci" -> "commit"
        assert!(registry.get("ci").is_some());
        // "pr" -> "commit-push-pr"
        assert!(registry.get("pr").is_some());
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
    registry.register(builtin::brief_skill());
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
    registry.register_alias("summary", "brief");
    registry.register_alias("recap", "brief");

    registry
}
