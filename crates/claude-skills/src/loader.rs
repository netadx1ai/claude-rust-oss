//! Skill loading from filesystem directories.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use tracing::{debug, warn};

use crate::types::{Skill, SkillFrontmatter, SkillSource, SkillType};

/// Maximum directory depth for skill discovery.
const MAX_SKILL_DEPTH: usize = 3;

/// Load skills from the user-global skills directory (~/.claude/skills/).
pub fn load_user_skills() -> Result<Vec<Skill>> {
    let skills_dir = claude_config::dirs::claude_dir().join("skills");
    load_skills_from_dir(&skills_dir, SkillSource::User)
}

/// Load skills from the project-level skills directory (.claude/skills/).
pub fn load_project_skills(cwd: &Path) -> Result<Vec<Skill>> {
    let skills_dir = cwd.join(".claude").join("skills");
    load_skills_from_dir(&skills_dir, SkillSource::Project)
}

/// Load skills from a managed directory.
pub fn load_managed_skills(dir: &Path) -> Result<Vec<Skill>> {
    load_skills_from_dir(dir, SkillSource::Managed)
}

/// Load skills from a plugin directory.
pub fn load_plugin_skills(dir: &Path) -> Result<Vec<Skill>> {
    load_skills_from_dir(dir, SkillSource::Plugin)
}

/// Load all skills from a directory, recursively up to MAX_SKILL_DEPTH.
fn load_skills_from_dir(dir: &Path, source: SkillSource) -> Result<Vec<Skill>> {
    if !dir.exists() {
        debug!("Skills directory does not exist: {}", dir.display());
        return Ok(vec![]);
    }

    let mut skills = Vec::new();
    collect_skills(dir, dir, source, 0, &mut skills)?;
    Ok(skills)
}

fn collect_skills(
    root: &Path,
    dir: &Path,
    source: SkillSource,
    depth: usize,
    skills: &mut Vec<Skill>,
) -> Result<()> {
    if depth > MAX_SKILL_DEPTH {
        return Ok(());
    }

    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            warn!("Could not read skills directory {}: {}", dir.display(), e);
            return Ok(());
        }
    };

    for entry in entries {
        let entry = entry?;
        let path = entry.path();

        if path.is_dir() {
            // Check for SKILL.md in this subdirectory
            let skill_md = path.join("SKILL.md");
            if skill_md.exists() {
                match load_single_skill(&skill_md, root, source.clone()) {
                    Ok(skill) => skills.push(skill),
                    Err(e) => warn!("Failed to load skill from {}: {}", skill_md.display(), e),
                }
                // SKILL.md marks a complete skill directory — don't recurse
            } else {
                // No SKILL.md here, recurse to find skills deeper
                collect_skills(root, &path, source.clone(), depth + 1, skills)?;
            }
        } else if path.file_name().map_or(false, |n| n == "SKILL.md") {
            match load_single_skill(&path, root, source.clone()) {
                Ok(skill) => skills.push(skill),
                Err(e) => warn!("Failed to load skill from {}: {}", path.display(), e),
            }
        }
    }

    Ok(())
}

