//! Auto-memory system for Claude Code.
//!
//! The memory system persists learned information across sessions:
//!
//! - `MEMORY.md` — an index file listing all memories
//! - Individual memory files with YAML frontmatter (name, description, type)
//! - Memory types: user, feedback, project, reference
//! - CRUD operations with automatic MEMORY.md truncation at 200 lines

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tracing::{debug, warn};
use uuid::Uuid;

/// Maximum number of lines in a MEMORY.md index file.
pub const MAX_MEMORY_INDEX_LINES: usize = 200;

/// The type of a memory entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryType {
    /// User-provided instruction or preference.
    User,
    /// Feedback from tool execution results.
    Feedback,
    /// Project-specific knowledge.
    Project,
    /// Reference information (docs, patterns, etc.).
    Reference,
}

impl std::fmt::Display for MemoryType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::User => write!(f, "user"),
            Self::Feedback => write!(f, "feedback"),
            Self::Project => write!(f, "project"),
            Self::Reference => write!(f, "reference"),
        }
    }
}

/// A single memory entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    /// Unique identifier.
    pub id: String,
    /// Short human-readable name.
    pub name: String,
    /// Longer description of the memory content.
    pub description: String,
    /// Type classification.
    pub memory_type: MemoryType,
    /// When this memory was created.
    pub created_at: DateTime<Utc>,
    /// When this memory was last updated.
    pub updated_at: DateTime<Utc>,
    /// Tags for categorization.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// The full content of the memory.
    pub content: String,
}

impl Memory {
    /// Creates a new memory entry with a generated UUID.
    pub fn new(
        name: String,
        description: String,
        memory_type: MemoryType,
        content: String,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4().to_string(),
            name,
            description,
            memory_type,
            created_at: now,
            updated_at: now,
            tags: Vec::new(),
            content,
        }
    }

    /// Serializes the memory as a markdown file with YAML frontmatter.
    pub fn to_markdown(&self) -> String {
        format!(
            "---\nid: {}\nname: {}\ndescription: {}\ntype: {}\ncreated: {}\nupdated: {}\ntags: [{}]\n---\n\n{}",
            self.id,
            self.name,
            self.description,
            self.memory_type,
            self.created_at.to_rfc3339(),
            self.updated_at.to_rfc3339(),
            self.tags.join(", "),
            self.content,
        )
    }

    /// Parses a memory from a markdown file with YAML frontmatter.
    pub fn from_markdown(text: &str) -> Result<Self> {
        if !text.starts_with("---") {
            anyhow::bail!("memory file missing frontmatter");
        }

        let end = text[3..]
            .find("---")
            .context("memory file missing closing frontmatter delimiter")?;
        let yaml_str = &text[3..3 + end];
        let body = text[3 + end + 3..].trim().to_string();

        // Parse frontmatter fields manually (avoids a full YAML parser dependency
        // for this simple format).
        let mut id = String::new();
        let mut name = String::new();
        let mut description = String::new();
        let mut memory_type = MemoryType::User;
        let mut created_at = Utc::now();
        let mut updated_at = Utc::now();
        let mut tags = Vec::new();

        for line in yaml_str.lines() {
            let line = line.trim();
            if let Some(val) = line.strip_prefix("id: ") {
                id = val.trim().to_string();
            } else if let Some(val) = line.strip_prefix("name: ") {
                name = val.trim().to_string();
            } else if let Some(val) = line.strip_prefix("description: ") {
                description = val.trim().to_string();
            } else if let Some(val) = line.strip_prefix("type: ") {
                memory_type = match val.trim() {
                    "user" => MemoryType::User,
                    "feedback" => MemoryType::Feedback,
                    "project" => MemoryType::Project,
                    "reference" => MemoryType::Reference,
                    _ => MemoryType::User,
                };
            } else if let Some(val) = line.strip_prefix("created: ") {
                if let Ok(dt) = val.trim().parse::<DateTime<Utc>>() {
                    created_at = dt;
                }
            } else if let Some(val) = line.strip_prefix("updated: ") {
                if let Ok(dt) = val.trim().parse::<DateTime<Utc>>() {
                    updated_at = dt;
                }
            } else if let Some(val) = line.strip_prefix("tags: ") {
                let val = val.trim().trim_start_matches('[').trim_end_matches(']');
                if !val.is_empty() {
                    tags = val.split(',').map(|s| s.trim().to_string()).collect();
                }
            }
        }

        if id.is_empty() {
            id = Uuid::new_v4().to_string();
        }

        Ok(Self {
            id,
            name,
            description,
            memory_type,
            created_at,
            updated_at,
            tags,
            content: body,
        })
    }
}

