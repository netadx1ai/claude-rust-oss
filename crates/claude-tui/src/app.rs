//! Main TUI application — event loop, terminal setup, and state management.

use std::collections::HashMap;
use std::io::{self, Stdout, Write as _};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

use fuzzy_matcher::FuzzyMatcher;
use fuzzy_matcher::skim::SkimMatcherV2;

use anyhow::Result;
use crossterm::{
    cursor,
    event::{DisableMouseCapture, EnableMouseCapture},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Alignment, Constraint, Flex, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Paragraph, Widget, Wrap},
    Terminal,
};
use tokio::sync::mpsc;

use crate::{
    animation::AnimationState,
    diff::FileDiff,
    events::{spawn_event_reader, AgentEvent, UiEvent},
    input::InputState,
    keybindings::{Action, KeybindingContext, KeybindingManager},
    layout::compute_layout,
    notify::notify_completion,
    output::{Message, OutputState},
    permission::{PermissionResponse, PermissionState},
    slash::{ControlCommand, SlashCommand, UserMessage},
    status::StatusState,
    theme::{Theme, ThemeColors},
};

/// Help text shown when the user types `/help`.
const HELP_TEXT: &str = crate::slash::HELP_TEXT;

/// Application mode — determines which UI element has focus and how keys are
/// dispatched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppMode {
    /// Normal input mode — user is typing a prompt.
    Input,
    /// The assistant is streaming a response.
    Streaming,
    /// A permission dialog is displayed.
    PermissionPrompt,
    /// A tool is executing (no user interaction needed).
    ToolExecution,
    /// Settings / configuration overlay.
    Settings,
    /// Model picker overlay.
    ModelPicker,
    /// Theme picker overlay.
    ThemePicker,
    /// History search overlay (Ctrl+R).
    HistorySearch,
    /// Todo list panel.
    TodoPanel,
    /// Diff dialog for reviewing file edits.
    DiffDialog,
    /// Transcript view overlay (Ctrl+O).
    Transcript,
    /// Tab completion / autocomplete popup.
    Autocomplete,
    /// AskUserQuestion dialog — waiting for user to answer.
    UserQuestionPrompt,
}

/// Channel type for sending user messages to the agent layer.
pub type UserInputTx = mpsc::UnboundedSender<UserMessage>;

/// Channel type for sending permission responses to the agent layer.
pub type PermissionTx = mpsc::UnboundedSender<(String, PermissionResponse)>;

// ── Settings panel state ──────────────────────────────────────────────

/// A single setting entry for the settings panel.
#[derive(Debug, Clone)]
pub struct SettingEntry {
    /// Display name of the setting.
    pub label: String,
    /// Current value as a displayable string.
    pub value: String,
    /// Whether this setting is a boolean toggle.
    pub is_toggle: bool,
}

/// State for the settings overlay panel.
#[derive(Debug)]
pub struct SettingsState {
    /// List of setting entries.
    pub entries: Vec<SettingEntry>,
    /// Currently selected index.
    pub selected: usize,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            entries: vec![
                SettingEntry {
                    label: "Theme".to_string(),
                    value: "Dark".to_string(),
                    is_toggle: false,
                },
                SettingEntry {
                    label: "Vim Mode".to_string(),
                    value: "Off".to_string(),
                    is_toggle: true,
                },
                SettingEntry {
                    label: "Show Thinking".to_string(),
                    value: "On".to_string(),
                    is_toggle: true,
                },
                SettingEntry {
                    label: "Auto Accept".to_string(),
                    value: "Off".to_string(),
                    is_toggle: true,
                },
                SettingEntry {
                    label: "Brief Mode".to_string(),
                    value: "Off".to_string(),
                    is_toggle: true,
                },
                SettingEntry {
                    label: "Fast Mode".to_string(),
                    value: "Off".to_string(),
                    is_toggle: true,
                },
            ],
            selected: 0,
        }
    }
}

impl SettingsState {
    /// Move selection up.
    pub fn select_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    /// Move selection down.
    pub fn select_down(&mut self) {
        if self.selected + 1 < self.entries.len() {
            self.selected += 1;
        }
    }

    /// Toggle the currently selected setting (if it's a toggle).
    /// Returns the label and new value so the caller can apply side effects.
    pub fn toggle_selected(&mut self) -> Option<(String, String)> {
        if let Some(entry) = self.entries.get_mut(self.selected) {
            if entry.is_toggle {
                entry.value = if entry.value == "On" {
                    "Off".to_string()
                } else {
                    "On".to_string()
                };
                return Some((entry.label.clone(), entry.value.clone()));
            }
            // For non-toggle entries (like Theme), cycle through options.
            if entry.label == "Theme" {
                entry.value = match entry.value.as_str() {
                    "Dark" => "Light".to_string(),
                    "Light" => "Dark (Daltonized)".to_string(),
                    "Dark (Daltonized)" => "Light (Daltonized)".to_string(),
                    "Light (Daltonized)" => "Dark ANSI".to_string(),
                    "Dark ANSI" => "Light ANSI".to_string(),
                    "Light ANSI" => "Auto".to_string(),
                    _ => "Dark".to_string(),
                };
                return Some((entry.label.clone(), entry.value.clone()));
            }
        }
        None
    }
}

// ── Model picker state ────────────────────────────────────────────────

/// State for the model picker overlay.
#[derive(Debug)]
pub struct ModelPickerState {
    /// Available models.
    pub models: Vec<String>,
    /// Currently selected index.
    pub selected: usize,
    /// Currently active model name.
    pub current: String,
}

impl ModelPickerState {
    pub fn new(current: String) -> Self {
        let models: Vec<String> = claude_config::models::known_models()
            .into_iter()
            .map(|m| m.id.0)
            .collect();
        let selected = models
            .iter()
            .position(|m| m == &current)
            .unwrap_or(0);
        Self {
            models,
            selected,
            current,
        }
    }

    /// Move selection up.
    pub fn select_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    /// Move selection down.
    pub fn select_down(&mut self) {
        if self.selected + 1 < self.models.len() {
            self.selected += 1;
        }
    }

    /// Return the selected model name.
    pub fn selected_model(&self) -> &str {
        &self.models[self.selected]
    }
}

// ── Theme picker state ────────────────────────────────────────────────

/// State for the theme picker overlay.
#[derive(Debug)]
pub struct ThemePickerState {
    /// All available themes.
    pub themes: Vec<Theme>,
    /// Currently selected index.
    pub selected: usize,
    /// Whether the preview is currently applied.
    pub preview_active: bool,
    /// The original theme to revert to on cancel.
    pub original_colors: ThemeColors,
}

impl ThemePickerState {
    /// Create a new theme picker with all available themes.
    pub fn new(current_colors: ThemeColors) -> Self {
        let themes = vec![
            Theme::Dark,
            Theme::Light,
            Theme::DarkDaltonized,
            Theme::LightDaltonized,
            Theme::DarkAnsi,
            Theme::LightAnsi,
            Theme::Auto,
        ];
        Self {
            themes,
            selected: 0,
            preview_active: true,
            original_colors: current_colors,
        }
    }

    /// Move selection up.
    pub fn select_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    /// Move selection down.
    pub fn select_down(&mut self) {
        if self.selected + 1 < self.themes.len() {
            self.selected += 1;
        }
    }

    /// Return the currently selected theme.
    pub fn selected_theme(&self) -> Theme {
        self.themes[self.selected]
    }

    /// Return a display name for a theme.
    pub fn theme_name(theme: &Theme) -> &'static str {
        match theme {
            Theme::Dark => "Dark",
            Theme::Light => "Light",
            Theme::DarkDaltonized => "Dark (Daltonized)",
            Theme::LightDaltonized => "Light (Daltonized)",
            Theme::DarkAnsi => "Dark ANSI",
            Theme::LightAnsi => "Light ANSI",
            Theme::Auto => "Auto",
        }
    }
}

// ── History search state ─────────────────────────────────────────────

/// State for the history search overlay (Ctrl+R).
#[derive(Debug)]
pub struct HistorySearchState {
    /// Current search query.
    pub query: String,
    /// Indices into input history that match the current query.
    pub matches: Vec<usize>,
    /// Currently highlighted match index (within `matches`).
    pub selected: usize,
}

impl HistorySearchState {
    pub fn new() -> Self {
        Self {
            query: String::new(),
            matches: Vec::new(),
            selected: 0,
        }
    }

    /// Move selection up.
    pub fn select_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    /// Move selection down.
    pub fn select_down(&mut self) {
        if !self.matches.is_empty() && self.selected + 1 < self.matches.len() {
            self.selected += 1;
        }
    }

    /// Update matches from a search result.
    pub fn update_matches(&mut self, matches: Vec<usize>) {
        self.matches = matches;
        if self.selected >= self.matches.len() {
            self.selected = 0;
        }
    }

    /// Return the history index of the currently selected match.
    pub fn selected_history_index(&self) -> Option<usize> {
        self.matches.get(self.selected).copied()
    }
}

// ── Todo panel state ─────────────────────────────────────────────────

/// Status of a todo item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TodoStatus {
    Pending,
    InProgress,
    Completed,
}

impl TodoStatus {
    /// Cycle to the next status.
    pub fn next(self) -> Self {
        match self {
            TodoStatus::Pending => TodoStatus::InProgress,
            TodoStatus::InProgress => TodoStatus::Completed,
            TodoStatus::Completed => TodoStatus::Pending,
        }
    }

    /// Display symbol for the status.
    pub fn symbol(self) -> &'static str {
        match self {
            TodoStatus::Pending => "[ ]",
            TodoStatus::InProgress => "[~]",
            TodoStatus::Completed => "[x]",
        }
    }
}

/// A single todo item.
#[derive(Debug, Clone)]
pub struct TodoItem {
    /// Content text of the todo.
    pub content: String,
    /// Current status.
    pub status: TodoStatus,
}

/// State for the todo panel overlay.
#[derive(Debug)]
pub struct TodoPanelState {
    /// List of todo items.
    pub todos: Vec<TodoItem>,
    /// Currently selected index.
    pub selected: usize,
    /// Whether the user is currently editing a todo inline.
    pub editing: bool,
    /// Buffer for inline editing / new item entry.
    pub edit_buffer: String,
}

impl Default for TodoPanelState {
    fn default() -> Self {
        Self {
            todos: Vec::new(),
            selected: 0,
            editing: false,
            edit_buffer: String::new(),
        }
    }
}

impl TodoPanelState {
    /// Move selection up.
    pub fn select_up(&mut self) {
        if !self.editing {
            self.selected = self.selected.saturating_sub(1);
        }
    }

    /// Move selection down.
    pub fn select_down(&mut self) {
        if !self.editing && !self.todos.is_empty() && self.selected + 1 < self.todos.len() {
            self.selected += 1;
        }
    }

    /// Toggle the status of the currently selected todo.
    pub fn toggle_status(&mut self) {
        if let Some(todo) = self.todos.get_mut(self.selected) {
            todo.status = todo.status.next();
        }
    }

    /// Delete the currently selected todo.
    pub fn delete_selected(&mut self) {
        if !self.todos.is_empty() {
            self.todos.remove(self.selected);
            if self.selected >= self.todos.len() && self.selected > 0 {
                self.selected -= 1;
            }
        }
    }

    /// Start adding a new todo item.
    pub fn start_add(&mut self) {
        self.editing = true;
        self.edit_buffer.clear();
    }

    /// Start editing the currently selected todo inline.
    pub fn start_edit(&mut self) {
        if let Some(todo) = self.todos.get(self.selected) {
            self.editing = true;
            self.edit_buffer = todo.content.clone();
        }
    }

    /// Confirm the current edit/add operation.
    pub fn confirm_edit(&mut self) {
        if self.edit_buffer.trim().is_empty() {
            self.editing = false;
            self.edit_buffer.clear();
            return;
        }
        if self.selected < self.todos.len() && self.todos.get(self.selected).is_some() {
            self.todos[self.selected].content = self.edit_buffer.clone();
        } else {
            self.todos.push(TodoItem {
                content: self.edit_buffer.clone(),
                status: TodoStatus::Pending,
            });
            self.selected = self.todos.len() - 1;
        }
        self.editing = false;
        self.edit_buffer.clear();
    }

    /// Cancel the current edit.
    pub fn cancel_edit(&mut self) {
        self.editing = false;
        self.edit_buffer.clear();
    }
}

// ── Diff dialog state ────────────────────────────────────────────────

/// State for the diff dialog overlay.
#[derive(Debug)]
pub struct DiffDialogState {
    /// Path to the file being modified.
    pub file_path: String,
    /// Original file content.
    pub old_content: String,
    /// New file content.
    pub new_content: String,
    /// Vertical scroll offset within the diff view.
    pub scroll: u16,
    /// User decision: `None` = pending, `Some(true)` = accepted, `Some(false)` = rejected.
    pub accepted: Option<bool>,
    /// Tool ID used to send the decision back to the agent via perm_tx.
    pub tool_id: String,
}

