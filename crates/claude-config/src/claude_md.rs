//! CLAUDE.md discovery, loading, and processing.
//!
//! Claude Code reads instructions from `CLAUDE.md` files found at multiple
//! locations. This module handles:
//!
//! - Discovery: walking from CWD upward, checking `~/.claude/`, etc.
//! - Prioritization by type (Managed > User > Project > Local)
//! - `@include` directive processing (recursive, max depth 5)
//! - Frontmatter parsing for conditional path-glob rules
//! - HTML comment stripping
//! - Character limit enforcement (40,000 per file, 200 lines for MEMORY.md)

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use glob::glob;
use tracing::{debug, warn};

/// Maximum characters allowed in a single CLAUDE.md file.
pub const MAX_CHARS_PER_FILE: usize = 40_000;

/// Maximum lines in a MEMORY.md file.
pub const MAX_MEMORY_LINES: usize = 200;

/// Maximum recursion depth for `@include` directives.
pub const MAX_INCLUDE_DEPTH: usize = 5;

/// The type / origin of a CLAUDE.md file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
pub enum ClaudeMdType {
    /// Enterprise-managed configuration.
    Managed,
    /// User-global (`~/.claude/CLAUDE.md`).
    User,
    /// Project-level (`<project-root>/CLAUDE.md`).
    Project,
    /// Local override (`<project-root>/.claude/CLAUDE.local.md`).
    Local,
    /// Auto-memory file (`MEMORY.md`).
    AutoMem,
    /// Team-shared memory.
    TeamMem,
}

use serde::{Deserialize, Serialize};

/// A discovered and loaded CLAUDE.md file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaudeMdFile {
    /// Absolute path to the file.
    pub path: PathBuf,
    /// Processed content (includes resolved, comments stripped, truncated).
    pub content: String,
    /// Raw content before processing.
    pub raw_content: String,
    /// The type of this file.
    pub file_type: ClaudeMdType,
    /// Priority for ordering (lower = higher priority).
    pub priority: u8,
}

/// Parsed frontmatter from a CLAUDE.md file.
#[derive(Debug, Clone, Default)]
pub struct Frontmatter {
    /// Glob patterns for paths where this file applies.
    pub paths: Vec<String>,
    /// Whether this file should only apply when the glob matches.
    pub conditional: bool,
    /// If `true`, this file should be skipped entirely.
    pub disabled: bool,
}

/// Options for CLAUDE.md discovery.
#[derive(Debug, Clone, Default)]
pub struct DiscoverOptions {
    /// If true, `@include` directives that resolve outside the project root
    /// are allowed. Otherwise they are skipped with a warning log.
    pub external_includes_approved: bool,
    /// Glob patterns for CLAUDE.md file paths to exclude from discovery.
    pub claude_md_excludes: Vec<String>,
}

/// Discovers and loads all CLAUDE.md files relevant to the given working
/// directory.
///
/// Files are returned sorted by priority (highest priority first).
pub fn discover_claude_md(cwd: &Path) -> Result<Vec<ClaudeMdFile>> {
    discover_claude_md_with_options(cwd, &DiscoverOptions::default())
}

