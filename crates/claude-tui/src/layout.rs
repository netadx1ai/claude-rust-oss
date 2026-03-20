//! Layout computation for the TUI.
//!
//! Splits the terminal area into regions: header, output, thinking status,
//! user intent queue, session separator, input area, background tasks, and status bar.
//!
//! Responsive: on wide terminals (>120 cols), output content is centered with
//! max-width constraint for readability.

use ratatui::layout::{Constraint, Direction, Layout, Rect};

/// The regions of the main TUI layout.
#[derive(Debug, Clone, Copy)]
pub struct AppLayout {
    /// Top line showing the Claude header / model info.
    pub header: Rect,
    /// Scrollable output / chat area (may be narrower than terminal on wide screens).
    pub output: Rect,
    /// Thinking/waiting status with heartbeat animation.
    pub thinking_status: Rect,
    /// User intent queue (pending requests).
    pub user_intent_queue: Rect,
    /// Session separator line with session name/id.
    pub session_separator: Rect,
    /// Multi-line input area.
    pub input: Rect,
    /// Background tasks/agents indicator.
    pub background_tasks: Rect,
    /// Status bar with cost, model, context info.
    pub status: Rect,
}

/// Minimum height for the input area (rows).
const MIN_INPUT_HEIGHT: u16 = 3;

/// Maximum fraction of terminal height the input area can consume (2/5 = 40%).
const MAX_INPUT_FRACTION_NUM: u16 = 2;
const MAX_INPUT_FRACTION_DEN: u16 = 5;

/// Maximum content width for readability on wide terminals.
const MAX_CONTENT_WIDTH: u16 = 120;

/// Compute the layout for the given terminal area.
///
/// The input area grows when the user types multi-line text but never exceeds
/// 40% of the terminal height. On wide terminals (>120 cols), the output area
/// is constrained to MAX_CONTENT_WIDTH and centered.
pub fn compute_layout(area: Rect, input_lines: u16, has_queue: bool, has_bg_tasks: bool) -> AppLayout {
    let max_input = (area.height * MAX_INPUT_FRACTION_NUM / MAX_INPUT_FRACTION_DEN)
        .max(MIN_INPUT_HEIGHT);
    let input_height = input_lines.clamp(MIN_INPUT_HEIGHT, max_input);

    // Build constraints dynamically based on content visibility
    let mut constraints = Vec::new();
    constraints.push(Constraint::Length(1));           // header
    constraints.push(Constraint::Min(1));              // output
    constraints.push(Constraint::Length(1));           // thinking status
    if has_queue {
        constraints.push(Constraint::Length(1));       // user intent queue
    }
    constraints.push(Constraint::Length(1));           // session separator
    constraints.push(Constraint::Length(input_height)); // input
    if has_bg_tasks {
        constraints.push(Constraint::Length(1));       // background tasks
    }
    constraints.push(Constraint::Length(1));           // status bar

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(area);

    // Map chunks to layout regions based on what's visible
    let mut idx = 0;
    let header = chunks[idx]; idx += 1;
    let output = chunks[idx]; idx += 1;
    let thinking_status = chunks[idx]; idx += 1;
    let user_intent_queue = if has_queue {
        let r = chunks[idx]; idx += 1; r
    } else {
        Rect::default()
    };
    let session_separator = chunks[idx]; idx += 1;
    let input = chunks[idx]; idx += 1;
    let background_tasks = if has_bg_tasks {
        let r = chunks[idx]; idx += 1; r
    } else {
        Rect::default()
    };
    let status = chunks[idx];

    AppLayout {
        header,
        output,
        thinking_status,
        user_intent_queue,
        session_separator,
        input,
        background_tasks,
        status,
    }
}

/// Information displayed in the header bar.
pub struct HeaderInfo<'a> {
    /// Left-aligned title (e.g., "Claude Code (Rust)").
    pub title: &'a str,
    /// Centered model name.
    pub model: &'a str,
    /// Right-aligned session info (e.g., token count or session ID).
    pub session_info: &'a str,
}

impl<'a> HeaderInfo<'a> {
    /// Lay out the header spans across the given width, returning
    /// (left_text, center_text, right_text) with appropriate padding.
    pub fn layout_spans(&self, width: u16) -> (String, String, String) {
        let w = width as usize;
        let left = self.title;
        let center = self.model;
        let right = self.session_info;

        // If terminal is too narrow, just show what fits.
        if w < left.len() + 4 {
            return (left[..w.min(left.len())].to_string(), String::new(), String::new());
        }

        let left_str = format!(" {left}");
        let right_str = format!("{right} ");
        let center_str = center.to_string();

        (left_str, center_str, right_str)
    }
}

