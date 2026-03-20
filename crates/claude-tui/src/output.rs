//! Scrollable output / chat display widget.
//!
//! Renders the conversation as a vertical list of messages with basic
//! markdown formatting for assistant text and tool-specific rendering for
//! different tool types (Bash, Read/Edit/Write, Glob/Grep, Agent, etc.).

use pulldown_cmark::{CodeBlockKind, Event as MdEvent, Options, Parser, Tag, TagEnd};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState, StatefulWidget, Widget, Wrap},
};
use serde_json;
use similar::{ChangeTag, TextDiff};
use std::sync::OnceLock;
use unicode_width::UnicodeWidthStr;
use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

use crate::theme::ThemeColors;

fn syntax_set() -> &'static SyntaxSet {
    static SYNTAX_SET: OnceLock<SyntaxSet> = OnceLock::new();
    SYNTAX_SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

fn theme_set() -> &'static ThemeSet {
    static THEME_SET: OnceLock<ThemeSet> = OnceLock::new();
    THEME_SET.get_or_init(ThemeSet::load_defaults)
}

/// Convert a syntect foreground color to a ratatui `Color`.
fn syntect_color_to_ratatui(c: syntect::highlighting::Color) -> Color {
    Color::Rgb(c.r, c.g, c.b)
}

/// Wrap text in an OSC 8 hyperlink escape sequence.
fn osc8_hyperlink(url: &str, text: &str) -> String {
    format!("\x1b]8;;{}\x1b\\{}\x1b]8;;\x1b\\", url, text)
}

/// Check whether the current terminal is known to support OSC 8 hyperlinks.
fn terminal_supports_osc8() -> bool {
    static SUPPORTS: OnceLock<bool> = OnceLock::new();
    *SUPPORTS.get_or_init(|| {
        let term_program = std::env::var("TERM_PROGRAM").unwrap_or_default().to_lowercase();
        // Known OSC 8 capable terminals
        matches!(
            term_program.as_str(),
            "iterm.app" | "wezterm" | "ghostty" | "hyper" | "mintty" | "contour"
        ) || std::env::var("TERM").unwrap_or_default().contains("kitty")
    })
}

/// Detect which inline image protocol the terminal supports.
#[derive(Debug, Clone, Copy, PartialEq)]
enum ImageProtocol {
    Iterm2,   // iTerm2 / WezTerm / Ghostty / Hyper
    Kitty,    // Kitty / Foot (supports Kitty protocol)
    Sixel,    // xterm, mlterm (sixel) — we don't implement this, fall through to text
    None,     // No inline image support
}

fn detect_image_protocol() -> ImageProtocol {
    static PROTOCOL: OnceLock<ImageProtocol> = OnceLock::new();
    *PROTOCOL.get_or_init(|| {
        let term_program = std::env::var("TERM_PROGRAM").unwrap_or_default().to_lowercase();
        let term = std::env::var("TERM").unwrap_or_default().to_lowercase();
        if matches!(term_program.as_str(), "iterm.app" | "wezterm" | "ghostty" | "hyper" | "mintty") {
            ImageProtocol::Iterm2
        } else if term.contains("kitty") || std::env::var("KITTY_WINDOW_ID").is_ok() {
            ImageProtocol::Kitty
        } else {
            ImageProtocol::None
        }
    })
}

/// Render an inline image and return the escape sequence string.
/// Returns None if the terminal doesn't support inline images.
fn render_inline_image_escape(data: &str, _media_type: &str, max_width: u32) -> Option<String> {
    match detect_image_protocol() {
        ImageProtocol::Iterm2 => {
            // iTerm2 inline image protocol:
            // ESC ] 1337 ; File=inline=1;width=NNNpx;preserveAspectRatio=1:<base64_data> BEL
            Some(format!(
                "\x1b]1337;File=inline=1;width={}px;preserveAspectRatio=1:{}\x07",
                max_width.min(800),
                data
            ))
        }
        ImageProtocol::Kitty => {
            // Kitty graphics protocol: split into 4096-byte base64 chunks
            // ESC _ G a=T,f=100,m=1;<chunk> ESC \
            // (f=100 means PNG/JPEG autodetect from data, a=T = transmit+display)
            let chunks: Vec<&str> = data.as_bytes()
                .chunks(4096)
                .map(|c| std::str::from_utf8(c).unwrap_or(""))
                .collect();
            let mut out = String::new();
            for (i, chunk) in chunks.iter().enumerate() {
                let more = if i + 1 < chunks.len() { 1 } else { 0 };
                out.push_str(&format!("\x1b_Ga=T,f=100,m={};{}\x1b\\", more, chunk));
            }
            Some(out)
        }
        _ => None,
    }
}

/// Render a hyperlink. If the terminal supports OSC 8, emit proper hyperlink
/// escape sequences via `Span::raw()`. Otherwise, fall back to `text (url)`.
fn render_hyperlink_spans(text: &str, url: &str, colors: &ThemeColors) -> Vec<Span<'static>> {
    if !url.is_empty() && terminal_supports_osc8() {
        // Emit an OSC 8 hyperlink using Span::raw so the escape codes pass through.
        vec![Span::raw(osc8_hyperlink(url, text))]
    } else {
        let mut spans = vec![Span::styled(
            text.to_string(),
            Style::default()
                .fg(colors.link)
                .add_modifier(Modifier::UNDERLINED),
        )];
        // If URL differs from text, append it in dim.
        if !url.is_empty() && url != text {
            spans.push(Span::styled(
                format!(" ({url})"),
                Style::default().fg(colors.dim),
            ));
        }
        spans
    }
}

/// Spinner frames for animated progress indicator during tool execution.
pub const SPINNER_FRAMES: &[char] = &[
    '\u{280B}', // ⠋
    '\u{2819}', // ⠙
    '\u{2839}', // ⠹
    '\u{2838}', // ⠸
    '\u{283C}', // ⠼
    '\u{2834}', // ⠴
    '\u{2826}', // ⠦
    '\u{2827}', // ⠧
    '\u{2807}', // ⠇
    '\u{280F}', // ⠏
];

/// Known tool types for specialized rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolKind {
    Bash,
    Read,
    Edit,
    Write,
    Glob,
    Grep,
    Agent,
    /// Any tool not specifically recognized.
    Other,
}

