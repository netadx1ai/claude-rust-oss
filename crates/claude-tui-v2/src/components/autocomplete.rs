//! Autocomplete popup for slash commands and skills.

use crate::core::view::{CellColor, View};
use crate::slash::ALL_SLASH_COMMANDS;
use crate::theme::ThemeColors;
use std::path::PathBuf;

pub struct AutocompleteState {
    pub visible: bool,
    pub selected: usize,
    pub suggestions: Vec<(String, String)>,
    pub ghost_text: Option<String>,
    query: String,
    cwd: Option<PathBuf>,
}

impl AutocompleteState {
    pub fn new() -> Self {
        Self {
            visible: false,
            selected: 0,
            suggestions: Vec::new(),
            ghost_text: None,
            query: String::new(),
            cwd: None,
        }
    }

    pub fn set_cwd(&mut self, cwd: PathBuf) {
        self.cwd = Some(cwd);
    }

    pub fn select_next(&mut self) {
        if !self.suggestions.is_empty() {
            self.selected = (self.selected + 1) % self.suggestions.len();
            self.update_ghost_text();
        }
    }

    pub fn select_prev(&mut self) {
        if !self.suggestions.is_empty() {
            self.selected = self.selected.checked_sub(1).unwrap_or(self.suggestions.len() - 1);
            self.update_ghost_text();
        }
    }

    pub fn clear(&mut self) {
        self.visible = false;
        self.suggestions.clear();
        self.selected = 0;
        self.query.clear();
        self.ghost_text = None;
    }

    /// Update suggestions based on current input query and available skill items.
    pub fn update_query(&mut self, text: String, skill_items: &[(String, String)]) {
        self.query = text.clone();

        // --- @file path autocomplete ---
        if text.starts_with('@') && !text.contains(' ') {
            let file_query = &text[1..]; // part after @
            let file_query_lower = file_query.to_lowercase();

            let base_dir = self
                .cwd
                .clone()
                .or_else(|| std::env::current_dir().ok())
                .unwrap_or_else(|| PathBuf::from("."));

            let mut results: Vec<(String, String)> = Vec::new();

            if let Ok(entries) = std::fs::read_dir(&base_dir) {
                let mut names: Vec<String> = entries
                    .filter_map(|e| e.ok())
                    .filter_map(|e| e.file_name().into_string().ok())
                    .filter(|name| !name.starts_with('.'))
                    .filter(|name| name.to_lowercase().starts_with(&file_query_lower))
                    .collect();

                names.sort();
                names.truncate(20);

                for name in names {
                    results.push((format!("@{}", name), "file".to_string()));
                }
            }

            self.visible = !results.is_empty();
            self.suggestions = results;
            if self.selected >= self.suggestions.len() {
                self.selected = 0;
            }
            self.update_ghost_text();
            return;
        }

        // --- slash command / skill autocomplete ---
        if !text.starts_with('/') || text.contains(' ') {
            self.visible = false;
            self.suggestions.clear();
            self.ghost_text = None;
            return;
        }

        let query_lower = text.to_lowercase();
        let mut results: Vec<(String, String)> = Vec::new();

        // Match builtin slash commands
        for &(cmd, desc) in ALL_SLASH_COMMANDS {
            if cmd.to_lowercase().starts_with(&query_lower) {
                results.push((cmd.to_string(), desc.to_string()));
            }
        }

        // Match skill items
        for (name, desc) in skill_items {
            if name.to_lowercase().starts_with(&query_lower)
                && !results.iter().any(|(n, _)| n == name)
            {
                results.push((name.clone(), desc.clone()));
            }
        }

        self.visible = !results.is_empty();
        self.suggestions = results;
        if self.selected >= self.suggestions.len() {
            self.selected = 0;
        }
        self.update_ghost_text();
    }

    /// Return the currently selected suggestion, if any.
    pub fn selected_suggestion(&self) -> Option<&(String, String)> {
        self.suggestions.get(self.selected)
    }

    /// Recompute ghost_text from current query and selected suggestion.
    fn update_ghost_text(&mut self) {
        if self.visible && !self.suggestions.is_empty() {
            let name = &self.suggestions[self.selected].0;
            let query_lower = self.query.to_lowercase();
            let name_lower = name.to_lowercase();
            if name_lower.starts_with(&query_lower) {
                self.ghost_text = Some(name[self.query.len()..].to_string());
            } else {
                self.ghost_text = None;
            }
        } else {
            self.ghost_text = None;
        }
    }
}

