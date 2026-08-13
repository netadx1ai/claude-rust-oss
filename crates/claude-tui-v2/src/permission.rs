use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionResponse {
    AllowOnce,
    AllowAlways,
    Deny,
    DenyAlways,
}

#[derive(Debug)]
pub struct PermissionState {
    pub tool_id: String,
    pub tool_name: String,
    pub description: String,
    pub command: Option<String>,
    pub file_path: Option<String>,
    pub selected: usize,
    pub show_explanation: bool,
    /// Show debug info (rule evaluation, classifier details).
    pub show_debug: bool,
    pub tool_input_json: Option<String>,
    pub matched_rule: Option<String>,
}

impl Default for PermissionState {
    fn default() -> Self {
        Self::new(String::new(), String::new(), String::new(), None, None)
    }
}

impl PermissionState {
    pub fn new(
        tool_id: String,
        tool_name: String,
        description: String,
        command: Option<String>,
        file_path: Option<String>,
    ) -> Self {
        Self {
            tool_id,
            tool_name,
            description,
            command,
            file_path,
            selected: 0,
            show_explanation: false,
            show_debug: false,
            tool_input_json: None,
            matched_rule: None,
        }
    }

    pub fn toggle_explanation(&mut self) {
        self.show_explanation = !self.show_explanation;
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Option<PermissionResponse> {
        match key.code {
            KeyCode::Enter => Some(self.current_response()),
            KeyCode::Esc => Some(PermissionResponse::Deny),
            KeyCode::Char('a') => Some(PermissionResponse::AllowAlways),
            KeyCode::Char('d') => Some(PermissionResponse::DenyAlways),
            KeyCode::Char('y') | KeyCode::Char('Y') => Some(PermissionResponse::AllowOnce),
            KeyCode::Char('n') | KeyCode::Char('N') => Some(PermissionResponse::Deny),
            KeyCode::Left | KeyCode::Char('h') => {
                self.selected = self.selected.saturating_sub(1);
                None
            }
            KeyCode::Right | KeyCode::Char('l') => {
                self.selected = (self.selected + 1).min(3);
                None
            }
            KeyCode::Tab => {
                self.selected = (self.selected + 1) % 4;
                None
            }
            // Ctrl+E: toggle explanation panel
            KeyCode::Char('e') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.toggle_explanation();
                None
            }
            // Ctrl+D: toggle debug rule evaluation display
            KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.show_debug = !self.show_debug;
                None
            }
            _ => None,
        }
    }

    fn current_response(&self) -> PermissionResponse {
        match self.selected {
            0 => PermissionResponse::AllowOnce,
            1 => PermissionResponse::AllowAlways,
            2 => PermissionResponse::Deny,
            3 => PermissionResponse::DenyAlways,
            _ => PermissionResponse::Deny,
        }
    }
}