impl ToolKind {
    /// Classify a tool by name.
    pub fn from_name(name: &str) -> Self {
        match name.to_lowercase().as_str() {
            "bash" | "shell" | "execute" | "run" => ToolKind::Bash,
            "read" | "readfile" | "read_file" | "cat" => ToolKind::Read,
            "edit" | "editfile" | "edit_file" | "sed" | "replace" => ToolKind::Edit,
            "write" | "writefile" | "write_file" | "create" => ToolKind::Write,
            "glob" | "find" | "ls" | "list_files" => ToolKind::Glob,
            "grep" | "search" | "rg" | "ripgrep" => ToolKind::Grep,
            "agent" | "subagent" | "sub_agent" | "dispatch" => ToolKind::Agent,
            _ => ToolKind::Other,
        }
    }

    /// Unicode icon for this tool type (matching JS version).
    pub fn icon(&self) -> &'static str {
        match self {
            ToolKind::Bash => "⚡",
            ToolKind::Read => "\u{1F4C4}",   // 📄
            ToolKind::Edit => "\u{270F}\u{FE0F}", // ✏️
            ToolKind::Write => "\u{1F4DD}",  // 📝
            ToolKind::Glob => "\u{1F50D}",   // 🔍
            ToolKind::Grep => "\u{1F50D}",   // 🔍
            ToolKind::Agent => "\u{1F916}",  // 🤖
            ToolKind::Other => "\u{1F527}",  // 🔧
        }
    }
}

/// Maximum lines to show for tool output before truncating.
const TOOL_OUTPUT_MAX_LINES: usize = 20;

/// A single message in the conversation.
#[derive(Debug, Clone)]
pub enum Message {
    /// User-submitted prompt.
    User(String),
    /// Assistant text (may arrive incrementally).
    Assistant(String),
    /// A thinking block (collapsible).
    Thinking {
        text: String,
        collapsed: bool,
    },
    /// A thinking block currently streaming (with animation).
    ThinkingProgress {
        text: String,
        /// Character index for text roll animation.
        roll_index: usize,
        /// Spinner frame for the "Thinking..." header animation.
        spinner_frame: usize,
    },
    /// A tool invocation header.
    ToolUse {
        tool_name: String,
        description: String,
        /// Raw JSON input (used to render inline diffs for edit/write tools).
        input_json: Option<String>,
    },
    /// A tool result.
    ToolResult {
        tool_name: String,
        output: String,
        is_error: bool,
        input_json: Option<String>,
    },
    /// An informational / system message.
    System(String),
    /// An inline image (base64-encoded, rendered via iTerm2/Kitty protocol).
    Image {
        media_type: String,
        data: String,
    },
    /// A tool currently executing (renders spinner).
    ToolProgress {
        tool_name: String,
        description: String,
        spinner_frame: usize,
    },
}

/// Thinking/waiting status for display above input.
#[derive(Debug, Clone)]
pub enum ThinkingStatus {
    /// Thinking with text roll animation.
    Thinking {
        text: String,
        spinner_frame: usize,
    },
}

/// State for the scrollable output area.
#[derive(Debug)]
pub struct OutputState {
    /// All messages in order.
    pub messages: Vec<Message>,
    /// Vertical scroll offset (in wrapped visual lines).
    pub scroll_offset: u32,
    /// Whether auto-scroll to bottom is active.
    pub auto_scroll: bool,
    /// Currently streaming assistant text buffer (appended to last
    /// Assistant message).
    streaming_buf: String,
    /// Current spinner frame for in-progress tools.
    spinner_frame: usize,
    /// Cached rendered lines — invalidated when `dirty` is true.
    line_cache: Vec<Line<'static>>,
    /// Cached wrapped line count (for scroll bounds).
    cached_visual_lines: u32,
    /// Viewport width used for the cached visual line count.
    pub cached_width: u16,
    /// Whether the line cache needs rebuilding.
    dirty: bool,
}

impl Default for OutputState {
    fn default() -> Self {
        Self::new()
    }
}

impl OutputState {
    pub fn new() -> Self {
        Self {
            messages: Vec::new(),
            scroll_offset: 0,
            auto_scroll: true,
            streaming_buf: String::new(),
            spinner_frame: 0,
            line_cache: Vec::new(),
            cached_visual_lines: 0,
            cached_width: 0,
            dirty: true,
        }
    }

    /// Whether the line cache needs rebuilding.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Advance spinner animation by one tick.
    pub fn tick_spinner(&mut self) {
        self.spinner_frame = (self.spinner_frame + 1) % SPINNER_FRAMES.len();
        // Update any in-progress tool messages (only mark dirty if found).
        let mut found = false;
        for msg in &mut self.messages {
            if let Message::ToolProgress { spinner_frame, .. } = msg {
                *spinner_frame = self.spinner_frame;
                found = true;
            }
        }
        if found {
            self.dirty = true;
        }
    }

    /// Advance thinking progress animation (text roll + spinner).
    pub fn tick_thinking(&mut self) {
        let mut found = false;
        for msg in &mut self.messages {
            if let Message::ThinkingProgress { text, roll_index, spinner_frame } = msg {
                // Advance spinner
                *spinner_frame = (*spinner_frame + 1) % SPINNER_FRAMES.len();
                // Advance text roll - show more characters each tick
                let text_len = text.len();
                if *roll_index < text_len {
                    // Roll in ~20 chars per tick for smooth effect
                    *roll_index = (*roll_index + 20).min(text_len);
                }
                found = true;
            }
        }
        if found {
            self.dirty = true;
        }
    }

    /// Get the current thinking/waiting status for display above input.
    pub fn get_thinking_status(&self) -> Option<ThinkingStatus> {
        // Check if we're in streaming mode (waiting for first response)
        // by checking if the last message is ThinkingProgress or if we have no assistant response yet
        if let Some(Message::ThinkingProgress { text, roll_index, spinner_frame }) = self.messages.last() {
            let visible_text = text.chars().take(*roll_index).collect::<String>();
            Some(ThinkingStatus::Thinking { 
                text: visible_text,
                spinner_frame: *spinner_frame,
            })
        } else {
            None
        }
    }

    /// Clear all messages and reset scroll position.
    pub fn clear(&mut self) {
        self.messages.clear();
        self.scroll_offset = 0;
        self.auto_scroll = true;
        self.streaming_buf.clear();
        self.dirty = true;
        self.line_cache.clear();
        self.cached_visual_lines = 0;
    }

    /// Append a complete message.
    pub fn push(&mut self, msg: Message) {
        // If the last message was a ToolProgress for the same tool, replace it.
        if let Message::ToolResult { tool_name: ref name, .. } = msg {
            if let Some(Message::ToolProgress { tool_name: prog_name, .. }) = self.messages.last() {
                if prog_name == name || name.is_empty() {
                    self.messages.pop();
                }
            }
        }
        self.messages.push(msg);
        self.dirty = true;
        if self.auto_scroll {
            self.scroll_offset = u32::MAX; // will be clamped in render
        }
    }

