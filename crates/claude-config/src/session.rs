//! Session persistence using append-only JSONL files.
//!
//! Each session is stored as a directory containing:
//! - `messages.jsonl` — one JSON object per line, append-only
//! - `metadata.json` — session metadata (pid, cwd, timestamps)
//!
//! Messages form a tree structure via `parent_uuid` to support forking.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tracing::debug;
use uuid::Uuid;

use crate::dirs::update_sessions_index;

/// Role of a message in the conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MessageRole {
    /// Human / user message.
    User,
    /// Assistant response.
    Assistant,
    /// System prompt or injected context.
    System,
    /// Tool use result.
    Tool,
}

/// A single message in a session conversation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMessage {
    /// Unique identifier for this message.
    pub uuid: String,
    /// Role of the speaker.
    pub role: MessageRole,
    /// Message content (may be structured JSON for tool calls).
    pub content: serde_json::Value,
    /// Timestamp when the message was created.
    pub timestamp: DateTime<Utc>,
    /// Parent message UUID, forming the conversation tree.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_uuid: Option<String>,
    /// Model used to generate this message (assistant messages only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Token usage for this message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage: Option<TokenUsage>,
}

/// Token usage information for a single message.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_read_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_creation_tokens: Option<u64>,
}

impl SessionMessage {
    /// Creates a new message with a fresh UUID and the current timestamp.
    pub fn new(role: MessageRole, content: serde_json::Value, parent_uuid: Option<String>) -> Self {
        Self {
            uuid: Uuid::new_v4().to_string(),
            role,
            content,
            timestamp: Utc::now(),
            parent_uuid,
            model: None,
            usage: None,
        }
    }
}

/// Metadata about a session, stored in `metadata.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionMetadata {
    /// Unique session identifier.
    pub session_id: String,
    /// Process ID of the Claude Code instance.
    pub pid: u32,
    /// Working directory when the session started.
    pub cwd: String,
    /// When the session was created.
    pub started_at: DateTime<Utc>,
    /// When the session was last active (updated on each message).
    pub last_active_at: DateTime<Utc>,
    /// Number of messages in this session.
    pub message_count: u64,
    /// Total input tokens consumed.
    pub total_input_tokens: u64,
    /// Total output tokens consumed.
    pub total_output_tokens: u64,
    /// Summary text for session listing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Model used for the session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl SessionMetadata {
    /// Creates new session metadata with defaults.
    pub fn new(session_id: String, cwd: String) -> Self {
        let now = Utc::now();
        Self {
            session_id,
            pid: std::process::id(),
            cwd,
            started_at: now,
            last_active_at: now,
            message_count: 0,
            total_input_tokens: 0,
            total_output_tokens: 0,
            summary: None,
            model: None,
        }
    }
}

/// Manages reading and writing session data on disk.
///
/// Each session lives in its own directory with `messages.jsonl` and
/// `metadata.json` files.
#[derive(Debug)]
pub struct SessionStore {
    /// Root directory for this session (e.g. `~/.claude/projects/<hash>/sessions/<id>/`).
    dir: PathBuf,
    /// Cached metadata.
    metadata: SessionMetadata,
}

impl SessionStore {
    /// Creates or opens a session store at the given directory.
    ///
    /// If `metadata.json` already exists the session is resumed; otherwise a
    /// new session is initialised.
    pub fn open(dir: &Path, cwd: &str) -> Result<Self> {
        fs::create_dir_all(dir)
            .with_context(|| format!("failed to create session dir: {}", dir.display()))?;

        let meta_path = dir.join("metadata.json");
        let (metadata, is_new) = if meta_path.exists() {
            let raw = fs::read_to_string(&meta_path)
                .with_context(|| format!("failed to read {}", meta_path.display()))?;
            let m = serde_json::from_str(&raw)
                .with_context(|| format!("failed to parse {}", meta_path.display()))?;
            (m, false)
        } else {
            let session_id = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| Uuid::new_v4().to_string());
            (SessionMetadata::new(session_id, cwd.to_string()), true)
        };

        let store = Self {
            dir: dir.to_path_buf(),
            metadata,
        };
        // Only persist metadata when creating a new session; on resume, keep the
        // original cwd / pid / started_at from the existing metadata.json intact.
        if is_new {
            store.save_metadata()?;
        }

        // Maintain the global sessions index for fast --resume / /history lookups.
        update_sessions_index(&store.metadata.session_id, dir);

