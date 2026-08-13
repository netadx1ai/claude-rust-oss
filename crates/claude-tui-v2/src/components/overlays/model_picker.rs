use crate::core::view::View;
use crate::theme::ThemeColors;

pub struct ModelPickerState {
    pub models: Vec<String>,
    pub selected: usize,
    pub current: String,
}

impl Default for ModelPickerState {
    fn default() -> Self {
        Self {
            models: vec![
                "claude-opus-4-5".to_string(),
                "claude-sonnet-4-5".to_string(),
                "claude-haiku-4-5".to_string(),
            ],
            selected: 0,
            current: "claude-sonnet-4-5".to_string(),
        }
    }
}

impl ModelPickerState {
    pub fn select_up(&mut self) { self.selected = self.selected.saturating_sub(1); }
    pub fn select_down(&mut self) { if self.selected + 1 < self.models.len() { self.selected += 1; } }
    pub fn confirm(&mut self) -> Option<String> {
        self.models.get(self.selected).cloned().map(|m| { self.current = m.clone(); m })
    }
}

pub fn render_model_picker(state: &ModelPickerState, colors: &ThemeColors) -> View {
    let items: Vec<View> = state.models.iter().enumerate().map(|(i, model)| {
        let selected = i == state.selected;
        let is_current = model == &state.current;
        View::row()
            .padding_h(1)
            .child(View::text(if selected { "> " } else { "  " }.to_string()).fg(colors.accent))
            .child(View::text(model.clone()).fg(if is_current { colors.accent } else { colors.fg }))
            .child(if is_current { View::text(" (current)".to_string()).fg(colors.dim) } else { View::empty() })
    }).collect();
    
    View::column()
        .border(true)
        .border_color(colors.accent)
        .border_title(" Select Model ".to_string())
        .padding(1)
        .children(items)
}
