//! Bottom panel widgets for the TUI.
//!
//! Includes thinking status, user intent queue, session separator,
//! background tasks indicator, and status bar.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};

use crate::theme::ThemeColors;

// ── Thinking Status with Heartbeat Animation ────────────────────────────────────

/// Slow heartbeat spinner frames (8 frames for smooth, slow animation).
pub const HEARTBEAT_FRAMES: &[char] = &[
    '⠸', // ⠸
    '⠴', // ⠴
    '⠦', // ⠦
    '⠧', // ⠧
    '⠇', // ⠇
    '⠏', // ⠏
    '⠋', // ⠋
    '⠙', // ⠙
];

/// Thinking status widget with slow heartbeat animation.
pub struct ThinkingStatusWidget<'a> {
    text: &'a str,
    spinner_frame: usize,
    colors: &'a ThemeColors,
}

impl Widget for ThinkingStatusWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let spinner_char = HEARTBEAT_FRAMES
            .get(self.spinner_frame)
            .copied()
            .unwrap_or(HEARTBEAT_FRAMES[0]);
        
        let content = format!(" {} {}", spinner_char, self.text);
        
        let paragraph = Paragraph::new(Line::from(vec![
            Span::styled(
                content,
                Style::default()
                    .fg(self.colors.spinner)
                    .add_modifier(Modifier::ITALIC),
            ),
        ]));
        paragraph.render(area, buf);
    }
}

impl<'a> ThinkingStatusWidget<'a> {
    pub fn new(text: &'a str, spinner_frame: usize, colors: &'a ThemeColors) -> Self {
        Self { text, spinner_frame, colors }
    }
}

// ── User Intent Queue ────────────────────────────────────────────────────────────

/// User intent queue widget showing pending requests.
pub struct UserIntentQueueWidget<'a> {
    queue: &'a [String],
    colors: &'a ThemeColors,
}

impl Widget for UserIntentQueueWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if self.queue.is_empty() {
            let paragraph = Paragraph::new(Line::from(vec![
                Span::styled(
                    "  (queue empty)".to_string(),
                    Style::default().fg(self.colors.dim),
                ),
            ]));
            paragraph.render(area, buf);
        } else {
            let queue_text = if self.queue.len() == 1 {
                format!(" ⏳ 1 request queued: {}", self.queue[0])
            } else {
                format!(" ⏳ {} requests queued: {}", self.queue.len(), self.queue.join(", "))
            };
            
            let paragraph = Paragraph::new(Line::from(vec![
                Span::styled(
                    queue_text,
                    Style::default().fg(self.colors.accent),
                ),
            ]));
            paragraph.render(area, buf);
        }
    }
}

impl<'a> UserIntentQueueWidget<'a> {
    pub fn new(queue: &'a [String], colors: &'a ThemeColors) -> Self {
        Self { queue, colors }
    }
}

// ── Session Separator ────────────────────────────────────────────────────────────

/// Session separator line widget.
pub struct SessionSeparatorWidget<'a> {
    session_name: &'a str,
    colors: &'a ThemeColors,
}

impl Widget for SessionSeparatorWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let width = area.width as usize;
        let session_text = if self.session_name.is_empty() {
            "session".to_string()
        } else {
            self.session_name.to_string()
        };
        
        let separator_len = width.saturating_sub(session_text.len() + 4);
        let left_sep = separator_len / 2;
        let right_sep = separator_len.saturating_sub(left_sep);
        
        let line_text = format!("{} {} {}", "─".repeat(left_sep), session_text, "─".repeat(right_sep));
        
        let paragraph = Paragraph::new(Line::from(vec![
            Span::styled(
                line_text,
                Style::default().fg(self.colors.border),
            ),
        ]));
        paragraph.render(area, buf);
    }
}

impl<'a> SessionSeparatorWidget<'a> {
    pub fn new(session_name: &'a str, colors: &'a ThemeColors) -> Self {
        Self { session_name, colors }
    }
}

// ── Background Tasks Indicator ──────────────────────────────────────────────────

/// Background tasks/agents indicator widget.
pub struct BackgroundTasksWidget<'a> {
    task_count: usize,
    colors: &'a ThemeColors,
}

impl Widget for BackgroundTasksWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let text = if self.task_count == 0 {
            "  No background tasks".to_string()
        } else if self.task_count == 1 {
            "  🤖 1 background agent running (Ctrl+Tab to show)".to_string()
        } else {
            format!("  🤖 {} background agents running (Ctrl+Tab to show)", self.task_count)
        };
        
        let paragraph = Paragraph::new(Line::from(vec![
            Span::styled(
                text,
                Style::default().fg(self.colors.dim),
            ),
        ]));
        paragraph.render(area, buf);
    }
}

impl<'a> BackgroundTasksWidget<'a> {
    pub fn new(task_count: usize, colors: &'a ThemeColors) -> Self {
        Self { task_count, colors }
    }
}

// ── Status Bar ──────────────────────────────────────────────────────────────────

/// Status bar widget with cost, model, and context info.
pub struct StatusBarWidget<'a> {
    yolo_mode: bool,
    model: &'a str,
    total_cost: f64,
    context_used_percent: f64,
    colors: &'a ThemeColors,
}

impl Widget for StatusBarWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let width = area.width as usize;
        
        // Build status parts
        let yolo_text = if self.yolo_mode {
            "⚡ YOLO mode (Shift+Tab)"
        } else {
            ""
        };
        
        let model_text = format!("| {}", self.model);
        let cost_text = format!("| Total  ${:.4}", self.total_cost);
        let context_text = format!("|  {:.1}% context used", self.context_used_percent);
        
        // Calculate positions for right-aligned items
        let right_content = format!("{}{}{}", model_text, cost_text, context_text);
        let right_len = right_content.len();
        
        // Build the line with left and right parts
        let mut spans = Vec::new();
        
        if !yolo_text.is_empty() {
            spans.push(Span::styled(
                format!(" {} ", yolo_text),
                Style::default().fg(self.colors.accent).add_modifier(Modifier::BOLD),
            ));
        }
        
        // Fill space
        let fill_len = width.saturating_sub(right_len + yolo_text.len() + 4);
        if fill_len > 0 {
            spans.push(Span::raw(" ".repeat(fill_len)));
        }
        
        // Right-aligned content
        spans.push(Span::styled(
            right_content,
            Style::default().fg(self.colors.dim),
        ));
        
        let paragraph = Paragraph::new(Line::from(spans));
        paragraph.render(area, buf);
    }
}

impl<'a> StatusBarWidget<'a> {
    pub fn new(
        yolo_mode: bool,
        model: &'a str,
        total_cost: f64,
        context_used_percent: f64,
        colors: &'a ThemeColors,
    ) -> Self {
        Self {
            yolo_mode,
            model,
            total_cost,
            context_used_percent,
            colors,
        }
    }
}
