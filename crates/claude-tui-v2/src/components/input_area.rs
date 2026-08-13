use std::path::PathBuf;

use crate::core::signal::Signal;
use crate::core::view::{SizeConstraint, View};
use crate::theme::ThemeColors;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Path to the on-disk history file (`~/.claude/history.json`).
fn history_file_path() -> PathBuf {
    claude_config::dirs::claude_dir().join("history.json")
}

/// Maximum number of history entries persisted to disk.
const MAX_HISTORY_ENTRIES: usize = 500;

/// Saved input state for stash/unstash, preserving cursor position.
#[derive(Clone)]
pub struct StashedInput {
    pub lines: Vec<String>,
    pub cursor_row: usize,
    pub cursor_col: usize,
}

/// Maximum undo history entries.
const MAX_UNDO: usize = 100;

/// Snapshot of input state for undo/redo.
#[derive(Clone)]
pub struct InputSnapshot {
    pub lines: Vec<String>,
    pub cursor_row: usize,
    pub cursor_col: usize,
}

pub struct InputState {
    pub lines: Signal<Vec<String>>,
    pub cursor_row: Signal<usize>,
    pub cursor_col: Signal<usize>,
    pub history: Signal<Vec<String>>,
    pub history_idx: Signal<Option<usize>>,
    pub vim_mode: bool,
    pub vim_normal: Signal<bool>,
    pub vim_pending: Signal<Option<char>>,
    pub vim_yank: Signal<Option<String>>,
    pub pending_input: Signal<String>,
    pub stash: Signal<Option<StashedInput>>,
    pub undo_stack: Signal<Vec<InputSnapshot>>,
    pub redo_stack: Signal<Vec<InputSnapshot>>,
    /// Vim visual mode active.
    pub vim_visual: Signal<bool>,
    /// Visual mode selection start (row, col).
    pub vim_visual_start: Signal<(usize, usize)>,
}

impl Default for InputState {
    fn default() -> Self {
        Self {
            lines: Signal::new(vec![String::new()]),
            cursor_row: Signal::new(0),
            cursor_col: Signal::new(0),
            history: Signal::new(Vec::new()),
            history_idx: Signal::new(None),
            vim_mode: false,
            vim_normal: Signal::new(false),
            vim_pending: Signal::new(None),
            vim_yank: Signal::new(None),
            pending_input: Signal::new(String::new()),
            stash: Signal::new(None),
            undo_stack: Signal::new(Vec::new()),
            redo_stack: Signal::new(Vec::new()),
            vim_visual: Signal::new(false),
            vim_visual_start: Signal::new((0, 0)),
        }
    }
}

impl InputState {
    pub fn with_vim(mut self, vim: bool) -> Self {
        self.vim_mode = vim;
        self
    }

    pub fn get_text(&self) -> String {
        self.lines.with(|l| l.join("\n"))
    }

    pub fn clear(&self) {
        self.lines.set(vec![String::new()]);
        self.cursor_row.set(0);
        self.cursor_col.set(0);
    }

    /// Save current state to undo stack before a mutation.
    pub fn save_undo(&self) {
        let snapshot = InputSnapshot {
            lines: self.lines.get(),
            cursor_row: self.cursor_row.get(),
            cursor_col: self.cursor_col.get(),
        };
        self.undo_stack.update(|stack| {
            stack.push(snapshot);
            if stack.len() > MAX_UNDO {
                stack.remove(0);
            }
        });
        self.redo_stack.set(Vec::new());
    }

    /// Undo the last text edit.
    pub fn undo(&self) -> bool {
        let stack = self.undo_stack.get();
        if let Some(snapshot) = stack.last().cloned() {
            // Save current state to redo stack
            let current = InputSnapshot {
                lines: self.lines.get(),
                cursor_row: self.cursor_row.get(),
                cursor_col: self.cursor_col.get(),
            };
            self.redo_stack.update(|s| s.push(current));
            // Pop from undo stack
            self.undo_stack.update(|s| { s.pop(); });
            // Restore
            self.lines.set(snapshot.lines);
            self.cursor_row.set(snapshot.cursor_row);
            self.cursor_col.set(snapshot.cursor_col);
            true
        } else {
            false
        }
    }

