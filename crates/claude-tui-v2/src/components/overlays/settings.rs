use crate::core::view::View;
use crate::theme::ThemeColors;

pub struct SettingsState {
    pub entries: Vec<SettingEntry>,
    pub selected: usize,
}

pub struct SettingEntry {
    pub label: String,
    pub value: String,
    pub is_toggle: bool,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            entries: vec![
                SettingEntry { label: "Theme".to_string(), value: "Dark".to_string(), is_toggle: false },
                SettingEntry { label: "Vim Mode".to_string(), value: "Off".to_string(), is_toggle: true },
                SettingEntry { label: "Show Thinking".to_string(), value: "On".to_string(), is_toggle: true },
                SettingEntry { label: "Auto Accept".to_string(), value: "Off".to_string(), is_toggle: true },
            ],
            selected: 0,
        }
    }
}

impl SettingsState {
    pub fn select_up(&mut self) { self.selected = self.selected.saturating_sub(1); }
    pub fn select_down(&mut self) { if self.selected + 1 < self.entries.len() { self.selected += 1; } }
    pub fn toggle_selected(&mut self) -> Option<(String, String)> {
        if let Some(entry) = self.entries.get_mut(self.selected) {
            if entry.is_toggle {
                entry.value = if entry.value == "On" { "Off".to_string() } else { "On".to_string() };
                return Some((entry.label.clone(), entry.value.clone()));
            }
        }
        None
    }
}

pub fn render_settings(state: &SettingsState, colors: &ThemeColors) -> View {
    let items: Vec<View> = state.entries.iter().enumerate().map(|(i, entry)| {
        let selected = i == state.selected;
        let label_color = if selected { colors.accent } else { colors.fg };
        View::row()
            .padding_h(1)
            .child(View::text(if selected { "> " } else { "  " }.to_string()).fg(colors.accent))
            .child(View::text(entry.label.clone()).fg(label_color))
            .child(View::text(format!(" [{}]", entry.value)).fg(colors.dim))
    }).collect();
    
    View::column()
        .border(true)
        .border_color(colors.accent)
        .border_title(" Settings ".to_string())
        .padding(1)
        .children(items)
}
