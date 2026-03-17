//! Multi-line text input widget for the prompt area.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Widget, Wrap},
};
use crate::theme::ThemeColors;

/// Multi-line text input with history support.
#[derive(Debug)]
pub struct InputState {
    /// Current buffer contents (one string per line).
    lines: Vec<String>,
    /// Cursor row within `lines`.
    cursor_row: usize,
    /// Cursor column (byte offset within the current line).
    cursor_col: usize,
    /// Command history.
    history: Vec<String>,
    /// Current position in history (-1 = composing new).
    history_idx: Option<usize>,
    /// Stash of the in-progress text when navigating history.
    draft: String,
    /// Whether vim-mode keybindings are active.
    vim_mode: bool,
    /// Vim mode: normal vs insert.
    vim_normal: bool,
}

impl Default for InputState {
    fn default() -> Self {
        Self::new()
    }
}

impl InputState {
    pub fn new() -> Self {
        Self {
            lines: vec![String::new()],
            cursor_row: 0,
            cursor_col: 0,
            history: Vec::new(),
            history_idx: None,
            draft: String::new(),
            vim_mode: false,
            vim_normal: false,
        }
    }

    /// Enable or disable vim-mode keybindings.
    pub fn set_vim_mode(&mut self, enabled: bool) {
        self.vim_mode = enabled;
        self.vim_normal = false;
    }

    /// Returns the full input text (lines joined by newlines).
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    /// Returns the number of display lines in the input.
    pub fn line_count(&self) -> u16 {
        self.lines.len().max(1) as u16
    }

    /// Clear the input buffer and reset cursor.
    pub fn clear(&mut self) {
        self.lines = vec![String::new()];
        self.cursor_row = 0;
        self.cursor_col = 0;
        self.history_idx = None;
        if self.vim_mode {
            self.vim_normal = false; // back to insert on clear
        }
    }

    /// Push the current text into history and clear.
    pub fn submit(&mut self) -> String {
        let text = self.text();
        if !text.trim().is_empty() {
            self.history.push(text.clone());
        }
        self.clear();
        text
    }

    /// Handle a key event. Returns `Some(text)` if the user submitted.
    pub fn handle_key(&mut self, key: KeyEvent) -> Option<String> {
        // Vim normal-mode handling.
        if self.vim_mode && self.vim_normal {
            return self.handle_vim_normal(key);
        }

        match key.code {
            KeyCode::Enter => {
                if key.modifiers.contains(KeyModifiers::SHIFT) {
                    // Shift+Enter = newline.
                    self.insert_newline();
                    None
                } else {
                    let text = self.text();
                    if text.trim().is_empty() {
                        None
                    } else {
                        Some(self.submit())
                    }
                }
            }
            KeyCode::Char(c) => {
                self.insert_char(c);
                None
            }
            KeyCode::Backspace => {
                self.backspace();
                None
            }
            KeyCode::Delete => {
                self.delete();
                None
            }
            KeyCode::Left => {
                self.move_left();
                None
            }
            KeyCode::Right => {
                self.move_right();
                None
            }
            KeyCode::Up => {
                if key.modifiers.contains(KeyModifiers::ALT) || self.lines.len() == 1 {
                    self.history_prev();
                } else {
                    self.move_up();
                }
                None
            }
            KeyCode::Down => {
                if key.modifiers.contains(KeyModifiers::ALT) || self.lines.len() == 1 {
                    self.history_next();
                } else {
                    self.move_down();
                }
                None
            }
            KeyCode::Home => {
                self.cursor_col = 0;
                None
            }
            KeyCode::End => {
                self.cursor_col = self.current_line().len();
                None
            }
            KeyCode::Esc if self.vim_mode => {
                self.vim_normal = true;
                None
            }
            _ => None,
        }
    }

    // ── Vim normal mode ────────────────────────────────────────────────

    fn handle_vim_normal(&mut self, key: KeyEvent) -> Option<String> {
        match key.code {
            KeyCode::Char('i') => {
                self.vim_normal = false;
                None
            }
            KeyCode::Char('a') => {
                self.vim_normal = false;
                self.move_right();
                None
            }
            KeyCode::Char('A') => {
                self.vim_normal = false;
                self.cursor_col = self.current_line().len();
                None
            }
            KeyCode::Char('I') => {
                self.vim_normal = false;
                self.cursor_col = 0;
                None
            }
            KeyCode::Char('h') | KeyCode::Left => {
                self.move_left();
                None
            }
            KeyCode::Char('l') | KeyCode::Right => {
                self.move_right();
                None
            }
            KeyCode::Char('j') | KeyCode::Down => {
                self.move_down();
                None
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.move_up();
                None
            }
            KeyCode::Char('0') => {
                self.cursor_col = 0;
                None
            }
            KeyCode::Char('$') => {
                self.cursor_col = self.current_line().len();
                None
            }
            KeyCode::Char('x') => {
                self.delete();
                None
            }
            KeyCode::Char('d') => {
                // dd = clear line (simplified)
                self.lines[self.cursor_row].clear();
                self.cursor_col = 0;
                None
            }
            _ => None,
        }
    }

