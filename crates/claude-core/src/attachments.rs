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

#[cfg(test)]
mod tests {
    use super::*;

    // -----------------------------------------------------------------------
    // Attachments::is_empty / to_message
    // -----------------------------------------------------------------------

    #[test]
    fn empty_attachments_is_empty() {
        let att = Attachments::new();
        assert!(att.is_empty());
        assert!(att.to_content_blocks().is_none());
        assert!(att.to_message().is_none());
    }

    #[test]
    fn system_reminder_injection() {
        let mut att = Attachments::new();
        att.system_reminder = Some("Remember: you are helpful.".to_string());
        assert!(!att.is_empty());
        let blocks = att.to_content_blocks().expect("should produce blocks");
        assert_eq!(blocks.len(), 1);
        match &blocks[0] {
            ContentBlock::Text(tb) => {
                assert!(tb.text.contains("Remember: you are helpful."));
            }
            _ => panic!("expected text block"),
        }
    }

    #[test]
    fn file_change_notification_contains_path() {
        let mut att = Attachments::new();
        att.file_changes.push(FileChange {
            path: "/some/file.rs".to_string(),
            change_type: FileChangeType::Modified,
        });
        let blocks = att.to_content_blocks().expect("should produce blocks");
        let combined: String = blocks
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text(tb) => Some(tb.text.clone()),
                _ => None,
            })
            .collect();
        assert!(combined.contains("/some/file.rs"), "path should appear in output");
        assert!(combined.contains("modified"), "change type should appear");
    }

    #[test]
    fn multiple_file_changes_all_appear() {
        let mut att = Attachments::new();
        att.file_changes.push(FileChange {
            path: "/a/foo.rs".to_string(),
            change_type: FileChangeType::Created,
        });
        att.file_changes.push(FileChange {
            path: "/b/bar.rs".to_string(),
            change_type: FileChangeType::Deleted,
        });
        let blocks = att.to_content_blocks().unwrap();
        let combined: String = blocks
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text(tb) => Some(tb.text.clone()),
                _ => None,
            })
            .collect();
        assert!(combined.contains("/a/foo.rs"));
        assert!(combined.contains("/b/bar.rs"));
        assert!(combined.contains("created"));
        assert!(combined.contains("deleted"));
    }

    #[test]
    fn deferred_tool_updates_appear_in_output() {
        let mut att = Attachments::new();
        att.deferred_tool_updates.push("ToolAlpha".to_string());
        att.deferred_tool_updates.push("ToolBeta".to_string());
        let blocks = att.to_content_blocks().unwrap();
        let combined: String = blocks
            .iter()
            .filter_map(|b| match b {
                ContentBlock::Text(tb) => Some(tb.text.clone()),
                _ => None,
            })
            .collect();
        assert!(combined.contains("ToolAlpha"));
        assert!(combined.contains("ToolBeta"));
        assert!(combined.contains("available-deferred-tools"));
    }

    #[test]
    fn to_message_has_user_role() {
        let mut att = Attachments::new();
        att.system_reminder = Some("Hello".to_string());
        let msg = att.to_message().unwrap();
        assert_eq!(msg.role, Role::User);
        assert!(!msg.content.is_empty());
    }

    #[test]
    fn file_change_type_display() {
        assert_eq!(FileChangeType::Modified.to_string(), "modified");
        assert_eq!(FileChangeType::Created.to_string(), "created");
        assert_eq!(FileChangeType::Deleted.to_string(), "deleted");
    }

    // -----------------------------------------------------------------------
    // DateChangeDetector
    // -----------------------------------------------------------------------

    #[test]
    fn date_change_detector_no_change_returns_false() {
        let mut det = DateChangeDetector::new();
        // Same day — should return false (no change).
        assert!(!det.check(), "same day should not report a change");
    }

    #[test]
    fn date_change_detector_current_date_is_nonempty() {
        let det = DateChangeDetector::new();
        let date = det.current_date();
        // YYYY-MM-DD format: length should be 10
        assert_eq!(date.len(), 10, "date should be 10 chars, got: {}", date);
        assert!(date.contains('-'), "date should contain dashes");
    }
}
