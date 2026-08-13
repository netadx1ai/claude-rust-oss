//! File checkpointing / rewind system.
//!
//! Before any file edit or write, the caller should use [`CheckpointManager`] to
//! save a versioned backup of the original file. Backups are stored under:
//!
//! ```text
//! ~/.claude/file-history/{session_id}/{hash}@v{n}
//! ```
//!
//! where `hash` is the hex-encoded SHA-256 of the absolute file path and `v{n}`
//! is a monotonically increasing version counter per file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use tracing::debug;

use crate::dirs;

/// A single checkpoint (backup) of a file at a point in time.
#[derive(Debug, Clone)]
pub struct FileCheckpoint {
    /// The original file path that was checkpointed.
    pub file_path: PathBuf,
    /// Session that created this checkpoint.
    pub session_id: String,
    /// Version number (starts at 1, increments per file per session).
    pub version: u32,
    /// Path to the backup copy on disk.
    pub backup_path: PathBuf,
    /// When the checkpoint was created.
    pub timestamp: DateTime<Utc>,
}

/// Manages file checkpoints for a single session.
///
/// # Usage
///
/// ```ignore
/// let mut mgr = CheckpointManager::new("session-abc");
/// // Before editing foo.rs:
/// let cp = mgr.save_checkpoint(Path::new("/project/src/foo.rs"))?;
/// // Later, to undo:
/// mgr.restore_checkpoint(&cp)?;
/// ```
#[derive(Debug, Clone)]
pub struct CheckpointManager {
    /// Current session identifier.
    session_id: String,
    /// Root directory for this session's file history:
    /// `~/.claude/file-history/{session_id}/`
    base_dir: PathBuf,
    /// Tracks the next version number for each file path.
    versions: HashMap<PathBuf, u32>,
}

impl CheckpointManager {
    /// Creates a new `CheckpointManager` for the given session.
    ///
    /// The backing directory is created lazily on the first call to
    /// [`save_checkpoint`](Self::save_checkpoint).
    pub fn new(session_id: &str) -> Self {
        let base_dir = dirs::claude_dir()
            .join("file-history")
            .join(session_id);
        Self {
            session_id: session_id.to_string(),
            base_dir,
            versions: HashMap::new(),
        }
    }

    /// Creates a new `CheckpointManager` with a custom base directory.
    ///
    /// Useful for testing or non-standard layouts.
    pub fn with_base_dir(session_id: &str, base_dir: PathBuf) -> Self {
        Self {
            session_id: session_id.to_string(),
            base_dir,
            versions: HashMap::new(),
        }
    }

    /// Returns the session ID.
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// Returns the base directory for this session's checkpoints.
    pub fn base_dir(&self) -> &Path {
        &self.base_dir
    }

    /// Saves a checkpoint of the given file.
    ///
    /// The file is copied to `{base_dir}/{hash}@v{n}`. If the file does not
    /// exist on disk, an error is returned.
    pub fn save_checkpoint(&mut self, file_path: &Path) -> Result<FileCheckpoint> {
        let canonical = file_path
            .canonicalize()
            .with_context(|| format!("cannot canonicalize path: {}", file_path.display()))?;

        if !canonical.is_file() {
            bail!(
                "cannot checkpoint non-file path: {}",
                canonical.display()
            );
        }

        // Ensure the backup directory exists.
        std::fs::create_dir_all(&self.base_dir).with_context(|| {
            format!(
                "failed to create checkpoint dir: {}",
                self.base_dir.display()
            )
        })?;

        let hash = path_hash(&canonical);
        let version = self.next_version(&canonical);
        let backup_name = format!("{hash}@v{version}");
        let backup_path = self.base_dir.join(&backup_name);

        std::fs::copy(&canonical, &backup_path).with_context(|| {
            format!(
                "failed to copy {} -> {}",
                canonical.display(),
                backup_path.display()
            )
        })?;

        let checkpoint = FileCheckpoint {
            file_path: canonical,
            session_id: self.session_id.clone(),
            version,
            backup_path,
            timestamp: Utc::now(),
        };

        debug!(
            "saved checkpoint v{} for {} -> {}",
            version,
            checkpoint.file_path.display(),
            checkpoint.backup_path.display(),
        );

        Ok(checkpoint)
    }

    /// Lists all checkpoints for a given file in this session, ordered by
    /// version (ascending).
    pub fn list_checkpoints(&self, file_path: &Path) -> Vec<FileCheckpoint> {
        let canonical = file_path
            .canonicalize()
            .unwrap_or_else(|_| file_path.to_path_buf());
        let hash = path_hash(&canonical);
        let prefix = format!("{hash}@v");

        let mut results = Vec::new();

        let entries = match std::fs::read_dir(&self.base_dir) {
            Ok(e) => e,
            Err(_) => return results,
        };

        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if let Some(version_str) = name_str.strip_prefix(&prefix) {
                if let Ok(version) = version_str.parse::<u32>() {
                    let metadata = entry.metadata().ok();
                    let timestamp = metadata
                        .and_then(|m| m.modified().ok())
                        .map(DateTime::<Utc>::from)
                        .unwrap_or_else(Utc::now);

                    results.push(FileCheckpoint {
                        file_path: canonical.clone(),
                        session_id: self.session_id.clone(),
                        version,
                        backup_path: entry.path(),
                        timestamp,
                    });
                }
            }
        }

