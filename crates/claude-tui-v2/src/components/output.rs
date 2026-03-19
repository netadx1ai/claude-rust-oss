use crate::core::signal::Signal;
use crate::core::view::{SizeConstraint, View};
use crate::theme::ThemeColors;
use crate::components::markdown::render_markdown;

#[derive(Debug, Clone)]
pub enum ToolStatus {
    Running,
    Done,
    Error,
}

#[derive(Debug, Clone)]
pub enum Message {
    User(String),
    Assistant(String),
    AssistantStreaming(String),
    Thinking {
        text: String,
        collapsed: bool,
    },
    ToolUse {
        tool_id: String,
        tool_name: String,
        description: String,
        status: ToolStatus,
    },
    ToolResult {
        tool_id: String,
        tool_name: String,
        output: String,
        is_error: bool,
    },
    ToolOutput {
        tool_name: String,
        output: String,
    },
    Error(String),
    Image {
        media_type: String,
        data: String,
    },
    System(String),
    Separator,
}

pub struct OutputState {
    pub messages: Signal<Vec<Message>>,
    pub scroll_offset: Signal<usize>,
}

impl Default for OutputState {
    fn default() -> Self {
        Self {
            messages: Signal::new(Vec::new()),
            scroll_offset: Signal::new(0),
        }
    }
}

impl OutputState {
    pub fn push(&self, msg: Message) {
        self.messages.update(|v| v.push(msg));
    }
    
    pub fn scroll_up(&self) {
        self.scroll_offset.update(|v| *v = v.saturating_sub(3));
    }
    
    pub fn scroll_down(&self) {
        self.scroll_offset.update(|v| *v += 3);
    }
    
    pub fn scroll_to_bottom(&self) {
        self.scroll_offset.set(usize::MAX);
    }
    
    pub fn append_assistant_text(&self, chunk: &str) {
        self.messages.update(|msgs| {
            match msgs.last_mut() {
                Some(Message::AssistantStreaming(s)) => s.push_str(chunk),
                _ => msgs.push(Message::AssistantStreaming(chunk.to_string())),
            }
        });
    }
    
    pub fn finalize_assistant(&self) {
        self.messages.update(|msgs| {
            if let Some(Message::AssistantStreaming(s)) = msgs.last_mut() {
                let text = std::mem::take(s);
                *msgs.last_mut().unwrap() = Message::Assistant(text);
            }
        });
    }
    
    pub fn update_tool_status(&self, tool_id: &str, status: ToolStatus) {
        self.messages.update(|msgs| {
            for msg in msgs.iter_mut() {
                if let Message::ToolUse { tool_id: id, status: s, .. } = msg {
                    if id == tool_id {
                        *s = status.clone();
                        break;
                    }
                }
            }
        });
    }
}