impl DiffDialogState {
    pub fn new(file_path: String, old_content: String, new_content: String) -> Self {
        Self {
            file_path,
            old_content,
            new_content,
            scroll: 0,
            accepted: None,
            tool_id: String::new(),
        }
    }

    /// Create with an explicit tool ID for wiring back the response.
    pub fn with_tool_id(mut self, tool_id: String) -> Self {
        self.tool_id = tool_id;
        self
    }

    /// Build a `FileDiff` for rendering.
    pub fn file_diff(&self) -> FileDiff {
        FileDiff::new(&self.file_path, &self.old_content, &self.new_content)
    }

    /// Scroll up by `n` lines.
    pub fn scroll_up(&mut self, n: u16) {
        self.scroll = self.scroll.saturating_sub(n);
    }

    /// Scroll down by `n` lines.
    pub fn scroll_down(&mut self, n: u16) {
        self.scroll = self.scroll.saturating_add(n);
    }
}

// ── Attachment types ──────────────────────────────────────────────────

/// An image attachment pasted from the clipboard.
#[derive(Debug, Clone)]
pub struct ImageAttachment {
    /// MIME type, e.g. `"image/png"`.
    pub media_type: String,
    /// Base64-encoded image data.
    pub data: String,
    /// `(compressed_bytes, original_bytes)`.
    pub size: (usize, usize),
}

/// A text file attachment loaded from disk.
#[derive(Debug, Clone)]
pub struct TextAttachment {
    /// Path to the attached file.
    pub path: String,
    /// File contents.
    pub content: String,
}

/// A pending attachment waiting to be included in the next message.
#[derive(Debug, Clone)]
pub enum Attachment {
    /// An image pasted from the clipboard.
    Image(ImageAttachment),
    /// A text file read from disk.
    Text(TextAttachment),
}

/// An action that requires an additional input step before executing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingAction {
    /// User is entering a file path to attach.
    AttachFile,
}

/// Fuzzy-filter a list of history strings against a query.
/// Returns `(text, score)` pairs sorted by score descending (best first).
fn fuzzy_filter_history(query: &str, history: &[String]) -> Vec<(String, i64)> {
    if query.is_empty() {
        return history.iter().map(|s| (s.clone(), 0)).collect();
    }
    let matcher = SkimMatcherV2::default();
    let mut results: Vec<(String, i64)> = history
        .iter()
        .filter_map(|item| {
            matcher.fuzzy_match(item, query).map(|score| (item.clone(), score))
        })
        .collect();
    results.sort_by(|a, b| b.1.cmp(&a.1));
    results
}

/// Main TUI application state.
pub struct App {
    /// Current application mode.
    pub mode: AppMode,
    /// Theme color palette.
    pub colors: ThemeColors,
    /// Input widget state.
    pub input: InputState,
    /// Output / chat widget state.
    pub output: OutputState,
    /// Status bar state.
    pub status: StatusState,
    /// Active permission prompt, if any.
    pub permission: Option<PermissionState>,
    /// Settings panel state.
    pub settings: SettingsState,
    /// Model picker state, if active.
    pub model_picker: Option<ModelPickerState>,
    /// Theme picker state, if active.
    pub theme_picker: Option<ThemePickerState>,
    /// History search state, if active.
    pub history_search: Option<HistorySearchState>,
    /// Todo panel state (persists across open/close).
    pub todo_panel: TodoPanelState,
    /// Diff dialog state, if active.
    pub diff_dialog: Option<DiffDialogState>,
    /// Transcript overlay state, if active.
    pub transcript: Option<crate::transcript::TranscriptState>,
    /// Autocomplete popup state, if active.
    pub autocomplete: Option<crate::autocomplete::AutocompleteState>,
    /// The current theme (for saving on theme picker confirm).
    pub current_theme: Theme,
    /// Whether brief mode is enabled (affects output rendering).
    pub brief_mode: bool,
    /// Whether system notifications are enabled (terminal bell + OS notification).
    pub notifications_enabled: bool,
    /// Attachments waiting to be sent with the next user message.
    pub pending_attachments: Vec<Attachment>,
    /// An action that requires a follow-up text input from the user.
    pub pending_action: Option<PendingAction>,
    /// Buffer used when collecting file paths for attachment.
    pub file_path_buffer: String,
    /// Status message to flash in the status bar (used for attachment feedback).
    pub status_message: Option<String>,
    /// Cached tool inputs keyed by tool_id (used for diff rendering on results).
    tool_inputs: HashMap<String, Option<String>>,
    /// Channel to send user messages to the agent.
    user_tx: UserInputTx,
    /// Channel to send permission responses.
    permission_tx: PermissionTx,
    /// Keybinding manager for resolving key events to actions.
    keybindings: KeybindingManager,
    /// Whether the application should quit.
    should_quit: bool,
    /// Session identifier for header display.
    session_info: String,
    /// Timestamp of last Ctrl+C press (for double-tap quit).
    last_ctrl_c: Option<Instant>,
    /// Extra slash-command items sourced from the skill registry.
    /// Each entry is `(command, description)`, e.g. `("/commit", "stage and commit")`.
    /// Populated by `set_skill_items()` after construction.
    skill_items: Vec<(String, String)>,
    /// User question prompt state: (question_text, user_input_buffer).
    pub user_question: Option<(String, String)>,
    /// Whether mouse capture is temporarily disabled for text selection.
    copy_mode: bool,
    /// Abort flag shared with the agent task; set to `true` to interrupt streaming.
    abort_flag: Arc<AtomicBool>,
    /// Timestamp of last received agent event (for streaming watchdog).
    last_agent_event: Option<Instant>,
    /// Whether we already showed the streaming-stall hint.
    stall_hint_shown: bool,
    /// Read-only mode: input is suppressed (used for remote viewer and replay).
    pub readonly: bool,
    /// Centralized animation state (shimmer, cursor blink, transitions).
    pub animation: AnimationState,
    /// Dirty flag: when false, skip redraw on tick to save CPU.
    dirty: bool,
    /// User intent queue (pending requests).
    pub user_intent_queue: Vec<String>,
    /// Fast/YOLO mode flag.
    pub fast_mode: bool,
}

impl App {
    /// Create a new application instance.
    ///
    /// - `theme` — visual theme to use.
    /// - `vim_mode` — enable vim keybindings for the input area.
    /// - `user_tx` — channel for sending submitted user text to the agent.
    /// - `permission_tx` — channel for sending permission decisions.
    /// - `notifications_enabled` — emit terminal bell (and OS notification on macOS) on turn completion.
    pub fn new(
        theme: Theme,
        vim_mode: bool,
        user_tx: UserInputTx,
        permission_tx: PermissionTx,
        notifications_enabled: bool,
    ) -> Self {
        Self::new_with_abort(theme, vim_mode, user_tx, permission_tx, notifications_enabled, Arc::new(AtomicBool::new(false)))
    }

    /// Create a new application instance with an explicit abort flag.
    pub fn new_with_abort(
        theme: Theme,
        vim_mode: bool,
        user_tx: UserInputTx,
        permission_tx: PermissionTx,
        notifications_enabled: bool,
        abort_flag: Arc<AtomicBool>,
    ) -> Self {
        let colors = theme.colors();
        let mut input = InputState::new();
        input.set_vim_mode(vim_mode);

        let mut keybindings = KeybindingManager::with_defaults();
        keybindings.load_custom_bindings();

        Self {
            mode: AppMode::Input,
            colors,
            input,
            output: OutputState::new(),
            status: StatusState::default(),
            permission: None,
            settings: SettingsState::default(),
            model_picker: None,
            theme_picker: None,
            history_search: None,
            todo_panel: TodoPanelState::default(),
            diff_dialog: None,
            transcript: None,
            autocomplete: None,
            current_theme: theme,
            brief_mode: false,
            notifications_enabled,
            pending_attachments: Vec::new(),
            pending_action: None,
            file_path_buffer: String::new(),
            status_message: None,
            tool_inputs: HashMap::new(),
            user_tx,
            permission_tx,
            keybindings,
            should_quit: false,
            session_info: String::new(),
            last_ctrl_c: None,
            skill_items: Vec::new(),
            user_question: None,
            copy_mode: true,
            abort_flag,
            last_agent_event: None,
            stall_hint_shown: false,
            readonly: false,
            animation: AnimationState::default(),
            dirty: true,
            user_intent_queue: Vec::new(),
            fast_mode: false,
        }
    }

    /// Set read-only mode (disables input; used for remote viewer and replay).
    pub fn set_readonly(&mut self, readonly: bool) {
        self.readonly = readonly;
    }

    /// Register additional slash-command completions sourced from a skill registry.
    ///
    /// Each `(command, description)` pair (e.g. `("/commit".to_string(), "…")`) will
    /// be merged into the autocomplete popup when the user types `/`.  Call this
    /// once after construction, before entering the event loop.
    pub fn set_skill_items(&mut self, items: Vec<(String, String)>) {
        self.skill_items = items;
    }

    // ── Centralised slash command dispatch ─────────────────────────────

