#![allow(unused_variables, dead_code)]

use std::io::{stdout, Write};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use anyhow::Result;
use crossterm::{
    cursor::{Hide, Show},
    event::{DisableMouseCapture, EnableMouseCapture, KeyEvent, MouseEvent},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen, size as terminal_size},
};
use tokio::sync::mpsc;

use crate::app_mode::AppMode;
use crate::core::{
    buffer::CellBuffer,
    layout::compute_layout,
    signal::{mark_dirty, Signal, take_dirty},
    view::{SizeConstraint, View},
};
use crate::components::{
    header::render_header,
    input_area::{render_input, InputState},
    output::{render_output, Message, OutputState, ToolStatus},
    rasterizer::rasterize,
    status::{render_status, StatusState},
    overlays::{
        settings::{render_settings, SettingsState},
        model_picker::{render_model_picker, ModelPickerState},
        theme_picker::{render_theme_picker, ThemePickerState},
        history_search::{render_history_search, HistorySearchState},
        todo_panel::{render_todo_panel, TodoPanelState},
        diff_dialog::{render_diff_dialog, DiffDialogState},
        permission_prompt::render_permission_prompt,
    },
};
use crate::events::{AgentEvent, UiEvent, spawn_event_reader};
use crate::keybindings::{Action, KeybindingContext, KeybindingManager};
use crate::permission::{PermissionResponse, PermissionState};
use crate::slash::{ControlCommand, SlashCommand, UserMessage};
use crate::theme::{Theme, ThemeColors};

pub type UserInputTx = mpsc::UnboundedSender<UserMessage>;
pub type PermissionTx = mpsc::UnboundedSender<(String, PermissionResponse)>;

pub struct App {
    /// Current application mode — plain field so callers can do `app.mode = AppMode::Streaming`.
    pub mode: AppMode,
    pub output: OutputState,
    pub status: StatusState,
    pub input: InputState,
    pub settings: SettingsState,
    pub model_picker: ModelPickerState,
    pub theme_picker: ThemePickerState,
    pub history_search: HistorySearchState,
    pub todo_panel: TodoPanelState,
    pub diff_dialog: DiffDialogState,
    pub permission: PermissionState,
    pub autocomplete: crate::components::autocomplete::AutocompleteState,

    colors: ThemeColors,
    theme: Signal<Theme>,
    vim_mode: bool,
    notifications_enabled: bool,

    user_tx: UserInputTx,
    permission_tx: PermissionTx,
    should_quit: Signal<bool>,
    abort_flag: Arc<AtomicBool>,

    keybindings: KeybindingManager,
    pending_tool_id: Signal<Option<String>>,
    skill_items: Vec<(String, String)>,
}

impl App {
    pub fn new(
        theme: Theme,
        vim_mode: bool,
        user_tx: UserInputTx,
        permission_tx: PermissionTx,
        notifications_enabled: bool,
    ) -> Self {
        Self::new_with_abort(theme, vim_mode, user_tx, permission_tx, notifications_enabled, Arc::new(AtomicBool::new(false)))
    }
    
    pub fn new_with_abort(
        theme: Theme,
        vim_mode: bool,
        user_tx: UserInputTx,
        permission_tx: PermissionTx,
        notifications_enabled: bool,
        abort_flag: Arc<AtomicBool>,
    ) -> Self {
        let colors = theme.colors();
        Self {
            mode: AppMode::Input,
            output: OutputState::default(),
            status: StatusState::default(),
            input: InputState::default().with_vim(vim_mode),
            settings: SettingsState::default(),
            model_picker: ModelPickerState::default(),
            theme_picker: ThemePickerState::default(),
            history_search: HistorySearchState::default(),
            todo_panel: TodoPanelState::default(),
            diff_dialog: DiffDialogState::default(),
            permission: PermissionState::default(),
            autocomplete: crate::components::autocomplete::AutocompleteState::new(),
            colors,
            theme: Signal::new(theme),
            vim_mode,
            notifications_enabled,
            user_tx,
            permission_tx,
            should_quit: Signal::new(false),
            abort_flag,
            keybindings: KeybindingManager::default(),
            pending_tool_id: Signal::new(None),
            skill_items: Vec::new(),
        }
    }
    
