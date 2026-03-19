use crate::core::signal::Signal;
use crate::core::view::{SizeConstraint, View};
use crate::theme::ThemeColors;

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
    ToolUse {
        tool_id: String,
        tool_name: String,
        description: String,
        status: ToolStatus,
    },
    ToolResult {
        tool_id: String,
        output: String,
        is_error: bool,
    },
    Error(String),
    Image {
        media_type: String,
        data: String,
    },
    System(String),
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

pub fn render_output(state: &OutputState, colors: &ThemeColors, height: u16) -> View {
    let messages = state.messages.get();
    let scroll = state.scroll_offset.get();
    
    let mut lines: Vec<View> = Vec::new();
    
    for msg in &messages {
        match msg {
            Message::User(text) => {
                lines.push(
                    View::row()
                        .padding_h(1)
                        .child(View::text("You: ".to_string()).fg(colors.user_msg).bold())
                        .child(View::text(text.clone()).fg(colors.fg))
                );
                lines.push(View::empty());
            }
            Message::Assistant(text) | Message::AssistantStreaming(text) => {
                lines.push(
                    View::row()
                        .padding_h(1)
                        .child(View::text("Claude: ".to_string()).fg(colors.claude).bold())
                );
                for line in text.lines() {
                    lines.push(
                        View::text(line.to_string())
                            .fg(colors.assistant_msg)
                            .padding_h(1)
                    );
                }
                lines.push(View::empty());
            }
            Message::ToolUse { tool_name, description, status, .. } => {
                let (icon, color) = match status {
                    ToolStatus::Running => ("⟳", colors.claude_blue),
                    ToolStatus::Done => ("✓", colors.success),
                    ToolStatus::Error => ("✗", colors.error),
                };
                lines.push(
                    View::row()
                        .padding_h(1)
                        .child(View::text(format!("{} {} ", icon, tool_name)).fg(color).bold())
                        .child(View::text(description.clone()).fg(colors.dim))
                );
            }
            Message::ToolResult { output, is_error, .. } => {
                if *is_error {
                    lines.push(
                        View::text(format!("Error: {}", output))
                            .fg(colors.error)
                            .padding_h(2)
                    );
                }
            }
            Message::Error(e) => {
                lines.push(
                    View::text(format!("Error: {}", e))
                        .fg(colors.error)
                        .padding_h(1)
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
            }
            Message::Image { .. } => {
                lines.push(
                    View::text("[Image]".to_string())
                        .fg(colors.dim)
                        .padding_h(1)
                );
            }
        }
    }
    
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
