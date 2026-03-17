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
    let skills_dir = claude_config::dirs::project_dir(cwd).join("skills");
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
            }
            // Recurse into subdirectories
            collect_skills(root, &path, source.clone(), depth + 1, skills)?;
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