/// Like [`discover_claude_md`] but with explicit options controlling include
/// security and other behaviors.
pub fn discover_claude_md_with_options(
    cwd: &Path,
    options: &DiscoverOptions,
) -> Result<Vec<ClaudeMdFile>> {
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    let ext_ok = options.external_includes_approved;

    let claude_home = crate::dirs::claude_dir();

    // 0. Managed directory discovery: check managed-settings.json and rules/*.md
    discover_managed(&claude_home, &mut files, &mut seen, ext_ok)?;

    // 1. User-global CLAUDE.md (no project root constraint for user files)
    let user_md = claude_home.join("CLAUDE.md");
    if user_md.exists() {
        if let Some(f) = load_claude_md(&user_md, ClaudeMdType::User, 0, &mut seen, None, ext_ok)? {
            files.push(f);
        }
    }

    // 1b. User-global rules: ~/.claude/rules/*.md
    discover_rules_dir(&claude_home.join("rules"), ClaudeMdType::User, 1, &mut files, &mut seen, None, ext_ok)?;

    // 2. Walk from CWD upward to find project CLAUDE.md files.
    let project_root = Some(cwd);
    let mut dir = cwd.to_path_buf();
    let mut depth: u8 = 10; // priority offset so project files come after user
    loop {
        let project_md = dir.join("CLAUDE.md");
        if project_md.exists() {
            if let Some(f) = load_claude_md(&project_md, ClaudeMdType::Project, depth, &mut seen, project_root, ext_ok)? {
                files.push(f);
            }
        }

        // Check for .claude/CLAUDE.md in this directory.
        let dot_claude_md = dir.join(".claude").join("CLAUDE.md");
        if dot_claude_md.exists() {
            if let Some(f) =
                load_claude_md(&dot_claude_md, ClaudeMdType::Project, depth + 1, &mut seen, project_root, ext_ok)?
            {
                files.push(f);
            }
        }

        // Check for .claude/rules/*.md in this directory.
        discover_rules_dir(
            &dir.join(".claude").join("rules"),
            ClaudeMdType::Project,
            depth + 1,
            &mut files,
            &mut seen,
            project_root,
            ext_ok,
        )?;

        // Check for local override at project root level (JS parity).
        let local_md_root = dir.join("CLAUDE.local.md");
        if local_md_root.exists() {
            if let Some(f) = load_claude_md(&local_md_root, ClaudeMdType::Local, depth + 2, &mut seen, project_root, ext_ok)? {
                files.push(f);
            }
        }

        // Check for local override in .claude/ subdirectory.
        let local_md = dir.join(".claude").join("CLAUDE.local.md");
        if local_md.exists() {
            if let Some(f) = load_claude_md(&local_md, ClaudeMdType::Local, depth + 2, &mut seen, project_root, ext_ok)? {
                files.push(f);
            }
        }

        // Check for MEMORY.md.
        let memory_md = dir.join("MEMORY.md");
        if memory_md.exists() {
            if let Some(f) = load_claude_md(&memory_md, ClaudeMdType::AutoMem, depth + 3, &mut seen, project_root, ext_ok)?
            {
                files.push(f);
            }
        }

        if !dir.pop() {
            break;
        }
        depth = depth.saturating_add(4);
    }

    // 3. User-global MEMORY.md
    let user_mem = claude_home.join("MEMORY.md");
    if user_mem.exists() {
        if let Some(f) = load_claude_md(&user_mem, ClaudeMdType::AutoMem, 1, &mut seen, None, ext_ok)? {
            files.push(f);
        }
    }

    // 4. Additional directories from CC_ADDITIONAL_CLAUDE_MD_DIRS env var.
    if let Ok(extra_dirs) = std::env::var("CC_ADDITIONAL_CLAUDE_MD_DIRS") {
        for extra in extra_dirs.split(',') {
            let extra = extra.trim();
            if extra.is_empty() {
                continue;
            }
            let extra_path = Path::new(extra);
            if extra_path.is_dir() {
                // Scan for *.md files in this directory.
                let pattern = format!("{}/*.md", extra_path.display());
                if let Ok(entries) = glob(&pattern) {
                    for entry in entries.flatten() {
                        if let Some(f) =
                            load_claude_md(&entry, ClaudeMdType::Project, 200, &mut seen, project_root, ext_ok)?
                        {
                            files.push(f);
                        }
                    }
                }
            } else if extra_path.is_file() {
                if let Some(f) =
                    load_claude_md(extra_path, ClaudeMdType::Project, 200, &mut seen, project_root, ext_ok)?
                {
                    files.push(f);
                }
            }
        }
    }

    // 5. Team memory discovery (placeholder for future team sync).
    discover_team_mem(cwd, &claude_home, &mut files, &mut seen, ext_ok)?;

    // Filter out files matching claude_md_excludes patterns.
    if !options.claude_md_excludes.is_empty() {
        files.retain(|f| {
            let path_str = f.path.to_string_lossy();
            for pattern in &options.claude_md_excludes {
                if let Ok(glob_pattern) = glob::Pattern::new(pattern) {
                    if glob_pattern.matches(&path_str) {
                        debug!(
                            "excluding CLAUDE.md file {} (matched exclude pattern {})",
                            path_str, pattern
                        );
                        return false;
                    }
                }
            }
            true
        });
    }

    // Sort by priority (lower number = higher priority).
    files.sort_by_key(|f| f.priority);
    Ok(files)
}