        results.sort_by_key(|c| c.version);
        results
    }

    /// Returns the latest (highest version) checkpoint for a file, if any.
    pub fn latest_checkpoint(&self, file_path: &Path) -> Option<FileCheckpoint> {
        self.list_checkpoints(file_path).into_iter().last()
    }

    /// Restores a file from a checkpoint by copying the backup back to the
    /// original path.
    pub fn restore_checkpoint(&self, checkpoint: &FileCheckpoint) -> Result<()> {
        if !checkpoint.backup_path.exists() {
            bail!(
                "checkpoint backup not found: {}",
                checkpoint.backup_path.display()
            );
        }

        // Ensure parent directory of the target file exists.
        if let Some(parent) = checkpoint.file_path.parent() {
            std::fs::create_dir_all(parent).with_context(|| {
                format!(
                    "failed to create parent dir for restore: {}",
                    parent.display()
                )
            })?;
        }

        std::fs::copy(&checkpoint.backup_path, &checkpoint.file_path).with_context(|| {
            format!(
                "failed to restore {} from {}",
                checkpoint.file_path.display(),
                checkpoint.backup_path.display()
            )
        })?;

        debug!(
            "restored {} from checkpoint v{}",
            checkpoint.file_path.display(),
            checkpoint.version,
        );

        Ok(())
    }

    /// Undo the most recent modification to every tracked file by restoring
    /// each file to its latest checkpoint (the version saved just before
    /// the last edit).
    ///
    /// Returns the list of file paths that were successfully restored.
    pub fn undo_all_latest(&self) -> Result<Vec<PathBuf>> {
        let mut restored = Vec::new();

        for path in self.versions.keys() {
            if let Some(cp) = self.latest_checkpoint(path) {
                self.restore_checkpoint(&cp)?;
                restored.push(path.clone());
            }
        }

        Ok(restored)
    }

    /// Advances and returns the next version number for a file path.
    fn next_version(&mut self, canonical_path: &Path) -> u32 {
        // If this is the first time we see this file, scan disk for existing
        // checkpoints to avoid overwriting them.
        let current = *self.versions.get(canonical_path).unwrap_or(&0);
        if current == 0 {
            let existing = self.list_checkpoints(canonical_path);
            if let Some(last) = existing.last() {
                self.versions.insert(canonical_path.to_path_buf(), last.version);
            }
        }

        let entry = self.versions.entry(canonical_path.to_path_buf()).or_insert(0);
        *entry += 1;
        *entry
    }
}

/// Computes a hex-encoded SHA-256 hash of a file's absolute path.
fn path_hash(path: &Path) -> String {
    let mut hasher = Sha256::new();
    hasher.update(path.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    hex_encode(&digest)
}

/// Simple hex encoder (mirrors the one in `dirs`).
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
    use tempfile::TempDir;

    fn make_manager(tmp: &Path) -> CheckpointManager {
        CheckpointManager::with_base_dir("test-session", tmp.join("file-history").join("test-session"))
    }

    #[test]
    fn save_and_list_checkpoint() {
        let tmp = TempDir::new().unwrap();

        // Create a source file.
        let src = tmp.path().join("hello.txt");
        std::fs::write(&src, "version 1").unwrap();

        let mut mgr = make_manager(tmp.path());
        let cp = mgr.save_checkpoint(&src).unwrap();
        assert_eq!(cp.version, 1);
        assert!(cp.backup_path.exists());

        // Modify the file and checkpoint again.
        std::fs::write(&src, "version 2").unwrap();
        let cp2 = mgr.save_checkpoint(&src).unwrap();
        assert_eq!(cp2.version, 2);

        let list = mgr.list_checkpoints(&src);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].version, 1);
        assert_eq!(list[1].version, 2);
    }

    #[test]
    fn restore_checkpoint() {
        let tmp = TempDir::new().unwrap();

        let src = tmp.path().join("data.txt");
        std::fs::write(&src, "original").unwrap();

        let mut mgr = make_manager(tmp.path());
        let cp = mgr.save_checkpoint(&src).unwrap();

        // Overwrite the file.
        std::fs::write(&src, "modified").unwrap();
        assert_eq!(std::fs::read_to_string(&src).unwrap(), "modified");

        // Restore.
        mgr.restore_checkpoint(&cp).unwrap();
        assert_eq!(std::fs::read_to_string(&src).unwrap(), "original");
    }

    #[test]
    fn latest_checkpoint_returns_highest_version() {
        let tmp = TempDir::new().unwrap();
        let src = tmp.path().join("file.txt");
        std::fs::write(&src, "v1").unwrap();

        let mut mgr = make_manager(tmp.path());
        mgr.save_checkpoint(&src).unwrap();
        std::fs::write(&src, "v2").unwrap();
        mgr.save_checkpoint(&src).unwrap();
        std::fs::write(&src, "v3").unwrap();
        mgr.save_checkpoint(&src).unwrap();

        let latest = mgr.latest_checkpoint(&src).unwrap();
        assert_eq!(latest.version, 3);
    }

    #[test]
    fn list_checkpoints_empty_for_unknown_file() {
        let tmp = TempDir::new().unwrap();
        let mgr = make_manager(tmp.path());
        let list = mgr.list_checkpoints(Path::new("/nonexistent/file.txt"));
        assert!(list.is_empty());
    }

    #[test]
    fn version_continuity_across_manager_instances() {
        let tmp = TempDir::new().unwrap();
        let src = tmp.path().join("cont.txt");
        std::fs::write(&src, "a").unwrap();

        // First manager saves v1.
        {
            let mut mgr = make_manager(tmp.path());
            let cp = mgr.save_checkpoint(&src).unwrap();
            assert_eq!(cp.version, 1);
        }

        // Second manager should continue at v2.
        {
            let mut mgr = make_manager(tmp.path());
            std::fs::write(&src, "b").unwrap();
            let cp = mgr.save_checkpoint(&src).unwrap();
            assert_eq!(cp.version, 2);
        }
    }
}
