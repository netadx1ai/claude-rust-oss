use crate::core::view::View;
use crate::theme::ThemeColors;

pub struct HistorySearchState {
    pub query: String,
    pub history: Vec<String>,
    pub matches: Vec<(usize, String)>,
    pub selected: usize,
}

impl Default for HistorySearchState {
    fn default() -> Self {
        Self { query: String::new(), history: Vec::new(), matches: Vec::new(), selected: 0 }
    }
}

impl HistorySearchState {
    pub fn update_query(&mut self, q: String) {
        self.query = q;
        self.matches = self.history.iter().enumerate()
            .filter(|(_, h)| h.contains(&self.query))
            .map(|(i, h)| (i, h.clone()))
            .collect();
        self.selected = 0;
    }
    pub fn select_up(&mut self) { self.selected = self.selected.saturating_sub(1); }
    pub fn select_down(&mut self) { if self.selected + 1 < self.matches.len() { self.selected += 1; } }
    pub fn confirm(&self) -> Option<String> { self.matches.get(self.selected).map(|(_, s)| s.clone()) }
}

pub fn render_history_search(state: &HistorySearchState, colors: &ThemeColors) -> View {
    let search_row = View::row()
        .padding_h(1)
        .child(View::text("Search: ".to_string()).fg(colors.accent))
        .child(View::text(state.query.clone()).fg(colors.fg));
    
    let items: Vec<View> = state.matches.iter().enumerate().take(10).map(|(i, (_, text))| {
        let selected = i == state.selected;
        let first_line = text.lines().next().unwrap_or("").to_string();
        View::row()
            .padding_h(1)
            .child(View::text(if selected { "> " } else { "  " }.to_string()).fg(colors.accent))
            .child(View::text(first_line).fg(if selected { colors.fg } else { colors.dim }))
    }).collect();
    
    View::column()
        .border(true)
        .border_color(colors.accent)
        .border_title(" History Search ".to_string())
        .padding(1)
        .child(search_row)
        .children(items)
}