pub fn render_output(state: &OutputState, colors: &ThemeColors, height: u16, width: u16) -> View {
    let messages = state.messages.get();
    let scroll = state.scroll_offset.get();

    let mut lines: Vec<View> = Vec::new();

    for msg in &messages {
        match msg {
            Message::User(text) => {
                // User message with distinctive styling
                lines.push(View::empty()); // Spacing before
                lines.push(
                    View::row()
                        .padding_h(1)
                        .child(View::text("▌ ".to_string()).fg(colors.user_msg).bold())
                        .child(View::text(text.clone()).fg(colors.user_msg))
                );
                lines.push(View::empty());
            }
            Message::Assistant(text) | Message::AssistantStreaming(text) => {
                // Render assistant message with markdown
                let is_streaming = matches!(msg, Message::AssistantStreaming(_));
                
                // Header for assistant
                if !is_streaming {
                    lines.push(
                        View::row()
                            .padding_h(1)
                            .child(View::text("Claude".to_string()).fg(colors.claude).bold())
                    );
                }
                
                // Render markdown content
                let content_views = render_markdown(text, colors, Some(width.saturating_sub(2)));
                for view in content_views {
                    lines.push(view.padding_h(1));
                }
                lines.push(View::empty());
            }
            Message::Thinking { text, collapsed } => {
                // Thinking block with collapsible indicator
                let icon = if *collapsed { "▸" } else { "▾" };
                lines.push(
                    View::row()
                        .padding_h(1)
                        .child(View::text(format!("{} Thinking... ", icon).to_string()).fg(colors.dim).italic())
                );
                
                if !*collapsed {
                    // Show thinking content in dimmed/italic style
                    for line in text.lines() {
                        lines.push(
                            View::text(line.to_string())
                                .fg(colors.dim)
                                .italic()
                                .padding_h(2)
                        );
                    }
                }
                lines.push(View::empty());
            }
            Message::ToolUse { tool_name, description, status, .. } => {
                let (icon, color, status_text) = match status {
                    ToolStatus::Running => ("⟳", colors.claude_blue, "Running"),
                    ToolStatus::Done => ("✓", colors.success, "Done"),
                    ToolStatus::Error => ("✗", colors.error, "Error"),
                };
                
                // Tool use header with status badge
                lines.push(
                    View::row()
                        .padding_h(1)
                        .child(View::text(format!("{} ", icon).to_string()).fg(color).bold())
                        .child(View::text(format!("{} ", tool_name).to_string()).fg(color).bold())
                        .child(View::text(format!("[{}] ", status_text)).fg(colors.dim))
                        .child(View::text(description.clone()).fg(colors.dim).italic())
                );
            }
            Message::ToolResult { tool_name, output, is_error, .. } => {
                // Tool result with header
                let color = if *is_error { colors.error } else { colors.success };
                let icon = if *is_error { "✗" } else { "✓" };
                
                lines.push(
                    View::row()
                        .padding_h(1)
                        .child(View::text(format!("{} {} output:", icon, tool_name)).fg(color).bold())
                );
                
                // Render output content
                if !output.is_empty() {
                    // Try to render as markdown, fall back to plain text
                    let output_views = render_markdown(output, colors, Some(width.saturating_sub(2)));
                    if output_views.is_empty() {
                        for line in output.lines() {
                            lines.push(
                                View::text(line.to_string())
                                    .fg(if *is_error { colors.error } else { colors.fg })
                                    .padding_h(2)
                            );
                        }
                    } else {
                        for view in output_views {
                            lines.push(view.padding_h(2));
                        }
                    }
                }
                lines.push(View::empty());
            }
            Message::ToolOutput { tool_name, output } => {
                lines.push(
                    View::row()
                        .padding_h(1)
                        .child(View::text(format!("{}:", tool_name)).fg(colors.claude_blue).bold())
                );
                
                if !output.is_empty() {
                    for line in output.lines() {
                        lines.push(
                            View::text(line.to_string())
                                .fg(colors.fg)
                                .padding_h(2)
                        );
                    }
                }
                lines.push(View::empty());
            }
            Message::Error(e) => {
                lines.push(
                    View::row()
                        .padding_h(1)
                        .child(View::text("Error: ".to_string()).fg(colors.error).bold())
                        .child(View::text(e.clone()).fg(colors.error))
                );
                lines.push(View::empty());
            }
            Message::System(s) => {
                lines.push(
                    View::text(s.clone())
                        .fg(colors.dim)
                        .italic()
                        .padding_h(1)
                );
                lines.push(View::empty());
            }
            Message::Image { media_type, .. } => {
                lines.push(
                    View::row()
                        .padding_h(1)
                        .child(View::text("📷 Image".to_string()).fg(colors.dim).italic())
                        .child(View::text(format!(" ({})", media_type)).fg(colors.dim))
                );
            }
            Message::Separator => {
                lines.push(View::text("─".repeat(width as usize)).fg(colors.separator));
            }
        }
    }

    // Calculate scroll offset
    let total = lines.len();
    let visible = height as usize;
    let offset = if scroll == usize::MAX {
        total.saturating_sub(visible)
    } else {
        scroll.min(total.saturating_sub(visible))
    };

    let visible_lines: Vec<View> = lines.into_iter().skip(offset).take(visible).collect();

    View::column()
        .flex_grow(1.0)
        .children(visible_lines)
}