    pub fn setup_terminal() -> Result<()> {
        enable_raw_mode()?;
        execute!(stdout(), EnterAlternateScreen, EnableMouseCapture, Hide)?;
        Ok(())
    }
    
    pub fn teardown_terminal() -> Result<()> {
        disable_raw_mode()?;
        execute!(stdout(), LeaveAlternateScreen, DisableMouseCapture, Show)?;
        Ok(())
    }
    
    pub fn set_skill_items(&mut self, items: Vec<(String, String)>) {
        self.skill_items = items;
    }
    
    fn render(&self, width: u16, height: u16) -> View {
        let header = render_header("Claude", &self.status.model, "", &self.colors);
        let output_height = height.saturating_sub(4);
        let output = render_output(&self.output, &self.colors, output_height, width);
        let input = render_input(&self.input, &self.colors, "> ");
        let status = render_status(&self.status, &self.colors);

        let mut main = View::column()
            .width(SizeConstraint::Fixed(width))
            .height(SizeConstraint::Fixed(height))
            .child(header)
            .child(output)
            .child(input)
            .child(status);

        // Render overlays and popups
        match self.mode {
            AppMode::Settings => {
                main = main.child(render_settings(&self.settings, &self.colors));
            }
            AppMode::ModelPicker => {
                main = main.child(render_model_picker(&self.model_picker, &self.colors));
            }
            AppMode::ThemePicker => {
                main = main.child(render_theme_picker(&self.theme_picker, &self.colors));
            }
            AppMode::HistorySearch => {
                main = main.child(render_history_search(&self.history_search, &self.colors));
            }
            AppMode::TodoPanel => {
                main = main.child(render_todo_panel(&self.todo_panel, &self.colors));
            }
            AppMode::DiffDialog => {
                main = main.child(render_diff_dialog(&self.diff_dialog, &self.colors, height));
            }
            AppMode::PermissionPrompt => {
                main = main.child(render_permission_prompt(&self.permission, &self.colors));
            }
            _ => {}
        }

        // Render autocomplete popup (on top of everything in Input mode)
        if self.mode == AppMode::Input && self.autocomplete.visible {
            main = main.child(crate::components::autocomplete::render_autocomplete(&self.autocomplete, &self.colors));
        }

        main
    }
    
    fn rasterize(&self, width: u16, height: u16) -> CellBuffer {
        let view = self.render(width, height);
        let layout = compute_layout(&view, width, height);
        rasterize(&view, &layout, width, height)
    }
    
    fn handle_event(&mut self, evt: UiEvent, width: &mut u16, height: &mut u16) {
        match evt {
            UiEvent::Key(key) => self.handle_key(key),
            UiEvent::Mouse(mouse) => self.handle_mouse(mouse),
            UiEvent::Resize(w, h) => {
                *width = w;
                *height = h;
                mark_dirty();
            }
            UiEvent::Tick => {
                self.status.tick();
                mark_dirty();
            }
            UiEvent::Agent(agent_evt) => self.handle_agent_event(agent_evt),
        }
    }
    
    fn handle_key(&mut self, key: KeyEvent) {
        let mode = self.mode;
        use crossterm::event::{KeyCode, KeyModifiers};
        
        if key.code == KeyCode::Char('q') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit.set(true);
            return;
        }
        
