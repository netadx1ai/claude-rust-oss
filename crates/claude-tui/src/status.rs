//! Status bar widget at the bottom of the TUI.

use std::time::Instant;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::Widget,
};

use crate::app::AppMode;
use crate::theme::ThemeColors;

/// State backing the status bar display.
#[derive(Debug, Clone)]
pub struct StatusState {
    /// Currently active model name.
    pub model: String,
    /// Total input tokens consumed (cumulative).
    pub input_tokens: u64,
    /// Total output tokens consumed (cumulative).
    pub output_tokens: u64,
    /// Cumulative cost in USD.
    pub cost_usd: f64,
    /// Input tokens for the last turn only.
    pub last_input_tokens: u64,
    /// Output tokens for the last turn only.
    pub last_output_tokens: u64,
    /// Cumulative session cost in USD (alias kept separate for clarity).
    pub total_cost_usd: f64,
    /// Time to first token for the last turn, in milliseconds.
    pub ttft_ms: Option<u64>,
    /// Short session identifier (e.g. first 8 chars of UUID).
    pub session_id: String,
    /// Transient hint message (e.g. "copy mode ON"). Suppresses other fields while set.
    pub hint: Option<String>,
    /// Current application mode.
    pub mode: AppMode,
    /// Spinner frame index (cycles 0..N).
    pub spinner_frame: usize,
    /// Temporary flash message with expiry timestamp.
    pub flash_message: Option<(String, Instant)>,
}

/// Duration in seconds before a flash message expires.
const FLASH_DURATION_SECS: u64 = 3;

impl Default for StatusState {
    fn default() -> Self {
        Self {
            model: String::from("claude"),
            input_tokens: 0,
            output_tokens: 0,
            cost_usd: 0.0,
            last_input_tokens: 0,
            last_output_tokens: 0,
            total_cost_usd: 0.0,
            ttft_ms: None,
            session_id: String::new(),
            hint: None,
            mode: AppMode::Input,
            spinner_frame: 0,
            flash_message: None,
        }
    }
}

impl StatusState {
    /// Advance the spinner by one tick. Returns `true` if visual state changed.
    pub fn tick(&mut self) -> bool {
        self.spinner_frame = (self.spinner_frame + 1) % SPINNER_FRAMES.len();
        // Expire flash messages after FLASH_DURATION_SECS.
        if let Some((_, created)) = &self.flash_message {
            if created.elapsed().as_secs() >= FLASH_DURATION_SECS {
                self.flash_message = None;
                return true; // Visual state changed — need redraw
            }
        }
        false
    }

    /// Set a flash message that will auto-expire after 3 seconds.
    pub fn set_flash(&mut self, msg: impl Into<String>) {
        self.flash_message = Some((msg.into(), Instant::now()));
    }

    /// Check and expire flash message. Returns true if flash is still active.
    pub fn has_flash(&self) -> bool {
        if let Some((_, created)) = &self.flash_message {
            created.elapsed().as_secs() < FLASH_DURATION_SECS
        } else {
            false
        }
    }

    /// Build the widget.
    pub fn widget<'a>(&'a self, colors: &ThemeColors) -> StatusWidget<'a> {
        StatusWidget {
            state: self,
            colors: colors.clone(),
        }
    }
}

const SPINNER_FRAMES: &[&str] = &["\u{280B}", "\u{2819}", "\u{2839}", "\u{2838}", "\u{283C}", "\u{2834}", "\u{2826}", "\u{2827}", "\u{2807}", "\u{280F}"];

/// Widget rendering the status bar.
pub struct StatusWidget<'a> {
    state: &'a StatusState,
    colors: ThemeColors,
}

