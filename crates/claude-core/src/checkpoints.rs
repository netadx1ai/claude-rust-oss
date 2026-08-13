//! File checkpointing — snapshot file state per agent turn for rewind capability.
//!
//! The [`CheckpointManager`] tracks files modified by Edit/Write tools and
//! creates snapshots at the end of each tool-execution turn. This allows
//! restoring the working tree to any previous turn state.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tracing::{debug, info, warn};

/// A snapshot of a single file's state at checkpoint time.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileSnapshot {
    /// Absolute path to the file.
    pub path: PathBuf,
    /// Hex-encoded SHA-256 of the file content.
    pub content_hash: String,
    /// The file content as UTF-8, or `None` if the file is binary or missing.
    pub content: Option<String>,
}

/// A checkpoint capturing the state of all tracked files at a given turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Checkpoint {
    /// The turn number this checkpoint was created after.
    pub turn_number: usize,
    /// ISO-8601 timestamp of checkpoint creation.
    pub timestamp: String,
    /// Snapshots of every tracked file at this turn.
    pub files: Vec<FileSnapshot>,
}

/// Manages file checkpoints across agent turns.
pub struct CheckpointManager {
    /// Ordered list of checkpoints (one per turn that modified files).
    checkpoints: Vec<Checkpoint>,
    /// Map from file path to its last known content hash (used for change detection).
    tracked_files: HashMap<PathBuf, String>,
    /// Directory where checkpoint JSON files are persisted.
    session_dir: PathBuf,
}

impl CheckpointManager {
    /// Create a new checkpoint manager that persists data under `session_dir/checkpoints/`.
    pub fn new(session_dir: PathBuf) -> Self {
        Self {
            checkpoints: Vec::new(),
            tracked_files: HashMap::new(),
            session_dir,
        }
    }

    /// Register a file for checkpointing.
    ///
    /// Called when an Edit or Write tool modifies a file. The file will be
    /// included in the next checkpoint.
    pub fn track_file(&mut self, path: PathBuf) {
        let canonical = path.canonicalize().unwrap_or(path);
        if !self.tracked_files.contains_key(&canonical) {
            debug!("Checkpoint: tracking file {}", canonical.display());
            self.tracked_files.insert(canonical, String::new());
        }
    }

    /// Create a checkpoint for the given turn, snapshotting all tracked files.
    ///
    /// Only files whose content hash has changed since the last checkpoint are
    /// stored with their full content; unchanged files still appear in the
    /// checkpoint but reuse the previous hash.
    pub fn create_checkpoint(&mut self, turn: usize) -> Result<()> {
        let mut snapshots = Vec::new();

        for (path, last_hash) in &mut self.tracked_files {
            let snapshot = match std::fs::read(path) {
                Ok(bytes) => {
                    let hash = sha256_hex(&bytes);
                    let content = if hash != *last_hash {
                        // Content changed — store it if it is valid UTF-8.
                        *last_hash = hash.clone();
                        String::from_utf8(bytes).ok()
                    } else {
                        // Unchanged — no need to store content again.
                        None
                    };
                    FileSnapshot {
                        path: path.clone(),
                        content_hash: hash,
                        content,
                    }
                }
                Err(e) => {
                    // File may have been deleted — record that.
                    warn!(
                        "Checkpoint: could not read {}: {}",
                        path.display(),
                        e
                    );
                    FileSnapshot {
                        path: path.clone(),
                        content_hash: String::new(),
                        content: None,
                    }
                }
            };
            snapshots.push(snapshot);
        }

        let checkpoint = Checkpoint {
            turn_number: turn,
            timestamp: Utc::now().to_rfc3339(),
            files: snapshots,
        };

        // Persist to disk.
        self.persist_checkpoint(&checkpoint)?;

        info!(
            "Checkpoint created for turn {} ({} files)",
            turn,
            checkpoint.files.len()
        );
        self.checkpoints.push(checkpoint);
        Ok(())
    }