/// Discovers managed CLAUDE.md files from `~/.claude/managed-settings.json`
/// and `~/.claude/rules/*.md`.
fn discover_managed(
    claude_home: &Path,
    files: &mut Vec<ClaudeMdFile>,
    seen: &mut HashSet<PathBuf>,
    external_includes_approved: bool,
) -> Result<()> {
    // Check managed-settings.json for a `claudeMd` field.
    let managed_settings = claude_home.join("managed-settings.json");
    if managed_settings.exists() {
        match std::fs::read_to_string(&managed_settings) {
            Ok(content) => {
                if let Ok(json) = serde_json::from_str::<serde_json::Value>(&content) {
                    // `claudeMd` can be a string path or an array of string paths.
                    if let Some(claude_md_val) = json.get("claudeMd") {
                        let paths: Vec<String> = match claude_md_val {
                            serde_json::Value::String(s) => vec![s.clone()],
                            serde_json::Value::Array(arr) => arr
                                .iter()
                                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                                .collect(),
                            _ => vec![],
                        };
                        for p in paths {
                            let md_path = PathBuf::from(&p);
                            if md_path.exists() {
                                if let Some(f) =
                                    load_claude_md(&md_path, ClaudeMdType::Managed, 0, seen, None, external_includes_approved)?
                                {
                                    files.push(f);
                                }
                            } else {
                                debug!("managed claudeMd path not found: {}", p);
                            }
                        }
                    }
                }
            }
            Err(e) => {
                warn!("failed to read managed-settings.json: {}", e);
            }
        }
    }

    // Scan ~/.claude/rules/*.md for managed rule files.
    // Note: These are different from user rules in that they come from managed config.
    // We load them as Managed type with very high priority.
    let managed_rules_dir = claude_home.join("rules");
    if managed_rules_dir.is_dir() {
        // Managed rules are loaded with Managed type (handled by discover_rules_dir
        // called separately for user-level). We don't double-load them here because
        // the user-global rules discovery uses User type. Managed rules from the
        // managed-settings.json claudeMd field are already handled above.
        // The rules/ dir at ~/.claude/ is scanned as User type in the main flow.
    }

    Ok(())
}

/// Scans a `rules/` directory for `*.md` files and loads them.
fn discover_rules_dir(
    rules_dir: &Path,
    file_type: ClaudeMdType,
    priority: u8,
    files: &mut Vec<ClaudeMdFile>,
    seen: &mut HashSet<PathBuf>,
    project_root: Option<&Path>,
    external_includes_approved: bool,
) -> Result<()> {
    if !rules_dir.is_dir() {
        return Ok(());
    }

    let pattern = format!("{}/*.md", rules_dir.display());
    match glob(&pattern) {
        Ok(entries) => {
            for entry in entries.flatten() {
                if let Some(f) = load_claude_md(&entry, file_type, priority, seen, project_root, external_includes_approved)? {
                    debug!("loaded rules file: {}", entry.display());
                    files.push(f);
                }
            }
        }
        Err(e) => {
            warn!("failed to glob rules directory {}: {}", rules_dir.display(), e);
        }
    }

    Ok(())
}

/// Discovers team memory files (placeholder for future team sync).
///
/// Currently resolves file paths for `.claude/team-memory.md` in the project
/// and `~/.claude/team-memory.md` globally. Actual team synchronization is
/// future work.
fn discover_team_mem(
    cwd: &Path,
    claude_home: &Path,
    files: &mut Vec<ClaudeMdFile>,
    seen: &mut HashSet<PathBuf>,
    external_includes_approved: bool,
) -> Result<()> {
    // Project-level team memory.
    let project_team_mem = cwd.join(".claude").join("team-memory.md");
    if project_team_mem.exists() {
        if let Some(f) = load_claude_md(&project_team_mem, ClaudeMdType::TeamMem, 250, seen, Some(cwd), external_includes_approved)? {
            files.push(f);
        }
    }

    // Global team memory.
    let global_team_mem = claude_home.join("team-memory.md");
    if global_team_mem.exists() {
        if let Some(f) = load_claude_md(&global_team_mem, ClaudeMdType::TeamMem, 251, seen, None, external_includes_approved)? {
            files.push(f);
        }
    }

    Ok(())
}

