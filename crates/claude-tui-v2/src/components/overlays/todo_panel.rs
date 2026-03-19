use crate::core::view::View;
use crate::theme::ThemeColors;

#[derive(Debug, Clone)]
pub struct TodoItem {
    pub id: String,
    pub content: String,
    pub status: TodoStatus,
    pub priority: TodoPriority,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TodoStatus { Pending, InProgress, Completed, Cancelled }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TodoPriority { High, Medium, Low }

pub struct TodoPanelState {
    pub items: Vec<TodoItem>,
    pub selected: usize,
}

impl Default for TodoPanelState {
    fn default() -> Self {
        Self { items: Vec::new(), selected: 0 }
    }
}

impl TodoPanelState {
    pub fn select_up(&mut self) { self.selected = self.selected.saturating_sub(1); }
    pub fn select_down(&mut self) { if self.selected + 1 < self.items.len() { self.selected += 1; } }
}

pub fn render_todo_panel(state: &TodoPanelState, colors: &ThemeColors) -> View {
    if state.items.is_empty() {
        return View::column()
            .border(true)
            .border_color(colors.accent)
            .border_title(" Todos ".to_string())
            .padding(1)
            .child(View::text("No todos".to_string()).fg(colors.dim));
    }
    
    let items: Vec<View> = state.items.iter().enumerate().map(|(i, item)| {
        let selected = i == state.selected;
        let status_icon = match item.status {
            TodoStatus::Pending => "○",
            TodoStatus::InProgress => "◐",
            TodoStatus::Completed => "●",
            TodoStatus::Cancelled => "✗",
        };
        let color = match item.status {
            TodoStatus::Completed => colors.success,
            TodoStatus::Cancelled => colors.dim,
            TodoStatus::InProgress => colors.accent,
            TodoStatus::Pending => colors.fg,
        };
        View::row()
            .padding_h(1)
            .child(View::text(if selected { "> " } else { "  " }.to_string()).fg(colors.accent))
            .child(View::text(format!("{} ", status_icon)).fg(color))
            .child(View::text(item.content.clone()).fg(color))
    }).collect();
    
    View::column()
        .border(true)
        .border_color(colors.accent)
        .border_title(" Todos ".to_string())
        .padding(1)
        .children(items)
}