impl Widget for StatusWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.height == 0 {
            return;
        }

        // Fill background.
        for x in area.x..area.x + area.width {
            buf[(x, area.y)]
                .set_style(Style::default().bg(self.colors.status_bg).fg(self.colors.status_fg));
        }

        // If there is a transient hint, show it prominently and suppress other fields.
        if let Some(ref hint) = self.state.hint {
            let hint_line = Line::from(vec![
                Span::styled(
                    format!(" {hint} "),
                    Style::default()
                        .fg(Color::Yellow)
                        .bg(self.colors.status_bg)
                        .add_modifier(Modifier::BOLD),
                ),
            ]);
            buf.set_line(area.x, area.y, &hint_line, area.width);
            return;
        }

        // If there is an active flash message, show it instead of normal status.
        if let Some((ref msg, ref created)) = self.state.flash_message {
            if created.elapsed().as_secs() < FLASH_DURATION_SECS {
                let flash_line = Line::from(vec![
                    Span::styled(
                        format!(" {msg} "),
                        Style::default()
                            .fg(self.colors.warning)
                            .bg(self.colors.status_bg)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]);
                buf.set_line(area.x, area.y, &flash_line, area.width);
                return;
            }
        }

        let mut spans: Vec<Span<'_>> = Vec::new();

        // Model name.
        spans.push(Span::styled(
            format!(" {} ", self.state.model),
            Style::default()
                .fg(self.colors.status_fg)
                .bg(self.colors.status_bg)
                .add_modifier(Modifier::BOLD),
        ));

        spans.push(Span::styled(
            " | ",
            Style::default()
                .fg(self.colors.dim)
                .bg(self.colors.status_bg),
        ));

        // Tokens: cumulative (↑in ↓out) plus per-turn if different.
        let token_str = if self.state.last_input_tokens > 0 || self.state.last_output_tokens > 0 {
            format!(
                "\u{2191}{} \u{2193}{} (+\u{2191}{} +\u{2193}{})",
                self.state.input_tokens,
                self.state.output_tokens,
                self.state.last_input_tokens,
                self.state.last_output_tokens,
            )
        } else {
            format!("\u{2191}{} \u{2193}{}", self.state.input_tokens, self.state.output_tokens)
        };
        spans.push(Span::styled(
            token_str,
            Style::default()
                .fg(self.colors.status_fg)
                .bg(self.colors.status_bg),
        ));

        spans.push(Span::styled(
            " | ",
            Style::default()
                .fg(self.colors.dim)
                .bg(self.colors.status_bg),
        ));

        // Cost (cumulative session cost, dim color).
        let cost = if self.state.total_cost_usd > 0.0 {
            self.state.total_cost_usd
        } else {
            self.state.cost_usd
        };
        spans.push(Span::styled(
            format!("${:.4}", cost),
            Style::default()
                .fg(self.colors.dim)
                .bg(self.colors.status_bg),
        ));

        // TTFT — time to first token from last turn.
        if let Some(ttft) = self.state.ttft_ms {
            spans.push(Span::styled(
                format!(" ttft:{}ms", ttft),
                Style::default()
                    .fg(self.colors.dim)
                    .bg(self.colors.status_bg),
            ));
        }

        // Session ID (short hash) — shown when non-empty.
        if !self.state.session_id.is_empty() {
            let short = if self.state.session_id.len() > 8 {
                &self.state.session_id[..8]
            } else {
                &self.state.session_id
            };
            spans.push(Span::styled(
                format!(" #{short}"),
                Style::default()
                    .fg(self.colors.dim)
                    .bg(self.colors.status_bg),
            ));
        }

        // 529 overload indicator.
        let count_529 = claude_api::retry::get_529_count();
        if count_529 > 0 {
            spans.push(Span::styled(
                " | ",
                Style::default()
                    .fg(self.colors.dim)
                    .bg(self.colors.status_bg),
            ));
            spans.push(Span::styled(
                format!(" \u{26a0} {}x529", count_529),
                Style::default()
                    .fg(Color::Yellow)
                    .bg(self.colors.status_bg)
                    .add_modifier(Modifier::BOLD),
            ));
        }

        // Mode indicator.
        let mode_str = match self.state.mode {
            AppMode::Input => "",
            AppMode::Streaming => {
                // Show spinner.
                SPINNER_FRAMES[self.state.spinner_frame]
            }
            AppMode::PermissionPrompt => " [PERMISSION]",
            AppMode::ToolExecution => " [TOOL]",
            AppMode::Settings => " [SETTINGS]",
            AppMode::ModelPicker => " [MODEL]",
            AppMode::DiffDialog => " [DIFF]",
            AppMode::ThemePicker => " [THEME]",
            AppMode::HistorySearch => " [SEARCH]",
            AppMode::TodoPanel => " [TODOS]",
            AppMode::Transcript => " [TRANSCRIPT]",
            AppMode::Autocomplete => "",
            AppMode::UserQuestionPrompt => " [QUESTION]",
        };

        if !mode_str.is_empty() {
            spans.push(Span::styled(
                " | ",
                Style::default()
                    .fg(self.colors.dim)
                    .bg(self.colors.status_bg),
            ));

            let mode_color = match self.state.mode {
                AppMode::Streaming => self.colors.spinner,
                AppMode::PermissionPrompt => self.colors.permission_border,
                AppMode::ToolExecution => self.colors.tool_name,
                AppMode::ModelPicker => self.colors.accent,
                AppMode::DiffDialog => self.colors.diff_add,
                AppMode::ThemePicker => self.colors.accent,
                AppMode::HistorySearch => self.colors.accent,
                AppMode::TodoPanel => self.colors.warning,
                _ => self.colors.status_fg,
            };

            spans.push(Span::styled(
                mode_str.to_string(),
                Style::default()
                    .fg(mode_color)
                    .bg(self.colors.status_bg),
            ));
        }

        let line = Line::from(spans);
        buf.set_line(area.x, area.y, &line, area.width);
    }
}