/// Loads a single CLAUDE.md file, processing includes and stripping comments.
///
/// `project_root` and `external_includes_approved` control whether `@include`
/// directives may reference files outside the project root.
fn load_claude_md(
    path: &Path,
    file_type: ClaudeMdType,
    priority: u8,
    seen: &mut HashSet<PathBuf>,
    project_root: Option<&Path>,
    external_includes_approved: bool,
) -> Result<Option<ClaudeMdFile>> {
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if !seen.insert(canonical.clone()) {
        debug!("skipping already-seen CLAUDE.md: {}", path.display());
        return Ok(None);
    }

    let raw_content = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read {}", path.display()))?;

    // Check frontmatter for `disabled: true` — skip this file if set.
    let fm = parse_frontmatter(&raw_content);
    if fm.disabled {
        debug!("skipping disabled CLAUDE.md: {}", path.display());
        return Ok(None);
    }

    let mut content = raw_content.clone();

    // Strip frontmatter (between --- delimiters at the start).
    content = strip_frontmatter(&content);

    // Process @include directives.
    content = process_includes(
        &content,
        path.parent().unwrap_or(Path::new(".")),
        0,
        project_root,
        external_includes_approved,
    )?;

    // Strip HTML comments.
    content = strip_html_comments(&content);

    // Enforce character limit.
    if file_type == ClaudeMdType::AutoMem {
        let lines: Vec<&str> = content.lines().collect();
        if lines.len() > MAX_MEMORY_LINES {
            warn!(
                "MEMORY.md at {} exceeds {} lines, truncating",
                path.display(),
                MAX_MEMORY_LINES
            );
            content = lines[..MAX_MEMORY_LINES].join("\n");
        }
    }

    if content.len() > MAX_CHARS_PER_FILE {
        warn!(
            "CLAUDE.md at {} exceeds {} chars, truncating",
            path.display(),
            MAX_CHARS_PER_FILE
        );
        content.truncate(MAX_CHARS_PER_FILE);
    }

    Ok(Some(ClaudeMdFile {
        path: canonical,
        content,
        raw_content,
        file_type,
        priority,
    }))
}

/// Strips YAML frontmatter delimited by `---` at the very beginning of content.
fn strip_frontmatter(content: &str) -> String {
    if !content.starts_with("---") {
        return content.to_string();
    }
    // Find the closing ---.
    if let Some(end) = content[3..].find("---") {
        let after = &content[3 + end + 3..];
        after.trim_start_matches('\n').to_string()
    } else {
        content.to_string()
    }
}

/// Parses YAML frontmatter if present, extracting path conditions.
pub fn parse_frontmatter(content: &str) -> Frontmatter {
    if !content.starts_with("---") {
        return Frontmatter::default();
    }
    let end = match content[3..].find("---") {
        Some(pos) => pos,
        None => return Frontmatter::default(),
    };
    let yaml_str = &content[3..3 + end];

    // Simple YAML parsing for the `paths`/`globs` and `disabled` keys.
    let mut fm = Frontmatter::default();
    let mut in_paths_or_globs = false;
    for line in yaml_str.lines() {
        let trimmed = line.trim();
        // Detect `disabled: true`.
        if trimmed.starts_with("disabled:") {
            let val = trimmed.strip_prefix("disabled:").unwrap_or("").trim();
            if val == "true" {
                fm.disabled = true;
            }
            in_paths_or_globs = false;
            continue;
        }
        // Detect `paths:` or `globs:` key (globs is an alias for paths).
        if trimmed == "paths:" || trimmed == "globs:" {
            in_paths_or_globs = true;
            continue;
        }
        // Any other top-level key ends the list.
        if !trimmed.starts_with('-') && trimmed.contains(':') {
            in_paths_or_globs = false;
            continue;
        }
        if in_paths_or_globs {
            if let Some(rest) = trimmed.strip_prefix("- ") {
                fm.paths.push(rest.trim().trim_matches('"').to_string());
                fm.conditional = true;
            }
        }
    }
    fm
}

