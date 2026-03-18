//! Permission prompt dialog widget.
//!
//! Renders a centered popup asking the user to allow or deny a tool
//! invocation.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::{
    buffer::Buffer,
    layout::{Alignment, Constraint, Flex, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph, Widget, Wrap},
};

use crate::theme::ThemeColors;

/// The user's response to a permission prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionResponse {
    AllowOnce,
    AllowAlways,
    Deny,
    DenyAlways,
}

/// State for the permission dialog.
#[derive(Debug)]
pub struct PermissionState {
    /// Unique ID of the tool invocation.
    pub tool_id: String,
    /// Name of the tool requesting permission.
    pub tool_name: String,
    /// Human-readable description.
    pub description: String,
    /// Optional command being run.
    pub command: Option<String>,
    /// Optional file path being accessed.
    pub file_path: Option<String>,
    /// Currently highlighted button index (0..3).
    pub selected: usize,
    /// Whether to show the expanded explanation of WHY the tool needs permission.
    pub show_explanation: bool,
    /// Optional raw tool input JSON for detailed explanation view.
    pub tool_input_json: Option<String>,
    /// Optional matched permission rule description.
    pub matched_rule: Option<String>,
}

impl PermissionState {
    pub fn new(
        tool_id: String,
        tool_name: String,
        description: String,
        command: Option<String>,
        file_path: Option<String>,
    ) -> Self {
        Self {
            tool_id,
            tool_name,
            description,
            command,
            file_path,
            selected: 0,
            show_explanation: false,
            tool_input_json: None,
            matched_rule: None,
        }
    }

    /// Toggle the expanded explanation panel.
    pub fn toggle_explanation(&mut self) {
        self.show_explanation = !self.show_explanation;
    }

    /// Handle a key event. Returns `Some(response)` if the user made a choice.
    pub fn handle_key(&mut self, key: KeyEvent) -> Option<PermissionResponse> {
        match key.code {
            KeyCode::Enter => Some(self.current_response()),
            KeyCode::Esc => Some(PermissionResponse::Deny),
            KeyCode::Char('a') => Some(PermissionResponse::AllowAlways),
            KeyCode::Char('d') => Some(PermissionResponse::DenyAlways),
            KeyCode::Char('y') | KeyCode::Char('Y') => Some(PermissionResponse::AllowOnce),
            KeyCode::Char('n') | KeyCode::Char('N') => Some(PermissionResponse::Deny),
            KeyCode::Left | KeyCode::Char('h') => {
                self.selected = self.selected.saturating_sub(1);
                None
            }
            KeyCode::Right | KeyCode::Char('l') => {
                self.selected = (self.selected + 1).min(3);
                None
            }
            KeyCode::Tab => {
                self.selected = (self.selected + 1) % 4;
                None
            }
            _ => None,
        }
    }

    fn current_response(&self) -> PermissionResponse {
        match self.selected {
            0 => PermissionResponse::AllowOnce,
            1 => PermissionResponse::AllowAlways,
            2 => PermissionResponse::Deny,
            3 => PermissionResponse::DenyAlways,
            _ => PermissionResponse::Deny,
        }
    }

    /// Build the widget.
    pub fn widget<'a>(&'a self, colors: &ThemeColors) -> PermissionWidget<'a> {
        PermissionWidget {
            state: self,
            colors: colors.clone(),
        }
    }
}

/// Widget that renders the permission popup.
pub struct PermissionWidget<'a> {
    state: &'a PermissionState,
    colors: ThemeColors,
}

impl PermissionWidget<'_> {
    /// Compute a centered rect within `area`.
    fn centered_rect(area: Rect, width_pct: u16, height: u16) -> Rect {
        let popup_width = (area.width * width_pct / 100).min(80).max(40);
        let popup_height = height.min(area.height.saturating_sub(2));

        let vertical = Layout::vertical([Constraint::Length(popup_height)])
            .flex(Flex::Center)
            .split(area);

        let horizontal = Layout::horizontal([Constraint::Length(popup_width)])
            .flex(Flex::Center)
            .split(vertical[0]);

        horizontal[0]
    }
}

