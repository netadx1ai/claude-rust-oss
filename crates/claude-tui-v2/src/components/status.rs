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
        }
    }
}

impl StatusState {
    pub fn tick(&mut self) {
        if self.is_busy {
            self.spinner_frame = (self.spinner_frame + 1) % 10;
        }
    }
}

static SPINNER_FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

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
    
    let status_text = format!(
        " {} {} {} {} {} ",
        spinner, mode_str, state.model, tokens_str, cost_str
    );
    
    View::row()
        .height(SizeConstraint::Fixed(1))
        .child(View::text(status_text).fg(colors.dim))
}
