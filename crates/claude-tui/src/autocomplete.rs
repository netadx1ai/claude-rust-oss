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

/// Available slash commands with descriptions.
const SLASH_COMMANDS: &[(&str, &str)] = &[
    ("/compact",        "compact conversation to save context"),
    ("/commit",         "stage and commit changes with ai message"),
    ("/commit-push-pr", "commit, push, and open a pull request"),
    ("/simplify",       "review changed code for quality and reuse"),
    ("/batch",          "run a prompt on multiple files in batch"),
    ("/loop",           "run a command on a recurring interval"),
    ("/claude-api",     "help with claude api / anthropic sdk"),
    ("/debug",          "diagnose and fix errors in the codebase"),
    ("/insights",       "summarise key learnings from this session"),
    ("/init-verifiers", "scaffold test and lint verification hooks"),
    ("/help",           "show available commands and keybindings"),
    ("/model",          "switch the active claude model"),
    ("/theme",          "pick a colour theme"),
    ("/config",         "open settings overlay"),
    ("/quit",           "exit claude"),
];

/// State for the autocomplete popup.
#[derive(Debug, Clone)]
pub struct AutocompleteState {
    /// Filtered list of matching suggestions (command, description).
    pub suggestions: Vec<(String, String)>,
    /// Currently selected index in the suggestion list.
    pub selected: usize,
    /// The prefix the user typed after `/`.
    pub prefix: String,
    /// Extra commands sourced from the skill registry (command, description).
    extra_commands: Vec<(String, String)>,
}

impl AutocompleteState {
    /// Create a new autocomplete state by filtering commands against the given prefix.
    ///
    /// `prefix` should be the text after the leading `/`, e.g. for `/com` pass `"com"`.
    pub fn new(prefix: &str) -> Self {
        Self::new_with_extra(prefix, &[])
    }

    /// Create a new autocomplete state that merges static built-in commands with
    /// extra skill commands sourced from the registry.
    ///
    /// `extra` is a slice of `(command, description)` pairs, e.g. from
    /// [`AutocompleteState::load_from_registry`].
    pub fn new_with_extra(prefix: &str, extra: &[(String, String)]) -> Self {
        let extra_commands = extra.to_vec();
        let query = format!("/{prefix}");
        let suggestions = Self::filter_with_extra(&query, &extra_commands);
        Self {
            suggestions,
            selected: 0,
            prefix: prefix.to_string(),
            extra_commands,
        }
    }

    fn filter(query: &str) -> Vec<(String, String)> {
        Self::filter_with_extra(query, &[])
    }

    fn filter_with_extra(query: &str, extra: &[(String, String)]) -> Vec<(String, String)> {
        let mut results: Vec<(String, String)> = SLASH_COMMANDS
            .iter()
            .filter(|(cmd, _)| cmd.starts_with(query))
            .map(|(cmd, desc)| (cmd.to_string(), desc.to_string()))
            .collect();

        // Merge in registry skills, deduplicating against the static list.
        for (cmd, desc) in extra {
            if cmd.starts_with(query) && !results.iter().any(|(c, _)| c == cmd) {
                results.push((cmd.clone(), desc.clone()));
            }
        }
        results
    }

    /// Update the filter with a new prefix.
    pub fn update_filter(&mut self, prefix: &str) {
        let query = format!("/{prefix}");
        let extra = self.extra_commands.clone();
        self.suggestions = Self::filter_with_extra(&query, &extra);
        self.prefix = prefix.to_string();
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
        self.suggestions.get(self.selected).map(|(cmd, _)| cmd.as_str())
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
            .map(|(cmd, desc)| AutocompleteItem {
                command: cmd.to_string(),
                description: desc.to_string(),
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

        // Each suggestion uses 2 lines (command + description).
        // Cap visible items at 6 to avoid covering the whole screen.
        // Use a fixed maximum popup height (not capped to area.height, which is
        // the input widget height and only ~3 rows).
        const LINES_PER_ITEM: u16 = 2;
        const MAX_ITEMS: u16 = 6;
        const MAX_POPUP_HEIGHT: u16 = 16;
        let visible_items = (self.state.suggestions.len() as u16).min(MAX_ITEMS);
        let inner_h = visible_items * LINES_PER_ITEM;
        let popup_height = (inner_h + 2).min(MAX_POPUP_HEIGHT); // +2 for border
        let popup_width = 54u16.min(area.width.saturating_sub(2));

        let popup_y = area.y.saturating_sub(popup_height);
        let popup = Rect::new(area.x + 1, popup_y, popup_width, popup_height);

        Clear.render(popup, buf);

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(self.colors.border_focused))
            .title(" Commands  ↑↓ navigate  Tab/Enter select  Esc dismiss ");

        let inner = block.inner(popup);
        block.render(popup, buf);

        let max_visible = (inner.height as usize) / (LINES_PER_ITEM as usize);
        let mut lines: Vec<Line<'static>> = Vec::new();

        // Scroll window: keep selected item visible.
        let start = if self.state.selected >= max_visible {
            self.state.selected - max_visible + 1
        } else {
            0
        };

        for (i, (cmd, desc)) in self.state.suggestions.iter().enumerate().skip(start).take(max_visible) {
            let is_selected = i == self.state.selected;

            let cmd_style = if is_selected {
                Style::default()
                    .fg(self.colors.selection_fg)
                    .bg(self.colors.selection_bg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
                    .fg(self.colors.fg)
                    .add_modifier(Modifier::BOLD)
            };

            let desc_style = if is_selected {
                Style::default()
                    .fg(self.colors.selection_fg)
                    .bg(self.colors.selection_bg)
            } else {
                Style::default().fg(self.colors.dim)
            };

            let marker = if is_selected { "▶ " } else { "  " };

            // Line 1: marker + command
            lines.push(Line::from(vec![
                Span::styled(marker.to_string(), cmd_style),
                Span::styled(cmd.clone(), cmd_style),
            ]));

            // Line 2: description (indented)
            lines.push(Line::from(vec![
                Span::styled("  ".to_string(), desc_style),
                Span::styled(desc.clone(), desc_style),
            ]));
        }

        let paragraph = Paragraph::new(lines)
            .style(Style::default().fg(self.colors.fg));
        paragraph.render(inner, buf);
    }
}