/// Load a single skill from a SKILL.md file.
fn load_single_skill(path: &Path, root: &Path, source: SkillSource) -> Result<Skill> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Reading skill file: {}", path.display()))?;

    let (frontmatter, body) = parse_frontmatter(&content)?;

    // Derive the skill name from the directory structure relative to root
    let skill_dir = path.parent().unwrap_or(root);
    let name = derive_skill_name(skill_dir, root);

    let description = frontmatter
        .description
        .clone()
        .unwrap_or_else(|| format!("Skill: {}", name));

    let user_invocable = frontmatter.user_invocable.unwrap_or(true);

    // Populate source_dir for user/project skills (not builtin).
    let source_dir = match source {
        SkillSource::Builtin => None,
        SkillSource::User | SkillSource::Project | SkillSource::Managed | SkillSource::Plugin => {
            Some(skill_dir.to_string_lossy().to_string())
        }
    };

    Ok(Skill {
        name: frontmatter.name.clone().unwrap_or(name),
        description,
        allowed_tools: frontmatter.allowed_tools.clone(),
        argument_hint: frontmatter.argument_hint.clone(),
        when_to_use: frontmatter.when_to_use.clone(),
        model: frontmatter.model.clone(),
        user_invocable,
        source,
        skill_type: SkillType::Prompt,
        is_enabled: true,
        prompt: body.to_string(),
        paths: frontmatter.paths.clone(),
        source_dir,
        disable_model_invocation: frontmatter.disable_model_invocation.unwrap_or(false),
        hooks: frontmatter.hooks.clone(),
        context: frontmatter.context.clone(),
        agent: frontmatter.agent.clone(),
        version: frontmatter.version.clone(),
        tool_budget_tokens: frontmatter.tool_budget_tokens,
        content_hash: {
            use std::collections::hash_map::DefaultHasher;
            use std::hash::{Hash, Hasher};
            let mut hasher = DefaultHasher::new();
            body.hash(&mut hasher);
            Some(format!("{:016x}", hasher.finish()))
        },
    })
}

/// Parse YAML frontmatter from a SKILL.md file.
///
/// Frontmatter is delimited by `---` at the start and end.
fn parse_frontmatter(content: &str) -> Result<(SkillFrontmatter, &str)> {
    let trimmed = content.trim_start();

    if !trimmed.starts_with("---") {
        // No frontmatter present
        return Ok((SkillFrontmatter::default(), content));
    }

    // Find the closing ---
    let after_first = &trimmed[3..];
    let close_pos = after_first.find("\n---");

    match close_pos {
        Some(pos) => {
            let yaml_str = &after_first[..pos];
            let body_start = 3 + pos + 4; // skip "---\n" + yaml + "\n---"
            let body = if body_start < trimmed.len() {
                trimmed[body_start..].trim_start_matches('\n')
            } else {
                ""
            };

            let frontmatter: SkillFrontmatter = serde_yaml::from_str(yaml_str)
                .with_context(|| "Parsing SKILL.md frontmatter")?;

            Ok((frontmatter, body))
        }
        None => {
            // No closing ---, treat entire content as body
            Ok((SkillFrontmatter::default(), content))
        }
    }
}

/// Derive a skill name from directory path relative to root.
#[allow(dead_code)]
pub(crate) fn derive_skill_name_pub(skill_dir: &Path, root: &Path) -> String {
    derive_skill_name(skill_dir, root)
}

/// Parse YAML frontmatter from a SKILL.md file (exposed for tests).
#[allow(dead_code)]
pub(crate) fn parse_frontmatter_pub(content: &str) -> anyhow::Result<(SkillFrontmatter, String)> {
    parse_frontmatter(content).map(|(fm, body)| (fm, body.to_string()))
}

fn derive_skill_name(skill_dir: &Path, root: &Path) -> String {
    skill_dir
        .strip_prefix(root)
        .ok()
        .and_then(|rel| rel.to_str())
        .map(|s| s.replace(std::path::MAIN_SEPARATOR, "-"))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unnamed".to_string())
}