    /// Redo the last undone edit.
    pub fn redo(&self) -> bool {
        let stack = self.redo_stack.get();
        if let Some(snapshot) = stack.last().cloned() {
            // Save current state to undo stack
            let current = InputSnapshot {
                lines: self.lines.get(),
                cursor_row: self.cursor_row.get(),
                cursor_col: self.cursor_col.get(),
            };
            self.undo_stack.update(|s| s.push(current));
            // Pop from redo stack
            self.redo_stack.update(|s| { s.pop(); });
            // Restore
            self.lines.set(snapshot.lines);
            self.cursor_row.set(snapshot.cursor_row);
            self.cursor_col.set(snapshot.cursor_col);
            true
        } else {
            false
        }
    }

    pub fn set_text(&self, text: &str) {
        let lines: Vec<String> = text.lines().map(String::from).collect();
        let row = lines.len().saturating_sub(1);
        let col = lines.last().map(|l| l.chars().count()).unwrap_or(0);
        self.lines.set(if lines.is_empty() { vec![String::new()] } else { lines });
        self.cursor_row.set(row);
        self.cursor_col.set(col);
    }

    pub fn push_history(&self, text: String) {
        self.history.update(|h| {
            if h.last().map(|l| l != &text).unwrap_or(true) {
                h.push(text);
                // Trim to cap if needed
                if h.len() > MAX_HISTORY_ENTRIES {
                    let excess = h.len() - MAX_HISTORY_ENTRIES;
                    h.drain(..excess);
                }
            }
        });
        self.history_idx.set(None);
        self.save_history_to_disk();
    }

    /// Load history from `~/.claude/history.json` (best-effort, silent on error).
    pub fn load_history_from_disk(&self) {
        let path = history_file_path();
        if let Ok(data) = std::fs::read_to_string(&path) {
            if let Ok(entries) = serde_json::from_str::<Vec<String>>(&data) {
                self.history.set(entries);
            }
        }
    }

