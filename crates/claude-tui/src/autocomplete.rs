//! Slash-command autocomplete popup for the input area.
//!
//! When the user types `/` at the start of input, shows a filtered list of
//! available slash commands. Tab/Enter selects, Esc dismisses.

use claude_skills::registry::SkillRegistry;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Widget},
};

use crate::theme::ThemeColors;

/// Available slash commands for autocomplete.
const SLASH_COMMANDS: &[&str] = &[
    "/compact",
    "/commit",
    "/commit-push-pr",
    "/simplify",
    "/batch",
    "/loop",
    "/claude-api",
    "/debug",
    "/insights",
    "/init-verifiers",
    "/help",
    "/model",
    "/theme",
    "/config",
    "/quit",
];

/// State for the autocomplete popup.
#[derive(Debug, Clone)]
pub struct AutocompleteState {
    /// Filtered list of matching suggestions.
    pub suggestions: Vec<String>,
    /// Currently selected index in the suggestion list.
    pub selected: usize,
    /// The prefix the user typed after `/`.
    pub prefix: String,
}

impl AutocompleteState {
    /// Create a new autocomplete state by filtering commands against the given prefix.
    ///
    /// `prefix` should be the text after the leading `/`, e.g. for `/com` pass `"com"`.
    pub fn new(prefix: &str) -> Self {
        let query = format!("/{prefix}");
        let suggestions: Vec<String> = SLASH_COMMANDS
            .iter()
            .filter(|cmd| cmd.starts_with(&query))
            .map(|cmd| cmd.to_string())
            .collect();
        Self {
            suggestions,
            selected: 0,
            prefix: prefix.to_string(),
        }
    }

    /// Update the filter with a new prefix.
    pub fn update_filter(&mut self, prefix: &str) {
        let query = format!("/{prefix}");
        self.suggestions = SLASH_COMMANDS
            .iter()
            .filter(|cmd| cmd.starts_with(&query))
            .map(|cmd| cmd.to_string())
            .collect();
        self.prefix = prefix.to_string();
        // Clamp selection.
        if self.selected >= self.suggestions.len() {
            self.selected = self.suggestions.len().saturating_sub(1);
        }
    }

    /// Move selection up.
    pub fn select_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    /// Move selection down.
    pub fn select_down(&mut self) {
        if !self.suggestions.is_empty() && self.selected + 1 < self.suggestions.len() {
            self.selected += 1;
        }
    }

    /// Return the currently selected command, if any.
    pub fn selected_command(&self) -> Option<&str> {
        self.suggestions.get(self.selected).map(|s| s.as_str())
    }

    /// Returns `true` if there are suggestions to show.
    pub fn has_suggestions(&self) -> bool {
        !self.suggestions.is_empty()
    }

    /// Build the widget.
    pub fn widget<'a>(&'a self, colors: &ThemeColors) -> AutocompleteWidget<'a> {
        AutocompleteWidget {
            state: self,
            colors: colors.clone(),
        }
    }
}

/// A single autocomplete command entry with metadata.
#[derive(Debug, Clone)]
pub struct AutocompleteItem {
    /// The slash command string, e.g. `"/compact"`.
    pub command: String,
    /// Short description of what the command does.
    pub description: String,
    /// Category: `"builtin"` or `"skill"`.
    pub category: String,
}

impl AutocompleteState {
    /// Build a list of all autocomplete commands by merging builtins with skills
    /// from the provided registry.
    pub fn load_from_registry(registry: &SkillRegistry) -> Vec<AutocompleteItem> {
        let mut commands = Self::builtin_commands();
        for skill in registry.list_invocable() {
            commands.push(AutocompleteItem {
                command: format!("/{}", skill.name),
                description: skill.description.clone(),
                category: "skill".to_string(),
            });
        }
        commands
    }

    /// Return the hardcoded built-in commands as `AutocompleteItem` values.
    fn builtin_commands() -> Vec<AutocompleteItem> {
        SLASH_COMMANDS
            .iter()
            .map(|cmd| AutocompleteItem {
                command: cmd.to_string(),
                description: String::new(),
                category: "builtin".to_string(),
            })
            .collect()
    }
}

/// Check whether the current input text should trigger autocomplete.
///
/// Returns `Some(prefix)` if the input starts with `/` and is a single line,
/// or `None` if autocomplete should not be shown.
pub fn should_autocomplete(input_text: &str) -> Option<String> {
    let trimmed = input_text.trim_end();
    if trimmed.starts_with('/') && !trimmed.contains('\n') {
        // Extract the part after `/`.
        Some(trimmed[1..].to_string())
    } else {
        None
    }
}

/// Widget that renders the autocomplete popup above the input area.
pub struct AutocompleteWidget<'a> {
    state: &'a AutocompleteState,
    colors: ThemeColors,
}

impl Widget for AutocompleteWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if self.state.suggestions.is_empty() {
            return;
        }

        let popup_height = (self.state.suggestions.len() as u16 + 2)
            .min(12)
            .min(area.height);
        let popup_width = 30u16.min(area.width.saturating_sub(2));

        // Position above the provided area (input area), aligned to the left.
        let popup_y = area.y.saturating_sub(popup_height);
        let popup = Rect::new(area.x + 1, popup_y, popup_width, popup_height);

        Clear.render(popup, buf);

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(self.colors.border_focused))
            .title(" Commands ");

        let inner = block.inner(popup);
        block.render(popup, buf);

        let max_visible = inner.height as usize;
        let mut lines: Vec<Line<'static>> = Vec::new();

        // Determine visible window around the selected item.
        let start = if self.state.selected >= max_visible {
            self.state.selected - max_visible + 1
        } else {
            0
        };

        for (i, cmd) in self.state.suggestions.iter().enumerate().skip(start).take(max_visible) {
            let is_selected = i == self.state.selected;
            let style = if is_selected {
                Style::default()
                    .fg(self.colors.selection_fg)
                    .bg(self.colors.selection_bg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(self.colors.fg)
            };

            let marker = if is_selected { "> " } else { "  " };
            lines.push(Line::from(vec![
                Span::styled(marker.to_string(), style),
                Span::styled(cmd.clone(), style),
            ]));
        }

        let paragraph = Paragraph::new(lines)
            .style(Style::default().fg(self.colors.fg));
        paragraph.render(inner, buf);
    }
}
