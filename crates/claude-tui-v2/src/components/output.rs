use crate::core::signal::Signal;
use crate::core::view::{Overflow, SizeConstraint, View};
use crate::theme::ThemeColors;
use crate::components::markdown::render_markdown;
/// Padding overhead for assistant message icon prefix (padding_h*2 + icon width).
const ASSISTANT_WIDTH_OVERHEAD: u16 = 6;
/// Padding overhead for tool label (padding + icon + space + padding).
const TOOL_LABEL_OVERHEAD: usize = 7;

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
        input_json: Option<String>,
        status: ToolStatus,
    },
    ToolResult {
        tool_id: String,
        tool_name: String,
        output: String,
        is_error: bool,
        /// When true the full output is shown; when false it is truncated to 5 lines.
        expanded: bool,
    },
    PermissionPrompt {
        tool_name: String,
        description: String,
        command: Option<String>,
        file_path: Option<String>,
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
}

impl Default for OutputState {
    fn default() -> Self {
        Self {
            messages: Signal::new(Vec::new()),
        }
    }
}

impl OutputState {
    pub fn push(&self, msg: Message) {
        self.messages.update(|v| v.push(msg));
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

    /// Toggle the `expanded` flag on the last `ToolResult` message.
    /// Returns `true` if a message was found and toggled.
    pub fn expand_last_sub_message(&self) -> bool {
        self.messages.update(|msgs| {
            for msg in msgs.iter_mut().rev() {
                match msg {
                    Message::ToolResult { expanded, .. } => {
                        *expanded = !*expanded;
                        return;
                    }
                    _ => {}
                }
            }
        });
        // Check if we actually found one (returns true if any ToolResult/ToolOutput exists).
        self.messages.get().iter().rev().any(|m| {
            matches!(m, Message::ToolResult { .. })
        })
    }
}

/// Spinner frames for running tools (braille dots, matching JS VBq).
const SPINNER_FRAMES: &[char] = &['\u{2802}', '\u{2810}'];

pub fn render_output(state: &OutputState, colors: &ThemeColors, height: u16, width: u16, frame: usize, color_frame: usize) -> View {
    let messages = state.messages.get();

    let mut lines: Vec<View> = Vec::new();

    for msg in messages.iter() {
        match msg {
            // ── 1. User message — JS-style: ❯ prompt ──────────────────
            Message::User(text) => {
                lines.push(View::empty());
                for (i, line) in text.lines().enumerate() {
                    if i == 0 {
                        lines.push(
                            View::row().padding_h(1)
                                .child(View::text("\u{276F} ").fg(colors.accent).bold())
                                .child(View::text(line.to_string()).fg(colors.fg))
                        );
                    } else {
                        lines.push(
                            View::text(format!("  {}", line)).fg(colors.fg).padding_h(1)
                        );
                    }
                }
                lines.push(View::empty());
            }

            // ── 2. Assistant message — clean markdown output ─────────
            Message::Assistant(text) | Message::AssistantStreaming(text) => {
                let text = strip_role_prefix(text);
                let mut content_views = render_markdown(text, colors, Some(width.saturating_sub(ASSISTANT_WIDTH_OVERHEAD)));
                // Drop leading empty/spacer views so ⏺ lands on the first real content line.
                while matches!(content_views.first().map(|v| &v.content), Some(crate::core::view::ViewContent::Empty)) {
                    content_views.remove(0);
                }
                if !content_views.is_empty() {
                    let first = content_views.remove(0);
                    lines.push(
                        View::row().padding_h(1)
                            .child(View::text("\u{23FA} ".to_string()).fg(colors.success))
                            .child(first)
                    );
                    for view in content_views {
                        lines.push(view.padding_h(2));
                    }
                }
                lines.push(View::empty());
            }

            // ── 5. Thinking block — collapsible ──────────────────────
            Message::Thinking { text, collapsed } => {
                let icon = if *collapsed { "\u{25B8}" } else { "\u{25BE}" };
                let duration_hint = if text.len() > 500 { " (long)" } else { "" };
                lines.push(
                    View::text(format!(" {} Thinking{}", icon, duration_hint))
                        .fg(colors.dim).italic().padding_h(1)
                );
                if !*collapsed {
                    let max_visible = (height as usize / 5).max(5);
                    let total = text.lines().count();
                    for (i, line) in text.lines().enumerate() {
                        if i >= max_visible {
                            let remaining = total - max_visible;
                            lines.push(
                                View::text(format!("     \u{2026} +{} lines", remaining))
                                    .fg(colors.dim).italic().padding_h(1)
                            );
                            break;
                        }
                        lines.push(
                            View::text(format!("  {}", line))
                                .fg(colors.dim).italic().padding_h(2)
                        );
                    }
                }
                lines.push(View::empty());
            }

            // ── 3. Tool use — JS-style: ⏺ ToolName(description) ──────
            Message::ToolUse { tool_name, description, input_json, status, .. } => {
                let (dot_icon, dot_color) = match status {
                    ToolStatus::Running => {
                        let color = colors.rainbow_shimmer[(color_frame / 13) % colors.rainbow_shimmer.len()];
                        ("\u{23FA}".to_string(), color)
                    }
                    ToolStatus::Done => ("\u{23FA}".to_string(), colors.success),
                    ToolStatus::Error => ("\u{23FA}".to_string(), colors.error),
                };

                // Extract a human-readable summary from input_json if description is empty.
                let effective_desc = if !description.is_empty() {
                    description.clone()
                } else if let Some(json_str) = input_json {
                    extract_tool_description(json_str)
                } else {
                    String::new()
                };

                // Bash tool: bordered box around the command (JS parity).
                if tool_name == "Bash" {
                    let cmd_text = if !effective_desc.is_empty() {
                        effective_desc.clone()
                    } else {
                        "...".to_string()
                    };
                    let inner_w = (width as usize).saturating_sub(6).max(10);
                    // Top border: ╭─ $ command ─────╮
                    let header = format!("$ {}", cmd_text);
                    let header_display: String = if header.len() > inner_w.saturating_sub(4) {
                        format!("{}…", &header[..inner_w.saturating_sub(5)])
                    } else {
                        header.clone()
                    };
                    let pad_len = inner_w.saturating_sub(header_display.len() + 3);
                    let top = format!(" \u{256D}\u{2500} {} {}\u{256E}",
                        header_display, "\u{2500}".repeat(pad_len));
                    lines.push(View::text(top).fg(colors.bash_border));
                    // Bottom border: ╰─────────────────╯
                    let bottom = format!(" \u{2570}{}\u{256F}", "\u{2500}".repeat(inner_w + 1));
                    lines.push(View::text(bottom).fg(colors.bash_border));
                } else {
                    // Non-Bash tools: standard dot icon + label.
                    let max_label = (width as usize).saturating_sub(TOOL_LABEL_OVERHEAD).max(20);
                    // Agent tool: append model info if available.
                    let extra_info = if tool_name == "Agent" {
                        input_json.as_ref().and_then(|j| {
                            serde_json::from_str::<serde_json::Value>(j).ok()
                        }).and_then(|v| {
                            let model = v.get("model").and_then(|m| m.as_str()).unwrap_or("");
                            let agent_type = v.get("subagent_type").and_then(|m| m.as_str()).unwrap_or("");
                            if !model.is_empty() || !agent_type.is_empty() {
                                let parts: Vec<&str> = [agent_type, model].iter().copied().filter(|s| !s.is_empty()).collect();
                                Some(format!(" ({})", parts.join(", ")))
                            } else {
                                None
                            }
                        }).unwrap_or_default()
                    } else {
                        String::new()
                    };

                    let label = if effective_desc.is_empty() {
                        format!("{}{}", tool_name, extra_info)
                    } else {
                        let full = format!("{}  {}{}", tool_name, effective_desc, extra_info);
                        if full.len() > max_label {
                            format!("{}…", &full[..max_label.saturating_sub(1)])
                        } else {
                            full
                        }
                    };

                    lines.push(
                        View::row().padding_h(1)
                            .child(View::text(format!("{} ", dot_icon)).fg(dot_color))
                            .child(View::text(label).fg(colors.fg).bold())
                    );
                }
            }

            // ── Tool result — JS-style compact summaries + diff view ──
            Message::ToolResult { tool_name, output, is_error, expanded, .. } => {
                if !output.is_empty() {
                    let is_diff_tool = matches!(tool_name.to_lowercase().as_str(), "edit" | "write");
                    let is_compact_tool = matches!(tool_name.as_str(), "Read" | "Glob" | "Grep");
                    let base_fg = if *is_error { colors.error } else { colors.dim };
                    let total = output.lines().count();

                    if is_compact_tool && !*expanded && !*is_error {
                        // Compact tools collapsed: single metadata summary, zero content lines.
                        let summary = match tool_name.as_str() {
                            "Read"  => format!("{} lines", total),
                            "Glob"  => format!("{} files", total),
                            "Grep"  => format!("{} matches", total),
                            _       => unreachable!(),
                        };
                        lines.push(
                            View::text(format!("  \u{23BF}  {} (ctrl+o to expand)", summary))
                                .fg(colors.dim).italic().padding_h(1)
                        );
                    } else if is_diff_tool || *expanded {
                        // Diff tools always full; expanded compact/other tools also full.
                        for (i, line) in output.lines().enumerate() {
                            let prefix = if i == 0 { "  \u{23BF}  " } else { "     " };
                            let line_fg = if is_diff_tool && !*is_error {
                                if line.starts_with('+') || line.starts_with('>') {
                                    colors.diff_added_word
                                } else if line.starts_with('-') || line.starts_with('<') {
                                    colors.diff_removed_word
                                } else if line.starts_with("@@") {
                                    colors.accent
                                } else {
                                    base_fg
                                }
                            } else {
                                base_fg
                            };
                            lines.push(
                                View::text(format!("{}{}", prefix, line)).fg(line_fg).padding_h(1)
                            );
                        }
                    } else {
                        // Non-compact, non-diff tools (Bash, Agent, etc.): truncate to ~5 lines.
                        let max_visible = (height as usize / 4).max(5);
                        for (i, line) in output.lines().enumerate() {
                            if i >= max_visible {
                                let remaining = total - max_visible;
                                lines.push(
                                    View::text(format!("     \u{2026} +{} lines (ctrl+o to expand)", remaining))
                                        .fg(colors.dim).italic().padding_h(1)
                                );
                                break;
                            }
                            let prefix = if i == 0 { "  \u{23BF}  " } else { "     " };
                            lines.push(
                                View::text(format!("{}{}", prefix, line)).fg(base_fg).padding_h(1)
                            );
                        }
                    }
                }
                lines.push(View::empty());
            }

            // ── Permission prompt — inline with tool calls ──────────
            Message::PermissionPrompt { tool_name, description, command, file_path } => {
                lines.push(
                    View::row().padding_h(1)
                        .child(View::text("\u{23FA} ".to_string()).fg(colors.permission))
                        .child(View::text("Permission Required".to_string()).fg(colors.permission).bold())
                );
                lines.push(
                    View::row().padding_h(2)
                        .child(View::text("Tool: ".to_string()).fg(colors.dim))
                        .child(View::text(tool_name.clone()).fg(colors.fg).bold())
                );
                if !description.is_empty() {
                    lines.push(
                        View::text(format!("    {}", description)).fg(colors.fg).padding_h(1)
                    );
                }
                if let Some(cmd) = command {
                    lines.push(
                        View::row().padding_h(2)
                            .child(View::text("Command: ".to_string()).fg(colors.dim))
                            .child(View::text(cmd.clone()).fg(colors.warning))
                    );
                }
                if let Some(path) = file_path {
                    lines.push(
                        View::row().padding_h(2)
                            .child(View::text("Path: ".to_string()).fg(colors.dim))
                            .child(View::text(path.clone()).fg(colors.fg))
                    );
                }
                lines.push(
                    View::text("    [Y]es  [A]lways  [N]o  [D]eny always".to_string())
                        .fg(colors.permission).padding_h(1)
                );
                lines.push(View::empty());
            }

            // ── 4. Error message ─────────────────────────────────────
            Message::Error(e) => {
                lines.push(
                    View::row().padding_h(1)
                        .child(View::text("\u{23FA} ").fg(colors.error))
                        .child(View::text(format!("Error: {}", e)).fg(colors.error))
                );
                lines.push(View::empty());
            }

            // ── 6. System messages (italic, dimmed, no prefix) ───────────
            Message::System(s) => {
                lines.push(
                    View::text(s.clone()).fg(colors.dim).italic().padding_h(1)
                );
                lines.push(View::empty());
            }

            Message::Image { media_type, .. } => {
                lines.push(
                    View::row().padding_h(1)
                        .child(View::text("[image]").fg(colors.dim).italic())
                        .child(View::text(format!(" {}", media_type)).fg(colors.dim))
                );
            }

            Message::Separator => {
                lines.push(View::text("\u{2500}".repeat(width as usize)).fg(colors.separator));
            }
        }
    }

    // Show only the tail that fits the viewport — older content is in terminal scrollback.
    let visible = height as usize;
    let skip = lines.len().saturating_sub(visible);
    let visible_lines: Vec<View> = lines.into_iter().skip(skip).take(visible).collect();

    View::column()
        .flex_grow(1.0)
        .overflow_y(Overflow::Hidden)
        .children(visible_lines)
}

/// Extract a human-readable summary from tool input JSON.
fn extract_tool_description(json_str: &str) -> String {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(json_str) else {
        return String::new();
    };
    let obj = match val.as_object() {
        Some(o) => o,
        None => return String::new(),
    };
    // Priority order of fields to display
    for key in &["command", "file_path", "pattern", "query", "prompt", "description", "url", "subject"] {
        if let Some(v) = obj.get(*key) {
            if let Some(s) = v.as_str() {
                let s = s.trim();
                if !s.is_empty() {
                    // Truncate very long values and collapse newlines
                    let oneline: String = s.chars().take(120).map(|c| if c == '\n' { ' ' } else { c }).collect();
                    return oneline;
                }
            }
        }
    }
    String::new()
}

fn strip_role_prefix(text: &str) -> &str {
    let t = text.trim_start();
    for prefix in &["Claude:\n", "Claude\n", "claude:\n", "claude\n"] {
        if t.starts_with(prefix) {
            return t[prefix.len()..].trim_start();
        }
    }
    // "Claude: text on same line" — only strip if it looks like a role label
    // (first word is exactly "Claude:" and is followed by a space)
    if let Some(rest) = t.strip_prefix("Claude: ") {
        // Only strip if the rest doesn't itself start with another role marker
        if !rest.starts_with("Claude") {
            return rest;
        }
    }
    text
}