    /// Persist current history to `~/.claude/history.json` (best-effort, silent on error).
    pub fn save_history_to_disk(&self) {
        let entries = self.history.get();
        let path = history_file_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&entries) {
            let _ = std::fs::write(&path, json);
        }
    }

    pub fn stash_toggle(&self) {
        let current_stash = self.stash.get();
        if let Some(stashed) = current_stash {
            self.lines.set(stashed.lines);
            self.cursor_row.set(stashed.cursor_row);
            self.cursor_col.set(stashed.cursor_col);
            self.stash.set(None);
        } else {
            let stashed = StashedInput {
                lines: self.lines.get(),
                cursor_row: self.cursor_row.get(),
                cursor_col: self.cursor_col.get(),
            };
            self.stash.set(Some(stashed));
            self.clear();
        }
    }

    pub fn handle_key(&self, key: KeyEvent) -> Option<String> {
        let vim_normal = self.vim_normal.get();

        // Handle pending two-char vim commands (dd, yy)
        if vim_normal && self.vim_mode {
            if let Some(pending) = self.vim_pending.get() {
                self.vim_pending.set(None);
                match (pending, key.code) {
                    ('d', KeyCode::Char('d')) => {
                        self.vim_delete_line();
                        return None;
                    }
                    ('y', KeyCode::Char('y')) => {
                        let row = self.cursor_row.get();
                        let line = self.lines.with(|l| l[row].clone());
                        self.vim_yank.set(Some(line));
                        return None;
                    }
                    _ => {
                        return None;
                    }
                }
            }
        }

        match key.code {
            KeyCode::Backspace => {
                if !vim_normal { self.delete_back(); }
            }
            KeyCode::Delete => {
                if !vim_normal { self.delete_forward(); }
            }
            // Ctrl+Left / Ctrl+Right: word navigation (non-vim)
            KeyCode::Left if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.move_word_backward();
            }
            KeyCode::Right if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.move_word_forward();
            }
            KeyCode::Left => self.move_left(),
            KeyCode::Right => self.move_right(),
            // Emacs shortcuts: Ctrl+A = home, Ctrl+E = end
            KeyCode::Char('a') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.move_home();
            }
            KeyCode::Char('e') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.move_end();
            }
            KeyCode::Home => self.move_home(),
            KeyCode::End => self.move_end(),
            KeyCode::Char('i') if vim_normal && self.vim_mode && !self.vim_visual.get() => {
                self.vim_normal.set(false);
            }
            // Vim visual mode: v to enter, Esc to exit, d/y/x to act on selection
            KeyCode::Char('v') if vim_normal && self.vim_mode && !self.vim_visual.get() => {
                self.vim_visual.set(true);
                self.vim_visual_start.set((self.cursor_row.get(), self.cursor_col.get()));
                return None;
            }
            KeyCode::Esc if self.vim_mode && self.vim_visual.get() => {
                self.vim_visual.set(false);
                return None;
            }
            KeyCode::Char('d') | KeyCode::Char('x') if self.vim_visual.get() && self.vim_mode => {
                self.vim_visual_delete(true);
                return None;
            }
            KeyCode::Char('y') if self.vim_visual.get() && self.vim_mode => {
                self.vim_visual_yank();
                return None;
            }
            KeyCode::Esc if self.vim_mode => {
                self.vim_normal.set(true);
            }
            KeyCode::Char('h') if vim_normal && self.vim_mode => self.move_left(),
            KeyCode::Char('l') if vim_normal && self.vim_mode => self.move_right(),
            KeyCode::Char('k') if vim_normal && self.vim_mode => self.move_up(),
            KeyCode::Char('j') if vim_normal && self.vim_mode => self.move_down(),
            KeyCode::Char('0') if vim_normal && self.vim_mode => self.move_home(),
            KeyCode::Char('$') if vim_normal && self.vim_mode => self.move_end(),
            KeyCode::Char('^') if vim_normal && self.vim_mode => self.move_first_non_blank(),
            KeyCode::Char('w') if vim_normal && self.vim_mode => self.move_word_forward(),
            KeyCode::Char('b') if vim_normal && self.vim_mode => self.move_word_backward(),
            KeyCode::Char('e') if vim_normal && self.vim_mode => self.move_word_end(),
            KeyCode::Char('x') if vim_normal && self.vim_mode => {
                self.delete_forward();
            }
            KeyCode::Char('d') if vim_normal && self.vim_mode => {
                self.vim_pending.set(Some('d'));
            }
            KeyCode::Char('y') if vim_normal && self.vim_mode => {
                self.vim_pending.set(Some('y'));
            }
            KeyCode::Char('p') if vim_normal && self.vim_mode => {
                if let Some(text) = self.vim_yank.get() {
                    let row = self.cursor_row.get();
                    let num_lines = self.lines.with(|l| l.len());
                    self.lines.update(|lines| {
                        let insert_at = (row + 1).min(num_lines);
                        lines.insert(insert_at, text);
                    });
                    self.cursor_row.update(|r| *r += 1);
                    self.cursor_col.set(0);
                }
            }
            KeyCode::Char('a') if vim_normal && self.vim_mode => {
                self.vim_normal.set(false);
                self.move_right();
            }
            KeyCode::Char('A') if vim_normal && self.vim_mode => {
                self.vim_normal.set(false);
                self.move_end();
            }
            KeyCode::Char('I') if vim_normal && self.vim_mode => {
                self.vim_normal.set(false);
                self.move_home();
            }
            KeyCode::Char('o') if vim_normal && self.vim_mode => {
                let row = self.cursor_row.get();
                self.lines.update(|lines| {
                    lines.insert(row + 1, String::new());
                });
                self.cursor_row.update(|r| *r += 1);
                self.cursor_col.set(0);
                self.vim_normal.set(false);
            }
            KeyCode::Char('O') if vim_normal && self.vim_mode => {
                let row = self.cursor_row.get();
                self.lines.update(|lines| {
                    lines.insert(row, String::new());
                });
                self.cursor_col.set(0);
                self.vim_normal.set(false);
            }
            _ => {}
        }
        None
    }

    /// Get the normalized visual selection range: (start_row, start_col, end_row, end_col)
    /// where start <= end in document order.
    fn visual_range(&self) -> (usize, usize, usize, usize) {
        let (sr, sc) = self.vim_visual_start.get();
        let (er, ec) = (self.cursor_row.get(), self.cursor_col.get());
        if sr < er || (sr == er && sc <= ec) {
            (sr, sc, er, ec)
        } else {
            (er, ec, sr, sc)
        }
    }

    /// Extract selected text from visual range.
    fn visual_selected_text(&self) -> String {
        let (sr, sc, er, ec) = self.visual_range();
        let lines = self.lines.get();
        if sr == er {
            // Same line
            let line = &lines[sr];
            let start = char_to_byte_idx(line, sc);
            let end = char_to_byte_idx(line, (ec + 1).min(line.chars().count()));
            line[start..end].to_string()
        } else {
            let mut result = String::new();
            for r in sr..=er {
                if r >= lines.len() { break; }
                let line = &lines[r];
                if r == sr {
                    let start = char_to_byte_idx(line, sc);
                    result.push_str(&line[start..]);
                    result.push('\n');
                } else if r == er {
                    let end = char_to_byte_idx(line, (ec + 1).min(line.chars().count()));
                    result.push_str(&line[..end]);
                } else {
                    result.push_str(line);
                    result.push('\n');
                }
            }
            result
        }
    }

    /// Delete the visual selection and optionally yank it.
    fn vim_visual_delete(&self, yank: bool) {
        self.save_undo();
        let text = self.visual_selected_text();
        if yank {
            self.vim_yank.set(Some(text));
        }
        let (sr, sc, er, ec) = self.visual_range();
        self.lines.update(|lines| {
            if sr == er {
                // Same line: remove characters from sc to ec (inclusive)
                let line = &lines[sr];
                let start = char_to_byte_idx(line, sc);
                let end = char_to_byte_idx(line, (ec + 1).min(line.chars().count()));
                let new_line = format!("{}{}", &line[..start], &line[end..]);
                lines[sr] = new_line;
            } else {
                // Multi-line: keep prefix of first line + suffix of last line
                let first_prefix = {
                    let line = &lines[sr];
                    let start = char_to_byte_idx(line, sc);
                    line[..start].to_string()
                };
                let last_suffix = {
                    let line = &lines[er.min(lines.len() - 1)];
                    let end = char_to_byte_idx(line, (ec + 1).min(line.chars().count()));
                    line[end..].to_string()
                };
                // Remove lines sr+1..=er, then merge
                let remove_end = er.min(lines.len() - 1);
                for _ in (sr + 1)..=remove_end {
                    if sr + 1 < lines.len() {
                        lines.remove(sr + 1);
                    }
                }
                lines[sr] = format!("{}{}", first_prefix, last_suffix);
            }
        });
        self.cursor_row.set(sr);
        self.cursor_col.set(sc);
        self.vim_visual.set(false);
    }

    /// Yank the visual selection without deleting.
    fn vim_visual_yank(&self) {
        let text = self.visual_selected_text();
        self.vim_yank.set(Some(text));
        self.vim_visual.set(false);
    }

    fn vim_delete_line(&self) {
        self.save_undo();
        let row = self.cursor_row.get();
        let num_lines = self.lines.with(|l| l.len());
        let line = self.lines.with(|l| l[row].clone());
        self.vim_yank.set(Some(line));
        if num_lines > 1 {
            self.lines.update(|lines| { lines.remove(row); });
            if row >= num_lines - 1 {
                self.cursor_row.set(num_lines - 2);
            }
            let new_row = self.cursor_row.get();
            let new_len = self.lines.with(|l| l[new_row].chars().count());
            self.cursor_col.update(|c| *c = (*c).min(new_len));
        } else {
            self.lines.set(vec![String::new()]);
            self.cursor_col.set(0);
        }
    }

    fn delete_back(&self) {
        self.save_undo();
        let row = self.cursor_row.get();
        let col = self.cursor_col.get();
        if col > 0 {
            self.lines.update(|lines| {
                if let Some(line) = lines.get_mut(row) {
                    let prev = char_to_byte_idx(line, col - 1);
                    line.remove(prev);
                }
            });
            self.cursor_col.update(|c| *c -= 1);
        } else if row > 0 {
            let prev_len = self.lines.with(|l| l[row - 1].chars().count());
            self.lines.update(|lines| {
                let current = lines.remove(row);
                lines[row - 1].push_str(&current);
            });
            self.cursor_row.update(|r| *r -= 1);
            self.cursor_col.set(prev_len);
        }
    }

    fn delete_forward(&self) {
        self.save_undo();
        let row = self.cursor_row.get();
        let col = self.cursor_col.get();
        let line_len = self.lines.with(|l| l[row].chars().count());
        if col < line_len {
            self.lines.update(|lines| {
                if let Some(line) = lines.get_mut(row) {
                    let byte_idx = char_to_byte_idx(line, col);
                    line.remove(byte_idx);
                }
            });
        } else {
            let num_lines = self.lines.with(|l| l.len());
            if row + 1 < num_lines {
                self.lines.update(|lines| {
                    let next = lines.remove(row + 1);
                    lines[row].push_str(&next);
                });
            }
        }
    }

    fn move_left(&self) {
        let col = self.cursor_col.get();
        if col > 0 { self.cursor_col.update(|c| *c -= 1); }
    }

    fn move_right(&self) {
        let row = self.cursor_row.get();
        let col = self.cursor_col.get();
        let line_len = self.lines.with(|l| l[row].chars().count());
        if col < line_len { self.cursor_col.update(|c| *c += 1); }
    }

    fn move_up(&self) {
        let row = self.cursor_row.get();
        if row > 0 {
            self.cursor_row.update(|r| *r -= 1);
            let new_row = self.cursor_row.get();
            let new_line_len = self.lines.with(|l| l[new_row].chars().count());
            self.cursor_col.update(|c| *c = (*c).min(new_line_len));
        }
    }

    fn move_down(&self) {
        let row = self.cursor_row.get();
        let num_lines = self.lines.with(|l| l.len());
        if row + 1 < num_lines {
            self.cursor_row.update(|r| *r += 1);
            let new_row = self.cursor_row.get();
            let new_line_len = self.lines.with(|l| l[new_row].chars().count());
            self.cursor_col.update(|c| *c = (*c).min(new_line_len));
        }
    }

    fn move_home(&self) { self.cursor_col.set(0); }

    fn move_end(&self) {
        let row = self.cursor_row.get();
        let len = self.lines.with(|l| l[row].chars().count());
        self.cursor_col.set(len);
    }

    fn move_first_non_blank(&self) {
        let row = self.cursor_row.get();
        let col = self.lines.with(|l| {
            l[row].chars().position(|c| !c.is_whitespace()).unwrap_or(0)
        });
        self.cursor_col.set(col);
    }

    fn move_word_forward(&self) {
        let row = self.cursor_row.get();
        let col = self.cursor_col.get();
        let line_chars: Vec<char> = self.lines.with(|l| l[row].chars().collect());
        let len = line_chars.len();
        if col >= len {
            let num_lines = self.lines.with(|l| l.len());
            if row + 1 < num_lines {
                self.cursor_row.update(|r| *r += 1);
                self.cursor_col.set(0);
            }
            return;
        }
        let mut i = col;
        if line_chars[i].is_alphanumeric() || line_chars[i] == '_' {
            while i < len && (line_chars[i].is_alphanumeric() || line_chars[i] == '_') { i += 1; }
        } else if !line_chars[i].is_whitespace() {
            while i < len && !line_chars[i].is_alphanumeric() && line_chars[i] != '_' && !line_chars[i].is_whitespace() { i += 1; }
        }
        while i < len && line_chars[i].is_whitespace() { i += 1; }
        self.cursor_col.set(i);
    }

    fn move_word_backward(&self) {
        let row = self.cursor_row.get();
        let col = self.cursor_col.get();
        if col == 0 {
            if row > 0 {
                self.cursor_row.update(|r| *r -= 1);
                let new_row = self.cursor_row.get();
                let new_len = self.lines.with(|l| l[new_row].chars().count());
                self.cursor_col.set(new_len);
            }
            return;
        }
        let line_chars: Vec<char> = self.lines.with(|l| l[row].chars().collect());
        let mut i = col;
        while i > 0 && line_chars[i - 1].is_whitespace() { i -= 1; }
        if i > 0 && (line_chars[i - 1].is_alphanumeric() || line_chars[i - 1] == '_') {
            while i > 0 && (line_chars[i - 1].is_alphanumeric() || line_chars[i - 1] == '_') { i -= 1; }
        } else if i > 0 {
            while i > 0 && !line_chars[i - 1].is_alphanumeric() && line_chars[i - 1] != '_' && !line_chars[i - 1].is_whitespace() { i -= 1; }
        }
        self.cursor_col.set(i);
    }

    fn move_word_end(&self) {
        let row = self.cursor_row.get();
        let col = self.cursor_col.get();
        let line_chars: Vec<char> = self.lines.with(|l| l[row].chars().collect());
        let len = line_chars.len();
        if col + 1 >= len {
            return;
        }
        let mut i = col + 1;
        while i < len && line_chars[i].is_whitespace() { i += 1; }
        if i < len && (line_chars[i].is_alphanumeric() || line_chars[i] == '_') {
            while i + 1 < len && (line_chars[i + 1].is_alphanumeric() || line_chars[i + 1] == '_') { i += 1; }
        } else if i < len {
            while i + 1 < len && !line_chars[i + 1].is_alphanumeric() && line_chars[i + 1] != '_' && !line_chars[i + 1].is_whitespace() { i += 1; }
        }
        self.cursor_col.set(i);
    }
}

fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

/// Render input area — matches JS Claude Code: separator line + `> ` prompt (no border).
pub fn render_input(state: &InputState, colors: &ThemeColors, prompt: &str, is_streaming: bool, frame: usize, session_name: Option<&str>, width: u16, ghost_text: Option<&str>) -> View {
    let lines = state.lines.get();
    let cursor_row = state.cursor_row.get();
    let cursor_col = state.cursor_col.get();
    let vim_normal = state.vim_normal.get();

    let separator_color = if state.vim_mode && vim_normal {
        colors.dim
    } else if is_streaming && frame % 2 == 1 {
        colors.input_border_shimmer
    } else if is_streaming {
        colors.input_border
    } else {
        colors.accent
    };

    // Separator line with optional session name
    let separator = if let Some(name) = session_name {
        let label = format!(" {} ", name);
        let line_chars = (width as usize).saturating_sub(label.len() + 2);
        let left = "─".repeat(line_chars);
        View::row()
            .height(SizeConstraint::Fixed(1))
            .child(View::text(left).fg(separator_color))
            .child(View::text(label).fg(colors.dim).italic())
            .child(View::text("──".to_string()).fg(separator_color))
    } else {
        View::text("─".repeat(width as usize))
            .fg(separator_color)
            .height(SizeConstraint::Fixed(1))
    };

    // Visual mode selection range
    let in_visual = state.vim_visual.get();
    let (vis_sr, vis_sc, vis_er, vis_ec) = if in_visual {
        state.visual_range()
    } else {
        (0, 0, 0, 0)
    };

    // Build input lines with cursor and optional visual selection
    let mut input_children: Vec<View> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let line_prompt = if i == 0 { prompt } else { "  " };
        let char_count = line.chars().count();

        if in_visual && i >= vis_sr && i <= vis_er {
            // Line is (partially) selected — render with selection highlighting
            let sel_start = if i == vis_sr { vis_sc } else { 0 };
            let sel_end = if i == vis_er { (vis_ec + 1).min(char_count) } else { char_count };

            let before = &line[..char_to_byte_idx(line, sel_start)];
            let selected = &line[char_to_byte_idx(line, sel_start)..char_to_byte_idx(line, sel_end)];
            let after = &line[char_to_byte_idx(line, sel_end)..];

            input_children.push(
                View::row()
                    .child(View::text(line_prompt.to_string()).fg(colors.dim))
                    .child(View::text(before.to_string()).fg(colors.fg))
                    .child(View::text(selected.to_string()).fg(colors.selection_fg).bg(colors.selection_bg))
                    .child(View::text(after.to_string()).fg(colors.fg))
            );
        } else if i == cursor_row {
            let before = &line[..char_to_byte_idx(line, cursor_col)];
            let cursor_char = line.chars().nth(cursor_col).unwrap_or(' ');
            let after_idx = char_to_byte_idx(line, (cursor_col + 1).min(char_count));
            let after = &line[after_idx.min(line.len())..];

            let mut row = View::row()
                .child(View::text(line_prompt.to_string()).fg(colors.dim))
                .child(View::text(before.to_string()).fg(colors.fg))
                .child(View::text(cursor_char.to_string()).fg(colors.bg).bg(colors.cursor))
                .child(View::text(after.to_string()).fg(colors.fg));
            if after.is_empty() {
                if let Some(ghost) = ghost_text {
                    row = row.child(View::text(ghost.to_string()).fg(colors.dim).italic());
                }
            }
            input_children.push(row);
        } else {
            input_children.push(
                View::row()
                    .child(View::text(line_prompt.to_string()).fg(colors.dim))
                    .child(View::text(line.clone()).fg(colors.fg))
            );
        }
    }

    // Vim mode indicator
    if state.vim_mode {
        let mode_text = if in_visual { "VISUAL" } else if vim_normal { "NORMAL" } else { "INSERT" };
        input_children.push(
            View::text(format!("-- {} --", mode_text)).fg(colors.dim).italic()
        );
    }

    // Total height: 1 (separator) + number of input lines + optional vim mode indicator
    let input_height = 1 + input_children.len() as u16;

    View::column()
        .height(SizeConstraint::Fixed(input_height))
        .child(separator)
        .children(input_children)
}
