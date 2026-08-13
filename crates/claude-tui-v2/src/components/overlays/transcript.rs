use crate::components::output::Message;
use crate::core::view::View;
use crate::theme::ThemeColors;

pub struct TranscriptState {
    pub scroll_offset: usize,
}

impl Default for TranscriptState {
    fn default() -> Self {
        Self { scroll_offset: 0 }
    }
}

impl TranscriptState {
    pub fn scroll_up(&mut self) {
        self.scroll_offset = self.scroll_offset.saturating_sub(1);
    }

    pub fn scroll_down(&mut self) {
        self.scroll_offset += 1;
    }
}

pub fn render_transcript(
    messages: &[Message],
    state: &TranscriptState,
    colors: &ThemeColors,
    height: u16,
) -> View {
    if messages.is_empty() {
        return View::column()
            .border(true)
            .border_color(colors.accent)
            .border_title(" Transcript (Ctrl+O to close) ".to_string())
            .padding(1)
            .child(View::text("No messages yet".to_string()).fg(colors.dim));
    }

    let mut items: Vec<View> = Vec::new();

    for msg in messages {
        let item = match msg {
            Message::User(t) => View::row()
                .child(View::text("\u{276F} ".to_string()).fg(colors.accent).bold())
                .child(View::text(truncate(t, 300)).fg(colors.fg)),
            Message::Assistant(t) | Message::AssistantStreaming(t) => View::row()
                .child(View::text(truncate(t, 300)).fg(colors.fg).padding_h(1)),
            Message::Thinking { text, .. } => View::row()
                .child(View::text("\u{25B8} ".to_string()).fg(colors.dim))
                .child(View::text(format!("Thinking: {}", truncate(text, 100))).fg(colors.dim).italic()),
            Message::ToolUse { tool_name, description, .. } => {
                let label = if description.is_empty() {
                    tool_name.clone()
                } else {
                    format!("{}  {}", tool_name, truncate(description, 60))
                };
                View::row()
                    .child(View::text("\u{23FA} ".to_string()).fg(colors.success))
                    .child(View::text(label).fg(colors.fg).bold())
            }
            Message::ToolResult { output, is_error, .. } => View::row()
                .child(View::text("  \u{23BF}  ".to_string()).fg(colors.dim))
                .child(View::text(truncate(output, 120)).fg(if *is_error { colors.error } else { colors.dim })),
            Message::Error(e) => View::row()
                .child(View::text("\u{23FA} ".to_string()).fg(colors.error))
                .child(View::text(format!("Error: {}", e)).fg(colors.error)),
            Message::System(t) => View::row()
                .child(View::text(truncate(t, 200)).fg(colors.dim).italic().padding_h(1)),
            _ => continue,
        };
        items.push(item);
    }

    // Apply scroll offset
    let visible_height = (height as usize).saturating_sub(4); // border + title + padding
    let max_scroll = items.len().saturating_sub(visible_height);
    let scroll = state.scroll_offset.min(max_scroll);
    let visible_items: Vec<View> = items.into_iter().skip(scroll).take(visible_height).collect();

    View::column()
        .flex_grow(1.0)
        .border(true)
        .border_color(colors.accent)
        .border_title(" Transcript (Esc / Ctrl+O to close) ".to_string())
        .padding(1)
        .children(visible_items)
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let truncated: String = s.chars().take(max_chars).collect();
        format!("{}...", truncated)
    }
}
