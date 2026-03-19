use crate::core::view::View;
use crate::theme::ThemeColors;

pub struct DiffDialogState {
    pub file_path: String,
    pub old_content: String,
    pub new_content: String,
    pub scroll: usize,
}

impl Default for DiffDialogState {
    fn default() -> Self {
        Self { file_path: String::new(), old_content: String::new(), new_content: String::new(), scroll: 0 }
    }
}

impl DiffDialogState {
    pub fn scroll_up(&mut self) { self.scroll = self.scroll.saturating_sub(1); }
    pub fn scroll_down(&mut self) { self.scroll += 1; }
}

pub fn render_diff_dialog(state: &DiffDialogState, colors: &ThemeColors, height: u16) -> View {
    let title = format!(" Diff: {} ", state.file_path);
    
    let old_lines: Vec<&str> = state.old_content.lines().collect();
    let new_lines: Vec<&str> = state.new_content.lines().collect();
    
    let max_lines = old_lines.len().max(new_lines.len());
    let visible = (height as usize).saturating_sub(4);
    
    let mut diff_lines: Vec<View> = Vec::new();
    for i in state.scroll..state.scroll.saturating_add(visible).min(max_lines) {
        let old = old_lines.get(i).copied().unwrap_or("");
        let new = new_lines.get(i).copied().unwrap_or("");
        if old == new {
            diff_lines.push(View::text(format!("  {}", old)).fg(colors.dim));
        } else if old.is_empty() {
            diff_lines.push(View::text(format!("+ {}", new)).fg(colors.diff_add));
        } else if new.is_empty() {
            diff_lines.push(View::text(format!("- {}", old)).fg(colors.diff_del));
        } else {
            diff_lines.push(View::text(format!("- {}", old)).fg(colors.diff_del));
            diff_lines.push(View::text(format!("+ {}", new)).fg(colors.diff_add));
        }
    }
    
    let help = View::row()
        .padding_h(1)
        .child(View::text("[y] Accept  [n] Reject  [q] Cancel".to_string()).fg(colors.dim));
    
    View::column()
        .border(true)
        .border_color(colors.accent)
        .border_title(title)
        .padding(1)
        .children(diff_lines)
        .child(help)
}