    // ── Editing primitives ─────────────────────────────────────────────

    fn current_line(&self) -> &str {
        &self.lines[self.cursor_row]
    }

    fn insert_char(&mut self, c: char) {
        let col = self.cursor_col.min(self.lines[self.cursor_row].len());
        self.lines[self.cursor_row].insert(col, c);
        self.cursor_col = col + c.len_utf8();
    }

    fn insert_newline(&mut self) {
        let col = self.cursor_col.min(self.lines[self.cursor_row].len());
        let rest = self.lines[self.cursor_row][col..].to_string();
        self.lines[self.cursor_row].truncate(col);
        self.cursor_row += 1;
        self.lines.insert(self.cursor_row, rest);
        self.cursor_col = 0;
    }

    fn backspace(&mut self) {
        if self.cursor_col > 0 {
            let line = &mut self.lines[self.cursor_row];
            let col = self.cursor_col.min(line.len());
            // Find the previous char boundary.
            let prev = line[..col]
                .char_indices()
                .next_back()
                .map(|(i, _)| i)
                .unwrap_or(0);
            line.drain(prev..col);
            self.cursor_col = prev;
        } else if self.cursor_row > 0 {
            let removed = self.lines.remove(self.cursor_row);
            self.cursor_row -= 1;
            self.cursor_col = self.lines[self.cursor_row].len();
            self.lines[self.cursor_row].push_str(&removed);
        }
    }

    fn delete(&mut self) {
        let line = &mut self.lines[self.cursor_row];
        let col = self.cursor_col.min(line.len());
        if col < line.len() {
            let next = line[col..]
                .char_indices()
                .nth(1)
                .map(|(i, _)| col + i)
                .unwrap_or(line.len());
            line.drain(col..next);
        } else if self.cursor_row + 1 < self.lines.len() {
            let next_line = self.lines.remove(self.cursor_row + 1);
            self.lines[self.cursor_row].push_str(&next_line);
        }
    }

    fn move_left(&mut self) {
        if self.cursor_col > 0 {
            let line = &self.lines[self.cursor_row];
            let col = self.cursor_col.min(line.len());
            self.cursor_col = line[..col]
                .char_indices()
                .next_back()
                .map(|(i, _)| i)
                .unwrap_or(0);
        }
    }

    fn move_right(&mut self) {
        let line = &self.lines[self.cursor_row];
        let col = self.cursor_col.min(line.len());
        if col < line.len() {
            self.cursor_col = line[col..]
                .char_indices()
                .nth(1)
                .map(|(i, _)| col + i)
                .unwrap_or(line.len());
        }
    }

    fn move_up(&mut self) {
        if self.cursor_row > 0 {
            self.cursor_row -= 1;
            self.cursor_col = self.cursor_col.min(self.lines[self.cursor_row].len());
        }
    }

    fn move_down(&mut self) {
        if self.cursor_row + 1 < self.lines.len() {
            self.cursor_row += 1;
            self.cursor_col = self.cursor_col.min(self.lines[self.cursor_row].len());
        }
    }

    fn history_prev(&mut self) {
        if self.history.is_empty() {
            return;
        }
        match self.history_idx {
            None => {
                self.draft = self.text();
                let idx = self.history.len() - 1;
                self.history_idx = Some(idx);
                self.set_text(&self.history[idx].clone());
            }
            Some(idx) if idx > 0 => {
                let new_idx = idx - 1;
                self.history_idx = Some(new_idx);
                self.set_text(&self.history[new_idx].clone());
            }
            _ => {}
        }
    }

    fn history_next(&mut self) {
        match self.history_idx {
            Some(idx) => {
                if idx + 1 < self.history.len() {
                    let new_idx = idx + 1;
                    self.history_idx = Some(new_idx);
                    self.set_text(&self.history[new_idx].clone());
                } else {
                    self.history_idx = None;
                    let draft = self.draft.clone();
                    self.set_text(&draft);
                }
            }
            None => {}
        }
    }

    /// Insert a string at the current cursor position.
    pub fn insert_str(&mut self, s: &str) {
        for c in s.chars() {
            if c == '\n' {
                self.insert_newline();
            } else {
                self.insert_char(c);
            }
        }
    }

    /// Set the input text from external code (e.g. external editor result).
    pub fn set_text_public(&mut self, text: &str) {
        self.set_text(text);
    }

    fn set_text(&mut self, text: &str) {
        self.lines = text.split('\n').map(String::from).collect();
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        self.cursor_row = self.lines.len() - 1;
        self.cursor_col = self.lines[self.cursor_row].len();
    }

