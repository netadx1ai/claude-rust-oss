//! Transcript view overlay — shows all messages in the session as a condensed list.
//!
//! Toggled with Ctrl+O. Renders as a full-screen overlay with scrollable
//! message list. Enter expands a message to full content, q/Esc closes.

use ratatui::{
    buffer::Buffer,
    layout::{Alignment, Constraint, Flex, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState, StatefulWidget, Widget, Wrap},
};

use crate::output::Message;
use crate::theme::ThemeColors;

/// A single entry in the transcript list.
#[derive(Debug, Clone)]
pub struct TranscriptEntry {
    /// Role label: "user", "assistant", "tool", or "system".
    pub role: String,
    /// First ~100 chars of the message for the condensed list.
    pub preview: String,
    /// Timestamp string (or turn index).
    pub timestamp: String,
    /// Full content of the message.
    pub full_content: String,
}

impl TranscriptEntry {
    /// Build a transcript entry from a [`Message`].
    pub fn from_message(msg: &Message, index: usize) -> Self {
        let (role, full_content) = match msg {
            Message::User(text) => ("user".to_string(), text.clone()),
            Message::Assistant(text) => ("assistant".to_string(), text.clone()),
            Message::ToolUse { tool_name, description, .. } => {
                ("tool".to_string(), format!("[{tool_name}] {description}"))
            }
            Message::ToolResult { tool_name, output, is_error, .. } => {
                let prefix = if *is_error { "Error: " } else { "" };
                let name = if tool_name.is_empty() { "tool" } else { tool_name.as_str() };
                ("tool".to_string(), format!("[{name}] {prefix}{output}"))
            }
            Message::System(text) => ("system".to_string(), text.clone()),
            Message::ToolProgress { tool_name, description, .. } => {
                ("tool".to_string(), format!("[{tool_name}] {description} (in progress)"))
            }
            Message::Thinking { text, .. } => {
                ("thinking".to_string(), text.clone())
            }
            Message::ThinkingProgress { text, .. } => {
                ("thinking".to_string(), text.clone())
            }
            Message::Waiting { .. } => {
                ("system".to_string(), "Waiting for response...".to_string())
            }
            Message::Image { media_type, data } => {
                ("image".to_string(), format!("[image/{media_type} {} bytes]", data.len()))
            }
        };

        let preview = if full_content.len() > 100 {
            format!("{}...", &full_content[..97])
        } else {
            full_content.clone()
        };
        // Replace newlines in preview with spaces for single-line display.
        let preview = preview.replace('\n', " ");

        Self {
            role,
            preview,
            timestamp: format!("#{}", index + 1),
            full_content,
        }
    }
}

/// State for the transcript overlay.
#[derive(Debug)]
pub struct TranscriptState {
    /// All transcript entries built from the message list.
    pub messages: Vec<TranscriptEntry>,
    /// Scroll offset for the list view.
    pub scroll: u16,
    /// Currently selected entry index, if any.
    pub selected: Option<usize>,
    /// Whether an entry is expanded (showing full content).
    pub expanded: bool,
    /// Scroll offset within the expanded view.
    pub expanded_scroll: u16,
}

impl TranscriptState {
    /// Build transcript state from the output message list.
    pub fn from_messages(messages: &[Message]) -> Self {
        let entries: Vec<TranscriptEntry> = messages
            .iter()
            .enumerate()
            .map(|(i, m)| TranscriptEntry::from_message(m, i))
            .collect();
        let selected = if entries.is_empty() { None } else { Some(0) };
        Self {
            messages: entries,
            scroll: 0,
            selected,
            expanded: false,
            expanded_scroll: 0,
        }
    }

    /// Move selection up.
    pub fn select_up(&mut self) {
        if self.expanded {
            self.expanded_scroll = self.expanded_scroll.saturating_sub(3);
            return;
        }
        if let Some(sel) = self.selected {
            if sel > 0 {
                self.selected = Some(sel - 1);
                // Scroll up if selection goes above visible area.
                if (sel as u16).saturating_sub(1) < self.scroll {
                    self.scroll = self.scroll.saturating_sub(1);
                }
            }
        }
    }

    /// Move selection down.
    pub fn select_down(&mut self) {
        if self.expanded {
            self.expanded_scroll = self.expanded_scroll.saturating_add(3);
            return;
        }
        if let Some(sel) = self.selected {
            if sel + 1 < self.messages.len() {
                self.selected = Some(sel + 1);
            }
        }
    }

    /// Toggle expanded view for the selected message.
    pub fn toggle_expand(&mut self) {
        if self.expanded {
            self.expanded = false;
            self.expanded_scroll = 0;
        } else if self.selected.is_some() {
            self.expanded = true;
            self.expanded_scroll = 0;
        }
    }