    /// Push a thinking block message.
    pub fn push_thinking(&mut self, text: String) {
        self.messages.push(Message::Thinking {
            text,
            collapsed: true,
        });
        self.dirty = true;
        if self.auto_scroll {
            self.scroll_offset = u32::MAX;
        }
    }

    /// Push or update a thinking progress block (with animation).
    pub fn push_thinking_progress(&mut self, text: String, done: bool) {
        // Check if we already have a ThinkingProgress message at the end
        let mut found = false;
        if let Some(Message::ThinkingProgress { text: existing_text, roll_index, spinner_frame: _ }) = self.messages.last_mut() {
            // Update existing thinking progress
            *existing_text = text.clone();
            if done {
                // Show all text when done
                *roll_index = text.len();
            } else {
                // Keep current roll index - let tick_thinking advance it
                // But ensure it doesn't exceed new text length
                *roll_index = (*roll_index).min(text.len());
            }
            found = true;
        }
        
        if !found {
            // Create new thinking progress message
            // Start with 0 characters visible for dramatic roll-in effect
            self.messages.push(Message::ThinkingProgress {
                text,
                roll_index: 0,
                spinner_frame: 0,
            });
        }
        
        self.dirty = true;
        if self.auto_scroll {
            self.scroll_offset = u32::MAX;
        }
    }

    /// Convert thinking progress to final thinking block.
    pub fn finish_thinking_progress(&mut self) {
        // Convert the last ThinkingProgress to a Thinking block
        if let Some(Message::ThinkingProgress { text, .. }) = self.messages.pop() {
            self.messages.push(Message::Thinking {
                text,
                collapsed: false, // Auto-expand when complete
            });
        }
        self.dirty = true;
    }

    /// Toggle collapsed state of a thinking message at the given index.
    pub fn toggle_thinking(&mut self, index: usize) {
        if let Some(Message::Thinking { collapsed, .. }) = self.messages.get_mut(index) {
            *collapsed = !*collapsed;
            self.dirty = true;
        }
    }

    /// Push a tool-in-progress message (will show spinner).
    pub fn push_tool_progress(&mut self, tool_name: String, description: String) {
        self.messages.push(Message::ToolProgress {
            tool_name,
            description,
            spinner_frame: self.spinner_frame,
        });
        self.dirty = true;
        if self.auto_scroll {
            self.scroll_offset = u32::MAX;
        }
    }

    /// Push an inline image message.
    pub fn push_image(&mut self, media_type: String, data: String) {
        self.messages.push(Message::Image { media_type, data });
        self.dirty = true;
        self.auto_scroll = true;
    }

    /// Append streaming text to the current assistant message.
    pub fn append_streaming(&mut self, text: &str) {
        self.streaming_buf.push_str(text);
        // Update or create the assistant message.
        if let Some(Message::Assistant(s)) = self.messages.last_mut() {
            s.push_str(text);
        } else {
            self.messages.push(Message::Assistant(text.to_string()));
        }
        self.dirty = true;
        if self.auto_scroll {
            self.scroll_offset = u32::MAX;
        }
    }

    /// Mark the current streaming turn as complete.
    pub fn finish_streaming(&mut self) {
        self.streaming_buf.clear();
        self.dirty = true;
    }

    /// Scroll up by `n` lines.
    pub fn scroll_up(&mut self, n: u32) {
        self.auto_scroll = false;
        self.scroll_offset = self.scroll_offset.saturating_sub(n);
    }

    /// Scroll down by `n` lines.
    pub fn scroll_down(&mut self, n: u32) {
        self.scroll_offset = self.scroll_offset.saturating_add(n);
        // auto_scroll re-enabled when we reach the bottom (checked in render).
    }

    /// Jump to the bottom and re-enable auto-scroll.
    pub fn scroll_to_bottom(&mut self) {
        self.auto_scroll = true;
        self.scroll_offset = u32::MAX;
    }

    /// Rebuild the cached lines if dirty, and return a widget for rendering.
    ///
    /// Pass `viewport_width` so the wrapped-line-count cache is updated.
    pub fn prepare_and_widget<'a>(&'a mut self, colors: &ThemeColors, viewport_width: u16) -> OutputWidget<'a> {
        if self.dirty {
            let builder = OutputWidgetBuilder {
                messages: &self.messages,
                colors: colors.clone(),
            };
            self.line_cache = builder.build_lines();
            self.dirty = false;
            // Recompute visual line count.
            self.cached_visual_lines = wrapped_line_count(&self.line_cache, viewport_width);
            self.cached_width = viewport_width;
            // If auto-scroll is enabled, jump to the bottom after rebuilding content.
            if self.auto_scroll {
                self.scroll_offset = u32::MAX;
            }
        } else if self.cached_width != viewport_width && viewport_width > 0 {
            // Width changed (resize) — recompute visual lines from existing cache.
            self.cached_visual_lines = wrapped_line_count(&self.line_cache, viewport_width);
            self.cached_width = viewport_width;
            // If auto-scroll is enabled, jump to the bottom after resize.
            if self.auto_scroll {
                self.scroll_offset = u32::MAX;
            }
        }
        OutputWidget {
            state: self,
            colors: colors.clone(),
        }
    }
}

/// Helper for building lines from messages (used by cache rebuild).
struct OutputWidgetBuilder<'a> {
    messages: &'a [Message],
    colors: ThemeColors,
}

/// Ratatui widget that renders the output area.
pub struct OutputWidget<'a> {
    pub state: &'a OutputState,
    pub colors: ThemeColors,
}