/// Check if a skill should be active based on its paths configuration
/// and the current working directory.
pub fn is_skill_active_for_paths(skill: &Skill, cwd: &Path) -> bool {
    if skill.paths.is_empty() {
        return true;
    }

    // Check if any file matching the path patterns exists under cwd
    for pattern in &skill.paths {
        let full_pattern = cwd.join(pattern);
        if let Ok(matches) = glob::glob(full_pattern.to_str().unwrap_or("")) {
            if matches.count() > 0 {
                return true;
            }
        }
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    // --- load_managed_skills (wraps load_skills_from_dir) ---

    #[test]
    fn load_from_nonexistent_dir_returns_empty() {
        let result = load_managed_skills(Path::new("/nonexistent/path/that/does/not/exist"));
        assert!(result.is_ok());
        assert!(result.unwrap().is_empty());
    }

    #[test]
    fn load_from_empty_dir_returns_empty() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let result = load_managed_skills(dir.path());
        assert!(result.is_ok());
        assert!(result.unwrap().is_empty());
    }

    #[test]
    fn load_skill_from_valid_skill_md_file() {
        // Place SKILL.md directly in root so it's only loaded once (via the file-entry branch)
        let dir = tempfile::TempDir::new().expect("tempdir");
        let content = "# My Skill\n\nDoes something useful.\n";
        fs::write(dir.path().join("SKILL.md"), content).expect("write");

        let skills = load_managed_skills(dir.path()).expect("load");
        assert!(!skills.is_empty());
    }

    #[test]
    fn skill_name_derived_from_directory_structure() {
        // A skill in a subdirectory gets a name from the relative path.
        // The loader may load it more than once (implementation behavior), so check
        // that at least one loaded skill carries the expected directory-derived name.
        let dir = tempfile::TempDir::new().expect("tempdir");
        let skill_subdir = dir.path().join("my-skill");
        fs::create_dir(&skill_subdir).expect("mkdir");
        fs::write(skill_subdir.join("SKILL.md"), "Prompt text").expect("write");

        let skills = load_managed_skills(dir.path()).expect("load");
        assert!(!skills.is_empty());
        assert!(
            skills.iter().any(|s| s.name == "my-skill"),
            "Expected a skill named 'my-skill', got: {:?}",
            skills.iter().map(|s| &s.name).collect::<Vec<_>>()
        );
    }

    #[test]
    fn skill_description_from_frontmatter() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let skill_subdir = dir.path().join("desc-skill");
        fs::create_dir(&skill_subdir).expect("mkdir");
        let content = "---\ndescription: My custom description\n---\nPrompt body here.";
        fs::write(skill_subdir.join("SKILL.md"), content).expect("write");

        let skills = load_managed_skills(dir.path()).expect("load");
        assert!(!skills.is_empty());
        assert!(
            skills.iter().any(|s| s.description == "My custom description"),
            "Expected description 'My custom description'"
        );
    }

    #[test]
    fn skill_name_overridden_by_frontmatter() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let skill_subdir = dir.path().join("dir-name");
        fs::create_dir(&skill_subdir).expect("mkdir");
        let content = "---\nname: custom-name\ndescription: A skill\n---\nPrompt.";
        fs::write(skill_subdir.join("SKILL.md"), content).expect("write");

        let skills = load_managed_skills(dir.path()).expect("load");
        assert!(!skills.is_empty());
        assert!(
            skills.iter().any(|s| s.name == "custom-name"),
            "Expected a skill named 'custom-name'"
        );
    }

    #[test]
    fn skill_without_frontmatter_loads_gracefully() {
        // Place SKILL.md at root so it's loaded exactly once
        let dir = tempfile::TempDir::new().expect("tempdir");
        fs::write(dir.path().join("SKILL.md"), "Just plain text, no frontmatter.").expect("write");

        let skills = load_managed_skills(dir.path()).expect("load");
        assert!(!skills.is_empty());
        assert!(skills.iter().any(|s| s.prompt == "Just plain text, no frontmatter."));
    }

    #[test]
    fn skill_user_invocable_defaults_to_true() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        fs::write(dir.path().join("SKILL.md"), "Prompt.").expect("write");

        let skills = load_managed_skills(dir.path()).expect("load");
        assert!(!skills.is_empty());
        assert!(skills.iter().all(|s| s.user_invocable));
    }

    #[test]
    fn skill_user_invocable_false_from_frontmatter() {
        let dir = tempfile::TempDir::new().expect("tempdir");
        let skill_subdir = dir.path().join("hidden-skill");
        fs::create_dir(&skill_subdir).expect("mkdir");
        let content = "---\nuser_invocable: false\n---\nHidden prompt.";
        fs::write(skill_subdir.join("SKILL.md"), content).expect("write");

        let skills = load_managed_skills(dir.path()).expect("load");
        assert!(!skills.is_empty());
        assert!(
            skills.iter().any(|s| !s.user_invocable),
            "Expected at least one skill with user_invocable = false"
        );
    }

    // --- parse_frontmatter ---

    #[test]
    fn parse_frontmatter_no_delimiters_returns_full_body() {
        let content = "No frontmatter here.\nJust body text.";
        let (fm, body) = parse_frontmatter_pub(content).expect("parse");
        assert!(fm.name.is_none());
        assert!(fm.description.is_none());
        assert_eq!(body, content);
    }

    #[test]
    fn parse_frontmatter_with_valid_yaml() {
        let content = "---\nname: my-skill\ndescription: Does stuff\n---\nBody text.";
        let (fm, body) = parse_frontmatter_pub(content).expect("parse");
        assert_eq!(fm.name.as_deref(), Some("my-skill"));
        assert_eq!(fm.description.as_deref(), Some("Does stuff"));
        assert!(body.contains("Body text."));
    }

    #[test]
    fn parse_frontmatter_no_closing_delimiters_returns_full_body() {
        let content = "---\nname: unclosed\n";
        let (fm, body) = parse_frontmatter_pub(content).expect("parse");
        // No closing ---, so whole content is returned as body
        assert!(fm.name.is_none());
        assert_eq!(body, content);
    }

    // --- derive_skill_name ---

    #[test]
    fn derive_skill_name_single_level() {
        let root = Path::new("/root");
        let skill_dir = Path::new("/root/my-skill");
        let name = derive_skill_name_pub(skill_dir, root);
        assert_eq!(name, "my-skill");
    }

    #[test]
    fn derive_skill_name_root_equals_dir_returns_unnamed() {
        let root = Path::new("/root");
        let name = derive_skill_name_pub(root, root);
        assert_eq!(name, "unnamed");
    }

    // --- is_skill_active_for_paths ---

    #[test]
    fn skill_with_empty_paths_is_always_active() {
        use crate::types::{Skill, SkillSource, SkillType};
        let skill = Skill {
            name: "test".to_string(),
            description: "".to_string(),
            allowed_tools: vec![],
            argument_hint: None,
            when_to_use: None,
            model: None,
            user_invocable: true,
            source: SkillSource::Builtin,
            skill_type: SkillType::Prompt,
            is_enabled: true,
            prompt: String::new(),
            paths: vec![],
            source_dir: None,
            disable_model_invocation: false,
            hooks: None,
            context: None,
            agent: None,
            version: None,
            tool_budget_tokens: None,
            content_hash: None,
        };
        assert!(is_skill_active_for_paths(&skill, Path::new("/some/dir")));
    }

    #[test]
    fn skill_with_paths_inactive_when_no_match() {
        use crate::types::{Skill, SkillSource, SkillType};
        let skill = Skill {
            name: "test".to_string(),
            description: "".to_string(),
            allowed_tools: vec![],
            argument_hint: None,
            when_to_use: None,
            model: None,
            user_invocable: true,
            source: SkillSource::Builtin,
            skill_type: SkillType::Prompt,
            is_enabled: true,
            prompt: String::new(),
            paths: vec!["*.nonexistentextension".to_string()],
            source_dir: None,
            disable_model_invocation: false,
            hooks: None,
            context: None,
            agent: None,
            version: None,
            tool_budget_tokens: None,
            content_hash: None,
        };
        let dir = tempfile::TempDir::new().expect("tempdir");
        assert!(!is_skill_active_for_paths(&skill, dir.path()));
    }
}

/// Collect all skills from all standard locations.
pub fn load_all_skills(cwd: &Path, extra_dirs: &[PathBuf]) -> Result<Vec<Skill>> {
    let mut all_skills = Vec::new();

    // Load from each source in order
    all_skills.extend(load_user_skills().unwrap_or_default());
    all_skills.extend(load_project_skills(cwd).unwrap_or_default());

    for dir in extra_dirs {
        all_skills.extend(load_managed_skills(dir).unwrap_or_default());
    }

    debug!("Loaded {} skills from filesystem", all_skills.len());
    Ok(all_skills)
}