        match mode {
            AppMode::Input => {
                let ctx = KeybindingContext::Input;
                if let Some(action) = self.keybindings.resolve(ctx, &key) {
                    self.handle_action(action);
                    return;
                }
                
                // Handle autocomplete navigation
                if self.autocomplete.visible {
                    use crossterm::event::KeyCode;
                    match key.code {
                        KeyCode::Tab | KeyCode::Down => {
                            self.autocomplete.select_next();
                            mark_dirty();
                            return;
                        }
                        KeyCode::Up => {
                            self.autocomplete.select_prev();
                            mark_dirty();
                            return;
                        }
                        KeyCode::Enter => {
                            if let Some((cmd, _)) = self.autocomplete.selected_suggestion() {
                                // Insert selected command
                                self.input.lines.set(vec![cmd.clone()]);
                                self.autocomplete.clear();
                                mark_dirty();
                            }
                            return;
                        }
                        KeyCode::Esc => {
                            self.autocomplete.clear();
                            mark_dirty();
                            return;
                        }
                        _ => {}
                    }
                }
                
                // Handle regular input
                if let Some(text) = self.input.handle_key(key) {
                    // Update autocomplete
                    self.autocomplete.update_query(text.clone(), &self.skill_items);
                    self.submit_input(text);
                } else {
                    // Update autocomplete on any character input
                    let current_text = self.input.get_text();
                    self.autocomplete.update_query(current_text, &self.skill_items);
                    mark_dirty();
                }
            }
            AppMode::Settings => {
                use crossterm::event::KeyCode;
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => { self.mode = AppMode::Input; mark_dirty(); }
                    KeyCode::Up | KeyCode::Char('k') => { self.settings.select_up(); mark_dirty(); }
                    KeyCode::Down | KeyCode::Char('j') => { self.settings.select_down(); mark_dirty(); }
                    KeyCode::Enter => {
                        if let Some((label, value)) = self.settings.toggle_selected() {
                            self.apply_setting(&label, &value);
                        }
                        mark_dirty();
                    }
                    _ => {}
                }
            }
            AppMode::ModelPicker => {
                use crossterm::event::KeyCode;
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => { self.mode = AppMode::Input; mark_dirty(); }
                    KeyCode::Up | KeyCode::Char('k') => { self.model_picker.select_up(); mark_dirty(); }
                    KeyCode::Down | KeyCode::Char('j') => { self.model_picker.select_down(); mark_dirty(); }
                    KeyCode::Enter => {
                        if let Some(model) = self.model_picker.confirm() {
                            self.status.model = model;
                        }
                        self.mode = AppMode::Input; mark_dirty();
                    }
                    _ => {}
                }
            }
            AppMode::ThemePicker => {
                use crossterm::event::KeyCode;
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => { self.mode = AppMode::Input; mark_dirty(); }
                    KeyCode::Up | KeyCode::Char('k') => { self.theme_picker.select_up(); mark_dirty(); }
                    KeyCode::Down | KeyCode::Char('j') => { self.theme_picker.select_down(); mark_dirty(); }
                    KeyCode::Enter => {
                        if let Some(theme) = self.theme_picker.confirm() {
                            self.theme.set(theme);
                            self.colors = theme.colors();
                        }
                        self.mode = AppMode::Input; mark_dirty();
                    }
                    _ => {}
                }
            }
            AppMode::HistorySearch => {
                use crossterm::event::KeyCode;
                match key.code {
                    KeyCode::Esc => { self.mode = AppMode::Input; mark_dirty(); }
                    KeyCode::Up => { self.history_search.select_up(); mark_dirty(); }
                    KeyCode::Down => { self.history_search.select_down(); mark_dirty(); }
                    KeyCode::Enter => {
                        if let Some(text) = self.history_search.confirm() {
                            self.input.lines.set(text.lines().map(String::from).collect());
                        }
                        self.mode = AppMode::Input; mark_dirty();
                    }
                    KeyCode::Char(c) => {
                        let mut q = self.history_search.query.clone();
                        q.push(c);
                        self.history_search.update_query(q);
                        mark_dirty();
                    }
                    KeyCode::Backspace => {
                        let mut q = self.history_search.query.clone();
                        q.pop();
                        self.history_search.update_query(q);
                        mark_dirty();
                    }
                    _ => {}
                }
            }
            AppMode::TodoPanel => {
                use crossterm::event::KeyCode;
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => { self.mode = AppMode::Input; mark_dirty(); }
                    KeyCode::Up | KeyCode::Char('k') => { self.todo_panel.select_up(); mark_dirty(); }
                    KeyCode::Down | KeyCode::Char('j') => { self.todo_panel.select_down(); mark_dirty(); }
                    _ => {}
                }
            }
            AppMode::DiffDialog => {
                use crossterm::event::KeyCode;
                match key.code {
                    KeyCode::Char('y') => {
                        let _ = self.user_tx.send(UserMessage::DiffResponse(true));
                        self.mode = AppMode::Input; mark_dirty();
                    }
                    KeyCode::Char('n') | KeyCode::Esc => {
                        let _ = self.user_tx.send(UserMessage::DiffResponse(false));
                        self.mode = AppMode::Input; mark_dirty();
                    }
                    KeyCode::Up | KeyCode::Char('k') => { self.diff_dialog.scroll_up(); mark_dirty(); }
                    KeyCode::Down | KeyCode::Char('j') => { self.diff_dialog.scroll_down(); mark_dirty(); }
                    _ => {}
                }
            }
            AppMode::PermissionPrompt => {
                use crossterm::event::KeyCode;
                match key.code {
                    KeyCode::Char('y') | KeyCode::Char('Y') => {
                        if let Some(tool_id) = self.pending_tool_id.get() {
                            let _ = self.permission_tx.send((tool_id, PermissionResponse::AllowOnce));
                        }
                        self.pending_tool_id.set(None);
                        self.mode = AppMode::Input; mark_dirty();
                    }
                    KeyCode::Char('a') | KeyCode::Char('A') => {
                        if let Some(tool_id) = self.pending_tool_id.get() {
                            let _ = self.permission_tx.send((tool_id, PermissionResponse::AllowAlways));
                        }
                        self.pending_tool_id.set(None);
                        self.mode = AppMode::Input; mark_dirty();
                    }
                    KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                        if let Some(tool_id) = self.pending_tool_id.get() {
                            let _ = self.permission_tx.send((tool_id, PermissionResponse::Deny));
                        }
                        self.pending_tool_id.set(None);
                        self.mode = AppMode::Input; mark_dirty();
                    }
                    KeyCode::Char('d') | KeyCode::Char('D') => {
                        if let Some(tool_id) = self.pending_tool_id.get() {
                            let _ = self.permission_tx.send((tool_id, PermissionResponse::DenyAlways));
                        }
                        self.pending_tool_id.set(None);
                        self.mode = AppMode::Input; mark_dirty();
                    }
                    KeyCode::Left | KeyCode::Char('h') => {
                        self.permission.selected = self.permission.selected.saturating_sub(1);
                        mark_dirty();
                    }
                    KeyCode::Right | KeyCode::Char('l') => {
                        self.permission.selected = (self.permission.selected + 1).min(3);
                        mark_dirty();
                    }
                    KeyCode::Tab => {
                        self.permission.selected = (self.permission.selected + 1) % 4;
                        mark_dirty();
                    }
                    KeyCode::Enter => {
                        let response = match self.permission.selected {
                            0 => PermissionResponse::AllowOnce,
                            1 => PermissionResponse::AllowAlways,
                            2 | _ => PermissionResponse::Deny,
                        };
                        if let Some(tool_id) = self.pending_tool_id.get() {
                            let _ = self.permission_tx.send((tool_id, response));
                        }
                        self.pending_tool_id.set(None);
                        self.mode = AppMode::Input; mark_dirty();
                    }
                    KeyCode::Char('e') if key.modifiers.contains(crossterm::event::KeyModifiers::CONTROL) => {
                        self.permission.toggle_explanation();
                        mark_dirty();
                    }
                    _ => {}
                }
            }
            AppMode::Streaming | AppMode::ToolExecution => {
                use crossterm::event::{KeyCode, KeyModifiers};
                if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                    self.abort_flag.store(true, Ordering::Release);
                    self.mode = AppMode::Input; mark_dirty();
                }
            }
            _ => {}
        }
    }
    
    fn handle_mouse(&mut self, mouse: MouseEvent) {
        use crossterm::event::MouseEventKind;
        match mouse.kind {
            MouseEventKind::ScrollUp => { self.output.scroll_up(); }
            MouseEventKind::ScrollDown => { self.output.scroll_down(); }
            _ => {}
        }
    }
    
    fn handle_action(&mut self, action: Action) {
        match action {
            Action::ThemePickerOpen => { self.mode = AppMode::ThemePicker; mark_dirty(); }
            Action::ModelPicker => { self.mode = AppMode::ModelPicker; mark_dirty(); }
            Action::HistorySearchOpen => { 
                self.history_search.history = self.input.history.get();
                self.mode = AppMode::HistorySearch; mark_dirty(); 
            }
            Action::ToggleTodos => { self.mode = AppMode::TodoPanel; mark_dirty(); }
            Action::Quit | Action::Exit => { self.should_quit.set(true); }
            Action::ScrollUp => { self.output.scroll_up(); }
            Action::ScrollDown => { self.output.scroll_down(); }
            Action::ScrollToBottom => { self.output.scroll_to_bottom(); }
            Action::AbortStreaming => {
                self.abort_flag.store(true, Ordering::Release);
                self.mode = AppMode::Input; mark_dirty();
            }
            Action::Cancel | Action::CloseOverlay => {
                self.mode = AppMode::Input; mark_dirty();
            }
            _ => {}
        }
    }
    
    fn handle_agent_event(&mut self, evt: AgentEvent) {
        match evt {
            AgentEvent::AssistantText(chunk) => {
                self.mode = AppMode::Streaming; mark_dirty();
                self.output.append_assistant_text(&chunk);
                self.output.scroll_to_bottom();
                self.status.is_busy = true;
            }
            AgentEvent::AssistantDone => {
                self.output.finalize_assistant();
                self.mode = AppMode::Input; mark_dirty();
                self.status.is_busy = false;
                self.output.scroll_to_bottom();
            }
            AgentEvent::Thinking { text } => {
                self.output.push(Message::Thinking { text, collapsed: false });
                mark_dirty();
            }
            AgentEvent::ToolUse { tool_id, tool_name, description } => {
                self.mode = AppMode::ToolExecution; mark_dirty();
                self.output.push(Message::ToolUse {
                    tool_id,
                    tool_name,
                    description,
                    status: ToolStatus::Running,
                });
                self.status.is_busy = true;
            }
            AgentEvent::ToolResult { tool_id, tool_name, output, is_error } => {
                self.output.update_tool_status(&tool_id, if is_error { ToolStatus::Error } else { ToolStatus::Done });
                self.output.push(Message::ToolResult { tool_id, tool_name, output, is_error });
            }
            AgentEvent::PermissionRequest { tool_id, tool_name, description, .. } => {
                self.pending_tool_id.set(Some(tool_id.clone()));
                self.permission = PermissionState::new(tool_id, tool_name, description, None, None);
                self.mode = AppMode::PermissionPrompt; mark_dirty();
            }
            AgentEvent::UsageUpdate { input_tokens, output_tokens, cost_usd } => {
                self.status.tokens_in = input_tokens;
                self.status.tokens_out = output_tokens;
                self.status.cost_usd = cost_usd;
            }
            AgentEvent::ModelInfo(model) => {
                self.status.model = model.clone();
                self.model_picker.current = model;
            }
            AgentEvent::Error(e) => {
                self.output.push(Message::Error(e));
                self.mode = AppMode::Input; mark_dirty();
                self.status.is_busy = false;
            }
            AgentEvent::Image { media_type, data } => {
                self.output.push(Message::Image { media_type, data });
            }
            AgentEvent::FileEditProposal { file_path, old_content, new_content } => {
                self.diff_dialog.file_path = file_path;
                self.diff_dialog.old_content = old_content;
                self.diff_dialog.new_content = new_content;
                self.diff_dialog.scroll = 0;
                self.mode = AppMode::DiffDialog; mark_dirty();
            }
            AgentEvent::UserQuestionRequest { question, .. } => {
                self.output.push(Message::System(question));
                self.mode = AppMode::UserQuestionPrompt; mark_dirty();
            }
            AgentEvent::DiffResponse(_) => {}
        }
    }
    
    fn submit_input(&mut self, text: String) {
        let mode = self.mode;
        if mode == AppMode::Streaming || mode == AppMode::ToolExecution {
            return;
        }
        
        if text.starts_with('/') {
            if let Some(cmd) = SlashCommand::parse(&text) {
                match cmd {
                    SlashCommand::Exit => { self.should_quit.set(true); return; }
                    SlashCommand::Help => {
                        self.output.push(Message::System(crate::slash::HELP_TEXT.to_string()));
                        return;
                    }
                    SlashCommand::Clear => {
                        self.output.messages.set(Vec::new());
                        return;
                    }
                    SlashCommand::Config => { self.mode = AppMode::Settings; mark_dirty(); return; }
                    SlashCommand::Theme => { self.mode = AppMode::ThemePicker; mark_dirty(); return; }
                    SlashCommand::Model(None) => { self.mode = AppMode::ModelPicker; mark_dirty(); return; }
                    SlashCommand::Model(Some(m)) => {
                        let _ = self.user_tx.send(UserMessage::Control(ControlCommand::ChangeModel(m)));
                        return;
                    }
                    SlashCommand::Compact(focus) => {
                        let _ = self.user_tx.send(UserMessage::Control(ControlCommand::CompactConversation(focus)));
                        return;
                    }
                    SlashCommand::Resume(id) => {
                        if let Some(id) = id {
                            let _ = self.user_tx.send(UserMessage::Control(ControlCommand::ResumeSession(id)));
                        }
                        return;
                    }
                    SlashCommand::Rename(name) => {
                        if let Some(name) = name {
                            let _ = self.user_tx.send(UserMessage::Control(ControlCommand::RenameSession(name)));
                        }
                        return;
                    }
                    _ => {
                        self.output.push(Message::User(text.clone()));
                        let _ = self.user_tx.send(UserMessage::Prompt(text));
                        self.mode = AppMode::Streaming; mark_dirty();
                        self.status.is_busy = true;
                    }
                }
            }
        } else {
            self.output.push(Message::User(text.clone()));
            let _ = self.user_tx.send(UserMessage::Prompt(text));
            self.mode = AppMode::Streaming; mark_dirty();
            self.status.is_busy = true;
        }
        self.output.scroll_to_bottom();
    }
    
    fn apply_setting(&mut self, _label: &str, _value: &str) {
        // Future: apply settings
    }
    
    pub async fn run(self, agent_rx: mpsc::UnboundedReceiver<AgentEvent>) -> Result<()> {
        let (term_width, term_height) = terminal_size()?;
        let mut term_width = term_width;
        let mut term_height = term_height;
        let mut stdout = stdout();
        let mut events = spawn_event_reader(agent_rx);
        
        mark_dirty();
        let initial = self.rasterize(term_width, term_height);
        initial.full_draw(&mut stdout)?;
        let mut prev_buffer = initial;
        
        let mut app = self;
        
        loop {
            let mut count = 0;
            while count < 64 {
                match events.try_recv() {
                    Ok(evt) => {
                        app.handle_event(evt, &mut term_width, &mut term_height);
                        count += 1;
                    }
                    Err(tokio::sync::mpsc::error::TryRecvError::Empty) => break,
                    Err(_) => return Ok(()),
                }
            }
            
            if count == 0 {
                match events.recv().await {
                    Some(evt) => app.handle_event(evt, &mut term_width, &mut term_height),
                    None => break,
                }
            }
            
            if app.should_quit.get() { break; }
            
            if take_dirty() {
                let new_buffer = app.rasterize(term_width, term_height);
                new_buffer.diff_draw(&prev_buffer, &mut stdout)?;
                prev_buffer = new_buffer;
            }
        }
        
        App::teardown_terminal()?;
        Ok(())
    }
}