    /// Search history entries with fuzzy matching against the query.
    ///
    /// Returns a list of `(index, entry)` pairs where the entry contains the
    /// query as a case-insensitive substring. Results are ordered from most
    /// recent to oldest.
    pub fn search_history(&self, query: &str) -> Vec<(usize, &str)> {
        if query.is_empty() {
            return self
                .history
                .iter()
                .enumerate()
                .rev()
                .map(|(i, s)| (i, s.as_str()))
                .collect();
        }
        let lower_query = query.to_lowercase();
        self.history
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, entry)| entry.to_lowercase().contains(&lower_query))
            .map(|(i, s)| (i, s.as_str()))
            .collect()
    }

    /// Set the input text from an external source (e.g., history search selection).
    pub fn set_text_external(&mut self, text: &str) {
        self.set_text(text);
    }

    /// Return the history entry at the given index, if it exists.
    pub fn history_get(&self, idx: usize) -> Option<String> {
        self.history.get(idx).cloned()
    }

    /// Return the number of history entries.
    pub fn history_len(&self) -> usize {
        self.history.len()
    }

    /// Return all history entries as a cloned Vec.
    pub fn history_all(&self) -> Vec<String> {
        self.history.clone()
    }

    /// Build the ratatui widget for rendering.
    pub fn widget<'a>(&'a self, colors: &ThemeColors, focused: bool) -> InputWidget<'a> {
        InputWidget {
            state: self,
            colors: colors.clone(),
            focused,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submit_clears_buffer_and_returns_text() {
        let mut input = InputState::new();
        input.insert_char('H');
        input.insert_char('i');
        assert_eq!(input.text(), "Hi");

        let submitted = input.submit();
        assert_eq!(submitted, "Hi");
        assert_eq!(input.text(), "");
        assert_eq!(input.line_count(), 1);
    }

    #[test]
    fn submit_adds_to_history() {
        let mut input = InputState::new();
        input.insert_char('A');
        input.submit();
        input.insert_char('B');
        input.submit();

        assert_eq!(input.history.len(), 2);
        assert_eq!(input.history[0], "A");
        assert_eq!(input.history[1], "B");
    }

    #[test]
    fn submit_empty_does_not_add_to_history() {
        let mut input = InputState::new();
        input.submit(); // empty
        assert!(input.history.is_empty());
    }

    #[test]
    fn clear_resets_state() {
        let mut input = InputState::new();
        input.insert_char('x');
        input.insert_char('y');
        input.insert_newline();
        input.insert_char('z');
        assert_eq!(input.line_count(), 2);

        input.clear();
        assert_eq!(input.text(), "");
        assert_eq!(input.line_count(), 1);
    }

    #[test]
    fn multiline_input() {
        let mut input = InputState::new();
        input.insert_char('a');
        input.insert_newline();
        input.insert_char('b');
        assert_eq!(input.text(), "a\nb");
        assert_eq!(input.line_count(), 2);
    }

    #[test]
    fn backspace_removes_character() {
        let mut input = InputState::new();
        input.insert_char('a');
        input.insert_char('b');
        input.insert_char('c');
        input.backspace();
        assert_eq!(input.text(), "ab");
    }

    #[test]
    fn default_is_new() {
        let input = InputState::default();
        assert_eq!(input.text(), "");
        assert_eq!(input.line_count(), 1);
    }
}

/// Ratatui widget that renders the input area.
pub struct InputWidget<'a> {
    state: &'a InputState,
    colors: ThemeColors,
    focused: bool,
}

impl Widget for InputWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let border_color = if self.focused {
            self.colors.accent
        } else {
            self.colors.dim
        };

        let mode_hint = if self.state.vim_mode && self.state.vim_normal {
            " [NORMAL] "
        } else if self.state.vim_mode {
            " [INSERT] "
        } else {
            ""
        };

        let title = format!(" Input{mode_hint}");

        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color))
            .title(title);

        let inner = block.inner(area);
        block.render(area, buf);

        // Render text lines with `>` prompt in Claude brand color.
        let display_lines: Vec<Line<'_>> = self
            .state
            .lines
            .iter()
            .enumerate()
            .map(|(i, line)| {
                let prompt = if i == 0 {
                    Span::styled(
                        "> ".to_string(),
                        Style::default()
                            .fg(self.colors.claude)
                            .add_modifier(Modifier::BOLD),
                    )
                } else {
                    Span::styled(
                        "  ".to_string(),
                        Style::default().fg(self.colors.dim),
                    )
                };

                if self.focused && i == self.state.cursor_row {
                    // Highlight cursor position.
                    let col = self.state.cursor_col.min(line.len());
                    let before = &line[..col];
                    let (cursor_ch, after) = if col < line.len() {
                        let end = line[col..]
                            .char_indices()
                            .nth(1)
                            .map(|(i, _)| col + i)
                            .unwrap_or(line.len());
                        (&line[col..end], &line[end..])
                    } else {
                        (" ", "")
                    };
                    Line::from(vec![
                        prompt,
                        Span::raw(before.to_string()),
                        Span::styled(
                            cursor_ch.to_string(),
                            Style::default()
                                .fg(self.colors.bg)
                                .bg(self.colors.fg)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::raw(after.to_string()),
                    ])
                } else {
                    Line::from(vec![
                        prompt,
                        Span::raw(line.clone()),
                    ])
                }
            })
            .collect();

        let paragraph = Paragraph::new(display_lines)
            .style(Style::default().fg(self.colors.fg))
            .wrap(Wrap { trim: false });

        paragraph.render(inner, buf);
    }
}