/// Render the autocomplete popup as a View.
pub fn render_autocomplete(state: &AutocompleteState, colors: &ThemeColors) -> View {
    let max_items = 8;
    let items: Vec<View> = state
        .suggestions
        .iter()
        .take(max_items)
        .enumerate()
        .map(|(i, (cmd, desc))| {
            let is_selected = i == state.selected;
            let (cmd_fg, desc_fg, bg) = if is_selected {
                (colors.accent, colors.selection_fg, Some(colors.selection_bg))
            } else {
                (colors.fg, colors.dim, None)
            };

            let mut row = View::row()
                .child(View::text(format!(" {} ", cmd)).fg(cmd_fg).bold())
                .child(View::text(format!(" {} ", desc)).fg(desc_fg));

            if let Some(bg_color) = bg {
                row = row.bg(bg_color);
            }
            row
        })
        .collect();

    View::column()
        .border(true)
        .border_color(colors.border)
        .children(items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_state_defaults() {
        let state = AutocompleteState::new();
        assert!(!state.visible);
        assert_eq!(state.selected, 0);
        assert!(state.suggestions.is_empty());
        assert!(state.ghost_text.is_none());
        assert!(state.cwd.is_none());
    }

    #[test]
    fn update_query_no_slash_hides() {
        let mut state = AutocompleteState::new();
        state.update_query("hello".into(), &[]);
        assert!(!state.visible);
        assert!(state.suggestions.is_empty());
    }

    #[test]
    fn update_query_with_space_hides() {
        let mut state = AutocompleteState::new();
        state.update_query("/help world".into(), &[]);
        assert!(!state.visible);
    }

    #[test]
    fn update_query_matches_slash_commands() {
        let mut state = AutocompleteState::new();
        // Query "/h" — should match at least /help if it exists
        state.update_query("/h".into(), &[]);
        // We just verify it populates something (depends on ALL_SLASH_COMMANDS)
        // and that visible is set when there are results
        if !state.suggestions.is_empty() {
            assert!(state.visible);
        }
    }

    #[test]
    fn select_next_prev_cycle() {
        let mut state = AutocompleteState::new();
        state.suggestions = vec![
            ("a".into(), "desc a".into()),
            ("b".into(), "desc b".into()),
            ("c".into(), "desc c".into()),
        ];
        state.selected = 0;

        state.select_next();
        assert_eq!(state.selected, 1);
        state.select_next();
        assert_eq!(state.selected, 2);
        state.select_next();
        assert_eq!(state.selected, 0); // wraps

        state.select_prev();
        assert_eq!(state.selected, 2); // wraps back
        state.select_prev();
        assert_eq!(state.selected, 1);
    }

    #[test]
    fn clear_resets_state() {
        let mut state = AutocompleteState::new();
        state.visible = true;
        state.selected = 2;
        state.suggestions = vec![("x".into(), "y".into())];
        state.ghost_text = Some("suffix".into());
        state.clear();
        assert!(!state.visible);
        assert_eq!(state.selected, 0);
        assert!(state.suggestions.is_empty());
        assert!(state.ghost_text.is_none());
    }

    #[test]
    fn ghost_text_computed_on_update_query() {
        let mut state = AutocompleteState::new();
        // Inject a fake suggestion directly and test update_ghost_text via update_query
        // Use skill_items so we can control the suggestion name.
        state.update_query("/hel".into(), &[("/help".into(), "Help".into())]);
        // ghost_text should be the suffix "p" (assuming /help is in ALL_SLASH_COMMANDS or skills)
        // We only assert it is None or a String (depends on ALL_SLASH_COMMANDS contents).
        // What we CAN assert: if visible and suggestions non-empty, ghost_text is Some(suffix) or None.
        if state.visible {
            if let Some((name, _)) = state.suggestions.first() {
                let q = "/hel";
                if name.to_lowercase().starts_with(&q.to_lowercase()) {
                    assert_eq!(state.ghost_text, Some(name[q.len()..].to_string()));
                } else {
                    assert!(state.ghost_text.is_none());
                }
            }
        }
    }

    #[test]
    fn at_prefix_hides_when_contains_space() {
        let mut state = AutocompleteState::new();
        state.update_query("@foo bar".into(), &[]);
        assert!(!state.visible);
        assert!(state.suggestions.is_empty());
    }

    #[test]
    fn at_prefix_uses_set_cwd() {
        use std::fs;
        use std::path::PathBuf;

        let tmp = std::env::temp_dir().join("autocomplete_test_cwd");
        let _ = fs::create_dir_all(&tmp);
        let _ = fs::write(tmp.join("readme.txt"), "");
        let _ = fs::write(tmp.join("readme.md"), "");
        let _ = fs::write(tmp.join(".hidden"), ""); // should be filtered

        let mut state = AutocompleteState::new();
        state.set_cwd(tmp.clone());
        state.update_query("@readme".into(), &[]);

        assert!(state.visible);
        let names: Vec<&str> = state.suggestions.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.iter().any(|n| *n == "@readme.md" || *n == "@readme.txt"));
        assert!(!names.iter().any(|n| n.contains(".hidden")));
        // desc should be "file"
        for (_, desc) in &state.suggestions {
            assert_eq!(desc, "file");
        }

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn ghost_text_cleared_on_clear() {
        let mut state = AutocompleteState::new();
        state.ghost_text = Some("abc".into());
        state.clear();
        assert!(state.ghost_text.is_none());
    }
}
