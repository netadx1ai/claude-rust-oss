use crate::app_mode::AppMode;
use crate::core::view::{SizeConstraint, View};
use crate::theme::ThemeColors;

pub struct StatusState {
    pub model: String,
    pub mode: AppMode,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub cost_usd: f64,
    pub spinner_frame: usize,
    pub is_busy: bool,
    pub hint: Option<String>,
}

impl Default for StatusState {
    fn default() -> Self {
        Self {
            model: String::new(),
            mode: AppMode::Input,
            tokens_in: 0,
            tokens_out: 0,
            cost_usd: 0.0,
            spinner_frame: 0,
            is_busy: false,
            hint: None,
        }
    }
}

impl StatusState {
    pub fn tick(&mut self) {
        if self.is_busy {
            self.spinner_frame = (self.spinner_frame + 1) % 10;
        }
    }
    
    pub fn set_hint(&mut self, hint: impl Into<String>) {
        self.hint = Some(hint.into());
    }
    
    pub fn clear_hint(&mut self) {
        self.hint = None;
    }
}

static SPINNER_FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// Get keybinding hints based on current mode
fn get_keybinding_hints(mode: AppMode, colors: &ThemeColors) -> Vec<View> {
    let hints: Vec<(&str, &str)> = match mode {
        AppMode::Input => vec![
            ("Ctrl+R", "History"),
            ("Ctrl+T", "Todos"),
            ("Ctrl+O", "Transcript"),
            ("Tab", "Complete"),
        ],
        AppMode::Streaming => vec![
            ("Ctrl+C", "Interrupt"),
        ],
        AppMode::PermissionPrompt => vec![
            ("y", "Allow"),
            ("a", "Always"),
            ("n", "Deny"),
            ("d", "Never"),
        ],
        AppMode::Settings => vec![
            ("↑/↓", "Navigate"),
            ("Enter", "Toggle"),
            ("q", "Close"),
        ],
        AppMode::ModelPicker => vec![
            ("↑/↓", "Navigate"),
            ("Enter", "Select"),
            ("q", "Close"),
        ],
        AppMode::ThemePicker => vec![
            ("↑/↓", "Navigate"),
            ("Enter", "Select"),
            ("q", "Close"),
        ],
        AppMode::HistorySearch => vec![
            ("↑/↓", "Navigate"),
            ("Enter", "Select"),
            ("Esc", "Cancel"),
        ],
        AppMode::TodoPanel => vec![
            ("↑/↓", "Navigate"),
            ("q", "Close"),
        ],
        AppMode::DiffDialog => vec![
            ("y", "Accept"),
            ("n", "Reject"),
            ("↑/↓", "Scroll"),
        ],
        _ => vec![],
    };
    
    hints.iter().map(|(key, action)| {
        View::row()
            .child(View::text(format!("{} ", key).to_string()).fg(colors.accent).bold())
            .child(View::text(format!("{}", action).to_string()).fg(colors.dim))
    }).collect()
}

pub fn render_status(state: &StatusState, colors: &ThemeColors) -> View {
    let spinner = if state.is_busy {
        SPINNER_FRAMES[state.spinner_frame % SPINNER_FRAMES.len()]
    } else {
        " "
    };

    let mode_str = match state.mode {
        AppMode::Input => "INSERT",
        AppMode::Streaming => "STREAMING",
        AppMode::ToolExecution => "TOOL",
        AppMode::PermissionPrompt => "PERMISSION",
        AppMode::Settings => "SETTINGS",
        AppMode::ModelPicker => "MODEL",
        AppMode::ThemePicker => "THEME",
        AppMode::HistorySearch => "SEARCH",
        AppMode::TodoPanel => "TODOS",
        AppMode::DiffDialog => "DIFF",
        _ => "NORMAL",
    };

    let cost_str = if state.cost_usd > 0.0 {
        format!("${:.4}", state.cost_usd)
    } else {
        String::new()
    };

    let tokens_str = if state.tokens_in > 0 || state.tokens_out > 0 {
        format!("↑{} ↓{}", state.tokens_in, state.tokens_out)
    } else {
        String::new()
    };

    // Left section: spinner, mode, model
    let left_section = View::row()
        .padding_h(1)
        .child(View::text(format!("{} ", spinner).to_string()).fg(colors.claude))
        .child(View::text(format!("{} ", mode_str).to_string()).fg(colors.accent).bold())
        .child(View::text(format!("{} ", state.model).to_string()).fg(colors.fg));

    // Right section: tokens, cost
    let mut right_items: Vec<View> = Vec::new();
    if !tokens_str.is_empty() {
        right_items.push(View::text(tokens_str).fg(colors.dim));
    }
    if !cost_str.is_empty() {
        right_items.push(View::text(cost_str).fg(colors.success).bold());
    }
    let right_section = View::row()
        .padding_h(1)
        .children(right_items);

    // Combine sections
    let main_row = View::row()
        .child(left_section)
        .child(View::row().flex_grow(1.0))
        .child(right_section);

    // Add keybinding hints if no custom hint
    let mut content: Vec<View> = Vec::new();
    content.push(main_row);
    
    if let Some(ref hint) = state.hint {
        content.push(
            View::row()
                .padding_h(1)
                .child(View::text(hint.clone()).fg(colors.dim).italic())
        );
    } else {
        let hints = get_keybinding_hints(state.mode, colors);
        if !hints.is_empty() {
            content.push(
                View::row()
                    .padding_h(1)
                    .children(hints)
            );
        }
    }

    View::column()
        .height(SizeConstraint::Fixed(1))
        .children(content)
}