    /// Restore all tracked files to the state recorded at a given turn.
    ///
    /// This walks backwards through checkpoints to find the most recent
    /// snapshot for each file at or before the target turn, then writes
    /// the stored content back to disk.
    pub fn restore(&self, turn: usize) -> Result<()> {
        // Build a map of path -> most recent content at or before `turn`.
        let mut restore_map: HashMap<&Path, Option<&str>> = HashMap::new();

        for cp in &self.checkpoints {
            if cp.turn_number > turn {
                break;
            }
            for snap in &cp.files {
                if let Some(ref content) = snap.content {
                    restore_map.insert(&snap.path, Some(content.as_str()));
                }
            }
        }

        if restore_map.is_empty() {
            warn!("No checkpoint data found at or before turn {}", turn);
            return Ok(());
        }

        for (path, content_opt) in &restore_map {
            if let Some(content) = content_opt {
                // Ensure parent directory exists.
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)
                        .with_context(|| format!("creating parent dir for {}", path.display()))?;
                }
                std::fs::write(path, content)
                    .with_context(|| format!("restoring file {}", path.display()))?;
                info!("Restored {} to turn {} state", path.display(), turn);
            }
        }

        Ok(())
    }

    /// Return all checkpoints created so far.
    pub fn list(&self) -> &[Checkpoint] {
        &self.checkpoints
    }

    /// Persist a single checkpoint as a JSON file on disk.
    fn persist_checkpoint(&self, checkpoint: &Checkpoint) -> Result<()> {
        let dir = self.session_dir.join("checkpoints");
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("creating checkpoints dir: {}", dir.display()))?;

        let filename = format!("turn_{:04}.json", checkpoint.turn_number);
        let path = dir.join(filename);
        let json = serde_json::to_string_pretty(checkpoint)
            .context("serializing checkpoint")?;
        std::fs::write(&path, json)
            .with_context(|| format!("writing checkpoint to {}", path.display()))?;
        debug!("Checkpoint persisted to {}", path.display());
        Ok(())
    }
}

/// Compute the hex-encoded SHA-256 hash of a byte slice.
fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let result = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for byte in result.iter() {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// Extract the file path from tool input JSON for Edit or Write tools.
///
/// Returns `None` if the tool is not a file-modifying tool or if the path
/// cannot be extracted.
pub fn extract_file_path(tool_name: &str, input: &serde_json::Value) -> Option<PathBuf> {
    match tool_name {
        "Edit" | "Write" | "FileEdit" | "FileWrite" | "file_edit" | "file_write" => {
            input
                .get("file_path")
                .and_then(|v| v.as_str())
                .map(PathBuf::from)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn sha256_hex_produces_correct_hash() {
        let hash = sha256_hex(b"hello world");
        assert_eq!(
            hash,
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        );
    }

    #[test]
    fn extract_file_path_works_for_edit() {
        let input = serde_json::json!({"file_path": "/tmp/foo.rs", "old_string": "a", "new_string": "b"});
        assert_eq!(
            extract_file_path("Edit", &input),
            Some(PathBuf::from("/tmp/foo.rs"))
        );
    }

    #[test]
    fn extract_file_path_returns_none_for_bash() {
        let input = serde_json::json!({"command": "ls"});
        assert_eq!(extract_file_path("Bash", &input), None);
    }

    #[test]
    fn checkpoint_round_trip() {
        let tmp = std::env::temp_dir().join("claude_checkpoint_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        // Create a test file.
        let test_file = tmp.join("test.txt");
        fs::write(&test_file, "version 1").unwrap();

        let mut mgr = CheckpointManager::new(tmp.clone());
        mgr.track_file(test_file.clone());
        mgr.create_checkpoint(1).unwrap();

        // Modify the file.
        fs::write(&test_file, "version 2").unwrap();
        mgr.create_checkpoint(2).unwrap();

        assert_eq!(mgr.list().len(), 2);

        // Restore to turn 1.
        mgr.restore(1).unwrap();
        let content = fs::read_to_string(&test_file).unwrap();
        assert_eq!(content, "version 1");

        // Cleanup.
        let _ = fs::remove_dir_all(&tmp);
    }
}
