//! Diff view widget for displaying file edits.

use similar::{ChangeTag, TextDiff};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Widget, Wrap},
};

use crate::theme::ThemeColors;

/// A unified diff for a single file.
#[derive(Debug, Clone)]
pub struct FileDiff {
    /// Path to the file being modified.
    pub file_path: String,
    /// Original file content (empty string for new files).
    pub old_content: String,
    /// New file content.
    pub new_content: String,
}

impl FileDiff {
    pub fn new(file_path: impl Into<String>, old: impl Into<String>, new: impl Into<String>) -> Self {
        Self {
            file_path: file_path.into(),
            old_content: old.into(),
            new_content: new.into(),
        }
    }

    /// Build the ratatui widget.
    pub fn widget<'a>(&'a self, colors: &ThemeColors) -> DiffWidget<'a> {
        DiffWidget {
            diff: self,
            colors: colors.clone(),
        }
    }
}

/// Widget that renders a unified diff view.
pub struct DiffWidget<'a> {
    diff: &'a FileDiff,
    colors: ThemeColors,
}

impl DiffWidget<'_> {
    pub fn build_lines(&self) -> Vec<Line<'static>> {
        let mut lines: Vec<Line<'static>> = Vec::new();

        // File header.
        lines.push(Line::from(vec![
            Span::styled(
                format!("--- {}", self.diff.file_path),
                Style::default()
                    .fg(self.colors.diff_del)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled(
                format!("+++ {}", self.diff.file_path),
                Style::default()
                    .fg(self.colors.diff_add)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));

        // Compute diff.
        let text_diff = TextDiff::from_lines(&self.diff.old_content, &self.diff.new_content);

        for change in text_diff.iter_all_changes() {
            let (sign, color) = match change.tag() {
                ChangeTag::Delete => ("-", self.colors.diff_del),
                ChangeTag::Insert => ("+", self.colors.diff_add),
                ChangeTag::Equal => (" ", self.colors.dim),
            };

            let text = change.as_str().unwrap_or("");
            // Strip trailing newline for display.
            let text = text.strip_suffix('\n').unwrap_or(text);

            lines.push(Line::styled(
                format!("{sign}{text}"),
                Style::default().fg(color),
            ));
        }

        lines
    }
}

impl Widget for DiffWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let block = Block::default()
            .borders(Borders::TOP)
            .border_style(Style::default().fg(self.colors.dim))
            .title(format!(" {} ", self.diff.file_path));

        let inner = block.inner(area);
        block.render(area, buf);

        let lines = self.build_lines();
        let paragraph = Paragraph::new(lines)
            .wrap(Wrap { trim: false });

        paragraph.render(inner, buf);
    }
}
