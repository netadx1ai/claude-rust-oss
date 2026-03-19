use crate::core::signal::Signal;
use crate::core::view::View;
use crate::theme::ThemeColors;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

pub struct InputState {
    pub lines: Signal<Vec<String>>,
    pub cursor_row: Signal<usize>,
    pub cursor_col: Signal<usize>,
    pub history: Signal<Vec<String>>,
    pub history_idx: Signal<Option<usize>>,
    pub vim_mode: bool,
    pub vim_normal: Signal<bool>,
    pub pending_input: Signal<String>,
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
            pending_input: Signal::new(String::new()),
        }
    }
}

impl InputState {
    pub fn with_vim(mut self, vim: bool) -> Self {
        self.vim_mode = vim;
        self
    }
    
    pub fn get_text(&self) -> String {
        self.lines.get().join("\n")
    }
    
    pub fn clear(&self) {
        self.lines.set(vec![String::new()]);
        self.cursor_row.set(0);
        self.cursor_col.set(0);
    }
    
    pub fn push_history(&self, text: String) {
        if !text.trim().is_empty() {
            self.history.update(|h| {
                h.push(text);
            });
        }
        self.history_idx.set(None);
    }
    
    pub fn handle_key(&self, key: KeyEvent) -> Option<String> {
        let vim_normal = self.vim_normal.get();
        
        match key.code {
            KeyCode::Enter if key.modifiers.contains(KeyModifiers::CONTROL) => {
                return self.submit();
            }
            KeyCode::Enter if key.modifiers.contains(KeyModifiers::ALT) => {
                return self.submit();
            }
            KeyCode::Enter if vim_normal && self.vim_mode => {
                return self.submit();
            }
            KeyCode::Enter if !self.vim_mode => {
                if key.modifiers.contains(KeyModifiers::SHIFT) {
                    self.insert_newline();
                } else {
                    return self.submit();
                }
            }
            KeyCode::Enter => {
                self.insert_newline();
            }
            KeyCode::Backspace => {
                if !vim_normal { self.delete_back(); }
            }
            KeyCode::Delete => {
                if !vim_normal { self.delete_forward(); }
            }
            KeyCode::Left => self.move_left(),
            KeyCode::Right => self.move_right(),
            KeyCode::Up => self.move_up(),
            KeyCode::Down => self.move_down(),
            KeyCode::Home => self.move_home(),
            KeyCode::End => self.move_end(),
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.clear();
            }
            KeyCode::Char('i') if vim_normal && self.vim_mode => {
                self.vim_normal.set(false);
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
            KeyCode::Char(c) if !vim_normal => {
                self.insert_char(c);
            }
            _ => {}
        }
        None
    }
    
    fn submit(&self) -> Option<String> {
        let text = self.get_text();
        if !text.trim().is_empty() {
            self.push_history(text.clone());
            self.clear();
            return Some(text);
        }
        None
    }
    
    fn insert_char(&self, ch: char) {
        let row = self.cursor_row.get();
        let col = self.cursor_col.get();
        self.lines.update(|lines| {
            if let Some(line) = lines.get_mut(row) {
                let byte_idx = char_to_byte_idx(line, col);
                line.insert(byte_idx, ch);
            }
        });
        self.cursor_col.update(|c| *c += 1);
    }
    
    fn insert_newline(&self) {
        let row = self.cursor_row.get();
        let col = self.cursor_col.get();
        self.lines.update(|lines| {
            if let Some(line) = lines.get_mut(row) {
                let byte_idx = char_to_byte_idx(line, col);
                let rest = line[byte_idx..].to_string();
                line.truncate(byte_idx);
                lines.insert(row + 1, rest);
            }
        });
        self.cursor_row.update(|r| *r += 1);
        self.cursor_col.set(0);
    }
    
    fn delete_back(&self) {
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
        if col > 0 {
            self.cursor_col.update(|c| *c -= 1);
        }
    }
    
    fn move_right(&self) {
        let row = self.cursor_row.get();
        let col = self.cursor_col.get();
        let line_len = self.lines.with(|l| l[row].chars().count());
        if col < line_len {
            self.cursor_col.update(|c| *c += 1);
        }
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
}

fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(s.len())
}

pub fn render_input(state: &InputState, colors: &ThemeColors, prompt: &str) -> View {
    let lines = state.lines.get();
    let cursor_row = state.cursor_row.get();
    let cursor_col = state.cursor_col.get();
    let vim_normal = state.vim_normal.get();
    
    let border_color = if vim_normal && state.vim_mode {
        colors.dim
    } else {
        colors.accent
    };
    
    let mode_indicator = if state.vim_mode {
        if vim_normal { " NORMAL " } else { " INSERT " }
    } else {
        ""
    };
    
    let title = format!("{}{}", prompt, mode_indicator);
    
    let mut line_views: Vec<View> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if i == cursor_row {
            let before = &line[..char_to_byte_idx(line, cursor_col)];
            let cursor_char = line.chars().nth(cursor_col).unwrap_or(' ');
            let after_idx = char_to_byte_idx(line, (cursor_col + 1).min(line.chars().count()));
            let after = &line[after_idx.min(line.len())..];
            
            line_views.push(
                View::row()
                    .child(View::text(before.to_string()).fg(colors.fg))
                    .child(View::text(cursor_char.to_string()).fg(colors.bg).bg(colors.fg))
                    .child(View::text(after.to_string()).fg(colors.fg))
            );
        } else {
            line_views.push(View::text(line.clone()).fg(colors.fg));
        }
    }
    
    View::column()
        .border(true)
        .border_color(border_color)
        .border_title(title)
        .padding(0)
        .children(line_views)
}