impl OutputWidgetBuilder<'_> {
    /// Convert all messages into styled ratatui [`Line`]s.
    fn build_lines(&self) -> Vec<Line<'static>> {
        let mut lines: Vec<Line<'static>> = Vec::new();

        for msg in self.messages {
            match msg {
                Message::User(text) => {
                    lines.push(Line::from(vec![
                        Span::styled(
                            "> ".to_string(),
                            Style::default()
                                .fg(self.colors.user_msg)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            text.clone(),
                            Style::default().fg(self.colors.user_msg),
                        ),
                    ]));
                    lines.push(Line::raw(String::new()));
                }
                Message::Assistant(text) => {
                    let rendered = render_markdown(text, &self.colors);
                    lines.extend(rendered);
                    lines.push(Line::raw(String::new()));
                }
                Message::Thinking { text, collapsed } => {
                    if *collapsed {
                        lines.push(Line::from(vec![
                            Span::styled(
                                "\u{25B6} ".to_string(), // ▶
                                Style::default().fg(self.colors.dim),
                            ),
                            Span::styled(
                                "Thinking...".to_string(),
                                Style::default()
                                    .fg(self.colors.dim)
                                    .add_modifier(Modifier::ITALIC),
                            ),
                        ]));
                    } else {
                        // Expanded thinking with bordered box
                        let content_lines: Vec<&str> = text.lines().collect();

                        // Calculate box width based on content
                        let max_content_width = content_lines.iter()
                            .map(|line| line.width())
                            .max()
                            .unwrap_or(20)
                            .min(80);
                        let box_width = (max_content_width + 4).max(30) as usize;

                        // Header
                        lines.push(Line::from(vec![
                            Span::styled(
                                "\u{25BC} ".to_string(), // ▼
                                Style::default().fg(self.colors.dim),
                            ),
                            Span::styled(
                                "Thinking".to_string(),
                                Style::default()
                                    .fg(self.colors.dim)
                                    .add_modifier(Modifier::ITALIC),
                            ),
                        ]));

                        // Top border
                        lines.push(Line::styled(
                            format!("╭{}╮", "─".repeat(box_width.saturating_sub(2))),
                            Style::default().fg(self.colors.dim),
                        ));

                        // Content lines with side borders
                        for content_line in &content_lines {
                            let padding = box_width.saturating_sub(content_line.width() + 2);
                            let padded = format!("│ {}{} │", content_line, " ".repeat(padding));
                            lines.push(Line::styled(
                                padded,
                                Style::default()
                                    .fg(self.colors.dim)
                                    .add_modifier(Modifier::ITALIC),
                            ));
                        }

                        // Bottom border
                        lines.push(Line::styled(
                            format!("╰{}╯", "─".repeat(box_width.saturating_sub(2))),
                            Style::default().fg(self.colors.dim),
                        ));
                    }
                    lines.push(Line::raw(String::new()));
                }
                Message::ThinkingProgress { text, roll_index, spinner_frame } => {
                    // Animated thinking header with spinner
                    let spinner_char = SPINNER_FRAMES
                        .get(*spinner_frame)
                        .copied()
                        .unwrap_or(SPINNER_FRAMES[0]);

                    // Animated dots for "Thinking..."
                    let dot_count = (*spinner_frame % 4) as usize;
                    let dots = ".".repeat(dot_count);

                    // Text roll animation - show characters progressively
                    let visible_text = text.chars().take(*roll_index).collect::<String>();
                    let content_lines: Vec<&str> = visible_text.lines().collect();

                    // Calculate box width based on content
                    let max_content_width = content_lines.iter()
                        .map(|line| line.width())
                        .max()
                        .unwrap_or(20)
                        .min(80); // Cap at 80 chars
                    let box_width = (max_content_width + 4).max(40) as usize; // Min 40 chars wide

                    // Top border with header
                    let header = format!(" {} Thinking{dots} ", spinner_char);
                    let fill_width = box_width.saturating_sub(header.len() + 2);
                    let top_border = format!("╭{}{}{}╮", 
                        "─".repeat((fill_width / 2).max(1)),
                        header,
                        "─".repeat(fill_width.saturating_sub(fill_width / 2).max(1))
                    );
                    lines.push(Line::styled(
                        top_border,
                        Style::default().fg(self.colors.spinner),
                    ));

                    // Content lines with side borders
                    for content_line in &content_lines {
                        let padding = box_width.saturating_sub(content_line.width());
                        let padded = format!("│ {}{} │", content_line, " ".repeat(padding));
                        lines.push(Line::styled(
                            padded,
                            Style::default()
                                .fg(self.colors.accent)
                                .add_modifier(Modifier::ITALIC),
                        ));
                    }

                    // Empty content placeholder
                    if content_lines.is_empty() {
                        let placeholder = format!("│ {:<width$} │", "", width = box_width.saturating_sub(2));
                        lines.push(Line::styled(
                            placeholder,
                            Style::default().fg(self.colors.dim),
                        ));
                    }

                    // Show cursor at end of visible text if roll is not complete
                    if *roll_index < text.len() {
                        let last_line_len = content_lines.last().map(|s| s.width()).unwrap_or(0);
                        let inner_width = box_width.saturating_sub(2);
                        let cursor_padding = last_line_len;
                        let remaining = inner_width.saturating_sub(cursor_padding + 1);
                        lines.push(Line::from(vec![
                            Span::styled("│ ", Style::default()),
                            Span::raw(" ".repeat(cursor_padding)),
                            Span::styled(
                                "█",
                                Style::default().fg(self.colors.spinner).add_modifier(Modifier::RAPID_BLINK),
                            ),
                            Span::raw(" ".repeat(remaining)),
                            Span::styled(" │", Style::default()),
                        ]));
                    }

                    // Bottom border
                    lines.push(Line::styled(
                        format!("╰{}╯", "─".repeat(box_width.saturating_sub(2))),
                        Style::default().fg(self.colors.spinner),
                    ));

                    lines.push(Line::raw(String::new()));
                }
                Message::ToolUse {
                    tool_name,
                    description,
                    input_json,
                } => {
                    let kind = ToolKind::from_name(tool_name);
                    self.render_tool_use(&mut lines, tool_name, description, input_json.as_deref(), &kind);
                }
                Message::ToolResult {
                    tool_name,
                    output,
                    is_error,
                    input_json,
                } => {
                    let kind = ToolKind::from_name(tool_name);
                    self.render_tool_result(&mut lines, tool_name, output, *is_error, input_json.as_deref(), &kind);
                }
                Message::System(text) => {
                    let style = Style::default()
                        .fg(self.colors.dim)
                        .add_modifier(Modifier::ITALIC);
                    for line in text.lines() {
                        lines.push(Line::styled(line.to_string(), style));
                    }
                    lines.push(Line::raw(String::new()));
                }
                Message::ToolProgress {
                    tool_name,
                    description,
                    spinner_frame,
                } => {
                    let spinner_char = SPINNER_FRAMES
                        .get(*spinner_frame)
                        .copied()
                        .unwrap_or(SPINNER_FRAMES[0]);
                    lines.push(Line::from(vec![
                        Span::styled(
                            format!("{spinner_char} "),
                            Style::default().fg(self.colors.spinner),
                        ),
                        Span::styled(
                            format!("[{tool_name}]"),
                            Style::default()
                                .fg(self.colors.tool_name)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            format!("  {description}"),
                            Style::default().fg(self.colors.dim),
                        ),
                    ]));
                }
                Message::Image { media_type, data } => {
                    // Try terminal inline image protocol first
                    let protocol = detect_image_protocol();
                    if protocol != ImageProtocol::None {
                        // Emit the escape sequence as a raw span so ratatui passes it through
                        if let Some(esc) = render_inline_image_escape(data, media_type, 600) {
                            lines.push(Line::raw(esc));
                            lines.push(Line::raw(String::new()));
                        }
                    } else {
                        // Fallback: text description
                        lines.push(Line::from(vec![
                            Span::styled(
                                "\u{1F4F7} ".to_string(),
                                Style::default().fg(self.colors.dim),
                            ),
                            Span::styled(
                                format!("[{media_type} image, {} bytes]", data.len() * 3 / 4),
                                Style::default().fg(self.colors.dim).add_modifier(Modifier::ITALIC),
                            ),
                        ]));
                        lines.push(Line::raw(String::new()));
                    }
                }
            }
        }

        lines
    }

    /// Render a tool-use header with bordered box.
    fn render_tool_use(
        &self,
        lines: &mut Vec<Line<'static>>,
        tool_name: &str,
        description: &str,
        _input_json: Option<&str>,
        kind: &ToolKind,
    ) {
        let border_color = match kind {
            ToolKind::Bash => self.colors.bash_border,
            _ => self.colors.permission,
        };

        // All tools get a rounded bordered box (matching JS version)
        let tl = "\u{256D}"; // ╭
        let tr = "\u{256E}"; // ╮
        let bl = "\u{2570}"; // ╰
        let br = "\u{256F}"; // ╯
        let h = "\u{2500}";  // ─
        let v = "\u{2502}";  // │

        let icon = kind.icon();
        let label = format!(" {icon} {tool_name} ");
        let content_line = match kind {
            ToolKind::Bash => format!("$ {description}"),
            ToolKind::Read => format!("Reading: {description}"),
            ToolKind::Edit => format!("Editing: {description}"),
            ToolKind::Write => format!("Writing: {description}"),
            ToolKind::Glob => format!("Searching: {description}"),
            ToolKind::Grep => format!("Searching: {description}"),
            ToolKind::Agent => format!("Agent: {description}"),
            ToolKind::Other => description.to_string(),
        };

        let inner_width = content_line.len().max(label.len()) + 2;
        let top_fill = inner_width.saturating_sub(label.len()).max(1);
        let total_top = 1 + label.len() + top_fill; // after tl
        let bottom_fill = total_top;

        lines.push(Line::from(vec![
            Span::styled(
                format!("{tl}{}{label}{}{tr}", h, h.repeat(top_fill)),
                Style::default().fg(border_color),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled(
                format!("{v} "),
                Style::default().fg(border_color),
            ),
            Span::styled(
                content_line.clone(),
                Style::default()
                    .fg(self.colors.accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{}", " ".repeat(inner_width.saturating_sub(content_line.len()))),
                Style::default(),
            ),
            Span::styled(
                format!("{v}"),
                Style::default().fg(border_color),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled(
                format!("{bl}{}{br}", h.repeat(bottom_fill + 1)),
                Style::default().fg(border_color),
            ),
        ]));
    }

    /// Render a tool result with tool-specific formatting.
    fn render_tool_result(
        &self,
        lines: &mut Vec<Line<'static>>,
        tool_name: &str,
        output: &str,
        is_error: bool,
        input_json: Option<&str>,
        kind: &ToolKind,
    ) {
        if is_error {
            // Error results: red border + text
            lines.push(Line::styled(
                format!("\u{2502} Error from {tool_name}:"),
                Style::default()
                    .fg(self.colors.error)
                    .add_modifier(Modifier::BOLD),
            ));
            for line in output.lines() {
                lines.push(Line::from(vec![
                    Span::styled(
                        "\u{2502} ".to_string(),
                        Style::default().fg(self.colors.error),
                    ),
                    Span::styled(
                        line.to_string(),
                        Style::default().fg(self.colors.error),
                    ),
                ]));
            }
            lines.push(Line::raw(String::new()));
            return;
        }

        match kind {
            ToolKind::Bash => {
                // Stdout/stderr in dim, indented — truncated
                let all_lines: Vec<&str> = output.lines().collect();
                let total = all_lines.len();
                for line in all_lines.iter().take(TOOL_OUTPUT_MAX_LINES) {
                    lines.push(Line::styled(
                        format!("  {line}"),
                        Style::default().fg(self.colors.dim),
                    ));
                }
                if total > TOOL_OUTPUT_MAX_LINES {
                    lines.push(Line::styled(
                        format!("  [showing {TOOL_OUTPUT_MAX_LINES} of {total} lines \u{2014} scroll down for more]"),
                        Style::default()
                            .fg(self.colors.dim)
                            .add_modifier(Modifier::ITALIC),
                    ));
                }
                lines.push(Line::raw(String::new()));
            }
            ToolKind::Read => {
                // Read: Just show the line count summary
                let count = output.lines().count();
                lines.push(Line::styled(
                    format!("  Read {count} lines."),
                    Style::default().fg(self.colors.dim).add_modifier(Modifier::ITALIC),
                ));
                lines.push(Line::raw(String::new()));
            }
            ToolKind::Edit | ToolKind::Write => {
                // Edit/Write: Render diff with colors if input_json contains old/new content
                let diff_rendered = if let Some(json_str) = input_json {
                    if let Ok(input) = serde_json::from_str::<serde_json::Value>(json_str) {
                        // Try to extract old/new content for a diff
                        // Case 1: write/create (whole file) - show as added content
                        if let Some(file_text) = input.get("file_text").and_then(|v| v.as_str()) {
                            Some(self.render_diff_text("", file_text))
                        }
                        // Case 2: edit (search/replace) - show old vs new diff
                        else if let (Some(old), Some(new)) = (
                            input.get("old_str").and_then(|v| v.as_str()),
                            input.get("new_str").and_then(|v| v.as_str())
                        ) {
                            Some(self.render_diff_text(old, new))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };

                if let Some(diff_lines) = diff_rendered {
                    lines.extend(diff_lines);
                } else {
                    // Fallback to standard preview if no diff possible
                    let preview_lines: Vec<&str> = output.lines().take(20).collect();
                    for (i, line) in preview_lines.iter().enumerate() {
                        lines.push(Line::from(vec![
                            Span::styled(
                                format!("{:>4} ", i + 1),
                                Style::default().fg(self.colors.dim),
                            ),
                            Span::styled(
                                line.to_string(),
                                Style::default().fg(self.colors.code_fg).bg(self.colors.code_bg),
                            ),
                        ]));
                    }
                    let total = output.lines().count();
                    if total > 20 {
                        lines.push(Line::styled(
                            format!("  ... ({} more lines)", total - 20),
                            Style::default().fg(self.colors.dim),
                        ));
                    }
                }
                lines.push(Line::raw(String::new()));
            }
            ToolKind::Glob | ToolKind::Grep => {
                // File list with match counts
                let result_lines: Vec<&str> = output.lines().collect();
                let count = result_lines.len();
                for line in result_lines.iter().take(30) {
                    lines.push(Line::from(vec![
                        Span::styled(
                            "  \u{2022} ".to_string(),
                            Style::default().fg(self.colors.dim),
                        ),
                        Span::styled(
                            line.to_string(),
                            Style::default().fg(self.colors.accent),
                        ),
                    ]));
                }
                if count > 30 {
                    lines.push(Line::styled(
                        format!("  ... and {} more", count - 30),
                        Style::default().fg(self.colors.dim),
                    ));
                }
                lines.push(Line::styled(
                    format!("  ({count} result{})", if count == 1 { "" } else { "s" }),
                    Style::default()
                        .fg(self.colors.dim)
                        .add_modifier(Modifier::ITALIC),
                ));
                lines.push(Line::raw(String::new()));
            }
            ToolKind::Agent => {
                // Sub-agent output with indentation — truncated
                let all_lines: Vec<&str> = output.lines().collect();
                let total = all_lines.len();
                for line in all_lines.iter().take(TOOL_OUTPUT_MAX_LINES) {
                    lines.push(Line::from(vec![
                        Span::styled(
                            "  \u{2502} ".to_string(),
                            Style::default().fg(self.colors.claude),
                        ),
                        Span::styled(
                            line.to_string(),
                            Style::default().fg(self.colors.assistant_msg),
                        ),
                    ]));
                }
                if total > TOOL_OUTPUT_MAX_LINES {
                    lines.push(Line::styled(
                        format!("  [showing {TOOL_OUTPUT_MAX_LINES} of {total} lines \u{2014} scroll down for more]"),
                        Style::default()
                            .fg(self.colors.dim)
                            .add_modifier(Modifier::ITALIC),
                    ));
                }
                lines.push(Line::raw(String::new()));
            }
            ToolKind::Other => {
                // Generic tool result — truncated
                let all_lines: Vec<&str> = output.lines().collect();
                let total = all_lines.len();
                for line in all_lines.iter().take(TOOL_OUTPUT_MAX_LINES) {
                    lines.push(Line::styled(
                        format!("  {line}"),
                        Style::default().fg(self.colors.dim),
                    ));
                }
                if total > TOOL_OUTPUT_MAX_LINES {
                    lines.push(Line::styled(
                        format!("  [showing {TOOL_OUTPUT_MAX_LINES} of {total} lines \u{2014} scroll down for more]"),
                        Style::default()
                            .fg(self.colors.dim)
                            .add_modifier(Modifier::ITALIC),
                    ));
                }
                lines.push(Line::raw(String::new()));
            }
        }
    }

    /// Render a unified diff view for edit/write operations.
    fn render_diff_text(&self, old: &str, new: &str) -> Vec<Line<'static>> {
        let mut lines: Vec<Line<'static>> = Vec::new();
        let text_diff = TextDiff::from_lines(old, new);

        for change in text_diff.iter_all_changes() {
            let (sign, color, bg) = match change.tag() {
                ChangeTag::Delete => ("-", self.colors.diff_del, self.colors.diff_removed_bg),
                ChangeTag::Insert => ("+", self.colors.diff_add, self.colors.diff_added_bg),
                ChangeTag::Equal => (" ", self.colors.dim, Color::Reset),
            };

            let text = change.as_str().unwrap_or("");
            // Strip trailing newline for display.
            let text = text.strip_suffix('\n').unwrap_or(text);

            lines.push(Line::styled(
                format!("{sign}{text}"),
                Style::default().fg(color).bg(bg),
            ));
        }

        lines
    }
}

/// Compute the total number of visual (wrapped) lines for a set of logical
/// lines given a viewport width. This accounts for word-wrapping done by
/// ratatui's `Paragraph` with `Wrap { trim: false }`.
fn wrapped_line_count(lines: &[Line<'_>], width: u16) -> u32 {
    if width == 0 {
        return lines.len() as u32;
    }
    let w = width as usize;
    lines.iter().map(|line| {
        let line_width: usize = line.spans.iter()
            .map(|s| UnicodeWidthStr::width(s.content.as_ref()))
            .sum();
        if line_width == 0 {
            1u32
        } else {
            ((line_width + w - 1) / w) as u32
        }
    }).sum()
}

impl Widget for OutputWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let block = Block::default()
            .borders(Borders::NONE);

        let inner = block.inner(area);
        block.render(area, buf);

        // Use pre-computed visual line count from cache.
        let total_visual = self.state.cached_visual_lines;
        let viewport = inner.height as u32;

        // Clamp scroll offset.
        let max_scroll = total_visual.saturating_sub(viewport);
        let scroll = self.state.scroll_offset.min(max_scroll);

        // Clone cached lines — ratatui Paragraph::new requires owned Vec<Line>,
        // no From<&[Line]> impl exists. The cache still saves the expensive
        // markdown parsing + syntect highlighting; this clone is just memcpy.
        let paragraph = Paragraph::new(self.state.line_cache.clone())
            .style(Style::default().fg(self.colors.fg))
            .wrap(Wrap { trim: false })
            .scroll((scroll as u16, 0));

        paragraph.render(inner, buf);

        // Render scrollbar if content overflows.
        if total_visual > viewport {
            let mut scrollbar_state = ScrollbarState::new(total_visual as usize)
                .position(scroll as usize)
                .viewport_content_length(viewport as usize);

            let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .begin_symbol(None)
                .end_symbol(None);

            scrollbar.render(inner, buf, &mut scrollbar_state);
        }
    }
}

// ── Markdown rendering ─────────────────────────────────────────────────

/// Markdown-to-styled-lines conversion.
///
/// Handles: headings, bold, italic, code blocks, inline code, lists (ordered
/// and unordered), links, blockquotes, and horizontal rules.
fn render_markdown(text: &str, colors: &ThemeColors) -> Vec<Line<'static>> {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    let parser = Parser::new_ext(text, options);
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut current_spans: Vec<Span<'static>> = Vec::new();
    let mut in_code_block = false;
    let mut code_block_lang: String = String::new();
    let mut bold = false;
    let mut italic = false;
    let mut in_heading = false;
    let mut in_blockquote = false;
    let mut in_link = false;
    let mut link_url: String = String::new();
    let mut link_text: String = String::new();
    let mut ordered_item_index: Option<u64> = None;

    // ── Table state ──────────────────────────────────────────────────
    let mut _in_table = false;
    let mut in_table_head = false;
    let mut table_rows: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_cell: String = String::new();
    let mut in_table_cell = false;

    for event in parser {
        match event {
            // ── Code blocks (with syntax highlighting) ───────────
            MdEvent::Start(Tag::CodeBlock(kind)) => {
                if !current_spans.is_empty() {
                    lines.push(Line::from(std::mem::take(&mut current_spans)));
                }
                in_code_block = true;
                code_block_lang = match kind {
                    CodeBlockKind::Fenced(lang) => lang.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                let label = if code_block_lang.is_empty() {
                    "```".to_string()
                } else {
                    format!("```{}", code_block_lang)
                };
                lines.push(Line::styled(label, Style::default().fg(colors.dim)));
            }
            MdEvent::End(TagEnd::CodeBlock) => {
                in_code_block = false;
                code_block_lang.clear();
                lines.push(Line::styled(
                    "```".to_string(),
                    Style::default().fg(colors.dim),
                ));
            }

            // ── Headings ───────────────────────────────────────────
            MdEvent::Start(Tag::Heading { level, .. }) => {
                if !current_spans.is_empty() {
                    lines.push(Line::from(std::mem::take(&mut current_spans)));
                }
                in_heading = true;
                let prefix = "#".repeat(level as usize);
                current_spans.push(Span::styled(
                    format!("{prefix} "),
                    Style::default()
                        .fg(colors.header)
                        .add_modifier(Modifier::BOLD),
                ));
            }
            MdEvent::End(TagEnd::Heading(_)) => {
                in_heading = false;
                lines.push(Line::from(std::mem::take(&mut current_spans)));
            }

            // ── Inline formatting ──────────────────────────────────
            MdEvent::Start(Tag::Strong) => bold = true,
            MdEvent::End(TagEnd::Strong) => bold = false,
            MdEvent::Start(Tag::Emphasis) => italic = true,
            MdEvent::End(TagEnd::Emphasis) => italic = false,

            // ── Lists ──────────────────────────────────────────────
            MdEvent::Start(Tag::List(first_number)) => {
                ordered_item_index = first_number;
            }
            MdEvent::End(TagEnd::List(_)) => {
                ordered_item_index = None;
            }
            MdEvent::Start(Tag::Item) => {
                if !current_spans.is_empty() {
                    lines.push(Line::from(std::mem::take(&mut current_spans)));
                }
                if let Some(idx) = ordered_item_index {
                    current_spans.push(Span::styled(
                        format!("  {idx}. "),
                        Style::default().fg(colors.dim),
                    ));
                    ordered_item_index = Some(idx + 1);
                } else {
                    current_spans.push(Span::styled(
                        "  - ".to_string(),
                        Style::default().fg(colors.dim),
                    ));
                }
            }

            // ── Links (with hyperlink rendering) ─────────────────
            MdEvent::Start(Tag::Link { dest_url, .. }) => {
                in_link = true;
                link_url = dest_url.to_string();
                link_text.clear();
            }
            MdEvent::End(TagEnd::Link) => {
                in_link = false;
                let spans = render_hyperlink_spans(&link_text, &link_url, colors);
                current_spans.extend(spans);
                link_url.clear();
                link_text.clear();
            }

            // ── Tables ───────────────────────────────────────────
            MdEvent::Start(Tag::Table(_alignments)) => {
                if !current_spans.is_empty() {
                    lines.push(Line::from(std::mem::take(&mut current_spans)));
                }
                _in_table = true;
                table_rows.clear();
            }
            MdEvent::End(TagEnd::Table) => {
                // Render the collected table.
                render_table(&table_rows, &mut lines, colors);
                _in_table = false;
                table_rows.clear();
            }
            MdEvent::Start(Tag::TableHead) => {
                in_table_head = true;
                current_row.clear();
            }
            MdEvent::End(TagEnd::TableHead) => {
                in_table_head = false;
                // Insert header row as the first row (index 0).
                table_rows.insert(0, std::mem::take(&mut current_row));
            }
            MdEvent::Start(Tag::TableRow) => {
                current_row.clear();
            }
            MdEvent::End(TagEnd::TableRow) => {
                if !in_table_head {
                    table_rows.push(std::mem::take(&mut current_row));
                }
            }
            MdEvent::Start(Tag::TableCell) => {
                in_table_cell = true;
                current_cell.clear();
            }
            MdEvent::End(TagEnd::TableCell) => {
                in_table_cell = false;
                current_row.push(std::mem::take(&mut current_cell));
            }

            // ── Blockquotes ────────────────────────────────────────
            MdEvent::Start(Tag::BlockQuote(_)) => {
                if !current_spans.is_empty() {
                    lines.push(Line::from(std::mem::take(&mut current_spans)));
                }
                in_blockquote = true;
            }
            MdEvent::End(TagEnd::BlockQuote(_)) => {
                if !current_spans.is_empty() {
                    lines.push(Line::from(std::mem::take(&mut current_spans)));
                }
                in_blockquote = false;
            }

            // ── Paragraphs ────────────────────────────────────────
            MdEvent::Start(Tag::Paragraph) => {
                if !current_spans.is_empty() {
                    lines.push(Line::from(std::mem::take(&mut current_spans)));
                }
                if in_blockquote {
                    current_spans.push(Span::styled(
                        "> ".to_string(),
                        Style::default()
                            .fg(colors.dim)
                            .add_modifier(Modifier::BOLD),
                    ));
                }
            }
            MdEvent::End(TagEnd::Paragraph) => {
                lines.push(Line::from(std::mem::take(&mut current_spans)));
                lines.push(Line::raw(String::new()));
            }

            // ── Horizontal rule ────────────────────────────────────
            MdEvent::Rule => {
                if !current_spans.is_empty() {
                    lines.push(Line::from(std::mem::take(&mut current_spans)));
                }
                lines.push(Line::styled(
                    "\u{2500}".repeat(40),
                    Style::default().fg(colors.dim),
                ));
                lines.push(Line::raw(String::new()));
            }

            // ── Text content ───────────────────────────────────────
            MdEvent::Text(text) => {
                // Table cell text accumulation.
                if in_table_cell {
                    current_cell.push_str(&text);
                    continue;
                }

                if in_code_block {
                    // Attempt syntax highlighting.
                    let ss = syntax_set();
                    let ts = theme_set();
                    let syntax = if !code_block_lang.is_empty() {
                        ss.find_syntax_by_token(&code_block_lang)
                    } else {
                        None
                    };

                    if let Some(syntax) = syntax {
                        let theme = &ts.themes["base16-ocean.dark"];
                        let mut highlighter = HighlightLines::new(syntax, theme);
                        for line_text in LinesWithEndings::from(&text) {
                            let mut spans: Vec<Span<'static>> = Vec::new();
                            spans.push(Span::styled(
                                "  ".to_string(),
                                Style::default().bg(colors.code_bg),
                            ));
                            match highlighter.highlight_line(line_text, ss) {
                                Ok(ranges) => {
                                    for (style, fragment) in ranges {
                                        let fg =
                                            syntect_color_to_ratatui(style.foreground);
                                        spans.push(Span::styled(
                                            fragment.trim_end_matches('\n').to_string(),
                                            Style::default()
                                                .fg(fg)
                                                .bg(colors.code_bg),
                                        ));
                                    }
                                }
                                Err(_) => {
                                    // Fallback: render without highlighting.
                                    spans.push(Span::styled(
                                        line_text
                                            .trim_end_matches('\n')
                                            .to_string(),
                                        Style::default()
                                            .fg(colors.accent)
                                            .bg(colors.code_bg),
                                    ));
                                }
                            }
                            lines.push(Line::from(spans));
                        }
                    } else {
                        // No syntax found: fall back to single-color rendering.
                        for line in text.lines() {
                            lines.push(Line::styled(
                                format!("  {line}"),
                                Style::default()
                                    .fg(colors.accent)
                                    .bg(colors.code_bg),
                            ));
                        }
                    }
                } else if in_link {
                    // Accumulate link text for hyperlink rendering.
                    link_text.push_str(&text);
                } else {
                    let base_color = if in_heading {
                        colors.header
                    } else {
                        colors.assistant_msg
                    };
                    let mut style = Style::default().fg(base_color);
                    if bold || in_heading {
                        style = style.add_modifier(Modifier::BOLD);
                    }
                    if italic {
                        style = style.add_modifier(Modifier::ITALIC);
                    }
                    current_spans.push(Span::styled(text.to_string(), style));
                }
            }

            // ── Inline code ────────────────────────────────────────
            MdEvent::Code(code) => {
                if in_table_cell {
                    current_cell.push('`');
                    current_cell.push_str(&code);
                    current_cell.push('`');
                    continue;
                }
                current_spans.push(Span::styled(
                    format!("`{code}`"),
                    Style::default().fg(colors.accent),
                ));
            }

            // ── Line breaks ────────────────────────────────────────
            MdEvent::SoftBreak | MdEvent::HardBreak => {
                if in_table_cell {
                    current_cell.push(' ');
                    continue;
                }
                lines.push(Line::from(std::mem::take(&mut current_spans)));
                if in_blockquote {
                    current_spans.push(Span::styled(
                        "> ".to_string(),
                        Style::default()
                            .fg(colors.dim)
                            .add_modifier(Modifier::BOLD),
                    ));
                }
            }

            _ => {}
        }
    }

    if !current_spans.is_empty() {
        lines.push(Line::from(current_spans));
    }

    lines
}

/// Render a collected table as formatted lines.
///
/// The first row in `rows` is treated as the header. Column widths are
/// calculated from the maximum content width across all rows.
fn render_table(rows: &[Vec<String>], lines: &mut Vec<Line<'static>>, colors: &ThemeColors) {
    if rows.is_empty() {
        return;
    }

    // Determine column count and widths.
    let col_count = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    if col_count == 0 {
        return;
    }

    let mut col_widths = vec![0usize; col_count];
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            if i < col_count {
                col_widths[i] = col_widths[i].max(cell.len());
            }
        }
    }
    // Ensure minimum width of 1.
    for w in &mut col_widths {
        if *w == 0 {
            *w = 1;
        }
    }

    let border_style = Style::default().fg(colors.dim);
    let header_style = Style::default()
        .fg(colors.assistant_msg)
        .add_modifier(Modifier::BOLD);
    let cell_style = Style::default().fg(colors.assistant_msg);

    // Helper to build a row line.
    let build_row = |row: &[String], style: Style| -> Line<'static> {
        let mut spans: Vec<Span<'static>> = Vec::new();
        spans.push(Span::styled("| ".to_string(), border_style));
        for (i, width) in col_widths.iter().enumerate() {
            let content = row.get(i).map(|s| s.as_str()).unwrap_or("");
            spans.push(Span::styled(
                format!("{:<width$}", content, width = width),
                style,
            ));
            spans.push(Span::styled(" | ".to_string(), border_style));
        }
        Line::from(spans)
    };

    // Header row.
    lines.push(build_row(&rows[0], header_style));

    // Separator row.
    {
        let mut spans: Vec<Span<'static>> = Vec::new();
        spans.push(Span::styled("|".to_string(), border_style));
        for width in &col_widths {
            spans.push(Span::styled(
                "-".repeat(width + 2),
                border_style,
            ));
            spans.push(Span::styled("|".to_string(), border_style));
        }
        lines.push(Line::from(spans));
    }

    // Body rows.
    for row in rows.iter().skip(1) {
        lines.push(build_row(row, cell_style));
    }

    lines.push(Line::raw(String::new()));
}

// ── Thinking Status Widget ─────────────────────────────────────────────────

/// Widget that renders the thinking/waiting status above the input area.
pub struct ThinkingStatusWidget<'a> {
    status: &'a ThinkingStatus,
    colors: ThemeColors,
}

impl Widget for ThinkingStatusWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let content = match self.status {
            ThinkingStatus::Thinking { text, spinner_frame } => {
                let spinner_char = SPINNER_FRAMES
                    .get(*spinner_frame)
                    .copied()
                    .unwrap_or(SPINNER_FRAMES[0]);
                let dot_count = (*spinner_frame % 4) as usize;
                let dots = ".".repeat(dot_count);
                // Show first 80 chars of thinking text
                let preview: String = text.chars().take(80).collect();
                format!("{spinner_char} Thinking{dots} {preview}")
            }
        };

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

impl ThinkingStatus {
    /// Create a widget for rendering.
    pub fn widget(&self, colors: &ThemeColors) -> ThinkingStatusWidget<'_> {
        ThinkingStatusWidget {
            status: self,
            colors: colors.clone(),
        }
    }
}
