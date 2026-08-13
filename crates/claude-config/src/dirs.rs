//! Directory layout management for `~/.claude/` and project-specific paths.
//!
//! Claude Code stores data in a well-known directory structure rooted at
//! `~/.claude/` (or the XDG data home equivalent). Per-project data lives
//! in a subdirectory keyed by a SHA-256 hash of the absolute project path.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use tracing::debug;

/// Returns the root Claude configuration directory.
///
/// Resolution order:
/// 1. `CC_CONFIG_DIR` environment variable (if set)
/// 2. `$XDG_DATA_HOME/claude/` (Linux convention, only if it already exists)
/// 3. `~/.claude/` (default fallback)
pub fn claude_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("CC_CONFIG_DIR") {
        return PathBuf::from(dir);
    }

    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        let p = PathBuf::from(xdg).join("claude");
        if p.exists() {
            return p;
        }
    }

    directories::BaseDirs::new()
        .map(|b| b.home_dir().join(".claude"))
        .unwrap_or_else(|| PathBuf::from(".claude"))
}

/// Returns the effective project directory, respecting `workspace_local`.
///
/// When `workspace_local` is true, returns `{cwd}/.claude/` so all project
/// data (sessions, memory, file-history, plans, tasks, todos) lives inside
/// the repo — portable and git-trackable. Otherwise falls back to the
/// global hash-based directory under `~/.claude/projects/`.
pub fn resolve_project_dir(cwd: &Path, workspace_local: bool) -> PathBuf {
    if workspace_local {
        cwd.join(".claude")
    } else {
        project_dir(cwd)
    }
}

/// Generates a deterministic project directory from an absolute working path.
///
/// The directory name is the first 16 hex characters of the SHA-256 hash of
/// the canonical path, which avoids filesystem issues with long or special
/// characters while remaining collision-resistant.
pub fn project_dir(cwd: &Path) -> PathBuf {
    let canonical = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
    let mut hasher = Sha256::new();
    hasher.update(canonical.to_string_lossy().as_bytes());
    let hash = hasher.finalize();
    let hex = hex_encode(&hash[..8]); // 16 hex chars
    claude_dir().join("projects").join(hex)
}

/// Returns the session directory for a given project and session ID.
pub fn session_dir(proj_dir: &Path, session_id: &str) -> PathBuf {
    proj_dir.join("sessions").join(session_id)
}

/// Returns the global sessions directory.
pub fn sessions_dir() -> PathBuf {
    claude_dir().join("sessions")
}

/// Path to the global sessions index file.
pub fn sessions_index_path() -> PathBuf {
    claude_dir().join("sessions-index.json")
}

/// Find a session directory by ID, searching all project directories.
///
/// First checks `~/.claude/sessions-index.json` for an O(1) lookup. Falls
/// back to scanning `~/.claude/projects/*/sessions/<session_id>/` when the
/// index is missing or the indexed path no longer exists, and updates the
/// index after a successful scan.
pub fn find_session_dir(session_id: &str) -> Option<PathBuf> {
    // Fast path: check the index first.
    let index_path = sessions_index_path();
    if let Ok(raw) = std::fs::read_to_string(&index_path) {
        if let Ok(index) = serde_json::from_str::<std::collections::HashMap<String, String>>(&raw) {
            if let Some(dir_str) = index.get(session_id) {
                let candidate = PathBuf::from(dir_str);
                if candidate.is_dir() {
                    return Some(candidate);
                }
            }
        }
    }

    // Slow path: scan all project directories.
    let projects_root = claude_dir().join("projects");
    let read_dir = std::fs::read_dir(&projects_root).ok()?;
    for entry in read_dir.flatten() {
        let candidate = entry.path().join("sessions").join(session_id);
        if candidate.is_dir() {
            // Update the index so future lookups are fast.
            update_sessions_index(session_id, &candidate);
            return Some(candidate);
        }
    }
    None
}

