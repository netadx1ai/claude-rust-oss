use crate::core::view::View;
use crate::theme::{Theme, ThemeColors};

pub struct ThemePickerState {
    pub themes: Vec<(Theme, &'static str)>,
    pub selected: usize,
    pub current: Theme,
}

impl Default for ThemePickerState {
    fn default() -> Self {
        Self {
            themes: vec![
                (Theme::Dark, "Dark"),
                (Theme::Light, "Light"),
                (Theme::DarkDaltonized, "Dark (Daltonized)"),
                (Theme::LightDaltonized, "Light (Daltonized)"),
                (Theme::DarkAnsi, "Dark ANSI"),
                (Theme::LightAnsi, "Light ANSI"),
                (Theme::Auto, "Auto (detect terminal)"),
            ],
            selected: 0,
            current: Theme::Dark,
        }
    }
}

impl ThemePickerState {
    pub fn select_up(&mut self) { self.selected = self.selected.saturating_sub(1); }
    pub fn select_down(&mut self) { if self.selected + 1 < self.themes.len() { self.selected += 1; } }
    pub fn confirm(&mut self) -> Option<Theme> {
        self.themes.get(self.selected).map(|(t, _)| { self.current = *t; *t })
    }
}

pub fn render_theme_picker(state: &ThemePickerState, colors: &ThemeColors) -> View {
    let items: Vec<View> = state.themes.iter().enumerate().map(|(i, (theme, name))| {
        let selected = i == state.selected;
        let is_current = *theme == state.current;
        View::row()
            .padding_h(1)
            .child(View::text(if selected { "> " } else { "  " }.to_string()).fg(colors.accent))
            .child(View::text(name.to_string()).fg(if is_current { colors.accent } else { colors.fg }))
    }).collect();
    
    View::column()
        .border(true)
        .border_color(colors.accent)
        .border_title(" Select Theme ".to_string())
        .padding(1)
        .children(items)
}