    /// Build the widget.
    pub fn widget<'a>(&'a self, colors: &ThemeColors) -> TranscriptWidget<'a> {
        TranscriptWidget {
            state: self,
            colors: colors.clone(),
        }
    }
}

/// Widget that renders the transcript overlay.
pub struct TranscriptWidget<'a> {
    state: &'a TranscriptState,
    colors: ThemeColors,
}

impl Widget for TranscriptWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        // Use nearly full screen.
        let popup_width = area.width.saturating_sub(4).max(20);
        let popup_height = area.height.saturating_sub(4).max(6);

        let vertical = Layout::vertical([Constraint::Length(popup_height)])
            .flex(Flex::Center)
            .split(area);
        let horizontal = Layout::horizontal([Constraint::Length(popup_width)])
            .flex(Flex::Center)
            .split(vertical[0]);
        let popup = horizontal[0];

        Clear.render(popup, buf);

        let title = if self.state.expanded {
            " Transcript - Message Detail (q/Esc: back) "
        } else {
            " Transcript (Ctrl+O: close, Enter: expand) "
        };

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(self.colors.border_focused))
            .title(title)
            .title_alignment(Alignment::Center);

        let inner = block.inner(popup);
        block.render(popup, buf);

        if self.state.expanded {
            self.render_expanded(inner, buf);
        } else {
            self.render_list(inner, buf);
        }
    }
}

impl TranscriptWidget<'_> {
    fn render_list(&self, area: Rect, buf: &mut Buffer) {
        if self.state.messages.is_empty() {
            let empty = Paragraph::new("No messages yet.")
                .style(Style::default().fg(self.colors.dim));
            empty.render(area, buf);
            return;
        }

        let mut lines: Vec<Line<'static>> = Vec::new();

        for (i, entry) in self.state.messages.iter().enumerate() {
            let is_selected = self.state.selected == Some(i);
            let marker = if is_selected { "> " } else { "  " };

            let role_color = match entry.role.as_str() {
                "user" => self.colors.user_msg,
                "assistant" => self.colors.assistant_msg,
                "tool" => self.colors.tool_name,
                _ => self.colors.dim,
            };

            let style = if is_selected {
                Style::default()
                    .fg(self.colors.selection_fg)
                    .bg(self.colors.selection_bg)
            } else {
                Style::default().fg(self.colors.fg)
            };

            lines.push(Line::from(vec![
                Span::styled(marker.to_string(), style),
                Span::styled(
                    format!("{:<5}", entry.timestamp),
                    Style::default().fg(self.colors.dim),
                ),
                Span::styled(
                    format!("[{:<9}] ", entry.role),
                    Style::default().fg(role_color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(entry.preview.clone(), style),
            ]));
        }

        let total_lines = lines.len() as u16;
        let max_scroll = total_lines.saturating_sub(area.height);
        let scroll = self.state.scroll.min(max_scroll);

        let paragraph = Paragraph::new(lines)
            .style(Style::default().fg(self.colors.fg))
            .scroll((scroll, 0));

        paragraph.render(area, buf);

        // Scrollbar.
        if total_lines > area.height {
            let mut scrollbar_state = ScrollbarState::new(total_lines as usize)
                .position(scroll as usize)
                .viewport_content_length(area.height as usize);
            let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .begin_symbol(None)
                .end_symbol(None);
            scrollbar.render(area, buf, &mut scrollbar_state);
        }
    }

    fn render_expanded(&self, area: Rect, buf: &mut Buffer) {
        let Some(idx) = self.state.selected else {
            return;
        };
        let Some(entry) = self.state.messages.get(idx) else {
            return;
        };

        let mut lines: Vec<Line<'static>> = Vec::new();

        // Header.
        lines.push(Line::from(vec![
            Span::styled(
                format!("{} ", entry.timestamp),
                Style::default().fg(self.colors.dim),
            ),
            Span::styled(
                format!("[{}]", entry.role),
                Style::default().fg(self.colors.accent).add_modifier(Modifier::BOLD),
            ),
        ]));
        lines.push(Line::raw(String::new()));

        // Full content.
        for line in entry.full_content.lines() {
            lines.push(Line::raw(line.to_string()));
        }

        let total_lines = lines.len() as u16;
        let max_scroll = total_lines.saturating_sub(area.height);
        let scroll = self.state.expanded_scroll.min(max_scroll);

        let paragraph = Paragraph::new(lines)
            .style(Style::default().fg(self.colors.fg))
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0));

        paragraph.render(area, buf);

        if total_lines > area.height {
            let mut scrollbar_state = ScrollbarState::new(total_lines as usize)
                .position(scroll as usize)
                .viewport_content_length(area.height as usize);
            let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .begin_symbol(None)
                .end_symbol(None);
            scrollbar.render(area, buf, &mut scrollbar_state);
        }
    }
}
