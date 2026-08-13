//! System-reminder injection for contextual information.
//!
//! This module builds the `<system-reminder>` block that is injected
//! into the conversation, containing CLAUDE.md content, git status,
//! current date, and other dynamic context.

use claude_config::{ClaudeMdFile, ClaudeMdType};

/// Build the full system-reminder block.
///
/// This produces the `<system-reminder>...</system-reminder>` XML block
/// that is injected as context into the conversation.
///
/// When `memory_mode` is `Memorix`, `AutoMem` and `TeamMem` files are skipped
/// because their content is injected per-turn via the memory backend instead.
pub fn build_system_reminder(
    claude_md_files: &[ClaudeMdFile],
    git_status: Option<&str>,
    current_date: &str,
) -> String {
    build_system_reminder_with_options(claude_md_files, git_status, current_date, crate::builder::MemoryMode::File)
}

/// Build system-reminder with memory mode awareness.
pub fn build_system_reminder_with_options(
    claude_md_files: &[ClaudeMdFile],
    git_status: Option<&str>,
    current_date: &str,
    memory_mode: crate::builder::MemoryMode,
) -> String {
    let mut parts = Vec::new();

    // CLAUDE.md content
    for md_file in claude_md_files {
        // When memorix is active, skip AutoMem and TeamMem — they're injected per-turn.
        if memory_mode == crate::builder::MemoryMode::Memorix
            && matches!(md_file.file_type, ClaudeMdType::AutoMem | ClaudeMdType::TeamMem)
        {
            continue;
        }
        let label = match md_file.file_type {
            ClaudeMdType::User => {
                format!(
                    "Contents of {} (user's private global instructions for all projects):",
                    md_file.path.display()
                )
            }
            ClaudeMdType::Project => {
                format!(
                    "Contents of {} (project instructions, checked into the codebase):",
                    md_file.path.display()
                )
            }
            ClaudeMdType::Local => {
                format!(
                    "Contents of {} (local override instructions):",
                    md_file.path.display()
                )
            }
            ClaudeMdType::Managed => {
                format!(
                    "Contents of {} (managed/enterprise instructions):",
                    md_file.path.display()
                )
            }
            ClaudeMdType::AutoMem => {
                format!(
                    "Contents of {} (auto-memory):",
                    md_file.path.display()
                )
            }
            ClaudeMdType::TeamMem => {
                format!(
                    "Contents of {} (team memory):",
                    md_file.path.display()
                )
            }
        };

        parts.push(format!("# claudeMd\n{}\n\n{}", label, md_file.content));
    }

    // Git status
    if let Some(status) = git_status {
        parts.push(format!("# gitStatus\n{}", status));
    }

    // Current date
    parts.push(format!("# currentDate\nToday's date is {}.", current_date));

    // Assemble the reminder block
    let inner = parts.join("\n\n");

    // Wrap in the important instruction
    format!(
        "<system-reminder>\nAs you answer the user's questions, you can use the following context:\n{}\n\n      IMPORTANT: this context may or may not be relevant to your tasks. You should not respond to this context unless it is highly relevant to your task.\n</system-reminder>",
        inner
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn project_md(path: &str, content: &str) -> ClaudeMdFile {
        ClaudeMdFile {
            path: PathBuf::from(path),
            content: content.to_string(),
            raw_content: content.to_string(),
            file_type: ClaudeMdType::Project,
            priority: 0,
        }
    }

    fn user_md(path: &str, content: &str) -> ClaudeMdFile {
        ClaudeMdFile {
            path: PathBuf::from(path),
            content: content.to_string(),
            raw_content: content.to_string(),
            file_type: ClaudeMdType::User,
            priority: 0,
        }
    }

    // --- build_system_reminder ---

    #[test]
    fn build_system_reminder_wraps_in_tags() {
        let result = build_system_reminder(&[], None, "2026-03-18");
        assert!(
            result.starts_with("<system-reminder>"),
            "should start with <system-reminder>"
        );
        assert!(
            result.ends_with("</system-reminder>"),
            "should end with </system-reminder>"
        );
    }

    #[test]
    fn build_system_reminder_includes_date() {
        let result = build_system_reminder(&[], None, "2026-03-18");
        assert!(result.contains("2026-03-18"));
    }

    #[test]
    fn build_system_reminder_date_is_formatted_with_label() {
        let result = build_system_reminder(&[], None, "2026-03-18");
        assert!(result.contains("# currentDate"), "should have currentDate header");
        assert!(result.contains("Today's date is"), "should say Today's date is");
    }

    #[test]
    fn build_system_reminder_includes_claude_md_content() {
        let files = vec![ClaudeMdFile {
            path: PathBuf::from("/project/CLAUDE.md"),
            content: "Test instructions here".to_string(),
            raw_content: "Test instructions here".to_string(),
            file_type: ClaudeMdType::Project,
            priority: 0,
        }];
        let result = build_system_reminder(&files, None, "2026-03-18");
        assert!(result.contains("Test instructions here"));
        assert!(result.contains("project instructions"));
    }

    #[test]
    fn build_system_reminder_includes_git_status() {
        let result = build_system_reminder(&[], Some("On branch main"), "2026-03-18");
        assert!(result.contains("On branch main"));
        assert!(result.contains("# gitStatus"));
    }

    #[test]
    fn build_system_reminder_no_git_status_omits_git_section() {
        let result = build_system_reminder(&[], None, "2026-03-18");
        assert!(!result.contains("# gitStatus"), "gitStatus header should be absent when git_status is None");
    }

    #[test]
    fn build_system_reminder_user_md_labels_correctly() {
        let files = vec![user_md("/home/user/.claude/CLAUDE.md", "User prefs here.")];
        let result = build_system_reminder(&files, None, "2026-03-18");
        assert!(result.contains("User prefs here."), "user md content should appear");
        assert!(result.contains("user's private global instructions"), "user md label should say private global");
    }

    #[test]
    fn build_system_reminder_contains_important_instruction() {
        let result = build_system_reminder(&[], None, "2026-03-18");
        assert!(result.contains("IMPORTANT"), "should contain an IMPORTANT instruction");
    }

    #[test]
    fn build_system_reminder_multiple_claude_md_files_all_appear() {
        let files = vec![
            project_md("/project/CLAUDE.md", "Project instructions."),
            user_md("/home/user/.claude/CLAUDE.md", "User instructions."),
        ];
        let result = build_system_reminder(&files, None, "2026-03-18");
        assert!(result.contains("Project instructions."), "project md should appear");
        assert!(result.contains("User instructions."), "user md should appear");
    }

    #[test]
    fn build_system_reminder_minimal_call_is_valid() {
        // No CLAUDE.md files, no git status — should not panic, should produce valid output.
        let result = build_system_reminder(&[], None, "2025-01-01");
        assert!(!result.is_empty());
        assert!(result.contains("2025-01-01"));
    }

    #[test]
    fn build_system_reminder_local_md_labels_correctly() {
        let files = vec![ClaudeMdFile {
            path: PathBuf::from("/project/.claude/CLAUDE.md"),
            content: "Local override content.".to_string(),
            raw_content: "Local override content.".to_string(),
            file_type: ClaudeMdType::Local,
            priority: 0,
        }];
        let result = build_system_reminder(&files, None, "2026-03-18");
        assert!(result.contains("Local override content."));
        assert!(result.contains("local override instructions"), "local md should have correct label");
    }

    // --- combine_claude_md_content ---

    #[test]
    fn combine_claude_md_content_joins_files() {
        let files = vec![
            ClaudeMdFile {
                path: PathBuf::from("/a/CLAUDE.md"),
                content: "Content A".to_string(),
                raw_content: "Content A".to_string(),
                file_type: ClaudeMdType::User,
                priority: 0,
            },
            ClaudeMdFile {
                path: PathBuf::from("/b/CLAUDE.md"),
                content: "Content B".to_string(),
                raw_content: "Content B".to_string(),
                file_type: ClaudeMdType::Project,
                priority: 1,
            },
        ];
        let result = combine_claude_md_content(&files);
        assert!(result.contains("Content A"));
        assert!(result.contains("Content B"));
    }

    #[test]
    fn combine_claude_md_content_empty_list_returns_empty() {
        let result = combine_claude_md_content(&[]);
        assert!(result.is_empty(), "combining no files should return empty string");
    }

    #[test]
    fn combine_claude_md_content_single_file_no_separator() {
        let files = vec![project_md("/project/CLAUDE.md", "Only content.")];
        let result = combine_claude_md_content(&files);
        assert!(result.contains("Only content."));
    }

    #[test]
    fn combine_claude_md_content_includes_file_paths() {
        let files = vec![project_md("/my/special/path/CLAUDE.md", "content here")];
        let result = combine_claude_md_content(&files);
        assert!(result.contains("/my/special/path/CLAUDE.md"), "should include the file path");
    }
}

/// Assemble CLAUDE.md content from loaded files into a combined string.
///
/// This is used for contexts where the full structured data is not needed,
/// just the combined text.
pub fn combine_claude_md_content(files: &[ClaudeMdFile]) -> String {
    files
        .iter()
        .map(|f| {
            format!(
                "# From {}\n\n{}",
                f.path.display(), f.content
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n---\n\n")
}