/// Manages the MEMORY.md index and individual memory files in a directory.
#[derive(Debug)]
pub struct MemoryIndex {
    /// Directory containing memory files.
    dir: PathBuf,
    /// Loaded memories.
    memories: Vec<Memory>,
}

impl MemoryIndex {
    /// Opens a memory index from a directory, loading all `.md` memory files.
    pub fn open(dir: &Path) -> Result<Self> {
        let mut memories = Vec::new();

        if dir.exists() {
            for entry in std::fs::read_dir(dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "md")
                    && path.file_name().is_some_and(|n| n != "MEMORY.md")
                {
                    match std::fs::read_to_string(&path) {
                        Ok(content) => match Memory::from_markdown(&content) {
                            Ok(mem) => memories.push(mem),
                            Err(e) => {
                                warn!("skipping malformed memory file {}: {}", path.display(), e)
                            }
                        },
                        Err(e) => {
                            warn!("failed to read memory file {}: {}", path.display(), e)
                        }
                    }
                }
            }
        }

        // Sort by creation time, newest first.
        memories.sort_by(|a, b| b.created_at.cmp(&a.created_at));

        Ok(Self {
            dir: dir.to_path_buf(),
            memories,
        })
    }

    /// Returns all loaded memories.
    pub fn memories(&self) -> &[Memory] {
        &self.memories
    }

    /// Adds a new memory, writes it to disk, and rebuilds the index.
    pub fn add(&mut self, memory: Memory) -> Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let filename = format!("{}.md", memory.id);
        let path = self.dir.join(&filename);
        std::fs::write(&path, memory.to_markdown())
            .with_context(|| format!("failed to write memory file: {}", path.display()))?;
        debug!("wrote memory {} to {}", memory.id, path.display());
        self.memories.insert(0, memory);
        self.rebuild_index()?;
        Ok(())
    }

    /// Updates an existing memory by ID.
    pub fn update(&mut self, id: &str, content: String, description: Option<String>) -> Result<()> {
        let mem = self
            .memories
            .iter_mut()
            .find(|m| m.id == id)
            .context("memory not found")?;

        mem.content = content;
        mem.updated_at = Utc::now();
        if let Some(desc) = description {
            mem.description = desc;
        }

        let filename = format!("{}.md", mem.id);
        let path = self.dir.join(&filename);
        std::fs::write(&path, mem.to_markdown())
            .with_context(|| format!("failed to update memory file: {}", path.display()))?;

        self.rebuild_index()?;
        Ok(())
    }

    /// Deletes a memory by ID from disk and the index.
    pub fn delete(&mut self, id: &str) -> Result<()> {
        let filename = format!("{id}.md");
        let path = self.dir.join(&filename);
        if path.exists() {
            std::fs::remove_file(&path)
                .with_context(|| format!("failed to delete memory file: {}", path.display()))?;
        }
        self.memories.retain(|m| m.id != id);
        self.rebuild_index()?;
        Ok(())
    }

    /// Finds a memory by ID.
    pub fn get(&self, id: &str) -> Option<&Memory> {
        self.memories.iter().find(|m| m.id == id)
    }

    /// Rebuilds the MEMORY.md index file from the current set of memories.
    ///
    /// Truncates to [`MAX_MEMORY_INDEX_LINES`] lines if necessary.
    pub fn rebuild_index(&self) -> Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let index_path = self.dir.join("MEMORY.md");
        let mut lines = Vec::new();
        lines.push("# Memories".to_string());
        lines.push(String::new());

        for mem in &self.memories {
            lines.push(format!("## {} ({})", mem.name, mem.memory_type));
            lines.push(String::new());
            lines.push(mem.description.clone());
            lines.push(String::new());
        }

        // Enforce line limit.
        if lines.len() > MAX_MEMORY_INDEX_LINES {
            warn!(
                "MEMORY.md index exceeds {} lines, truncating",
                MAX_MEMORY_INDEX_LINES
            );
            lines.truncate(MAX_MEMORY_INDEX_LINES);
        }

        let content = lines.join("\n");
        std::fs::write(&index_path, &content)
            .with_context(|| format!("failed to write {}", index_path.display()))?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_markdown_roundtrip() {
        let mem = Memory::new(
            "test-memory".into(),
            "A test memory".into(),
            MemoryType::User,
            "This is the content.".into(),
        );
        let md = mem.to_markdown();
        let parsed = Memory::from_markdown(&md).unwrap();
        assert_eq!(parsed.name, "test-memory");
        assert_eq!(parsed.description, "A test memory");
        assert_eq!(parsed.memory_type, MemoryType::User);
        assert_eq!(parsed.content, "This is the content.");
    }

    #[test]
    fn memory_type_display() {
        assert_eq!(MemoryType::Feedback.to_string(), "feedback");
        assert_eq!(MemoryType::Project.to_string(), "project");
    }
}