        Ok(store)
    }

    /// Appends a message to the JSONL log and updates metadata.
    pub fn append(&mut self, message: &SessionMessage) -> Result<()> {
        let jsonl_path = self.dir.join("messages.jsonl");
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&jsonl_path)
            .with_context(|| format!("failed to open {}", jsonl_path.display()))?;

        let line = serde_json::to_string(message).context("failed to serialize message")?;
        writeln!(file, "{}", line)?;

        // Update metadata counters.
        self.metadata.message_count += 1;
        self.metadata.last_active_at = Utc::now();
        if let Some(ref usage) = message.usage {
            self.metadata.total_input_tokens += usage.input_tokens;
            self.metadata.total_output_tokens += usage.output_tokens;
        }
        self.save_metadata()?;

        debug!(
            "appended message {} to session {}",
            message.uuid, self.metadata.session_id
        );
        Ok(())
    }

    /// Reads all messages from the JSONL log.
    pub fn read_all(&self) -> Result<Vec<SessionMessage>> {
        let jsonl_path = self.dir.join("messages.jsonl");
        if !jsonl_path.exists() {
            return Ok(Vec::new());
        }

        let file = File::open(&jsonl_path)
            .with_context(|| format!("failed to open {}", jsonl_path.display()))?;
        let reader = BufReader::new(file);
        let mut messages = Vec::new();

        for (i, line) in reader.lines().enumerate() {
            let line = line.with_context(|| format!("failed to read line {}", i + 1))?;
            if line.trim().is_empty() {
                continue;
            }
            let msg: SessionMessage = match serde_json::from_str(&line) {
                Ok(m) => m,
                Err(e) => {
                    tracing::warn!("session {}: skipping malformed line {}: {e}", self.metadata.session_id, i + 1);
                    continue;
                }
            };
            messages.push(msg);
        }

        Ok(messages)
    }

    /// Resolves the linear conversation thread by following `parent_uuid`
    /// links from the most recent message backward.
    pub fn resolve_thread(&self) -> Result<Vec<SessionMessage>> {
        let all = self.read_all()?;
        if all.is_empty() {
            return Ok(Vec::new());
        }

        // Build a map from uuid -> message.
        let by_uuid: std::collections::HashMap<&str, &SessionMessage> =
            all.iter().map(|m| (m.uuid.as_str(), m)).collect();

        // Start from the last message and walk backwards.
        let mut thread = Vec::new();
        let mut current = all.last();
        while let Some(msg) = current {
            thread.push(msg.clone());
            current = msg
                .parent_uuid
                .as_deref()
                .and_then(|pid| by_uuid.get(pid).copied());
        }

        thread.reverse();
        Ok(thread)
    }

    /// Returns a reference to the session metadata.
    pub fn metadata(&self) -> &SessionMetadata {
        &self.metadata
    }

    /// Returns a mutable reference to the session metadata.
    pub fn metadata_mut(&mut self) -> &mut SessionMetadata {
        &mut self.metadata
    }

    /// Persists metadata to disk.
    pub fn save_metadata(&self) -> Result<()> {
        let meta_path = self.dir.join("metadata.json");
        let json = serde_json::to_string_pretty(&self.metadata)
            .context("failed to serialize session metadata")?;
        fs::write(&meta_path, json)
            .with_context(|| format!("failed to write {}", meta_path.display()))?;
        Ok(())
    }

    /// Lists all session directories under a parent (e.g. a project's sessions dir).
    pub fn list_sessions(sessions_root: &Path) -> Result<Vec<SessionMetadata>> {
        if !sessions_root.exists() {
            return Ok(Vec::new());
        }

        let mut sessions = Vec::new();
        for entry in fs::read_dir(sessions_root)? {
            let entry = entry?;
            let meta_path = entry.path().join("metadata.json");
            if meta_path.exists() {
                match fs::read_to_string(&meta_path) {
                    Ok(raw) => match serde_json::from_str::<SessionMetadata>(&raw) {
                        Ok(meta) => sessions.push(meta),
                        Err(e) => {
                            tracing::warn!(
                                "skipping malformed session metadata {}: {}",
                                meta_path.display(),
                                e
                            );
                        }
                    },
                    Err(e) => {
                        tracing::warn!(
                            "failed to read session metadata {}: {}",
                            meta_path.display(),
                            e
                        );
                    }
                }
            }
        }

        // Sort by last active, most recent first.
        sessions.sort_by(|a, b| b.last_active_at.cmp(&a.last_active_at));
        Ok(sessions)
    }

    /// Forks the current session into a new session directory, copying
    /// messages up to (and including) the given `fork_at_uuid`.
    pub fn fork(&self, new_dir: &Path, fork_at_uuid: &str, cwd: &str) -> Result<SessionStore> {
        let all = self.read_all()?;

        // Find messages up to and including the fork point.
        let mut forked: Vec<SessionMessage> = Vec::new();
        for msg in &all {
            forked.push(msg.clone());
            if msg.uuid == fork_at_uuid {
                break;
            }
        }

        // Create the new session store and write the forked messages.
        let mut new_store = SessionStore::open(new_dir, cwd)?;
        for msg in &forked {
            new_store.append(msg)?;
        }

        Ok(new_store)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_serialization_roundtrip() {
        let msg = SessionMessage::new(
            MessageRole::User,
            serde_json::json!("Hello, Claude!"),
            None,
        );
        let json = serde_json::to_string(&msg).unwrap();
        let deserialized: SessionMessage = serde_json::from_str(&json).unwrap();
        assert_eq!(deserialized.uuid, msg.uuid);
        assert_eq!(deserialized.role, MessageRole::User);
    }

    #[test]
    fn metadata_new() {
        let meta = SessionMetadata::new("test-session".into(), "/tmp".into());
        assert_eq!(meta.session_id, "test-session");
        assert_eq!(meta.message_count, 0);
    }
}