impl Widget for PermissionWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        // Compute required height.
        let mut content_lines = 4u16; // tool name + desc + blank + buttons
        if self.state.command.is_some() {
            content_lines += 1;
        }
        if self.state.file_path.is_some() {
            content_lines += 1;
        }
        // Extra lines for explanation panel.
        if self.state.show_explanation {
            content_lines += 3; // separator + header + at least one line
            if let Some(ref json) = self.state.tool_input_json {
                content_lines += json.lines().count() as u16 + 1;
            }
            if self.state.matched_rule.is_some() {
                content_lines += 2;
            }
            // Explanation text.
            content_lines += 3;
        } else {
            content_lines += 1; // hint line for Ctrl+E
        }
        let popup_height = content_lines + 4; // borders + padding

        let popup = Self::centered_rect(area, 60, popup_height);

        // Clear background.
        Clear.render(popup, buf);

        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(self.colors.permission_border))
            .title(" Permission Required ")
            .title_alignment(Alignment::Center);

        let inner = block.inner(popup);
        block.render(popup, buf);

        // Build content — match JS Claude Code layout:
        //   Claude wants to run a command
        //
        //   Bash
        //   $ npm install express
        //
        //   Allow this action?  [y] Yes  [n] No  [a] Always  [d] Deny always
        //
        //   (Enter to accept, Esc to deny)

        let mut lines: Vec<Line<'_>> = Vec::new();

        lines.push(Line::from(vec![
            Span::styled(
                "  Claude wants to run a command".to_string(),
                Style::default().fg(self.colors.fg),
            ),
        ]));

        lines.push(Line::raw(String::new()));

        // Tool name (bold).
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {}", self.state.tool_name),
                Style::default()
                    .fg(self.colors.tool_name)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));

        // Command with $ prefix, or file path, or description.
        if let Some(ref cmd) = self.state.command {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  $ {cmd}"),
                    Style::default().fg(self.colors.accent),
                ),
            ]));
        } else if let Some(ref path) = self.state.file_path {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {path}"),
                    Style::default().fg(self.colors.accent),
                ),
            ]));
        } else {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {}", self.state.description),
                    Style::default().fg(self.colors.dim),
                ),
            ]));
        }

        lines.push(Line::raw(String::new()));

        // Options row: [y] Yes  [n] No  [a] Always  [d] Deny always
        let buttons = [
            ("Yes", "y"),
            ("No", "n"),
            ("Always", "a"),
            ("Deny always", "d"),
        ];

        let mut btn_spans: Vec<Span<'_>> = Vec::new();
        btn_spans.push(Span::styled(
            "  Allow this action?  ".to_string(),
            Style::default().fg(self.colors.fg),
        ));
        for (i, (label, key)) in buttons.iter().enumerate() {
            if i > 0 {
                btn_spans.push(Span::raw("  "));
            }
            let style = if i == self.state.selected {
                Style::default()
                    .fg(self.colors.bg)
                    .bg(self.colors.accent)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(self.colors.fg)
            };
            btn_spans.push(Span::styled(format!("[{key}] {label}"), style));
        }
        lines.push(Line::from(btn_spans));

        lines.push(Line::raw(String::new()));
        lines.push(Line::from(vec![
            Span::styled(
                "  (Enter to accept, Esc to deny)".to_string(),
                Style::default().fg(self.colors.dim),
            ),
        ]));

        // Explanation panel.
        if self.state.show_explanation {
            lines.push(Line::raw(String::new()));
            lines.push(Line::styled(
                "\u{2500}".repeat(40),
                Style::default().fg(self.colors.dim),
            ));
            lines.push(Line::styled(
                "Explanation:",
                Style::default()
                    .fg(self.colors.permission)
                    .add_modifier(Modifier::BOLD),
            ));

            // Why the tool needs permission.
            let reason = match self.state.tool_name.to_lowercase().as_str() {
                "bash" | "shell" | "execute" | "run" => {
                    "This tool executes shell commands which could modify your system."
                }
                "write" | "writefile" | "write_file" | "create" => {
                    "This tool creates or overwrites files on disk."
                }
                "edit" | "editfile" | "edit_file" | "sed" | "replace" => {
                    "This tool modifies existing files on disk."
                }
                _ => "This tool performs an action that requires your approval.",
            };
            lines.push(Line::styled(
                reason.to_string(),
                Style::default().fg(self.colors.fg),
            ));

            // Tool input JSON.
            if let Some(ref json) = self.state.tool_input_json {
                lines.push(Line::raw(String::new()));
                lines.push(Line::styled(
                    "Tool input:",
                    Style::default()
                        .fg(self.colors.dim)
                        .add_modifier(Modifier::BOLD),
                ));
                for json_line in json.lines() {
                    lines.push(Line::styled(
                        format!("  {json_line}"),
                        Style::default().fg(self.colors.accent),
                    ));
                }
            }

            // Matched permission rule.
            if let Some(ref rule) = self.state.matched_rule {
                lines.push(Line::raw(String::new()));
                lines.push(Line::from(vec![
                    Span::styled(
                        "Matched rule: ",
                        Style::default()
                            .fg(self.colors.dim)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        rule.clone(),
                        Style::default().fg(self.colors.warning),
                    ),
                ]));
            }
        } else {
            lines.push(Line::styled(
                "  Ctrl+E: show explanation",
                Style::default().fg(self.colors.dim),
            ));
        }

        let paragraph = Paragraph::new(lines)
            .style(Style::default().fg(self.colors.fg))
            .wrap(Wrap { trim: false });

        paragraph.render(inner, buf);
    }
}
