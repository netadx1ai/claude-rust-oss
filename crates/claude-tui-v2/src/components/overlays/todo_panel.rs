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

impl TodoStatus {
    /// Cycle to the next status: Pending -> InProgress -> Completed -> Pending.
    pub fn next(&self) -> Self {
        match self {
            Self::Pending => Self::InProgress,
            Self::InProgress => Self::Completed,
            Self::Completed => Self::Pending,
            Self::Cancelled => Self::Pending,
        }
    }
}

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

    /// Toggle the status of the selected item (Pending -> InProgress -> Completed -> Pending).
    pub fn toggle_selected(&mut self) {
        if let Some(item) = self.items.get_mut(self.selected) {
            item.status = item.status.next();
        }
    }

    /// Delete the selected item.
    pub fn delete_selected(&mut self) {
        if !self.items.is_empty() {
            self.items.remove(self.selected);
            if self.selected >= self.items.len() && self.selected > 0 {
                self.selected -= 1;
            }
        }
    }

    /// Add a new todo item with default status.
    pub fn add_item(&mut self, content: String) {
        let id = format!("user-{}", self.items.len() + 1);
        self.items.push(TodoItem {
            id,
            content,
            status: TodoStatus::Pending,
            priority: TodoPriority::Medium,
        });
        self.selected = self.items.len() - 1;
    }

    /// Replace the entire todo list from agent-provided JSON (TodoWrite tool input).
    /// Expected format: `{"todos": [{"id": "...", "title": "...", "status": "...", "priority": "..."}]}`
    pub fn sync_from_json(&mut self, input_json: &str) {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(input_json) else {
            return;
        };
        self.sync_from_value(&val);
    }

    /// Replace the entire todo list from a parsed JSON value.
    pub fn sync_from_value(&mut self, val: &serde_json::Value) {
        let Some(todos) = val.get("todos").and_then(|v| v.as_array()) else {
            return;
        };
        self.items = todos.iter().enumerate().map(|(i, todo)| {
            let id = todo.get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let id = if id.is_empty() { format!("agent-{}", i + 1) } else { id };

            let title = todo.get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("(untitled)");

            let status_str = todo.get("status")
                .and_then(|v| v.as_str())
                .unwrap_or("pending");
            let status = match status_str {
                "in_progress" => TodoStatus::InProgress,
                "done" | "completed" => TodoStatus::Completed,
                "blocked" | "cancelled" => TodoStatus::Cancelled,
                _ => TodoStatus::Pending,
            };

            let priority_str = todo.get("priority")
                .and_then(|v| v.as_str())
                .unwrap_or("medium");
            let priority = match priority_str {
                "high" => TodoPriority::High,
                "low" => TodoPriority::Low,
                _ => TodoPriority::Medium,
            };

            TodoItem { id, content: title.to_string(), status, priority }
        }).collect();

        // Keep selection in bounds
        if self.selected >= self.items.len() {
            self.selected = self.items.len().saturating_sub(1);
        }
    }
}

pub fn render_todo_panel(state: &TodoPanelState, colors: &ThemeColors) -> View {
    let hint = View::text(
        "  j/k Navigate  Space Toggle  a Add  d Delete  q Close".to_string()
    ).fg(colors.dim).italic();

    if state.items.is_empty() {
        return View::column()
            .border(true)
            .border_color(colors.accent)
            .border_title(" Todos ".to_string())
            .padding(1)
            .child(View::text("No todos yet. Press 'a' to add one.".to_string()).fg(colors.dim))
            .child(hint);
    }

    let items: Vec<View> = state.items.iter().enumerate().map(|(i, item)| {
        let selected = i == state.selected;
        let status_icon = match item.status {
            TodoStatus::Pending => "[ ]",
            TodoStatus::InProgress => "[-]",
            TodoStatus::Completed => "[x]",
            TodoStatus::Cancelled => "[!]",
        };
        let priority_tag = match item.priority {
            TodoPriority::High => " [H]",
            TodoPriority::Medium => "",
            TodoPriority::Low => " [L]",
        };
        let color = match item.status {
            TodoStatus::Completed => colors.success,
            TodoStatus::Cancelled => colors.dim,
            TodoStatus::InProgress => colors.accent,
            TodoStatus::Pending => colors.fg,
        };
        let bg = if selected { Some(colors.selection_bg) } else { None };
        let mut row = View::row()
            .padding_h(1)
            .child(View::text(if selected { "> " } else { "  " }.to_string()).fg(colors.accent))
            .child(View::text(format!("{} ", status_icon)).fg(color))
            .child(View::text(format!("{}{}", item.content, priority_tag)).fg(color));
        if let Some(bg_color) = bg {
            row = row.bg(bg_color);
        }
        row
    }).collect();

    let count_done = state.items.iter().filter(|i| i.status == TodoStatus::Completed).count();
    let total = state.items.len();
    let progress = View::text(format!("  {}/{} completed", count_done, total)).fg(colors.dim);

    View::column()
        .border(true)
        .border_color(colors.accent)
        .border_title(" Todos ".to_string())
        .padding(1)
        .children(items)
        .child(progress)
        .child(hint)
}
