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

/// Vim visual mode type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualMode {
    Char,
    Line,
}

/// State of the vim visual selection (byte offsets into the flat text).
#[derive(Debug, Clone, PartialEq, Eq)]
struct VisualSelection {
    mode: VisualMode,
    /// Anchor byte offset in the flat text (where selection started).
    anchor_row: usize,
    anchor_col: usize,
}

/// Entry in the undo stack.
#[derive(Debug, Clone)]
struct UndoEntry {
    lines: Vec<String>,
    cursor_row: usize,
    cursor_col: usize,
}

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
    /// Tracks the last key pressed for double-key sequences (dd, cc, yy, gg).
    last_key: Option<char>,
    /// Visual selection state (Some = visual mode active).
    visual: Option<VisualSelection>,
    /// Yank buffer for vim yank/paste.
    yank_buffer: String,
    /// Whether `yank_buffer` holds a full line (for line-wise paste).
    yank_is_line: bool,
    /// Undo stack (capped at 50).
    undo_stack: Vec<UndoEntry>,
    /// Redo stack.
    redo_stack: Vec<UndoEntry>,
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
            last_key: None,
            visual: None,
            yank_buffer: String::new(),
            yank_is_line: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    /// Returns whether vim mode is enabled.
    pub fn vim_mode(&self) -> bool {
        self.vim_mode
    }

    /// Enable or disable vim-mode keybindings.
    pub fn set_vim_mode(&mut self, enabled: bool) {
        self.vim_mode = enabled;
        self.vim_normal = false;
        self.visual = None;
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
        self.visual = None;
        self.last_key = None;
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
                    self.push_undo();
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
                self.push_undo();
                self.insert_char(c);
                None
            }
            KeyCode::Backspace => {
                self.push_undo();
                self.backspace();
                None
            }
            KeyCode::Delete => {
                self.push_undo();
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
                // Vim: entering normal mode from insert moves cursor back one.
                if self.cursor_col > 0 {
                    self.cursor_col -= 1;
                }
                None
            }
            _ => None,
        }
    }

    // ── Vim normal mode ────────────────────────────────────────────────

    fn handle_vim_normal(&mut self, key: KeyEvent) -> Option<String> {
        // Visual mode: delegate to visual handler.
        if self.visual.is_some() {
            return self.handle_vim_visual(key);
        }

        // Handle Ctrl+r for redo.
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if let KeyCode::Char('r') = key.code {
                self.redo();
                self.last_key = None;
                return None;
            }
        }

        match key.code {
            // ── Mode switching ──────────────────────────────────────────
            KeyCode::Char('i') => {
                self.vim_normal = false;
                self.last_key = None;
                None
            }
            KeyCode::Char('a') => {
                self.vim_normal = false;
                self.move_right();
                self.last_key = None;
                None
            }
            KeyCode::Char('A') => {
                self.vim_normal = false;
                self.cursor_col = self.current_line().len();
                self.last_key = None;
                None
            }
            KeyCode::Char('I') => {
                self.vim_normal = false;
                self.cursor_col = self.move_to_first_non_whitespace();
                self.last_key = None;
                None
            }
            KeyCode::Char('o') => {
                self.push_undo();
                self.vim_normal = false;
                // Insert new line below current.
                let row = self.cursor_row;
                self.lines.insert(row + 1, String::new());
                self.cursor_row = row + 1;
                self.cursor_col = 0;
                self.last_key = None;
                None
            }
            KeyCode::Char('O') => {
                self.push_undo();
                self.vim_normal = false;
                // Insert new line above current.
                let row = self.cursor_row;
                self.lines.insert(row, String::new());
                self.cursor_col = 0;
                // cursor_row stays the same (now pointing at the new blank line).
                self.last_key = None;
                None
            }
            KeyCode::Esc => {
                self.visual = None;
                self.last_key = None;
                None
            }
            KeyCode::Char('v') => {
                self.visual = Some(VisualSelection {
                    mode: VisualMode::Char,
                    anchor_row: self.cursor_row,
                    anchor_col: self.cursor_col,
                });
                self.last_key = None;
                None
            }
            KeyCode::Char('V') => {
                self.visual = Some(VisualSelection {
                    mode: VisualMode::Line,
                    anchor_row: self.cursor_row,
                    anchor_col: self.cursor_col,
                });
                self.last_key = None;
                None
            }

            // ── Navigation ─────────────────────────────────────────────
            KeyCode::Char('h') | KeyCode::Left => {
                self.move_left();
                self.last_key = None;
                None
            }
            KeyCode::Char('l') | KeyCode::Right => {
                self.move_right();
                self.last_key = None;
                None
            }
            KeyCode::Char('j') | KeyCode::Down => {
                self.move_down();
                self.last_key = None;
                None
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.move_up();
                self.last_key = None;
                None
            }
            KeyCode::Char('0') => {
                self.cursor_col = 0;
                self.last_key = None;
                None
            }
            KeyCode::Char('$') => {
                self.cursor_col = self.current_line().len();
                self.last_key = None;
                None
            }
            KeyCode::Char('^') => {
                self.cursor_col = self.move_to_first_non_whitespace();
                self.last_key = None;
                None
            }
            KeyCode::Char('G') => {
                let last = self.lines.len() - 1;
                self.cursor_row = last;
                self.cursor_col = self.cursor_col.min(self.lines[last].len());
                self.last_key = None;
                None
            }
            KeyCode::Char('w') => {
                self.move_word_forward();
                self.last_key = None;
                None
            }
            KeyCode::Char('b') => {
                self.move_word_backward();
                self.last_key = None;
                None
            }
            KeyCode::Char('e') => {
                self.move_word_end();
                self.last_key = None;
                None
            }

            // ── Double-key sequences: g, d, c, y ───────────────────────
            KeyCode::Char('g') => {
                if self.last_key == Some('g') {
                    // gg = go to first line.
                    self.cursor_row = 0;
                    self.cursor_col = self.cursor_col.min(self.lines[0].len());
                    self.last_key = None;
                } else {
                    self.last_key = Some('g');
                }
                None
            }
            KeyCode::Char('d') => {
                if self.last_key == Some('d') {
                    // dd = delete current line.
                    self.push_undo();
                    self.delete_current_line();
                    self.last_key = None;
                } else {
                    self.last_key = Some('d');
                }
                None
            }
            KeyCode::Char('c') => {
                if self.last_key == Some('c') {
                    // cc = change line (delete + insert).
                    self.push_undo();
                    self.yank_buffer = self.lines[self.cursor_row].clone();
                    self.yank_is_line = true;
                    self.lines[self.cursor_row].clear();
                    self.cursor_col = 0;
                    self.vim_normal = false;
                    self.last_key = None;
                } else {
                    self.last_key = Some('c');
                }
                None
            }
            KeyCode::Char('y') => {
                if self.last_key == Some('y') {
                    // yy = yank current line.
                    self.yank_buffer = self.lines[self.cursor_row].clone();
                    self.yank_is_line = true;
                    self.last_key = None;
                } else {
                    self.last_key = Some('y');
                }
                None
            }

            // ── Single editing commands ─────────────────────────────────
            KeyCode::Char('x') => {
                self.push_undo();
                self.delete();
                self.last_key = None;
                None
            }
            KeyCode::Char('X') => {
                self.push_undo();
                self.backspace();
                self.last_key = None;
                None
            }
            KeyCode::Char('D') => {
                self.push_undo();
                // Delete to end of line.
                let col = self.cursor_col.min(self.lines[self.cursor_row].len());
                let deleted = self.lines[self.cursor_row][col..].to_string();
                self.yank_buffer = deleted;
                self.yank_is_line = false;
                self.lines[self.cursor_row].truncate(col);
                self.last_key = None;
                None
            }
            KeyCode::Char('C') => {
                self.push_undo();
                // Change to end of line.
                let col = self.cursor_col.min(self.lines[self.cursor_row].len());
                self.yank_buffer = self.lines[self.cursor_row][col..].to_string();
                self.yank_is_line = false;
                self.lines[self.cursor_row].truncate(col);
                self.vim_normal = false;
                self.last_key = None;
                None
            }
            KeyCode::Char('p') => {
                self.push_undo();
                self.paste_after();
                self.last_key = None;
                None
            }
            KeyCode::Char('P') => {
                self.push_undo();
                self.paste_before();
                self.last_key = None;
                None
            }
            KeyCode::Char('u') => {
                self.undo();
                self.last_key = None;
                None
            }

            _ => {
                // Any unrecognised key clears the pending double-key state.
                self.last_key = None;
                None
            }
        }
    }

    // ── Vim visual mode ────────────────────────────────────────────────

    fn handle_vim_visual(&mut self, key: KeyEvent) -> Option<String> {
        match key.code {
            KeyCode::Esc | KeyCode::Char('v') | KeyCode::Char('V') => {
                self.visual = None;
                None
            }
            // Movement extends the selection.
            KeyCode::Char('h') | KeyCode::Left => { self.move_left(); None }
            KeyCode::Char('l') | KeyCode::Right => { self.move_right(); None }
            KeyCode::Char('j') | KeyCode::Down => { self.move_down(); None }
            KeyCode::Char('k') | KeyCode::Up => { self.move_up(); None }
            KeyCode::Char('w') => { self.move_word_forward(); None }
            KeyCode::Char('b') => { self.move_word_backward(); None }
            KeyCode::Char('0') => { self.cursor_col = 0; None }
            KeyCode::Char('$') => { self.cursor_col = self.current_line().len(); None }
            // Yank selection.
            KeyCode::Char('y') => {
                self.yank_visual_selection();
                self.visual = None;
                None
            }
            // Delete selection.
            KeyCode::Char('d') | KeyCode::Char('x') => {
                self.push_undo();
                self.delete_visual_selection();
                self.visual = None;
                None
            }
            _ => None,
        }
    }

    // ── Undo / Redo ────────────────────────────────────────────────────

    fn push_undo(&mut self) {
        let entry = UndoEntry {
            lines: self.lines.clone(),
            cursor_row: self.cursor_row,
            cursor_col: self.cursor_col,
        };
        self.undo_stack.push(entry);
        if self.undo_stack.len() > 50 {
            self.undo_stack.remove(0);
        }
        // Any new edit clears redo.
        self.redo_stack.clear();
    }

    fn undo(&mut self) {
        if let Some(entry) = self.undo_stack.pop() {
            let current = UndoEntry {
                lines: self.lines.clone(),
                cursor_row: self.cursor_row,
                cursor_col: self.cursor_col,
            };
            self.redo_stack.push(current);
            self.lines = entry.lines;
            self.cursor_row = entry.cursor_row.min(self.lines.len() - 1);
            self.cursor_col = entry.cursor_col.min(self.lines[self.cursor_row].len());
        }
    }

    fn redo(&mut self) {
        if let Some(entry) = self.redo_stack.pop() {
            let current = UndoEntry {
                lines: self.lines.clone(),
                cursor_row: self.cursor_row,
                cursor_col: self.cursor_col,
            };
            self.undo_stack.push(current);
            if self.undo_stack.len() > 50 {
                self.undo_stack.remove(0);
            }
            self.lines = entry.lines;
            self.cursor_row = entry.cursor_row.min(self.lines.len() - 1);
            self.cursor_col = entry.cursor_col.min(self.lines[self.cursor_row].len());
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

    fn delete_current_line(&mut self) {
        self.yank_buffer = self.lines[self.cursor_row].clone();
        self.yank_is_line = true;
        if self.lines.len() == 1 {
            self.lines[0].clear();
            self.cursor_col = 0;
        } else {
            self.lines.remove(self.cursor_row);
            if self.cursor_row >= self.lines.len() {
                self.cursor_row = self.lines.len() - 1;
            }
            self.cursor_col = self.cursor_col.min(self.lines[self.cursor_row].len());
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

    /// Move cursor to first non-whitespace char on current line; returns new col.
    fn move_to_first_non_whitespace(&self) -> usize {
        self.lines[self.cursor_row]
            .char_indices()
            .find(|(_, c)| !c.is_whitespace())
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    /// Move forward one word (vim `w`).
    fn move_word_forward(&mut self) {
        let line = &self.lines[self.cursor_row];
        let col = self.cursor_col.min(line.len());
        let chars: Vec<(usize, char)> = line.char_indices().collect();
        let pos = chars.partition_point(|(i, _)| *i <= col);
        // Skip current word chars.
        let mut idx = pos.saturating_sub(if col < line.len() { 0 } else { 0 });
        // Find end of current word.
        while idx < chars.len() && !chars[idx].1.is_whitespace() {
            idx += 1;
        }
        // Skip whitespace.
        while idx < chars.len() && chars[idx].1.is_whitespace() {
            idx += 1;
        }
        if idx < chars.len() {
            self.cursor_col = chars[idx].0;
        } else if self.cursor_row + 1 < self.lines.len() {
            // Wrap to next line.
            self.cursor_row += 1;
            self.cursor_col = 0;
        } else {
            self.cursor_col = line.len();
        }
    }

    /// Move backward one word (vim `b`).
    fn move_word_backward(&mut self) {
        if self.cursor_col == 0 {
            if self.cursor_row > 0 {
                self.cursor_row -= 1;
                self.cursor_col = self.lines[self.cursor_row].len();
            }
            return;
        }
        let line = &self.lines[self.cursor_row];
        let col = self.cursor_col.min(line.len());
        let chars: Vec<(usize, char)> = line[..col].char_indices().collect();
        if chars.is_empty() {
            return;
        }
        let mut idx = chars.len() - 1;
        // Skip whitespace backwards.
        while idx > 0 && chars[idx].1.is_whitespace() {
            idx -= 1;
        }
        // Skip word chars backwards.
        while idx > 0 && !chars[idx - 1].1.is_whitespace() {
            idx -= 1;
        }
        self.cursor_col = chars[idx].0;
    }

    /// Move to end of current word (vim `e`).
    fn move_word_end(&mut self) {
        let line = &self.lines[self.cursor_row];
        let col = self.cursor_col.min(line.len());
        let chars: Vec<(usize, char)> = line.char_indices().collect();
        // Find current position index.
        let pos = chars.partition_point(|(i, _)| *i < col);
        let mut idx = pos;
        // If already at end of a word, advance one first.
        if idx + 1 < chars.len() {
            idx += 1;
        }
        // Skip whitespace.
        while idx < chars.len() && chars[idx].1.is_whitespace() {
            idx += 1;
        }
        // Go to end of word.
        while idx + 1 < chars.len() && !chars[idx + 1].1.is_whitespace() {
            idx += 1;
        }
        if idx < chars.len() {
            self.cursor_col = chars[idx].0;
        }
    }

    // ── Paste operations ───────────────────────────────────────────────

    fn paste_after(&mut self) {
        if self.yank_is_line {
            // Insert yanked line below current.
            let row = self.cursor_row;
            self.lines.insert(row + 1, self.yank_buffer.clone());
            self.cursor_row = row + 1;
            self.cursor_col = 0;
        } else {
            self.move_right();
            let yank = self.yank_buffer.clone();
            for c in yank.chars() {
                self.insert_char(c);
            }
        }
    }

    fn paste_before(&mut self) {
        if self.yank_is_line {
            // Insert yanked line above current.
            let row = self.cursor_row;
            self.lines.insert(row, self.yank_buffer.clone());
            self.cursor_col = 0;
            // cursor_row stays, now pointing at the inserted line.
        } else {
            let yank = self.yank_buffer.clone();
            for c in yank.chars() {
                self.insert_char(c);
            }
        }
    }

    // ── Visual selection helpers ───────────────────────────────────────

    /// Returns (start_row, start_col, end_row, end_col) for the current visual selection.
    fn visual_range(&self) -> Option<(usize, usize, usize, usize)> {
        let vis = self.visual.as_ref()?;
        let (ar, ac) = (vis.anchor_row, vis.anchor_col);
        let (cr, cc) = (self.cursor_row, self.cursor_col);
        // Normalise so start <= end.
        if (ar, ac) <= (cr, cc) {
            Some((ar, ac, cr, cc))
        } else {
            Some((cr, cc, ar, ac))
        }
    }

    fn yank_visual_selection(&mut self) {
        let vis = match self.visual.as_ref() {
            Some(v) => v.clone(),
            None => return,
        };
        match vis.mode {
            VisualMode::Line => {
                let (sr, _, er, _) = match self.visual_range() {
                    Some(r) => r,
                    None => return,
                };
                let yanked = self.lines[sr..=er].join("\n");
                self.yank_buffer = yanked;
                self.yank_is_line = true;
            }
            VisualMode::Char => {
                let (sr, sc, er, ec) = match self.visual_range() {
                    Some(r) => r,
                    None => return,
                };
                if sr == er {
                    let line = &self.lines[sr];
                    let sc = sc.min(line.len());
                    let ec = (ec + 1).min(line.len()); // inclusive end
                    self.yank_buffer = line[sc..ec].to_string();
                } else {
                    let mut yanked = String::new();
                    for row in sr..=er {
                        let line = &self.lines[row];
                        if row == sr {
                            yanked.push_str(&line[sc.min(line.len())..]);
                        } else if row == er {
                            let ec = (ec + 1).min(line.len());
                            yanked.push_str(&line[..ec]);
                        } else {
                            yanked.push_str(line);
                        }
                        if row < er {
                            yanked.push('\n');
                        }
                    }
                    self.yank_buffer = yanked;
                }
                self.yank_is_line = false;
            }
        }
    }

    fn delete_visual_selection(&mut self) {
        self.yank_visual_selection();
        let vis = match self.visual.as_ref() {
            Some(v) => v.clone(),
            None => return,
        };
        match vis.mode {
            VisualMode::Line => {
                let (sr, _, er, _) = match self.visual_range() {
                    Some(r) => r,
                    None => return,
                };
                for _ in sr..=er {
                    if self.lines.len() == 1 {
                        self.lines[0].clear();
                    } else {
                        self.lines.remove(sr);
                    }
                }
                self.cursor_row = sr.min(self.lines.len() - 1);
                self.cursor_col = 0;
            }
            VisualMode::Char => {
                let (sr, sc, er, ec) = match self.visual_range() {
                    Some(r) => r,
                    None => return,
                };
                if sr == er {
                    let line = &mut self.lines[sr];
                    let sc = sc.min(line.len());
                    let ec = (ec + 1).min(line.len());
                    line.drain(sc..ec);
                    self.cursor_col = sc.min(self.lines[sr].len());
                } else {
                    // Join start and end fragments, remove middle lines.
                    let start_part = {
                        let line = &self.lines[sr];
                        line[..sc.min(line.len())].to_string()
                    };
                    let end_part = {
                        let line = &self.lines[er];
                        let ec = (ec + 1).min(line.len());
                        line[ec..].to_string()
                    };
                    self.lines[sr] = format!("{}{}", start_part, end_part);
                    // Remove lines from er down to sr+1.
                    for _ in (sr + 1)..=er {
                        if sr + 1 < self.lines.len() {
                            self.lines.remove(sr + 1);
                        }
                    }
                    self.cursor_row = sr;
                    self.cursor_col = sc.min(self.lines[sr].len());
                }
            }
        }
    }

    // ── History navigation ─────────────────────────────────────────────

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

    #[test]
    fn vim_dd_deletes_line() {
        let mut input = InputState::new();
        input.set_vim_mode(true);
        input.insert_char('a');
        input.insert_char('b');
        input.insert_newline();
        input.insert_char('c');
        // cursor_row = 1 now, press Esc -> normal mode
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        input.handle_key(esc);
        // first 'd'
        input.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        // second 'd'
        input.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
        assert_eq!(input.text(), "ab");
    }

    #[test]
    fn vim_yy_and_p_pastes_line() {
        let mut input = InputState::new();
        input.set_vim_mode(true);
        input.insert_char('h');
        input.insert_char('i');
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        input.handle_key(esc);
        // yy
        input.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        input.handle_key(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        // p
        input.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE));
        assert_eq!(input.text(), "hi\nhi");
    }

    #[test]
    fn vim_undo_restores_text() {
        let mut input = InputState::new();
        input.set_vim_mode(true);
        input.insert_char('a');
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        input.handle_key(esc);
        // x deletes 'a' (push_undo first)
        input.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
        assert_eq!(input.text(), "");
        // u undoes
        input.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::NONE));
        assert_eq!(input.text(), "a");
    }

    #[test]
    fn vim_word_navigation() {
        let mut input = InputState::new();
        input.set_vim_mode(true);
        // type "hello world"
        for c in "hello world".chars() {
            input.insert_char(c);
        }
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        input.handle_key(esc);
        // Go to start with '0'
        input.handle_key(KeyEvent::new(KeyCode::Char('0'), KeyModifiers::NONE));
        assert_eq!(input.cursor_col, 0);
        // 'w' should jump past "hello " to "world"
        input.handle_key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::NONE));
        assert_eq!(input.cursor_col, 6);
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

        let mode_hint = if self.state.vim_mode && self.state.visual.is_some() {
            " [VISUAL] "
        } else if self.state.vim_mode && self.state.vim_normal {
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