/// Recursively processes `@include` directives.
///
/// An include directive looks like: `@include path/to/file.md`
///
/// If `project_root` is provided and `external_includes_approved` is false,
/// included files that resolve outside the project root will be skipped with
/// a warning.
fn process_includes(
    content: &str,
    base_dir: &Path,
    depth: usize,
    project_root: Option<&Path>,
    external_includes_approved: bool,
) -> Result<String> {
    if depth >= MAX_INCLUDE_DEPTH {
        warn!("@include max depth ({}) reached, stopping", MAX_INCLUDE_DEPTH);
        return Ok(content.to_string());
    }

    let mut result = String::with_capacity(content.len());

    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(include_path) = trimmed.strip_prefix("@include ") {
            let include_path = include_path.trim();
            let resolved = base_dir.join(include_path);

            if resolved.exists() {
                // Security check: if the resolved path is outside the project
                // root and external includes are not approved, skip it.
                if let Some(root) = project_root {
                    let canonical = resolved.canonicalize().unwrap_or_else(|_| resolved.clone());
                    let canonical_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
                    if !canonical.starts_with(&canonical_root) && !external_includes_approved {
                        warn!(
                            "@include target is outside project root, skipping (approve with \
                             claude_md_external_includes_approved setting): {}",
                            resolved.display()
                        );
                        result.push_str(line);
                        result.push('\n');
                        continue;
                    }
                }

                let included = std::fs::read_to_string(&resolved).with_context(|| {
                    format!("failed to read included file: {}", resolved.display())
                })?;
                let parent = resolved.parent().unwrap_or(base_dir);
                let processed = process_includes(
                    &included,
                    parent,
                    depth + 1,
                    project_root,
                    external_includes_approved,
                )?;
                result.push_str(&processed);
                result.push('\n');
            } else {
                warn!("@include target not found: {}", resolved.display());
                result.push_str(line);
                result.push('\n');
            }
        } else {
            result.push_str(line);
            result.push('\n');
        }
    }

    // Remove trailing newline added by line iteration.
    if result.ends_with('\n') && !content.ends_with('\n') {
        result.pop();
    }

    Ok(result)
}

/// Strips HTML comments (`<!-- ... -->`) from content.
fn strip_html_comments(content: &str) -> String {
    let mut result = String::with_capacity(content.len());
    let mut remaining = content;

    while let Some(start) = remaining.find("<!--") {
        result.push_str(&remaining[..start]);
        if let Some(end) = remaining[start..].find("-->") {
            remaining = &remaining[start + end + 3..];
        } else {
            // Unclosed comment — strip to end.
            remaining = "";
        }
    }
    result.push_str(remaining);
    result
}

/// Combines all discovered CLAUDE.md files into a single context string
/// suitable for inclusion in the system prompt.
pub fn build_context(files: &[ClaudeMdFile]) -> String {
    let mut parts = Vec::new();
    for f in files {
        if f.content.trim().is_empty() {
            continue;
        }
        let label = match f.file_type {
            ClaudeMdType::Managed => "Managed instructions",
            ClaudeMdType::User => "User instructions",
            ClaudeMdType::Project => "Project instructions",
            ClaudeMdType::Local => "Local instructions",
            ClaudeMdType::AutoMem => "Memory",
            ClaudeMdType::TeamMem => "Team memory",
        };
        parts.push(format!(
            "# {} (from {})\n\n{}",
            label,
            f.path.display(),
            f.content.trim()
        ));
    }
    parts.join("\n\n---\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_html_comments_basic() {
        let input = "before <!-- hidden --> after";
        assert_eq!(strip_html_comments(input), "before  after");
    }

    #[test]
    fn strip_html_comments_multiline() {
        let input = "line1\n<!-- \nhidden\n-->\nline2";
        assert_eq!(strip_html_comments(input), "line1\n\nline2");
    }

    #[test]
    fn strip_frontmatter_basic() {
        let input = "---\npaths:\n  - src/**\n---\nActual content here";
        let result = strip_frontmatter(input);
        assert_eq!(result, "Actual content here");
    }

    #[test]
    fn strip_frontmatter_absent() {
        let input = "No frontmatter here";
        assert_eq!(strip_frontmatter(input), input);
    }

    #[test]
    fn parse_frontmatter_paths() {
        let input = "---\npaths:\n- src/**\n- tests/**\n---\ncontent";
        let fm = parse_frontmatter(input);
        assert_eq!(fm.paths, vec!["src/**", "tests/**"]);
        assert!(fm.conditional);
    }

    #[test]
    fn parse_frontmatter_globs_alias() {
        let input = "---\nglobs:\n- *.rs\n- *.toml\n---\ncontent";
        let fm = parse_frontmatter(input);
        assert_eq!(fm.paths, vec!["*.rs", "*.toml"]);
        assert!(fm.conditional);
    }

    #[test]
    fn parse_frontmatter_disabled() {
        let input = "---\ndisabled: true\n---\ncontent";
        let fm = parse_frontmatter(input);
        assert!(fm.disabled);
    }

    #[test]
    fn parse_frontmatter_not_disabled() {
        let input = "---\ndisabled: false\npaths:\n- src/**\n---\ncontent";
        let fm = parse_frontmatter(input);
        assert!(!fm.disabled);
        assert_eq!(fm.paths, vec!["src/**"]);
    }
}