/// Reads `~/.claude/sessions-index.json`, inserts/updates the entry for
/// `session_id`, and writes back atomically (temp file + rename).
///
/// Errors are logged and swallowed — index maintenance is non-fatal.
pub fn update_sessions_index(session_id: &str, dir: &Path) {
    let index_path = sessions_index_path();

    let mut index: std::collections::HashMap<String, String> =
        std::fs::read_to_string(&index_path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();

    index.insert(session_id.to_string(), dir.to_string_lossy().into_owned());

    let json = match serde_json::to_string(&index) {
        Ok(j) => j,
        Err(e) => {
            tracing::warn!("sessions-index: failed to serialize: {}", e);
            return;
        }
    };

    // Write atomically: temp file next to the target, then rename.
    let tmp_path = index_path.with_extension("json.tmp");
    if let Err(e) = std::fs::write(&tmp_path, &json) {
        tracing::warn!("sessions-index: failed to write temp file: {}", e);
        return;
    }
    if let Err(e) = std::fs::rename(&tmp_path, &index_path) {
        tracing::warn!("sessions-index: failed to rename temp file: {}", e);
        let _ = std::fs::remove_file(&tmp_path);
    }
}

/// Returns the root directory for a named team's persistent data.
///
/// Path: `~/.claude/teams/<team_name>/`
pub fn team_dir(team_name: &str) -> PathBuf {
    claude_dir().join("teams").join(team_name)
}

/// Returns the mailbox directory for a specific recipient within a team.
///
/// Path: `~/.claude/teams/<team_name>/mailbox/<recipient>/`
///
/// Each message is stored as a separate JSON file named
/// `<timestamp_ms>-<uuid>.json` so files sort chronologically and are
/// collision-free across concurrent writers.
pub fn team_mailbox_dir(team_name: &str, recipient: &str) -> PathBuf {
    team_dir(team_name).join("mailbox").join(recipient)
}

/// Returns the path to a team's config file.
///
/// Path: `~/.claude/teams/<team_name>/config.json`
pub fn team_config_file(team_name: &str) -> PathBuf {
    team_dir(team_name).join("config.json")
}

/// Returns the skills directory.
pub fn skills_dir() -> PathBuf {
    claude_dir().join("skills")
}

/// Returns the plugins directory.
pub fn plugins_dir() -> PathBuf {
    claude_dir().join("plugins")
}

/// Returns the file-history directory inside a project directory.
pub fn file_history_dir(proj_dir: &Path) -> PathBuf {
    proj_dir.join("file-history")
}

/// Returns the plans directory inside a project directory.
pub fn plans_dir(proj_dir: &Path) -> PathBuf {
    proj_dir.join("plans")
}

/// Returns the tasks directory inside a project directory.
pub fn tasks_dir(proj_dir: &Path) -> PathBuf {
    proj_dir.join("tasks")
}

/// Returns the todos directory inside a project directory.
pub fn todos_dir(proj_dir: &Path) -> PathBuf {
    proj_dir.join("todos")
}

/// Returns the memory directory for user-scoped memories.
pub fn memory_dir() -> PathBuf {
    claude_dir().join("memory")
}

/// Returns the project-level memory directory.
pub fn project_memory_dir(proj_dir: &Path) -> PathBuf {
    proj_dir.join("memory")
}

/// Returns the path to the global settings file.
pub fn settings_file() -> PathBuf {
    claude_dir().join("settings.json")
}

/// Returns the path to the project-level settings file inside `~/.claude/projects/<hash>/`.
pub fn project_settings_file(proj_dir: &Path) -> PathBuf {
    proj_dir.join("settings.json")
}

/// Returns the path to the local settings file (`.claude/settings.local.json`
/// inside the working directory itself, typically git-ignored).
pub fn local_settings_file(cwd: &Path) -> PathBuf {
    cwd.join(".claude").join("settings.local.json")
}

/// Returns the path to the project settings file checked into the repo
/// (`.claude/settings.json` inside the working directory).
pub fn project_repo_settings_file(cwd: &Path) -> PathBuf {
    cwd.join(".claude").join("settings.json")
}

/// Creates all required directories under `~/.claude/`.
///
/// This is safe to call multiple times; existing directories are not modified.
pub fn ensure_dirs() -> Result<()> {
    let root = claude_dir();
    let dirs_to_create = [
        root.clone(),
        root.join("projects"),
        root.join("sessions"),
        root.join("skills"),
        root.join("plugins"),
        root.join("memory"),
        root.join("statsig"),
    ];

    for dir in &dirs_to_create {
        if !dir.exists() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("failed to create directory: {}", dir.display()))?;
            debug!("created directory: {}", dir.display());
        }
    }

    Ok(())
}

/// Ensures all project-specific subdirectories exist.
pub fn ensure_project_dirs(proj_dir: &Path) -> Result<()> {
    let dirs_to_create = [
        proj_dir.to_path_buf(),
        proj_dir.join("sessions"),
        proj_dir.join("file-history"),
        proj_dir.join("plans"),
        proj_dir.join("tasks"),
        proj_dir.join("todos"),
        proj_dir.join("memory"),
    ];

    for dir in &dirs_to_create {
        if !dir.exists() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("failed to create directory: {}", dir.display()))?;
            debug!("created project directory: {}", dir.display());
        }
    }

    Ok(())
}

/// Simple hex encoder (avoids pulling in the `hex` crate).
fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_dir_is_deterministic() {
        let p1 = project_dir(Path::new("/tmp/my-project"));
        let p2 = project_dir(Path::new("/tmp/my-project"));
        assert_eq!(p1, p2);
    }

    #[test]
    fn project_dir_differs_for_different_paths() {
        let p1 = project_dir(Path::new("/tmp/project-a"));
        let p2 = project_dir(Path::new("/tmp/project-b"));
        assert_ne!(p1, p2);
    }

    #[test]
    fn hex_encode_works() {
        assert_eq!(hex_encode(&[0xde, 0xad, 0xbe, 0xef]), "deadbeef");
    }
}
