//! Layout computation for the TUI.
//!
//! Splits the terminal area into five regions: header, output, separator,
//! status bar, and input area. The input area dynamically resizes based on
//! content (min 3 lines, max 40% of terminal height).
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
    /// Single-line separator between output and input.
    pub separator: Rect,
    /// Single-line status bar.
    pub status: Rect,
    /// Multi-line input area at the bottom.
    pub input: Rect,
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
pub fn compute_layout(area: Rect, input_lines: u16) -> AppLayout {
    let max_input = (area.height * MAX_INPUT_FRACTION_NUM / MAX_INPUT_FRACTION_DEN)
        .max(MIN_INPUT_HEIGHT);
    let input_height = input_lines.clamp(MIN_INPUT_HEIGHT, max_input);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),           // header
            Constraint::Min(1),              // output
            Constraint::Length(1),           // separator
            Constraint::Length(1),           // status
            Constraint::Length(input_height), // input
        ])
        .split(area);

    // On wide terminals, center the output area with max-width.
    let output = if chunks[1].width > MAX_CONTENT_WIDTH {
        let padding = (chunks[1].width - MAX_CONTENT_WIDTH) / 2;
        Rect::new(
            chunks[1].x + padding,
            chunks[1].y,
            MAX_CONTENT_WIDTH,
            chunks[1].height,
        )
    } else {
        chunks[1]
    };

    AppLayout {
        header: chunks[0],
        output,
        separator: chunks[2],
        status: chunks[3],
        input: chunks[4],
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

