//! Attachment collection — system reminders, file change notifications,
//! deferred tool updates, and date change detection.
//!
//! Before each API call, the agent loop collects "attachments" — additional
//! context injected into the conversation as synthetic user messages or
//! system reminder blocks.

use chrono::Utc;
use claude_api::types::{ContentBlock, Message, Role, TextBlock};
use tracing::debug;

/// Collected attachments to inject before the next API call.
#[derive(Debug, Clone, Default)]
pub struct Attachments {
    /// System reminder text to inject (CLAUDE.md, date, cwd, etc.).
    pub system_reminder: Option<String>,
    /// File change notifications since the last turn.
    pub file_changes: Vec<FileChange>,
    /// Deferred tool availability updates.
    pub deferred_tool_updates: Vec<String>,
}

/// A file change detected between turns.
#[derive(Debug, Clone)]
pub struct FileChange {
    /// The file path that changed.
    pub path: String,
    /// The type of change.
    pub change_type: FileChangeType,
}

/// The type of file change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileChangeType {
    /// File was modified.
    Modified,
    /// File was created.
    Created,
    /// File was deleted.
    Deleted,
}

impl std::fmt::Display for FileChangeType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Modified => write!(f, "modified"),
            Self::Created => write!(f, "created"),
            Self::Deleted => write!(f, "deleted"),
        }
    }
}

impl Attachments {
    /// Create empty attachments.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether there is anything to inject.
    pub fn is_empty(&self) -> bool {
        self.system_reminder.is_none()
            && self.file_changes.is_empty()
            && self.deferred_tool_updates.is_empty()
    }

    /// Build attachment content blocks to inject as a user message.
    ///
    /// Returns `None` if there's nothing to inject.
    pub fn to_content_blocks(&self) -> Option<Vec<ContentBlock>> {
        if self.is_empty() {
            return None;
        }

        let mut blocks = Vec::new();

        // System reminder.
        if let Some(ref reminder) = self.system_reminder {
            blocks.push(ContentBlock::Text(TextBlock {
                text: reminder.clone(),
                cache_control: None,
                citations: Vec::new(),
            }));
        }

        // File change notifications.
        if !self.file_changes.is_empty() {
            let mut text = String::from("<file-changes>\n");
            for change in &self.file_changes {
                text.push_str(&format!("  {} {}\n", change.change_type, change.path));
            }
            text.push_str("</file-changes>");
            blocks.push(ContentBlock::Text(TextBlock {
                text,
                cache_control: None,
                citations: Vec::new(),
            }));
        }

        // Deferred tool updates.
        if !self.deferred_tool_updates.is_empty() {
            let tools_list = self.deferred_tool_updates.join("\n");
            let text = format!(
                "<available-deferred-tools>\n{}\n</available-deferred-tools>",
                tools_list
            );
            blocks.push(ContentBlock::Text(TextBlock {
                text,
                cache_control: None,
                citations: Vec::new(),
            }));
        }

        if blocks.is_empty() {
            None
        } else {
            Some(blocks)
        }
    }

    /// Build a synthetic user message containing all attachments.
    pub fn to_message(&self) -> Option<Message> {
        self.to_content_blocks().map(|content| Message {
            role: Role::User,
            content,
            model: None,
            stop_reason: None,
            id: None,
            usage: None,
        })
    }
}

/// Detect whether the date has changed since the last check.
pub struct DateChangeDetector {
    last_date: String,
}

impl DateChangeDetector {
    /// Create a new detector initialized to today's date.
    pub fn new() -> Self {
        Self {
            last_date: today_string(),
        }
    }

    /// Check if the date has changed. Returns `true` if it has.
    pub fn check(&mut self) -> bool {
        let today = today_string();
        if today != self.last_date {
            debug!("Date changed from {} to {}", self.last_date, today);
            self.last_date = today;
            true
        } else {
            false
        }
    }

    /// Get the current date string.
    pub fn current_date(&self) -> &str {
        &self.last_date
    }
}

impl Default for DateChangeDetector {
    fn default() -> Self {
        Self::new()
    }
}

/// Get today's date as a YYYY-MM-DD string.
fn today_string() -> String {
    Utc::now().format("%Y-%m-%d").to_string()
}

/// Build a system reminder string with current context.
pub fn build_system_reminder(
    date: &str,
    claude_md_files: &[claude_config::ClaudeMdFile],
) -> String {
    claude_prompt::build_system_reminder(claude_md_files, None, date)
}