    /// Try to handle a slash command locally.
    ///
    /// Returns `true` if the command was handled (caller should NOT send to agent).
    /// Returns `false` if the text is not a recognised local command and should
    /// be forwarded to the agent task as a regular prompt.
    fn dispatch_slash(&mut self, text: &str) -> bool {
        let cmd = match SlashCommand::parse(text) {
            Some(cmd) => cmd,
            None => return false,
        };

        match cmd {
            // ── Core REPL ─────────────────────────────────────────
            SlashCommand::Exit => {
                self.should_quit = true;
            }
            SlashCommand::Help => {
                self.output.push(Message::System(HELP_TEXT.to_string()));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Compact(focus) => {
                let _ = self.user_tx.send(UserMessage::Control(
                    ControlCommand::CompactConversation(focus),
                ));
                self.output.push(Message::System("Compacting conversation...".to_string()));
                // Compact is a control command that completes immediately - stay in Input mode
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Clear => {
                self.output.clear();
                self.status.input_tokens = 0;
                self.status.output_tokens = 0;
                self.status.last_input_tokens = 0;
                self.status.last_output_tokens = 0;
                self.status.cost_usd = 0.0;
                self.status.total_cost_usd = 0.0;
                self.status.ttft_ms = None;
                let _ = self.user_tx.send(UserMessage::Control(ControlCommand::ClearConversation));
                self.output.push(Message::System("Conversation cleared.".to_string()));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Cost => {
                let msg = format!(
                    "Token Usage:\n  Input:  {} tokens\n  Output: {} tokens\n  Cost:   ${:.4}\n\n\
                     Last turn:\n  Input:  {} tokens\n  Output: {} tokens",
                    self.status.input_tokens,
                    self.status.output_tokens,
                    if self.status.total_cost_usd > 0.0 {
                        self.status.total_cost_usd
                    } else {
                        self.status.cost_usd
                    },
                    self.status.last_input_tokens,
                    self.status.last_output_tokens,
                );
                self.output.push(Message::System(msg));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Status => {
                let version = env!("CARGO_PKG_VERSION");
                let session = if self.status.session_id.is_empty() {
                    "none".to_string()
                } else {
                    self.status.session_id.clone()
                };
                let msg = format!(
                    "Status:\n  Version:  clauderust v{}\n  Model:    {}\n  Session:  {}\n  Mode:     {:?}",
                    version,
                    self.status.model,
                    session,
                    self.current_theme,
                );
                self.output.push(Message::System(msg));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Version => {
                let version = env!("CARGO_PKG_VERSION");
                let msg = format!("clauderust v{}", version);
                self.output.push(Message::System(msg));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Model(None) => {
                self.model_picker = Some(ModelPickerState::new(self.status.model.clone()));
                self.mode = AppMode::ModelPicker;
                self.status.mode = AppMode::ModelPicker;
            }
            SlashCommand::Model(Some(m)) => {
                self.status.model = m.clone();
                let _ = self.user_tx.send(UserMessage::Control(ControlCommand::ChangeModel(m.clone())));
                let _ = claude_config::Settings::save_model_preference(&m);
                self.status.set_flash(format!("Model changed to {m}"));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Theme => {
                self.theme_picker = Some(ThemePickerState::new(self.colors.clone()));
                self.mode = AppMode::ThemePicker;
                self.status.mode = AppMode::ThemePicker;
            }
            SlashCommand::Config => {
                self.settings = SettingsState::default();
                self.mode = AppMode::Settings;
                self.status.mode = AppMode::Settings;
            }
            SlashCommand::Diff => {
                match std::process::Command::new("git")
                    .args(["diff", "--stat", "--no-color"])
                    .output()
                {
                    Ok(output) => {
                        let stdout = String::from_utf8_lossy(&output.stdout);
                        let stderr = String::from_utf8_lossy(&output.stderr);
                        if stdout.is_empty() && stderr.is_empty() {
                            self.output.push(Message::System(
                                "No uncommitted changes.".to_string(),
                            ));
                        } else {
                            let mut msg = String::from("Uncommitted changes:\n\n");
                            if !stdout.is_empty() {
                                msg.push_str(&stdout);
                            }
                            if !stderr.is_empty() {
                                msg.push_str(&stderr);
                            }
                            self.output.push(Message::System(msg));
                        }
                    }
                    Err(e) => {
                        self.output.push(Message::System(
                            format!("Failed to run git diff: {e}"),
                        ));
                    }
                }
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Copy(n) => {
                let n = n.unwrap_or(1);
                let mut copied = Vec::new();
                for msg in self.output.messages.iter().rev() {
                    if let Message::Assistant(text) = msg {
                        copied.push(text.clone());
                        if copied.len() >= n {
                            break;
                        }
                    }
                }
                if copied.is_empty() {
                    self.output.push(Message::System(
                        "No assistant messages to copy.".to_string(),
                    ));
                } else {
                    copied.reverse();
                    let text = copied.join("\n\n---\n\n");
                    match crate::clipboard::copy_to_clipboard(&text) {
                        Ok(()) => {
                            self.status.set_flash("Copied to clipboard");
                        }
                        Err(e) => {
                            self.output.push(Message::System(
                                format!("Failed to copy: {e}"),
                            ));
                        }
                    }
                }
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Export(filename) => {
                let filename = filename.unwrap_or_else(|| "conversation.txt".to_string());
                let mut content = String::new();
                for msg in &self.output.messages {
                    match msg {
                        Message::User(t) => {
                            content.push_str("## User\n\n");
                            content.push_str(t);
                            content.push_str("\n\n");
                        }
                        Message::Assistant(t) => {
                            content.push_str("## Assistant\n\n");
                            content.push_str(t);
                            content.push_str("\n\n");
                        }
                        Message::System(t) => {
                            content.push_str("## System\n\n");
                            content.push_str(t);
                            content.push_str("\n\n");
                        }
                        _ => {}
                    }
                }
                match std::fs::write(&filename, &content) {
                    Ok(()) => {
                        self.output.push(Message::System(
                            format!("Conversation exported to {filename}"),
                        ));
                    }
                    Err(e) => {
                        self.output.push(Message::System(
                            format!("Failed to export: {e}"),
                        ));
                    }
                }
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Rename(name) => {
                if let Some(name) = name {
                    let _ = self.user_tx.send(UserMessage::Control(
                        ControlCommand::RenameSession(name.clone()),
                    ));
                    self.session_info = name.clone();
                    self.status.set_flash(format!("Session renamed to \"{name}\""));
                } else {
                    self.output.push(Message::System(
                        "Usage: /rename <name>".to_string(),
                    ));
                }
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Resume(session) => {
                if let Some(session) = session {
                    let _ = self.user_tx.send(UserMessage::Control(
                        ControlCommand::ResumeSession(session),
                    ));
                    self.output.clear();
                    self.output.push(Message::System("Resuming session...".to_string()));
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                } else {
                    // List available sessions.
                    let cwd = std::env::current_dir().unwrap_or_default();
                    let proj_dir = claude_config::dirs::project_dir(&cwd);
                    let sessions_dir = proj_dir.join("sessions");
                    let mut entries = Vec::new();
                    if let Ok(rd) = std::fs::read_dir(&sessions_dir) {
                        for entry in rd.flatten() {
                            let path = entry.path();
                            // Sessions are stored as .jsonl files, not directories.
                            if path.extension().map_or(false, |ext| ext == "jsonl") {
                                if let Some(name) = path.file_stem() {
                                    entries.push(name.to_string_lossy().to_string());
                                }
                            }
                        }
                    }
                    entries.sort();
                    entries.reverse();
                    if entries.is_empty() {
                        self.output.push(Message::System(
                            "No previous sessions found.".to_string(),
                        ));
                    } else {
                        let list: String = entries.iter().take(20)
                            .map(|e| format!("  {e}"))
                            .collect::<Vec<_>>()
                            .join("\n");
                        self.output.push(Message::System(
                            format!("Available sessions (use /resume <id>):\n{list}"),
                        ));
                    }
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                }
            }

            // ── Configuration ─────────────────────────────────────
            SlashCommand::Permissions => {
                self.output.push(Message::System(
                    "Permission mode: use --allowedTools or settings to configure.\n\
                     Run `clauderust config show` to see current permissions.".to_string(),
                ));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Fast(toggle) => {
                let new_val = match toggle {
                    Some(v) => v,
                    None => {
                        // Toggle current state (check settings entry).
                        let current = self.settings.entries.iter()
                            .find(|e| e.label == "Fast Mode")
                            .map(|e| e.value == "On")
                            .unwrap_or(false);
                        !current
                    }
                };
                if let Some(entry) = self.settings.entries.iter_mut().find(|e| e.label == "Fast Mode") {
                    entry.value = if new_val { "On".to_string() } else { "Off".to_string() };
                }
                self.status.set_flash(format!("Fast mode {}", if new_val { "ON" } else { "OFF" }));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Effort(level) => {
                let level = level.unwrap_or_else(|| "auto".to_string());
                self.status.set_flash(format!("Effort: {level}"));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Vim => {
                let new_vim = !self.input.vim_mode();
                self.input.set_vim_mode(new_vim);
                if let Some(entry) = self.settings.entries.iter_mut().find(|e| e.label == "Vim Mode") {
                    entry.value = if new_vim { "On".to_string() } else { "Off".to_string() };
                }
                self.status.set_flash(format!("Vim mode {}", if new_vim { "ON" } else { "OFF" }));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Color(_color) => {
                self.output.push(Message::System(
                    "Use /theme to change colours, or /config for full settings.".to_string(),
                ));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }

            // ── Project & Memory ──────────────────────────────────
            SlashCommand::Init => {
                let cwd = std::env::current_dir().unwrap_or_default();
                let claude_md = cwd.join("CLAUDE.md");
                if claude_md.exists() {
                    self.output.push(Message::System(
                        format!("CLAUDE.md already exists at {}", claude_md.display()),
                    ));
                } else {
                    let template = "# Project Instructions\n\n\
                        ## Overview\n\n\
                        Describe your project here.\n\n\
                        ## Guidelines\n\n\
                        Add project-specific instructions for Claude.\n";
                    match std::fs::write(&claude_md, template) {
                        Ok(()) => {
                            self.output.push(Message::System(
                                format!("Created {}", claude_md.display()),
                            ));
                        }
                        Err(e) => {
                            self.output.push(Message::System(
                                format!("Failed to create CLAUDE.md: {e}"),
                            ));
                        }
                    }
                }
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Memory => {
                self.output.push(Message::System(
                    "Memory files are in ~/.claude/projects/<project>/memory/\n\
                     Edit MEMORY.md to manage your auto-memory index.".to_string(),
                ));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Skills => {
                if self.skill_items.is_empty() {
                    self.output.push(Message::System("No skills loaded.".to_string()));
                } else {
                    let list: String = self.skill_items.iter()
                        .map(|(cmd, desc)| format!("  {cmd:<24} {desc}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    self.output.push(Message::System(
                        format!("Available skills:\n{list}"),
                    ));
                }
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Hooks => {
                self.output.push(Message::System(
                    "Hook configurations are in .claude/settings.json under the \"hooks\" key.\n\
                     Hooks run shell commands in response to tool events.".to_string(),
                ));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Mcp => {
                self.output.push(Message::System(
                    "Use `clauderust mcp list` to see configured MCP servers.\n\
                     Use `clauderust mcp add` to add a new server.\n\
                     Use `clauderust mcp remove` to remove a server.".to_string(),
                ));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::AddDir(_path) => {
                self.output.push(Message::System(
                    "Adding directories is not yet supported in the TUI.".to_string(),
                ));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }

            // ── Advanced ──────────────────────────────────────────
            SlashCommand::Context => {
                let total_tokens = self.status.input_tokens + self.status.output_tokens;
                let max_context = 200_000u64; // typical context window
                let usage_pct = if max_context > 0 {
                    (total_tokens as f64 / max_context as f64 * 100.0).min(100.0)
                } else {
                    0.0
                };
                let bar_width = 40;
                let filled = (usage_pct / 100.0 * bar_width as f64) as usize;
                let bar: String = "█".repeat(filled) + &"░".repeat(bar_width - filled);
                let msg = format!(
                    "Context Usage: {total_tokens}/{max_context} tokens ({usage_pct:.1}%)\n[{bar}]",
                );
                self.output.push(Message::System(msg));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Doctor => {
                let mut report = String::from("Doctor — Installation Check\n\n");
                // Version
                report.push_str(&format!("  Version:     clauderust v{}\n", env!("CARGO_PKG_VERSION")));
                // Model
                report.push_str(&format!("  Model:       {}\n", self.status.model));
                // Config dir
                let config_dir = claude_config::dirs::claude_dir();
                report.push_str(&format!("  Config dir:  {}\n", config_dir.display()));
                report.push_str(&format!("  Config OK:   {}\n", config_dir.exists()));
                // Git
                let git_ok = std::process::Command::new("git")
                    .arg("--version")
                    .output()
                    .map(|o| o.status.success())
                    .unwrap_or(false);
                report.push_str(&format!("  Git:         {}\n", if git_ok { "OK" } else { "NOT FOUND" }));
                self.output.push(Message::System(report));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Feedback(report) => {
                let msg = if let Some(report) = report {
                    format!(
                        "Thank you for your feedback: \"{report}\"\n\
                         Please also file issues at: https://github.com/anthropics/claude-code/issues"
                    )
                } else {
                    "Submit feedback at: https://github.com/anthropics/claude-code/issues".to_string()
                };
                self.output.push(Message::System(msg));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Plan => {
                // Forward as prompt to agent — it's a skill-like command.
                return false;
            }
            SlashCommand::Tasks => {
                // Toggle task panel.
                if self.mode == AppMode::TodoPanel {
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                } else {
                    self.mode = AppMode::TodoPanel;
                    self.status.mode = AppMode::TodoPanel;
                }
            }
            SlashCommand::Branch(name) => {
                let _ = self.user_tx.send(UserMessage::Prompt(
                    format!("/branch {}", name.unwrap_or_default()),
                ));
                self.output.push(Message::System("Branching conversation...".to_string()));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Rewind => {
                self.output.push(Message::System(
                    "Rewind is not yet implemented. Use /clear to start fresh.".to_string(),
                ));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Btw(question) => {
                if let Some(q) = question {
                    // Send as a regular prompt (side question).
                    self.output.push(Message::User(format!("[btw] {q}")));
                    self.mode = AppMode::Streaming;
                    self.status.mode = AppMode::Streaming;
                    let _ = self.user_tx.send(UserMessage::Prompt(
                        format!("Quick side question (don't add to main context): {q}"),
                    ));
                } else {
                    self.output.push(Message::System(
                        "Usage: /btw <question>".to_string(),
                    ));
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                }
                return true;
            }
            SlashCommand::ReleaseNotes => {
                let cwd = std::env::current_dir().unwrap_or_default();
                let changelog = cwd.join("CHANGELOG.md");
                if changelog.exists() {
                    match std::fs::read_to_string(&changelog) {
                        Ok(content) => {
                            // Show first ~100 lines.
                            let preview: String = content.lines().take(100)
                                .collect::<Vec<_>>()
                                .join("\n");
                            self.output.push(Message::System(preview));
                        }
                        Err(e) => {
                            self.output.push(Message::System(
                                format!("Failed to read CHANGELOG.md: {e}"),
                            ));
                        }
                    }
                } else {
                    self.output.push(Message::System(
                        "No CHANGELOG.md found in the current directory.".to_string(),
                    ));
                }
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::SecurityReview | SlashCommand::PrComments(_) => {
                // These are skill-based — forward to agent.
                return false;
            }
            SlashCommand::Ide => {
                // /ide - IDE integration protocol handler
                // Supports VS Code and JetBrains socket-based communication
                let ide_info = r#"IDE Integration Protocol

Claude Code supports IDE integrations via socket-based communication:

VS Code:
  - Extension: Install "Claude Code" from VS Code marketplace
  - Socket: Connects to localhost:8080 (configurable)
  - Protocol: JSON-RPC over WebSocket
  - Commands: /open, /edit, /select, /run

JetBrains (IntelliJ, WebStorm, etc.):
  - Plugin: Install "Claude Code" from JetBrains marketplace  
  - Socket: Connects to localhost:8081 (configurable)
  - Protocol: JSON-RPC over HTTP
  - Commands: /navigate, /refactor, /debug

Manual Socket Connection:
  To connect your IDE manually:
  
  1. Start socket server:
     clauderust relay --port 8080
  
  2. Connect from IDE:
     ws://localhost:8080 (VS Code)
     http://localhost:8081 (JetBrains)
  
  3. Send JSON-RPC commands:
     {"method": "ide:connect", "params": {"editor": "vscode"}}

Current Status: Socket server available via `clauderust relay` command.
See docs/IDE_INTEGRATION.md for full protocol specification."#;
                self.output.push(Message::System(ide_info.to_string()));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::TerminalSetup => {
                self.output.push(Message::System(
                    "Terminal Setup:\n\
                     • Shift+Enter for newlines: works in most terminals\n\
                     • Configure keybindings in ~/.claude/keybindings.json\n\
                     • Use /vim to toggle vim mode".to_string(),
                ));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::StatusLine => {
                self.output.push(Message::System(
                    "Status line shows: model | tokens | cost | session | mode\n\
                     Configure in settings.".to_string(),
                ));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Upgrade => {
                self.output.push(Message::System(
                    "Visit https://console.anthropic.com to manage your plan.".to_string(),
                ));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::PrivacySettings => {
                self.output.push(Message::System(
                    "Privacy settings can be configured at https://console.anthropic.com/settings".to_string(),
                ));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Desktop => {
                self.output.push(Message::System(
                    "Desktop app integration is not yet available for clauderust.".to_string(),
                ));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::RemoteControl => {
                self.output.push(Message::System(
                    "Use --remote flag when starting clauderust to enable remote control.".to_string(),
                ));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            SlashCommand::Voice => {
                self.output.push(Message::System(
                    "Voice input is not yet supported in clauderust.".to_string(),
                ));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }

            // ── Unknown → pass through to agent ───────────────────
            SlashCommand::Unknown(_) => {
                return false;
            }
        }

        true
    }

    /// Install a panic hook that restores the terminal before printing the panic.
    pub fn install_panic_hook() {
        let original_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            // Best-effort terminal restore.
            let _ = disable_raw_mode();
            let _ = execute!(
                io::stdout(),
                LeaveAlternateScreen,
                DisableMouseCapture,
                cursor::Show
            );
            original_hook(info);
        }));
    }

    /// Set up the terminal for TUI rendering.
    pub fn setup_terminal() -> Result<Terminal<CrosstermBackend<io::Stdout>>> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        // Start with mouse capture OFF so native text selection works by default.
        // Users can press Ctrl+Alt+C to enable mouse capture for scroll support.
        execute!(stdout, EnterAlternateScreen)?;
        let backend = CrosstermBackend::new(stdout);
        let terminal = Terminal::new(backend)?;
        Ok(terminal)
    }

    /// Restore the terminal to its original state.
    pub fn teardown_terminal(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> Result<()> {
        disable_raw_mode()?;
        execute!(
            terminal.backend_mut(),
            LeaveAlternateScreen,
            DisableMouseCapture
        )?;
        terminal.show_cursor()?;
        Ok(())
    }

    /// Toggle copy mode — temporarily disables mouse capture so the user can
    /// select text with the terminal emulator's native selection mechanism.
    fn toggle_copy_mode(&mut self, _terminal: &mut Terminal<CrosstermBackend<Stdout>>) {
        self.copy_mode = !self.copy_mode;
        if self.copy_mode {
            let _ = execute!(std::io::stdout(), DisableMouseCapture);
            self.status.set_flash("mouse select ON — select & copy text with mouse (Ctrl+Alt+C to toggle)");
        } else {
            let _ = execute!(std::io::stdout(), EnableMouseCapture);
            self.status.set_flash("mouse scroll ON — scroll with mouse wheel (Ctrl+Alt+C to toggle)");
        }
    }

    /// Open an external editor with the current input text.
    ///
    /// Tears down the terminal, spawns `$VISUAL` / `$EDITOR` / `vi`, then
    /// re-sets up the terminal and returns the edited text.
    fn open_external_editor(
        terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
        current_text: &str,
    ) -> Result<String> {
        let editor = std::env::var("VISUAL")
            .or_else(|_| std::env::var("EDITOR"))
            .unwrap_or_else(|_| "vi".to_string());

        let tmp = tempfile::NamedTempFile::new()?;
        std::fs::write(tmp.path(), current_text)?;

        // Teardown terminal so the editor can use the real terminal.
        Self::teardown_terminal(terminal)?;

        let status = std::process::Command::new(&editor)
            .arg(tmp.path())
            .status()?;

        // Re-setup terminal (no mouse capture by default).
        enable_raw_mode()?;
        execute!(
            terminal.backend_mut(),
            EnterAlternateScreen
        )?;
        terminal.clear()?;

        if status.success() {
            Ok(std::fs::read_to_string(tmp.path())?)
        } else {
            // Editor exited with non-zero; keep original text.
            Ok(current_text.to_string())
        }
    }

    /// Run the main event loop. This blocks until the user quits.
    pub async fn run(
        mut self,
        mut terminal: Terminal<CrosstermBackend<io::Stdout>>,
        agent_rx: mpsc::UnboundedReceiver<AgentEvent>,
    ) -> Result<()> {
        // Install panic hook for terminal restoration.
        Self::install_panic_hook();

        let mut events = spawn_event_reader(agent_rx);

        // Initial draw.
        self.prepare_output(&terminal);
        terminal.draw(|f| self.draw(f))?;

        while !self.should_quit {
            if let Some(event) = events.recv().await {
                self.handle_event(event, &mut terminal);

                // Drain any additional queued events before drawing to batch
                // rapid streaming chunks and avoid per-event redraws.
                let mut extra = 0;
                while extra < 64 {
                    match events.try_recv() {
                        Ok(evt) => {
                            self.handle_event(evt, &mut terminal);
                            extra += 1;
                        }
                        Err(_) => break,
                    }
                }

                if self.dirty {
                    self.prepare_output(&terminal);
                    terminal.draw(|f| self.draw(f))?;
                    self.dirty = false;
                }
            } else {
                // All senders dropped — exit.
                break;
            }
        }

        Self::teardown_terminal(&mut terminal)?;
        Ok(())
    }

    /// Pre-compute the output line cache before drawing (needs &mut self).
    fn prepare_output(&mut self, terminal: &Terminal<CrosstermBackend<io::Stdout>>) {
        if let Ok(size) = terminal.size() {
            let width = size.width;
            // Skip if cache is clean and terminal width hasn't changed.
            if !self.output.is_dirty() && self.output.cached_width == width {
                return;
            }
            let area = Rect::new(0, 0, width, size.height);
            let has_queue = !self.user_intent_queue.is_empty();
            let has_bg_tasks = false; // Placeholder for now
            let layout = compute_layout(area, self.input.line_count() + 2, has_queue, has_bg_tasks);
            self.output.prepare_and_widget(&self.colors, layout.output.width);
        }
    }

    /// Dispatch a single event.
    fn handle_event(
        &mut self,
        event: UiEvent,
        terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    ) {
        match event {
            UiEvent::Key(key) => {
                self.dirty = true;
                self.animation.reset_cursor_blink();
                self.handle_key(key, terminal);
            }
            UiEvent::Mouse(mouse) => {
                use crossterm::event::MouseEventKind;
                match mouse.kind {
                    MouseEventKind::ScrollUp => {
                        self.output.scroll_up(3);
                        self.dirty = true;
                    }
                    MouseEventKind::ScrollDown => {
                        self.output.scroll_down(3);
                        self.dirty = true;
                    }
                    _ => {}
                }
            }
            UiEvent::Resize(_w, _h) => {
                self.dirty = true;
                // Terminal will re-layout on next draw.
            }
            UiEvent::Tick => {
                // Tick status (flash expiry) and animation; mark dirty if visual state changed.
                if self.status.tick() {
                    self.dirty = true;
                }
                if self.animation.tick() {
                    self.dirty = true;
                }
                if self.mode == AppMode::Streaming || self.mode == AppMode::ToolExecution {
                    self.dirty = true; // Always redraw during streaming/tool execution
                    self.output.tick_spinner();
                    self.output.tick_thinking();
                    // Update terminal title with spinner.
                    let spinner_char = crate::output::SPINNER_FRAMES
                        .get(self.status.spinner_frame)
                        .copied()
                        .unwrap_or('\u{280B}');
                    let _ = write!(io::stdout(), "\x1b]0;{} Claude Code\x07", spinner_char);
                    let _ = io::stdout().flush();
                    // Streaming watchdog: if no agent events for 30s, show hint.
                    if !self.stall_hint_shown {
                        if let Some(last) = self.last_agent_event {
                            if last.elapsed() > Duration::from_secs(30) {
                                self.stall_hint_shown = true;
                                self.status.set_flash("Response stalled — press Ctrl+C to interrupt");
                            }
                        }
                    }
                } else {
                    // Reset terminal title when not streaming.
                    let _ = write!(io::stdout(), "\x1b]0;Claude Code\x07");
                    let _ = io::stdout().flush();
                }
            }
            UiEvent::Agent(agent_event) => {
                self.dirty = true;
                self.handle_agent_event(agent_event);
            }
        }
    }

    /// Map the current [`AppMode`] to a [`KeybindingContext`].
    fn keybinding_context(&self) -> KeybindingContext {
        match self.mode {
            AppMode::Input => KeybindingContext::Input,
            AppMode::Streaming => KeybindingContext::Streaming,
            AppMode::PermissionPrompt => KeybindingContext::PermissionPrompt,
            AppMode::ToolExecution => KeybindingContext::Streaming, // reuse streaming scrolling
            AppMode::Settings => KeybindingContext::Settings,
            AppMode::ModelPicker => KeybindingContext::ModelPickerCtx,
            AppMode::ThemePicker => KeybindingContext::ThemePicker,
            AppMode::HistorySearch => KeybindingContext::HistorySearch,
            AppMode::TodoPanel => KeybindingContext::TodoPanel,
            AppMode::DiffDialog => KeybindingContext::DiffDialog,
            AppMode::Transcript => KeybindingContext::Transcript,
            AppMode::Autocomplete => KeybindingContext::Autocomplete,
            AppMode::UserQuestionPrompt => KeybindingContext::Input, // reuse input keybindings
        }
    }

    /// Handle a key press by resolving it through the keybinding manager.
    fn handle_key(
        &mut self,
        key: crossterm::event::KeyEvent,
        terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    ) {
        let ctx = self.keybinding_context();

        // Try to resolve via the keybinding manager first.
        if let Some(action) = self.keybindings.resolve(ctx, &key) {
            match action {
                // ── Global actions ──────────────────────────────────
                Action::Quit => {
                    // Ctrl+C: interrupt streaming first, double-tap to quit.
                    if self.mode == AppMode::Streaming || self.mode == AppMode::ToolExecution {
                        // First Ctrl+C during streaming -> abort, return to input.
                        self.output.finish_streaming();
                        self.mode = AppMode::Input;
                        self.status.mode = AppMode::Input;
                        self.last_ctrl_c = None;
                        self.status.set_flash("Streaming interrupted");
                    } else if let Some(last) = self.last_ctrl_c {
                        if last.elapsed() < Duration::from_secs(2) {
                            // Second Ctrl+C within 2 seconds -> actually quit.
                            self.should_quit = true;
                        } else {
                            // Expired, treat as first press.
                            self.last_ctrl_c = Some(Instant::now());
                            self.status.set_flash("Press Ctrl+C again to quit");
                        }
                    } else {
                        self.last_ctrl_c = Some(Instant::now());
                        self.status.set_flash("Press Ctrl+C again to quit");
                    }
                    return;
                }
                Action::Exit => {
                    // Ctrl+D always quits immediately.
                    self.should_quit = true;
                    return;
                }
                Action::ScrollUp => {
                    if self.mode == AppMode::DiffDialog {
                        if let Some(ref mut diff) = self.diff_dialog {
                            diff.scroll_up(3);
                        }
                    } else {
                        self.output.scroll_up(10);
                    }
                    return;
                }
                Action::ScrollDown => {
                    if self.mode == AppMode::DiffDialog {
                        if let Some(ref mut diff) = self.diff_dialog {
                            diff.scroll_down(3);
                        }
                    } else {
                        self.output.scroll_down(10);
                    }
                    return;
                }
                Action::ScrollToTop => {
                    self.output.scroll_offset = 0;
                    self.output.auto_scroll = false;
                    return;
                }
                Action::ScrollToBottom => {
                    self.output.scroll_to_bottom();
                    return;
                }

                // ── Input-mode actions ─────────────────────────────
                Action::Submit if self.mode == AppMode::Input => {
                    // Check if we are waiting for a follow-up input.
                    if let Some(pending) = self.pending_action.take() {
                        match pending {
                            PendingAction::AttachFile => {
                                let path = self.input.text();
                                let path = path.trim().to_string();
                                if !path.is_empty() {
                                    match std::fs::read_to_string(&path) {
                                        Ok(content) => {
                                            let attachment = TextAttachment {
                                                path: path.clone(),
                                                content,
                                            };
                                            self.pending_attachments.push(Attachment::Text(attachment));
                                            self.status_message = Some(format!("File attached: {}", path));
                                            self.output.push(Message::System(
                                                format!("File attached: {path}. It will be included with your next message."),
                                            ));
                                        }
                                        Err(e) => {
                                            self.output.push(Message::System(
                                                format!("Failed to attach {path}: {e}"),
                                            ));
                                        }
                                    }
                                }
                                self.input.clear();
                                return;
                            }
                        }
                    }
                    let text = self.input.text();
                    if !text.trim().is_empty() {
                        let text = self.input.submit();
                        if !self.dispatch_slash(&text) {
                            self.output.push(Message::User(text.clone()));
                            self.mode = AppMode::Streaming;
                            self.status.mode = AppMode::Streaming;
                            // Don't show waiting in output - it's shown in thinking_status line
                            let _ = self.user_tx.send(UserMessage::Prompt(text));
                        }
                    }
                    return;
                }
                Action::NewLine if self.mode == AppMode::Input => {
                    // Delegate shift+enter to input for newline insertion.
                    self.input.handle_key(key);
                    return;
                }
                Action::Cancel if self.mode == AppMode::Input => {
                    // Delegate Esc to input (vim mode toggle).
                    self.input.handle_key(key);
                    return;
                }
                Action::ModelPicker if self.mode == AppMode::Input => {
                    self.model_picker = Some(ModelPickerState::new(self.status.model.clone()));
                    self.mode = AppMode::ModelPicker;
                    self.status.mode = AppMode::ModelPicker;
                    return;
                }
                Action::ExternalEditor if self.mode == AppMode::Input => {
                    let current_text = self.input.text();
                    match Self::open_external_editor(terminal, &current_text) {
                        Ok(new_text) => {
                            self.input.set_text_external(&new_text);
                        }
                        Err(e) => {
                            self.output.push(Message::System(
                                format!("External editor error: {e}"),
                            ));
                        }
                    }
                    return;
                }

                // ── Streaming actions ──────────────────────────────
                Action::AbortStreaming if self.mode == AppMode::Streaming => {
                    // Signal the agent loop to stop streaming.
                    self.abort_flag.store(true, Ordering::Relaxed);
                    self.output.finish_streaming();
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                    self.status.set_flash("Streaming aborted");
                    return;
                }
                // Allow switching back to input mode during tool execution (long-running tools).
                Action::Cancel if self.mode == AppMode::ToolExecution => {
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                    self.status.set_flash("Switched to input mode");
                    return;
                }

                // ── Permission actions ─────────────────────────────
                Action::AllowPermission if self.mode == AppMode::PermissionPrompt => {
                    self.resolve_permission(PermissionResponse::AllowOnce);
                    return;
                }
                Action::DenyPermission if self.mode == AppMode::PermissionPrompt => {
                    self.resolve_permission(PermissionResponse::Deny);
                    return;
                }
                Action::AllowAlways if self.mode == AppMode::PermissionPrompt => {
                    self.resolve_permission(PermissionResponse::AllowAlways);
                    return;
                }
                Action::DenyAlways if self.mode == AppMode::PermissionPrompt => {
                    self.resolve_permission(PermissionResponse::DenyAlways);
                    return;
                }
                Action::Submit if self.mode == AppMode::PermissionPrompt => {
                    // Enter confirms the currently selected button.
                    if let Some(ref perm) = self.permission {
                        let response = match perm.selected {
                            0 => PermissionResponse::AllowOnce,
                            1 => PermissionResponse::AllowAlways,
                            2 => PermissionResponse::Deny,
                            _ => PermissionResponse::DenyAlways,
                        };
                        self.resolve_permission(response);
                    }
                    return;
                }

                // ── User Question actions ─────────────────────────
                Action::Submit if self.mode == AppMode::UserQuestionPrompt => {
                    let text = self.input.text();
                    if !text.trim().is_empty() {
                        let answer = self.input.submit();
                        self.output.push(Message::User(answer.clone()));
                        // Send the answer back via permission_tx with a special prefix.
                        let _ = self.permission_tx.send((
                            "user_question".to_string(),
                            PermissionResponse::AllowOnce, // unused, answer is in tool_id
                        ));
                        // Also send the answer text through the user channel.
                        let _ = self.user_tx.send(UserMessage::Prompt(
                            format!("__user_question_answer:{}", answer),
                        ));
                        self.user_question = None;
                        self.mode = AppMode::Streaming;
                        self.status.mode = AppMode::Streaming;
                    }
                    return;
                }
                Action::Cancel if self.mode == AppMode::UserQuestionPrompt => {
                    // Esc cancels the question.
                    self.user_question = None;
                    self.mode = AppMode::Streaming;
                    self.status.mode = AppMode::Streaming;
                    return;
                }

                // ── Settings actions ───────────────────────────────
                Action::Cancel if self.mode == AppMode::Settings => {
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                    return;
                }
                Action::SelectUp if self.mode == AppMode::Settings => {
                    self.settings.select_up();
                    return;
                }
                Action::SelectDown if self.mode == AppMode::Settings => {
                    self.settings.select_down();
                    return;
                }
                Action::SelectConfirm if self.mode == AppMode::Settings => {
                    self.apply_settings_toggle();
                    return;
                }

                // ── Model picker actions ───────────────────────────
                Action::CloseOverlay if self.mode == AppMode::ModelPicker => {
                    self.model_picker = None;
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                    return;
                }
                Action::SelectUp if self.mode == AppMode::ModelPicker => {
                    if let Some(ref mut picker) = self.model_picker {
                        picker.select_up();
                    }
                    return;
                }
                Action::SelectDown if self.mode == AppMode::ModelPicker => {
                    if let Some(ref mut picker) = self.model_picker {
                        picker.select_down();
                    }
                    return;
                }
                Action::SelectConfirm if self.mode == AppMode::ModelPicker => {
                    if let Some(ref picker) = self.model_picker {
                        let model = picker.selected_model().to_string();
                        self.status.model = model.clone();
                        let _ = self.user_tx.send(UserMessage::Control(ControlCommand::ChangeModel(model.clone())));
                        // Persist model preference to user settings.
                        let _ = claude_config::Settings::save_model_preference(&model);
                        self.status.set_flash(format!("Model changed to {model}"));
                    }
                    self.model_picker = None;
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                    return;
                }

                // ── Diff dialog actions ──────────────────────────
                Action::AllowPermission if self.mode == AppMode::DiffDialog => {
                    // y = accept
                    if let Some(ref mut diff) = self.diff_dialog {
                        diff.accepted = Some(true);
                    }
                    self.dismiss_diff_dialog(true);
                    return;
                }
                Action::Submit if self.mode == AppMode::DiffDialog => {
                    // Enter = accept
                    if let Some(ref mut diff) = self.diff_dialog {
                        diff.accepted = Some(true);
                    }
                    self.dismiss_diff_dialog(true);
                    return;
                }
                Action::DenyPermission if self.mode == AppMode::DiffDialog => {
                    // n = reject
                    if let Some(ref mut diff) = self.diff_dialog {
                        diff.accepted = Some(false);
                    }
                    self.dismiss_diff_dialog(false);
                    return;
                }
                Action::CloseOverlay if self.mode == AppMode::DiffDialog => {
                    // Esc = reject
                    if let Some(ref mut diff) = self.diff_dialog {
                        diff.accepted = Some(false);
                    }
                    self.dismiss_diff_dialog(false);
                    return;
                }
                // ── Copy mode toggle ───────────────────────────────
                Action::ToggleCopyMode => {
                    self.toggle_copy_mode(terminal);
                    return;
                }

                // ── Clipboard actions ──────────────────────────────
                Action::CopyLastResponse => {
                    // Find the last assistant message and copy it.
                    let last_assistant = self
                        .output
                        .messages
                        .iter()
                        .rev()
                        .find_map(|m| {
                            if let Message::Assistant(text) = m {
                                Some(text.clone())
                            } else {
                                None
                            }
                        });
                    if let Some(text) = last_assistant {
                        match crate::clipboard::copy_to_clipboard(&text) {
                            Ok(()) => {
                                self.output.push(Message::System(
                                    "Copied last response to clipboard.".into(),
                                ));
                            }
                            Err(e) => {
                                self.output.push(Message::System(
                                    format!("Clipboard error: {e}"),
                                ));
                            }
                        }
                    } else {
                        self.output.push(Message::System(
                            "No assistant response to copy.".into(),
                        ));
                    }
                    return;
                }
                Action::Paste if self.mode == AppMode::Input => {
                    // Try image first, then text.
                    match crate::clipboard::read_clipboard_image() {
                        Ok(Some(image_bytes)) => {
                            // Encode the image as base64 and store as a pending attachment.
                            use base64::Engine as _;
                            let media_type = "image/png".to_string();
                            let original_len = image_bytes.len();
                            let base64_data = base64::engine::general_purpose::STANDARD
                                .encode(&image_bytes);
                            let attachment = ImageAttachment {
                                media_type,
                                data: base64_data,
                                size: (original_len, original_len),
                            };
                            self.pending_attachments.push(Attachment::Image(attachment));
                            self.status_message = Some(format!(
                                "Image attached ({} bytes)",
                                original_len
                            ));
                            self.output.push(Message::System(
                                format!("Image attached ({original_len} bytes). It will be included with your next message."),
                            ));
                        }
                        _ => {
                            // No image — try text.
                            match crate::clipboard::read_clipboard() {
                                Ok(text) if !text.is_empty() => {
                                    self.input.insert_str(&text);
                                }
                                Ok(_) => {}
                                Err(e) => {
                                    self.output.push(Message::System(
                                        format!("Clipboard error: {e}"),
                                    ));
                                }
                            }
                        }
                    }
                    return;
                }
                Action::AttachFile if self.mode == AppMode::Input => {
                    // Set up a pending action so the next Enter submits a file path.
                    self.pending_action = Some(PendingAction::AttachFile);
                    self.file_path_buffer.clear();
                    self.output.push(Message::System(
                        "Enter file path to attach (type path and press Enter):".into(),
                    ));
                    return;
                }
                Action::PushToTalk => {
                    self.output.push(Message::System(
                        "Voice input not available in this build.".into(),
                    ));
                    return;
                }

                // ── Autocomplete actions ───────────────────────────
                Action::SelectUp if self.mode == AppMode::Autocomplete => {
                    if let Some(ref mut ac) = self.autocomplete {
                        ac.select_up();
                    }
                    return;
                }
                Action::SelectDown if self.mode == AppMode::Autocomplete => {
                    if let Some(ref mut ac) = self.autocomplete {
                        ac.select_down();
                    }
                    return;
                }
                Action::SelectConfirm if self.mode == AppMode::Autocomplete => {
                    if let Some(ref ac) = self.autocomplete {
                        if let Some(cmd) = ac.selected_command() {
                            // Add a space after the command so user can continue typing arguments.
                            let cmd_with_space = format!("{} ", cmd);
                            self.input.set_text_external(&cmd_with_space);
                        }
                    }
                    self.autocomplete = None;
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                    return;
                }
                Action::Cancel if self.mode == AppMode::Autocomplete => {
                    self.autocomplete = None;
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                    // Clear the trigger character (e.g. `/`) from the input box.
                    self.input.clear();
                    return;
                }
                Action::CloseOverlay if self.mode == AppMode::Autocomplete => {
                    self.autocomplete = None;
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                    self.input.clear();
                    return;
                }

                // ── Transcript actions ─────────────────────────────
                Action::ToggleTranscript => {
                    if self.mode == AppMode::Transcript {
                        self.transcript = None;
                        self.mode = AppMode::Input;
                        self.status.mode = AppMode::Input;
                    } else {
                        self.transcript = Some(crate::transcript::TranscriptState::from_messages(&self.output.messages));
                        self.mode = AppMode::Transcript;
                        self.status.mode = AppMode::Transcript;
                    }
                    return;
                }
                Action::SelectUp if self.mode == AppMode::Transcript => {
                    if let Some(ref mut ts) = self.transcript {
                        ts.select_up();
                    }
                    return;
                }
                Action::SelectDown if self.mode == AppMode::Transcript => {
                    if let Some(ref mut ts) = self.transcript {
                        ts.select_down();
                    }
                    return;
                }
                Action::SelectConfirm if self.mode == AppMode::Transcript => {
                    if let Some(ref mut ts) = self.transcript {
                        ts.toggle_expand();
                    }
                    return;
                }
                Action::Cancel if self.mode == AppMode::Transcript => {
                    if let Some(ref mut ts) = self.transcript {
                        if ts.expanded {
                            ts.toggle_expand();
                        } else {
                            self.transcript = None;
                            self.mode = AppMode::Input;
                            self.status.mode = AppMode::Input;
                        }
                    }
                    return;
                }
                Action::CloseOverlay if self.mode == AppMode::Transcript => {
                    self.transcript = None;
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                    return;
                }

                // ── Todo panel actions ─────────────────────────────
                Action::ToggleTodos => {
                    if self.mode == AppMode::TodoPanel {
                        self.mode = AppMode::Input;
                        self.status.mode = AppMode::Input;
                    } else {
                        self.mode = AppMode::TodoPanel;
                        self.status.mode = AppMode::TodoPanel;
                    }
                    return;
                }
                Action::SelectUp if self.mode == AppMode::TodoPanel => {
                    self.todo_panel.select_up();
                    return;
                }
                Action::SelectDown if self.mode == AppMode::TodoPanel => {
                    self.todo_panel.select_down();
                    return;
                }
                Action::AddTodo if self.mode == AppMode::TodoPanel => {
                    self.todo_panel.start_add();
                    return;
                }
                Action::DeleteTodo if self.mode == AppMode::TodoPanel => {
                    self.todo_panel.delete_selected();
                    return;
                }
                Action::ToggleStatus if self.mode == AppMode::TodoPanel => {
                    self.todo_panel.toggle_status();
                    return;
                }
                Action::SelectConfirm if self.mode == AppMode::TodoPanel => {
                    if self.todo_panel.editing {
                        self.todo_panel.confirm_edit();
                    } else {
                        self.todo_panel.start_edit();
                    }
                    return;
                }
                Action::Cancel if self.mode == AppMode::TodoPanel => {
                    if self.todo_panel.editing {
                        self.todo_panel.cancel_edit();
                    } else {
                        self.mode = AppMode::Input;
                        self.status.mode = AppMode::Input;
                    }
                    return;
                }
                Action::CloseOverlay if self.mode == AppMode::TodoPanel => {
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                    return;
                }

                // ── Theme picker actions ───────────────────────────
                Action::ThemePickerOpen if self.mode == AppMode::Input => {
                    self.theme_picker = Some(ThemePickerState::new(self.colors.clone()));
                    self.mode = AppMode::ThemePicker;
                    self.status.mode = AppMode::ThemePicker;
                    return;
                }
                Action::CloseOverlay if self.mode == AppMode::ThemePicker => {
                    // Revert to original theme on cancel.
                    if let Some(ref picker) = self.theme_picker {
                        self.colors = picker.original_colors.clone();
                    }
                    self.theme_picker = None;
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                    return;
                }
                Action::Cancel if self.mode == AppMode::ThemePicker => {
                    if let Some(ref picker) = self.theme_picker {
                        self.colors = picker.original_colors.clone();
                    }
                    self.theme_picker = None;
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                    return;
                }
                Action::SelectUp if self.mode == AppMode::ThemePicker => {
                    if let Some(ref mut picker) = self.theme_picker {
                        picker.select_up();
                        // Live preview.
                        let selected = picker.selected_theme();
                        self.colors = selected.colors();
                        self.current_theme = selected;
                    }
                    return;
                }
                Action::SelectDown if self.mode == AppMode::ThemePicker => {
                    if let Some(ref mut picker) = self.theme_picker {
                        picker.select_down();
                        // Live preview.
                        let selected = picker.selected_theme();
                        self.colors = selected.colors();
                        self.current_theme = selected;
                    }
                    return;
                }
                Action::SelectConfirm if self.mode == AppMode::ThemePicker => {
                    // Commit the currently previewed theme.
                    self.theme_picker = None;
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                    return;
                }

                // ── History search actions ─────────────────────────
                Action::HistorySearchOpen if self.mode == AppMode::Input => {
                    self.history_search = Some(HistorySearchState::new());
                    self.mode = AppMode::HistorySearch;
                    self.status.mode = AppMode::HistorySearch;
                    return;
                }
                Action::SelectUp if self.mode == AppMode::HistorySearch => {
                    if let Some(ref mut hs) = self.history_search {
                        hs.select_up();
                    }
                    return;
                }
                Action::SelectDown if self.mode == AppMode::HistorySearch => {
                    if let Some(ref mut hs) = self.history_search {
                        hs.select_down();
                    }
                    return;
                }
                Action::SelectConfirm if self.mode == AppMode::HistorySearch => {
                    if let Some(ref hs) = self.history_search {
                        if let Some(idx) = hs.selected_history_index() {
                            if let Some(text) = self.input.history_get(idx) {
                                self.input.set_text_external(&text);
                            }
                        }
                    }
                    self.history_search = None;
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                    return;
                }
                Action::Cancel if self.mode == AppMode::HistorySearch => {
                    self.history_search = None;
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                    return;
                }
                Action::CloseOverlay if self.mode == AppMode::HistorySearch => {
                    self.history_search = None;
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                    return;
                }

                // Actions not applicable in the current mode fall through.
                _ => {}
            }
        }

        // Handle arrow keys for diff dialog scrolling (not captured by keybinding manager).
        if self.mode == AppMode::DiffDialog {
            match key.code {
                crossterm::event::KeyCode::Up => {
                    if let Some(ref mut diff) = self.diff_dialog {
                        diff.scroll_up(1);
                    }
                }
                crossterm::event::KeyCode::Down => {
                    if let Some(ref mut diff) = self.diff_dialog {
                        diff.scroll_down(1);
                    }
                }
                _ => {}
            }
            return;
        }

        // If no keybinding matched (or the action didn't apply), delegate to
        // the input widget in Input mode for character typing.
        match self.mode {
            AppMode::Input => {
                if let Some(text) = self.input.handle_key(key) {
                    if !self.dispatch_slash(&text) {
                        self.output.push(Message::User(text.clone()));
                        self.mode = AppMode::Streaming;
                        self.status.mode = AppMode::Streaming;
                        let _ = self.user_tx.send(UserMessage::Prompt(text));
                    }
                }
                // Check if autocomplete should trigger.
                let text = self.input.text();
                if let Some(prefix) = crate::autocomplete::should_autocomplete(&text) {
                    if self.autocomplete.is_none() {
                        self.autocomplete = Some(crate::autocomplete::AutocompleteState::new_with_extra(
                            &prefix,
                            &self.skill_items,
                        ));
                        self.mode = AppMode::Autocomplete;
                        self.status.mode = AppMode::Autocomplete;
                    } else if let Some(ref mut ac) = self.autocomplete {
                        ac.update_filter(&prefix);
                        if !ac.has_suggestions() {
                            self.autocomplete = None;
                            self.mode = AppMode::Input;
                            self.status.mode = AppMode::Input;
                        }
                    }
                } else if self.mode == AppMode::Autocomplete {
                    self.autocomplete = None;
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                }
            }
            // Allow typing (pre-buffering) during streaming/tool execution.
            // Keys are accepted into the input box but Enter is suppressed until
            // streaming finishes. The pending text is visible so the user knows
            // their input was captured.
            AppMode::Streaming | AppMode::ToolExecution => {
                self.input.handle_key(key);
            }
            AppMode::Autocomplete => {
                if let Some(text) = self.input.handle_key(key) {
                    self.autocomplete = None;
                    if !self.dispatch_slash(&text) {
                        self.mode = AppMode::Streaming;
                        self.status.mode = AppMode::Streaming;
                        self.output.push(Message::User(text.clone()));
                        let _ = self.user_tx.send(UserMessage::Prompt(text));
                    }
                    return;
                }
                // Update filter based on current input.
                let text = self.input.text();
                if let Some(prefix) = crate::autocomplete::should_autocomplete(&text) {
                    if let Some(ref mut ac) = self.autocomplete {
                        ac.update_filter(&prefix);
                        if !ac.has_suggestions() {
                            self.autocomplete = None;
                            self.mode = AppMode::Input;
                            self.status.mode = AppMode::Input;
                        }
                    }
                } else {
                    self.autocomplete = None;
                    self.mode = AppMode::Input;
                    self.status.mode = AppMode::Input;
                }
            }
            AppMode::HistorySearch => {
                // Typing updates the search query.
                use crossterm::event::{KeyCode, KeyModifiers};
                match key.code {
                    KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                        if let Some(ref mut hs) = self.history_search {
                            hs.query.push(c);
                            let history = self.input.history_all();
                            let fuzzy_results = fuzzy_filter_history(&hs.query, &history);
                            // Re-map fuzzy results back to original history indices, preserving score order.
                            let matches: Vec<usize> = fuzzy_results
                                .iter()
                                .filter_map(|(text, _)| {
                                    history.iter().position(|h| h == text)
                                })
                                .collect();
                            hs.update_matches(matches);
                        }
                    }
                    KeyCode::Backspace => {
                        if let Some(ref mut hs) = self.history_search {
                            hs.query.pop();
                            let history = self.input.history_all();
                            let fuzzy_results = fuzzy_filter_history(&hs.query, &history);
                            let matches: Vec<usize> = fuzzy_results
                                .iter()
                                .filter_map(|(text, _)| {
                                    history.iter().position(|h| h == text)
                                })
                                .collect();
                            hs.update_matches(matches);
                        }
                    }
                    _ => {}
                }
            }
            AppMode::TodoPanel if self.todo_panel.editing => {
                use crossterm::event::{KeyCode, KeyModifiers};
                match key.code {
                    KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                        self.todo_panel.edit_buffer.push(c);
                    }
                    KeyCode::Backspace => {
                        self.todo_panel.edit_buffer.pop();
                    }
                    _ => {}
                }
            }
            AppMode::PermissionPrompt => {
                // Navigation keys (Tab, Left, Right) for permission dialog.
                if let Some(ref mut perm) = self.permission {
                    if let Some(response) = perm.handle_key(key) {
                        let tool_id = perm.tool_id.clone();
                        let _ = self.permission_tx.send((tool_id, response));
                        self.permission = None;
                        self.mode = AppMode::ToolExecution;
                        self.status.mode = AppMode::ToolExecution;
                    }
                }
            }
            AppMode::UserQuestionPrompt => {
                // Delegate all keys to the input widget — the Submit/Cancel
                // actions are already handled in handle_key above.
                self.input.handle_key(key);
            }
            _ => {}
        }
    }

    /// Toggle a settings entry and apply its side effect to app state.
    fn apply_settings_toggle(&mut self) {
        if let Some((label, value)) = self.settings.toggle_selected() {
            match label.as_str() {
                "Theme" => {
                    let new_theme = match value.as_str() {
                        "Dark" => Theme::Dark,
                        "Light" => Theme::Light,
                        "Dark (Daltonized)" => Theme::DarkDaltonized,
                        "Light (Daltonized)" => Theme::LightDaltonized,
                        "Dark ANSI" => Theme::DarkAnsi,
                        "Light ANSI" => Theme::LightAnsi,
                        "Auto" => Theme::Auto,
                        _ => Theme::Dark,
                    };
                    self.current_theme = new_theme;
                    self.colors = new_theme.colors();
                }
                "Vim Mode" => {
                    let enabled = value == "On";
                    self.input.set_vim_mode(enabled);
                }
                "Brief Mode" => {
                    self.brief_mode = value == "On";
                }
                // Other toggles are noted in the settings entries but don't
                // have app-state side effects beyond the toggle value itself.
                _ => {}
            }
        }
    }

    /// Send the diff decision back to the agent via perm_tx and close the diff dialog.
    fn dismiss_diff_dialog(&mut self, accepted: bool) {
        if let Some(ref diff) = self.diff_dialog {
            let tool_id = diff.tool_id.clone();
            let response = if accepted {
                PermissionResponse::AllowOnce
            } else {
                PermissionResponse::Deny
            };
            let _ = self.permission_tx.send((tool_id, response));
        }
        self.diff_dialog = None;
        self.mode = AppMode::Streaming;
        self.status.mode = AppMode::Streaming;
    }

    /// Send a permission response and transition out of the permission prompt.
    fn resolve_permission(&mut self, response: PermissionResponse) {
        if let Some(ref perm) = self.permission {
            let tool_id = perm.tool_id.clone();
            let _ = self.permission_tx.send((tool_id, response));
        }
        self.permission = None;
        self.mode = AppMode::ToolExecution;
        self.status.mode = AppMode::ToolExecution;
    }

    /// Handle an event from the agent layer.
    fn handle_agent_event(&mut self, event: AgentEvent) {
        self.last_agent_event = Some(Instant::now());
        self.stall_hint_shown = false;
        match event {
            AgentEvent::AssistantText(text) => {
                // Clear thinking status when assistant starts responding
                self.output.clear_thinking_status();
                self.output.append_streaming(&text);
            }
            AgentEvent::AssistantDone => {
                self.output.finish_streaming();
                self.last_agent_event = None;
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
                self.output.scroll_to_bottom();
                notify_completion("Claude", "Agent turn complete", self.notifications_enabled);
            }
            AgentEvent::ThinkingText(text) => {
                self.output.push_thinking_progress(text, false);
            }
            AgentEvent::ThinkingDone => {
                self.output.finish_thinking_progress();
            }
            AgentEvent::ToolUse {
                tool_id,
                tool_name,
                description,
                input_json,
            } => {
                self.tool_inputs.insert(tool_id, input_json.clone());
                self.output.push(Message::ToolUse {
                    tool_name: tool_name.clone(),
                    description: description.clone(),
                    input_json,
                });
                // Also add a progress indicator.
                self.output.push_tool_progress(tool_name, description);
                self.mode = AppMode::ToolExecution;
                self.status.mode = AppMode::ToolExecution;
            }
            AgentEvent::ToolResult {
                tool_id,
                tool_name,
                output,
                is_error,
            } => {
                let input_json = self.tool_inputs.remove(&tool_id).flatten();
                self.output.push(Message::ToolResult {
                    tool_name,
                    output,
                    is_error,
                    input_json,
                });
            }
            AgentEvent::FileEditProposal {
                file_path,
                old_content,
                new_content,
            } => {
                // Show a diff dialog before applying the edit.
                // Use the file_path as the tool_id for the response; the agent
                // layer matches on this when the FileEditProposal carries no
                // separate tool_id field.
                let tool_id = file_path.clone();
                self.diff_dialog = Some(
                    DiffDialogState::new(file_path, old_content, new_content)
                        .with_tool_id(tool_id),
                );
                self.mode = AppMode::DiffDialog;
                self.status.mode = AppMode::DiffDialog;
            }
            AgentEvent::PermissionRequest {
                tool_id,
                tool_name,
                description,
                command,
                file_path,
            } => {
                self.permission =
                    Some(PermissionState::new(tool_id, tool_name, description, command, file_path));
                self.mode = AppMode::PermissionPrompt;
                self.status.mode = AppMode::PermissionPrompt;
            }
            AgentEvent::UsageUpdate {
                input_tokens,
                output_tokens,
                cost_usd,
            } => {
                self.status.input_tokens = input_tokens;
                self.status.output_tokens = output_tokens;
                self.status.cost_usd = cost_usd;
                // Update session info for header.
                let total = input_tokens + output_tokens;
                self.session_info = format!("{total} tokens | ${cost_usd:.4}");
            }
            AgentEvent::ModelInfo(model) => {
                self.status.model = model;
            }
            AgentEvent::Error(msg) => {
                self.output.push(Message::System(format!("Error: {msg}")));
                self.mode = AppMode::Input;
                self.status.mode = AppMode::Input;
            }
            AgentEvent::Image { media_type, data } => {
                self.output.push(Message::Image { media_type, data });
            }
            AgentEvent::UserQuestionRequest { question, options: _ } => {
                // Show the question as assistant text and switch to input mode
                // so the user can type a response. The user's next message will
                // be the answer to the question.
                self.output.push(Message::System(format!("Question: {question}")));
                self.user_question = Some((question, String::new()));
                self.mode = AppMode::UserQuestionPrompt;
                self.status.mode = AppMode::UserQuestionPrompt;
            }
            AgentEvent::DiffResponse(_) => { /* sent from TUI → agent; no-op on receive */ }
        }
    }

    /// Draw the full UI.
    fn draw(&self, frame: &mut ratatui::Frame<'_>) {
        let area = frame.area();
        let has_queue = !self.user_intent_queue.is_empty();
        let bg_tasks: usize = 0; // Placeholder - background tasks not yet implemented
        let has_bg_tasks = bg_tasks > 0;
        let layout = compute_layout(area, self.input.line_count() + 2, has_queue, has_bg_tasks);

        // Header.
        self.draw_header(frame, layout.header);

        // Output area — show welcome screen if no messages yet.
        if self.output.messages.is_empty() {
            self.draw_welcome(frame, layout.output);
        } else {
            // Lines are pre-cached by prepare_output(); just create the widget wrapper.
            let output_widget = crate::output::OutputWidget {
                state: &self.output,
                colors: self.colors.clone(),
            };
            frame.render_widget(output_widget, layout.output);
        }

        // Thinking/waiting status with heartbeat animation.
        let is_streaming = self.mode == AppMode::Streaming || self.mode == AppMode::ToolExecution;
        if let Some(ref thinking_status) = self.output.get_thinking_status(is_streaming) {
            let thinking_widget = crate::bottom_panel::ThinkingStatusWidget::new(
                match thinking_status {
                    crate::output::ThinkingStatus::Waiting { .. } => "Waiting for response...",
                    crate::output::ThinkingStatus::Thinking { text, .. } => text,
                },
                match thinking_status {
                    crate::output::ThinkingStatus::Waiting { spinner_frame } => *spinner_frame,
                    crate::output::ThinkingStatus::Thinking { spinner_frame, .. } => *spinner_frame,
                },
                &self.colors,
            );
            frame.render_widget(thinking_widget, layout.thinking_status);
        }

        // User intent queue (only if has content).
        if !layout.user_intent_queue.is_empty() && !self.user_intent_queue.is_empty() {
            let queue_widget = crate::bottom_panel::UserIntentQueueWidget::new(
                &self.user_intent_queue,
                &self.colors,
            );
            frame.render_widget(queue_widget, layout.user_intent_queue);
        }

        // Session separator.
        let session_widget = crate::bottom_panel::SessionSeparatorWidget::new(
            &self.status.session_id,
            &self.colors,
        );
        frame.render_widget(session_widget, layout.session_separator);

        // Input area.
        let input_widget = self.input.widget(&self.colors, self.mode == AppMode::Input);
        frame.render_widget(input_widget, layout.input);

        // Background tasks indicator (only if has content).
        if !layout.background_tasks.is_empty() && bg_tasks > 0 {
            let bg_widget = crate::bottom_panel::BackgroundTasksWidget::new(
                bg_tasks,
                &self.colors,
            );
            frame.render_widget(bg_widget, layout.background_tasks);
        }

        // Status bar with cost, model, context.
        let context_percent = self.calculate_context_usage_percent();
        let status_widget = crate::bottom_panel::StatusBarWidget::new(
            self.fast_mode,
            &self.status.model,
            self.status.cost_usd,
            context_percent,
            &self.colors,
        );
        frame.render_widget(status_widget, layout.status);

        // Permission overlay (on top of everything).
        if let Some(ref perm) = self.permission {
            let perm_widget = perm.widget(&self.colors);
            frame.render_widget(perm_widget, area);
        }

        // Settings overlay.
        if self.mode == AppMode::Settings {
            self.draw_settings_overlay(frame, area);
        }

        // Model picker overlay.
        if let Some(ref picker) = self.model_picker {
            self.draw_model_picker(frame, area, picker);
        }

        // Diff dialog overlay.
        if let Some(ref diff) = self.diff_dialog {
            self.draw_diff_dialog(frame, area, diff);
        }

        // Theme picker overlay.
        if let Some(ref picker) = self.theme_picker {
            self.draw_theme_picker(frame, area, picker);
        }
        // History search overlay.
        if let Some(ref hs) = self.history_search {
            self.draw_history_search(frame, area, hs);
        }
        // Todo panel overlay.
        if self.mode == AppMode::TodoPanel {
            self.draw_todo_panel(frame, area);
        }
        // Transcript overlay.
        if self.mode == AppMode::Transcript {
            if let Some(ref ts) = self.transcript {
                let widget = ts.widget(&self.colors);
                frame.render_widget(widget, area);
            }
        }
        // Autocomplete popup (above input area).
        if matches!(self.mode, AppMode::Autocomplete | AppMode::Input) {
            if let Some(ref ac) = self.autocomplete {
                if ac.has_suggestions() {
                    let widget = ac.widget(&self.colors);
                    frame.render_widget(widget, layout.input);
                }
            }
        }
    }

    /// Calculate context usage percentage for the status bar.
    fn calculate_context_usage_percent(&self) -> f64 {
        // Estimate context usage based on input/output tokens
        // Assuming ~100K token context window
        let total_tokens = self.status.input_tokens + self.status.output_tokens;
        let context_window = 100_000.0;
        (total_tokens as f64 / context_window * 100.0).min(100.0)
    }

    fn draw_header(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let width = area.width as usize;

        // JS format: ╭ Claude Code ─────── model ────── $X.XXXX ╮
        let title = "Claude Code";
        let model = &self.status.model;
        let cost = format!("${:.4}", self.status.cost_usd);
        let tokens = format!(
            "\u{2191}{} \u{2193}{}",
            self.status.input_tokens, self.status.output_tokens
        );
        let right_info = format!("{tokens}  {cost}");

        // Build with box-drawing characters for the header line.
        let left_part = format!("\u{256D} {title} ");
        let right_part = format!(" {right_info} \u{256E}");
        let center_part = format!(" {model} ");

        let left_len = left_part.chars().count();
        let center_len = center_part.chars().count();
        let right_len = right_part.chars().count();

        let total_fixed = left_len + center_len + right_len;
        let fill = width.saturating_sub(total_fixed);
        let left_fill = fill / 2;
        let right_fill = fill.saturating_sub(left_fill);

        let header_line = Line::from(vec![
            Span::styled(
                "\u{256D} ".to_string(),
                Style::default().fg(self.colors.dim),
            ),
            Span::styled(
                title.to_string(),
                Style::default()
                    .fg(self.colors.claude) // Claude brand color rgb(215,119,87)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" {}", "\u{2500}".repeat(left_fill)),
                Style::default().fg(self.colors.dim),
            ),
            Span::styled(
                center_part,
                Style::default().fg(self.colors.dim),
            ),
            Span::styled(
                format!("{} ", "\u{2500}".repeat(right_fill)),
                Style::default().fg(self.colors.dim),
            ),
            Span::styled(
                right_info,
                Style::default().fg(self.colors.dim),
            ),
            Span::styled(
                " \u{256E}".to_string(),
                Style::default().fg(self.colors.dim),
            ),
        ]);

        // Fill header background.
        for x in area.x..area.x + area.width {
            if area.y < frame.area().height {
                frame.buffer_mut()[(x, area.y)]
                    .set_style(Style::default().bg(self.colors.header_bg));
            }
        }

        frame.render_widget(header_line, area);
    }

    fn draw_separator(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let sep_char = "\u{2500}"; // ─
        let separator = Line::styled(
            sep_char.repeat(area.width as usize),
            Style::default().fg(self.colors.separator),
        );
        frame.render_widget(separator, area);
    }

    fn draw_welcome(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let lines = vec![
            Line::raw(String::new()),
            Line::from(vec![
                Span::styled(
                    "  Welcome to Claude Code (Rust)".to_string(),
                    Style::default()
                        .fg(self.colors.claude)
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::raw(String::new()),
            Line::styled(
                "  Type a message to get started, or try:".to_string(),
                Style::default().fg(self.colors.fg),
            ),
            Line::from(vec![
                Span::styled(
                    "    /help".to_string(),
                    Style::default()
                        .fg(self.colors.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    "       \u{2014} show available commands".to_string(),
                    Style::default().fg(self.colors.dim),
                ),
            ]),
            Line::from(vec![
                Span::styled(
                    "    /compact".to_string(),
                    Style::default()
                        .fg(self.colors.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    "    \u{2014} compress conversation history".to_string(),
                    Style::default().fg(self.colors.dim),
                ),
            ]),
            Line::from(vec![
                Span::styled(
                    "    /commit".to_string(),
                    Style::default()
                        .fg(self.colors.accent)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    "     \u{2014} create a git commit".to_string(),
                    Style::default().fg(self.colors.dim),
                ),
            ]),
            Line::raw(String::new()),
            Line::styled(
                "  Ctrl+C to interrupt \u{2022} Ctrl+D to exit \u{2022} Ctrl+Alt+C copy mode".to_string(),
                Style::default().fg(self.colors.dim),
            ),
            Line::styled(
                "  PageUp/PageDown to scroll \u{2022} Home/End to jump".to_string(),
                Style::default().fg(self.colors.dim),
            ),
        ];

        let paragraph = Paragraph::new(lines)
            .style(Style::default().fg(self.colors.fg))
            .wrap(Wrap { trim: false });
        frame.render_widget(paragraph, area);
    }

    fn draw_settings_overlay(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let popup_width = 50u16.min(area.width.saturating_sub(4));
        let popup_height = (self.settings.entries.len() as u16 + 4)
            .min(area.height.saturating_sub(4));

        let popup = centered_rect(area, popup_width, popup_height);

        Clear.render(popup, frame.buffer_mut());

        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(self.colors.border_focused))
            .title(" Settings ")
            .title_alignment(Alignment::Center);

        let inner = block.inner(popup);
        block.render(popup, frame.buffer_mut());

        let mut lines: Vec<Line<'_>> = Vec::new();
        for (i, entry) in self.settings.entries.iter().enumerate() {
            let is_selected = i == self.settings.selected;
            let marker = if is_selected { "> " } else { "  " };
            let style = if is_selected {
                Style::default()
                    .fg(self.colors.selection_fg)
                    .bg(self.colors.selection_bg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(self.colors.fg)
            };

            let value_style = if entry.is_toggle && entry.value == "On" {
                Style::default().fg(self.colors.success)
            } else if entry.is_toggle {
                Style::default().fg(self.colors.dim)
            } else {
                Style::default().fg(self.colors.accent)
            };

            lines.push(Line::from(vec![
                Span::styled(marker.to_string(), style),
                Span::styled(format!("{:<20}", entry.label), style),
                Span::styled(entry.value.clone(), value_style),
            ]));
        }

        lines.push(Line::raw(String::new()));
        lines.push(Line::styled(
            "  Enter: toggle/edit  Esc: close".to_string(),
            Style::default().fg(self.colors.dim),
        ));

        let paragraph = Paragraph::new(lines)
            .style(Style::default().fg(self.colors.fg))
            .wrap(Wrap { trim: false });
        paragraph.render(inner, frame.buffer_mut());
    }

    fn draw_model_picker(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        picker: &ModelPickerState,
    ) {
        let popup_width = 50u16.min(area.width.saturating_sub(4));
        let popup_height = (picker.models.len() as u16 + 4)
            .min(area.height.saturating_sub(4));

        let popup = centered_rect(area, popup_width, popup_height);

        Clear.render(popup, frame.buffer_mut());

        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(self.colors.border_focused))
            .title(" Model Picker ")
            .title_alignment(Alignment::Center);

        let inner = block.inner(popup);
        block.render(popup, frame.buffer_mut());

        let mut lines: Vec<Line<'_>> = Vec::new();
        for (i, model) in picker.models.iter().enumerate() {
            let is_selected = i == picker.selected;
            let is_current = model == &picker.current;

            let marker = if is_selected { "> " } else { "  " };
            let suffix = if is_current { " (current)" } else { "" };

            let style = if is_selected {
                Style::default()
                    .fg(self.colors.selection_fg)
                    .bg(self.colors.selection_bg)
                    .add_modifier(Modifier::BOLD)
            } else if is_current {
                Style::default()
                    .fg(self.colors.accent)
                    .add_modifier(Modifier::ITALIC)
            } else {
                Style::default().fg(self.colors.fg)
            };

            lines.push(Line::from(vec![
                Span::styled(marker.to_string(), style),
                Span::styled(format!("{model}{suffix}"), style),
            ]));
        }

        lines.push(Line::raw(String::new()));
        lines.push(Line::styled(
            "  Enter: select  Esc: cancel".to_string(),
            Style::default().fg(self.colors.dim),
        ));

        let paragraph = Paragraph::new(lines)
            .style(Style::default().fg(self.colors.fg))
            .wrap(Wrap { trim: false });
        paragraph.render(inner, frame.buffer_mut());
    }

    fn draw_diff_dialog(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        diff_state: &DiffDialogState,
    ) {
        // Use most of the screen for the diff.
        let popup_width = area.width.saturating_sub(4).max(40);
        let popup_height = area.height.saturating_sub(4).max(10);
        let popup = centered_rect(area, popup_width, popup_height);

        Clear.render(popup, frame.buffer_mut());

        let title = format!(" Diff: {} ", diff_state.file_path);
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(self.colors.border_focused))
            .title(title)
            .title_alignment(Alignment::Center);

        let inner = block.inner(popup);
        block.render(popup, frame.buffer_mut());

        // Build diff lines using the existing FileDiff widget's logic.
        let file_diff = diff_state.file_diff();
        let diff_widget = file_diff.widget(&self.colors);
        let diff_lines = diff_widget.build_lines();

        // Reserve space for the footer help line.
        let content_height = inner.height.saturating_sub(2);
        let content_area = Rect {
            x: inner.x,
            y: inner.y,
            width: inner.width,
            height: content_height,
        };

        let paragraph = Paragraph::new(diff_lines)
            .wrap(Wrap { trim: false })
            .scroll((diff_state.scroll, 0));
        paragraph.render(content_area, frame.buffer_mut());

        // Help line at the bottom.
        let help_y = inner.y + content_height + 1;
        if help_y < inner.y + inner.height {
            let help_area = Rect {
                x: inner.x,
                y: help_y,
                width: inner.width,
                height: 1,
            };
            let help = Line::from(vec![
                Span::styled(
                    "  y/Enter",
                    Style::default()
                        .fg(self.colors.success)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(": accept  ", Style::default().fg(self.colors.dim)),
                Span::styled(
                    "n/Esc",
                    Style::default()
                        .fg(self.colors.error)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(": reject  ", Style::default().fg(self.colors.dim)),
                Span::styled(
                    "\u{2191}\u{2193}",
                    Style::default().fg(self.colors.accent),
                ),
                Span::styled(": scroll", Style::default().fg(self.colors.dim)),
            ]);
            frame.render_widget(help, help_area);
        }
    }

    fn draw_theme_picker(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        picker: &ThemePickerState,
    ) {
        let popup_width = 50u16.min(area.width.saturating_sub(4));
        let popup_height = (picker.themes.len() as u16 + 5)
            .min(area.height.saturating_sub(4));
        let popup = centered_rect(area, popup_width, popup_height);
        Clear.render(popup, frame.buffer_mut());

        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(self.colors.border_focused))
            .title(" Theme Picker ")
            .title_alignment(Alignment::Center);

        let inner = block.inner(popup);
        block.render(popup, frame.buffer_mut());

        let mut lines: Vec<Line<'_>> = Vec::new();
        for (i, theme) in picker.themes.iter().enumerate() {
            let is_selected = i == picker.selected;
            let marker = if is_selected { "> " } else { "  " };
            let name = ThemePickerState::theme_name(theme);
            let style = if is_selected {
                Style::default()
                    .fg(self.colors.selection_fg)
                    .bg(self.colors.selection_bg)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(self.colors.fg)
            };
            lines.push(Line::from(vec![
                Span::styled(marker.to_string(), style),
                Span::styled(name.to_string(), style),
            ]));
        }
        lines.push(Line::raw(String::new()));
        lines.push(Line::styled(
            "  Enter: apply  Esc: cancel  ↑↓: preview".to_string(),
            Style::default().fg(self.colors.dim),
        ));

        let paragraph = Paragraph::new(lines)
            .style(Style::default().fg(self.colors.fg))
            .wrap(Wrap { trim: false });
        paragraph.render(inner, frame.buffer_mut());
    }

    fn draw_history_search(
        &self,
        frame: &mut ratatui::Frame<'_>,
        area: Rect,
        hs: &HistorySearchState,
    ) {
        let popup_width = 70u16.min(area.width.saturating_sub(4));
        let popup_height = 14u16.min(area.height.saturating_sub(4));
        let popup = centered_rect(area, popup_width, popup_height);
        Clear.render(popup, frame.buffer_mut());

        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(self.colors.border_focused))
            .title(" History Search (Ctrl+R) ")
            .title_alignment(Alignment::Center);

        let inner = block.inner(popup);
        block.render(popup, frame.buffer_mut());

        let mut lines: Vec<Line<'_>> = Vec::new();

        // Search input line.
        lines.push(Line::from(vec![
            Span::styled("Search: ", Style::default().fg(self.colors.dim)),
            Span::styled(hs.query.clone(), Style::default().fg(self.colors.fg).add_modifier(Modifier::BOLD)),
            Span::styled("\u{2588}", Style::default().fg(self.colors.accent)),
        ]));
        lines.push(Line::raw(String::new()));

        // Results.
        if hs.matches.is_empty() && !hs.query.is_empty() {
            lines.push(Line::styled("  No matches", Style::default().fg(self.colors.dim)));
        } else {
            for (display_idx, &hist_idx) in hs.matches.iter().enumerate().take(8) {
                let is_selected = display_idx == hs.selected;
                let marker = if is_selected { "> " } else { "  " };
                let text = self.input.history_get(hist_idx).unwrap_or_default();
                let preview: String = text.chars().take(60).collect();
                let style = if is_selected {
                    Style::default().fg(self.colors.selection_fg).bg(self.colors.selection_bg)
                } else {
                    Style::default().fg(self.colors.fg)
                };
                lines.push(Line::from(vec![
                    Span::styled(marker.to_string(), style),
                    Span::styled(preview, style),
                ]));
            }
        }

        lines.push(Line::raw(String::new()));
        lines.push(Line::styled(
            "  Enter: select  Esc: cancel  \u{2191}\u{2193}: navigate",
            Style::default().fg(self.colors.dim),
        ));

        let paragraph = Paragraph::new(lines)
            .style(Style::default().fg(self.colors.fg))
            .wrap(Wrap { trim: false });
        paragraph.render(inner, frame.buffer_mut());
    }

    fn draw_todo_panel(&self, frame: &mut ratatui::Frame<'_>, area: Rect) {
        let popup_width = 60u16.min(area.width.saturating_sub(4));
        let popup_height = ((self.todo_panel.todos.len() as u16 + 6).max(10))
            .min(area.height.saturating_sub(4));
        let popup = centered_rect(area, popup_width, popup_height);
        Clear.render(popup, frame.buffer_mut());

        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(self.colors.border_focused))
            .title(" Tasks ")
            .title_alignment(Alignment::Center);

        let inner = block.inner(popup);
        block.render(popup, frame.buffer_mut());

        let mut lines: Vec<Line<'_>> = Vec::new();

        if self.todo_panel.todos.is_empty() && !self.todo_panel.editing {
            lines.push(Line::styled(
                "  No tasks. Press 'a' to add one.",
                Style::default().fg(self.colors.dim),
            ));
        } else {
            for (i, todo) in self.todo_panel.todos.iter().enumerate() {
                let is_selected = i == self.todo_panel.selected && !self.todo_panel.editing;
                let marker = if is_selected { "> " } else { "  " };
                let symbol = todo.status.symbol();
                let status_style = match todo.status {
                    TodoStatus::Completed => Style::default().fg(self.colors.success),
                    TodoStatus::InProgress => Style::default().fg(self.colors.accent),
                    TodoStatus::Pending => Style::default().fg(self.colors.dim),
                };
                let text_style = if is_selected {
                    Style::default().fg(self.colors.selection_fg).bg(self.colors.selection_bg)
                } else if todo.status == TodoStatus::Completed {
                    Style::default().fg(self.colors.dim)
                } else {
                    Style::default().fg(self.colors.fg)
                };
                lines.push(Line::from(vec![
                    Span::styled(marker.to_string(), text_style),
                    Span::styled(format!("{symbol} "), status_style),
                    Span::styled(todo.content.clone(), text_style),
                ]));
            }
        }

        // Edit/add buffer.
        if self.todo_panel.editing {
            lines.push(Line::raw(String::new()));
            lines.push(Line::from(vec![
                Span::styled("  Edit: ", Style::default().fg(self.colors.dim)),
                Span::styled(self.todo_panel.edit_buffer.clone(), Style::default().fg(self.colors.fg).add_modifier(Modifier::BOLD)),
                Span::styled("\u{2588}", Style::default().fg(self.colors.accent)),
            ]));
        }

        lines.push(Line::raw(String::new()));
        if self.todo_panel.editing {
            lines.push(Line::styled(
                "  Enter: confirm  Esc: cancel",
                Style::default().fg(self.colors.dim),
            ));
        } else {
            lines.push(Line::styled(
                "  a: add  d: delete  Space: cycle status  Enter: edit  Esc: close",
                Style::default().fg(self.colors.dim),
            ));
        }

        let paragraph = Paragraph::new(lines)
            .style(Style::default().fg(self.colors.fg))
            .wrap(Wrap { trim: false });
        paragraph.render(inner, frame.buffer_mut());
    }
}

/// Compute a centered rect within `area` of the given dimensions.
fn centered_rect(area: Rect, width: u16, height: u16) -> Rect {
    let vertical = Layout::vertical([Constraint::Length(height)])
        .flex(Flex::Center)
        .split(area);

    let horizontal = Layout::horizontal([Constraint::Length(width)])
        .flex(Flex::Center)
        .split(vertical[0]);

    horizontal[0]
}
