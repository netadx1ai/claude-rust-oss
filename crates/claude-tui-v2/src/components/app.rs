#![allow(unused_variables, dead_code)]

use std::io::{stdin, stdout, BufRead, Write};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use anyhow::Result;
use crossterm::{
    cursor::{Hide, Show},
    event::{KeyEvent, MouseEvent, EnableBracketedPaste, DisableBracketedPaste},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, size as terminal_size},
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
    // header::render_header, // Not used - JS layout has no header row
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
        transcript::{render_transcript, TranscriptState},
        elicitation::{render_elicitation, ElicitationState},
    },
};
use crate::events::{AgentEvent, BgTaskEntry, BgTaskStatus, BgTaskType, SwarmAgentEntry, UiEvent, spawn_event_reader};
use crate::keybindings::{Action, KeybindingContext, KeybindingManager};
use crate::permission::{PermissionResponse, PermissionState};
use crate::slash::{ControlCommand, SlashCommand, UserMessage};
use crate::theme::{Theme, ThemeColors};

pub type UserInputTx = mpsc::UnboundedSender<UserMessage>;
pub type PermissionTx = mpsc::UnboundedSender<(String, PermissionResponse)>;

/// Spinner verbs — matches JS zy8 list (selected once per turn, stays fixed).
static SPINNER_VERBS: &[&str] = &[
    "Accomplishing", "Actioning", "Actualizing", "Architecting", "Baking", "Beaming",
    "Beboppin'", "Befuddling", "Billowing", "Blanching", "Bloviating", "Boogieing",
    "Boondoggling", "Booping", "Bootstrapping", "Brewing", "Bunning", "Burrowing",
    "Calculating", "Canoodling", "Caramelizing", "Cascading", "Catapulting", "Cerebrating",
    "Channeling", "Choreographing", "Churning", "Clauding", "Coalescing", "Cogitating",
    "Combobulating", "Composing", "Computing", "Concocting", "Considering", "Contemplating",
    "Cooking", "Crafting", "Creating", "Crunching", "Crystallizing", "Cultivating",
    "Deciphering", "Deliberating", "Determining", "Dilly-dallying", "Discombobulating",
    "Doing", "Doodling", "Drizzling", "Ebbing", "Effecting", "Elucidating", "Embellishing",
    "Enchanting", "Envisioning", "Evaporating", "Fermenting", "Fiddle-faddling", "Finagling",
    "Flowing", "Flummoxing", "Fluttering", "Forging", "Forming", "Frolicking", "Frosting",
    "Gallivanting", "Galloping", "Garnishing", "Generating", "Gesticulating", "Germinating",
    "Grooving", "Gusting", "Harmonizing", "Hashing", "Hatching", "Herding", "Honking",
    "Hullaballooing", "Hyperspacing", "Ideating", "Imagining", "Improvising", "Incubating",
    "Inferring", "Infusing", "Ionizing", "Jitterbugging", "Julienning", "Kneading",
    "Leavening", "Levitating", "Lollygagging", "Manifesting", "Marinating", "Meandering",
    "Metamorphosing", "Misting", "Moonwalking", "Moseying", "Mulling", "Mustering", "Musing",
    "Nebulizing", "Nesting", "Noodling", "Nucleating", "Orbiting", "Orchestrating",
    "Osmosing", "Perambulating", "Percolating", "Perusing", "Philosophising",
    "Photosynthesizing", "Pollinating", "Pondering", "Pontificating", "Pouncing",
    "Precipitating", "Prestidigitating", "Processing", "Proofing", "Propagating", "Puttering",
    "Puzzling", "Quantumizing", "Razzle-dazzling", "Recombobulating", "Reticulating",
    "Roosting", "Ruminating", "Scampering", "Schlepping", "Scurrying", "Seasoning",
    "Shenaniganing", "Shimmying", "Simmering", "Skedaddling", "Sketching", "Slithering",
    "Smooshing", "Spelunking", "Spinning", "Sprouting", "Stewing", "Sublimating", "Swirling",
    "Swooping", "Symbioting", "Synthesizing", "Tempering", "Thinking", "Thundering",
    "Tinkering", "Tomfoolering", "Transfiguring", "Transmuting", "Twisting", "Undulating",
    "Unfurling", "Unravelling", "Vibing", "Waddling", "Wandering", "Warping",
    "Whirlpooling", "Whirring", "Whisking", "Wibbling", "Working", "Wrangling",
    "Zesting", "Zigzagging",
];

/// Past-tense verbs — matches JS ZZ6 list (shown after turn completes).
static PAST_VERBS: &[&str] = &[
    "Baked", "Brewed", "Churned", "Cogitated", "Cooked", "Crunched", "Worked",
];

/// Per-tab conversation state. Each tab has its own output buffer and scroll
/// position so switching tabs preserves the prior conversation view.
pub struct ConversationTab {
    /// Display label shown in the tab bar (e.g. "1", "2", …).
    pub label: String,
    /// All messages and scroll state for this tab's conversation.
    pub output: OutputState,
}

impl ConversationTab {
    fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            output: OutputState::default(),
        }
    }
}

/// Status of a single task list item displayed below the spinner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskItemStatus {
    Pending,
    InProgress,
    Completed,
}

/// A task list item sourced from a TaskList tool result.
#[derive(Debug, Clone)]
pub struct TaskItem {
    pub id: String,
    pub subject: String,
    pub status: TaskItemStatus,
}

pub struct App {
    /// Current application mode — plain field so callers can do `app.mode = AppMode::Streaming`.
    pub mode: AppMode,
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
    pub elicitation: ElicitationState,
    pub readonly: bool,

    colors: ThemeColors,
    theme: Signal<Theme>,
    vim_mode: bool,
    notifications_enabled: bool,
    brief_mode: bool,
    fast_mode: bool,
    effort_level: Option<String>,
    session_name: Option<String>,
    thinking_enabled: bool,
    /// Current permission mode — cycled with shift+tab.
    permission_mode: String,
    /// Override terminal width from settings (0 = auto-detect).
    pub terminal_width_override: Option<u32>,
    /// Disable all ANSI color output.
    pub disable_colors: bool,
    /// Override syntax highlighting theme name.
    pub syntax_theme_override: Option<String>,

    user_tx: UserInputTx,
    permission_tx: PermissionTx,
    should_quit: Signal<bool>,
    abort_flag: Arc<AtomicBool>,
    /// Notify signal: fired when ctrl+b is pressed to background the current task.
    background_notify: Arc<tokio::sync::Notify>,

    keybindings: KeybindingManager,
    pending_tool_id: Signal<Option<String>>,
    skill_items: Vec<(String, String)>,
    pub transcript: TranscriptState,
    pending_editor: bool,
    voice_hint_shown: bool,
    /// Whether the help overlay is currently visible.
    help_visible: bool,
    /// Optional hook runner for firing hooks from TUI (ConfigChange, etc.)
    hook_runner: Option<Arc<claude_skills::hooks::HookRunner>>,
    /// Active sub-agents for the swarm status panel.
    pub swarm_agents: Vec<SwarmAgentEntry>,
    /// ctrl+b background tasks shown in the bg panel.
    pub bg_tasks: Vec<BgTaskEntry>,
    /// Task list populated from the last TaskList tool result.
    task_list_items: Vec<TaskItem>,
    /// Inputs queued while the agent is busy (streaming / tool execution).
    queued_inputs: Vec<String>,
    /// Shown after a turn completes: "✻ Crunched for 58s". Persists until next submit.
    last_run_summary: Option<String>,
    /// The actual session UUID — used in exit message for resume command.
    session_id: String,
    /// Deferred summary set in AssistantDone — promoted to last_run_summary only if no
    /// ToolUse fires before the next Tick (avoids flashing "Crunched" mid-turn).
    summary_pending: Option<String>,
    /// Verb chosen once at turn start, e.g. "Osmosing". Fixed for the whole turn.
    turn_verb: String,
    /// Past-tense verb for the done summary, e.g. "Crunched".
    turn_past_verb: String,
    /// Time of last Ctrl+C press — used to require double-press to exit.
    last_ctrl_c: Option<std::time::Instant>,
    /// Open conversation tabs. Each tab owns its own output buffer and scroll state.
    tabs: Vec<ConversationTab>,
    /// Index of the currently active tab.
    active_tab: usize,
    /// Cumulative token count across all turns — used to compute context window usage %.
    /// Updated each UsageUpdate by adding per-turn input+output tokens.
    context_tokens: u64,
    /// Whether the OS clipboard currently contains an image (polled once per ~30 ticks).
    clipboard_has_image: bool,
    /// Message selector overlay: list of (uuid, role label, text preview).
    message_selector_items: Vec<(String, String, String)>,
    /// Currently highlighted index in the message selector overlay.
    message_selector_index: usize,
    /// Plugin manager overlay: list of (name, enabled).
    plugin_list: Vec<(String, bool)>,
    /// Currently highlighted index in the plugin manager overlay.
    plugin_selected: usize,
    /// Whether the teammate preview panel is visible (Ctrl+Shift+O).
    pub teammate_preview_visible: bool,
    /// Recent teammate messages for the inbox preview panel.
    pub teammate_inbox: Vec<crate::events::TeammateInboxEntry>,
    /// Force-show the bg panel even when no tasks are running.
    pub bg_panel_force_visible: bool,
    /// Whether the interactive background tasks panel is active (post-ctrl+b).
    pub bg_panel_active: bool,
    /// Selected agent index in the background panel (↑/↓ navigation).
    pub selected_agent_idx: usize,
    /// Channel to send kill signals for background tasks (task_id).
    /// The REPL listens on the other end and aborts the corresponding task.
    pub bg_kill_tx: Option<tokio::sync::mpsc::UnboundedSender<String>>,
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
        Self::new_full(theme, vim_mode, user_tx, permission_tx, notifications_enabled, abort_flag, Arc::new(tokio::sync::Notify::new()))
    }

    pub fn new_full(
        theme: Theme,
        vim_mode: bool,
        user_tx: UserInputTx,
        permission_tx: PermissionTx,
        notifications_enabled: bool,
        abort_flag: Arc<AtomicBool>,
        background_notify: Arc<tokio::sync::Notify>,
    ) -> Self {
        let colors = theme.colors();
        let input = InputState::default().with_vim(vim_mode);
        input.load_history_from_disk();
        Self {
            mode: AppMode::Input,
            status: StatusState::default(),
            input,
            settings: SettingsState::default(),
            model_picker: ModelPickerState::default(),
            theme_picker: ThemePickerState::default(),
            history_search: HistorySearchState::default(),
            todo_panel: TodoPanelState::default(),
            diff_dialog: DiffDialogState::default(),
            permission: PermissionState::default(),
            autocomplete: crate::components::autocomplete::AutocompleteState::new(),
            elicitation: ElicitationState::default(),
            readonly: false,
            colors,
            theme: Signal::new(theme),
            vim_mode,
            notifications_enabled,
            brief_mode: false,
            fast_mode: false,
            effort_level: None,
            session_name: None,
            thinking_enabled: true,
            permission_mode: "default".to_string(),
            terminal_width_override: None,
            disable_colors: false,
            syntax_theme_override: None,
            user_tx,
            permission_tx,
            should_quit: Signal::new(false),
            abort_flag,
            background_notify,
            keybindings: KeybindingManager::default(),
            pending_tool_id: Signal::new(None),
            skill_items: Vec::new(),
            transcript: TranscriptState::default(),
            pending_editor: false,
            voice_hint_shown: false,
            help_visible: false,
            hook_runner: None,
            swarm_agents: Vec::new(),
            bg_tasks: Vec::new(),
            task_list_items: Vec::new(),
            queued_inputs: Vec::new(),
            last_run_summary: None,
            session_id: String::new(),
            summary_pending: None,
            turn_verb: String::new(),
            turn_past_verb: String::new(),
            last_ctrl_c: None,
            tabs: vec![ConversationTab::new("1")],
            active_tab: 0,
            context_tokens: 0,
            clipboard_has_image: false,
            message_selector_items: Vec::new(),
            message_selector_index: 0,
            plugin_list: Vec::new(),
            plugin_selected: 0,
            teammate_preview_visible: false,
            teammate_inbox: Vec::new(),
            bg_panel_force_visible: false,
            bg_panel_active: false,
            selected_agent_idx: 0,
            bg_kill_tx: None,
        }
    }
    
    /// Set the permission mode (e.g. from CLI flags at startup).
    pub fn set_permission_mode(&mut self, mode: &str) {
        self.permission_mode = mode.to_string();
    }

    pub fn setup_terminal() -> Result<()> {
        enable_raw_mode()?;
        // No alternate screen — conversation output flows into the terminal's native
        // scrollback buffer so users can scroll up with the mouse / scrollbar.
        execute!(stdout(), Hide, EnableBracketedPaste)?;
        Ok(())
    }

    pub fn teardown_terminal() -> Result<()> {
        disable_raw_mode()?;
        // Reset terminal title to a clean default before leaving
        let _ = write!(stdout(), "\x1b]0;\x07");
        execute!(stdout(), DisableBracketedPaste, Show)?;
        Ok(())
    }

    /// Build a dynamic terminal title based on current mode and model.
    fn terminal_title(mode: &AppMode, model: &str) -> String {
        let suffix = if model.is_empty() {
            String::new()
        } else {
            format!(" - {}", model)
        };
        match mode {
            AppMode::Streaming => format!("Claude Code - Streaming...{}", suffix),
            AppMode::ToolExecution => format!("Claude Code - Running tool...{}", suffix),
            AppMode::PermissionPrompt => format!("Claude Code - Permission needed{}", suffix),
            AppMode::MessageSelector => format!("Claude Code - Select message{}", suffix),
            AppMode::PluginDialog => format!("Claude Code - Plugins{}", suffix),
            _ => format!("Claude Code{}", suffix),
        }
    }
    
    pub fn set_skill_items(&mut self, items: Vec<(String, String)>) {
        self.skill_items = items;
    }

    pub fn set_readonly(&mut self, readonly: bool) {
        self.readonly = readonly;
    }

    pub fn set_session_id(&mut self, id: impl Into<String>) {
        self.session_id = id.into();
    }

    /// Returns the background notify handle so the REPL can listen for ctrl+b signals.
    pub fn background_notify(&self) -> Arc<tokio::sync::Notify> {
        self.background_notify.clone()
    }

    /// Immutable reference to the active tab.
    pub fn active_tab(&self) -> &ConversationTab {
        &self.tabs[self.active_tab]
    }

    /// Mutable reference to the active tab.
    pub fn active_tab_mut(&mut self) -> &mut ConversationTab {
        &mut self.tabs[self.active_tab]
    }

    /// Replace the displayed task list items (called when a TaskList result arrives).
    pub fn set_task_list(&mut self, items: Vec<TaskItem>) {
        self.task_list_items = items;
        mark_dirty();
    }

    /// Set the hook runner for firing hooks from the TUI.
    pub fn set_hook_runner(&mut self, runner: Arc<claude_skills::hooks::HookRunner>) {
        self.hook_runner = Some(runner);
    }

    /// Fire a ConfigChange hook if a hook runner is set.
    fn fire_config_change(&self, key: &str, value: &str) {
        if let Some(ref runner) = self.hook_runner {
            let mut env = std::collections::HashMap::new();
            env.insert("CONFIG_KEY".to_string(), key.to_string());
            env.insert("CONFIG_VALUE".to_string(), value.to_string());
            runner.run_hooks(&claude_skills::hooks::HookType::ConfigChange, &env);
        }
    }

    /// Install a panic hook that restores the terminal before printing the panic.
    pub fn install_panic_hook() {
        let original = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let _ = Self::teardown_terminal();
            original(info);
        }));
    }
    
    fn render(&self, width: u16, height: u16) -> View {
        // Sync status mode from app mode for footer rendering
        let status_state = StatusState {
            mode: self.mode,
            model: self.status.model.clone(),
            tokens_in: self.status.tokens_in,
            tokens_out: self.status.tokens_out,
            cost_usd: self.status.cost_usd,
            spinner_frame: self.status.spinner_frame,
            is_busy: self.status.is_busy,
            hint: self.status.hint.clone(),
            tick_counter: self.status.tick_counter,
            context_usage_percent: self.status.context_usage_percent,
            brief_mode: self.brief_mode,
            fast_mode: self.fast_mode,
            effort_level: self.effort_level.clone(),
            permission_mode: self.permission_mode.clone(),
            delta_in: self.status.delta_in,
            delta_out: self.status.delta_out,
            prev_tokens_in: self.status.prev_tokens_in,
            prev_tokens_out: self.status.prev_tokens_out,
            streaming_started: self.status.streaming_started,
            ttft_ms: self.status.ttft_ms,
            ttft_display_ticks: self.status.ttft_display_ticks,
            quote_frame: self.status.quote_frame,
            quote_tick: self.status.quote_tick,
            quote_flash: self.status.quote_flash,
            pulse_tick: self.status.pulse_tick,
            color_frame: self.status.color_frame,
            heartbeat_frame: self.status.heartbeat_frame,
            agent_count: self.status.agent_count,
            bash_count: self.bg_tasks.iter().filter(|t| t.task_type == BgTaskType::LocalBash && t.status.is_running()).count(),
            bg_panel_active: self.bg_panel_active,
            memory_mode: self.status.memory_mode.clone(),
        };

        // Layout: output (flex_grow fills remaining space) → indicators → input → footer.
        // Compute an estimate of non-output lines for scroll math; output View uses
        // flex_grow(1.0) so taffy gives it the actual remaining pixels automatically.
        let elapsed_for_layout = self.status.streaming_started.map(|t| t.elapsed().as_secs()).unwrap_or(0);
        let is_busy_mode = matches!(self.mode, AppMode::Streaming | AppMode::ToolExecution);
        // Extra lines below the spinner: task list rows (up to 8), or a tip line if no tasks.
        let task_extra_lines: u16 = if is_busy_mode && !self.task_list_items.is_empty() {
            self.task_list_items.len().min(8) as u16
        } else if is_busy_mode && elapsed_for_layout >= 30 {
            1 // tip line
        } else {
            0
        };
        let busy_lines: u16 = if is_busy_mode || self.last_run_summary.is_some() {
            1 + task_extra_lines
        } else {
            0
        };

        // Inline swarm panel -- only during streaming, collapsed otherwise
        let total_bg_item_count = self.bg_tasks.len() + self.swarm_agents.len();
        let is_streaming = matches!(self.mode, AppMode::Streaming | AppMode::ToolExecution);
        let swarm_lines: u16 = if self.bg_panel_active || self.swarm_agents.is_empty() || !is_streaming {
            0
        } else {
            let agent_rows = self.swarm_agents.len().min(8) as u16 * 2;
            1 + agent_rows + 1
        };
        // Interactive panel at bottom (between input and footer)
        let bg_interactive_lines: u16 = if self.bg_panel_active && total_bg_item_count > 0 {
            // header(1) + subtitle(1) + blank(1) + items + blank(1) + footer(1)
            5 + total_bg_item_count.min(16) as u16
        } else {
            0
        };
        let autocomplete_lines: u16 = if self.autocomplete.visible {
            (self.autocomplete.suggestions.len().min(8) as u16).saturating_add(2)
        } else {
            0
        };
        let input_lines: u16 = 1 + self.input.lines.get().len() as u16;
        let tab_bar_lines: u16 = if self.tabs.len() > 1 { 1 } else { 0 };
        let queued_display_lines: u16 = self.queued_inputs.len().min(5) as u16;
        // Background tasks panel -- collapsed by default, 0 lines unless force-visible
        let bg_task_lines: u16 = 0;
        let teammate_lines: u16 = if self.teammate_preview_visible && !self.teammate_inbox.is_empty() {
            1 + self.teammate_inbox.len().min(8) as u16
        } else {
            0
        };
        let fixed_space: u16 = input_lines + 1 + busy_lines + swarm_lines + autocomplete_lines + tab_bar_lines + queued_display_lines + bg_task_lines + teammate_lines + bg_interactive_lines;
        // output_height is used for scroll math only — taffy layout uses flex_grow(1.0).
        let output_height = height.saturating_sub(fixed_space);
        let output = render_output(&self.active_tab().output, &self.colors, output_height, width, status_state.spinner_frame, status_state.color_frame);

        // Indicator line — always 1 line tall when busy or after completion.
        // During work: rotating quotes. After done: permanent "✻ Crunched for Xs".
        // Indicator line: JS-style "✻ Osmosing… (3m 13s · ↓ 1.7k tokens)"
        // Verb is fixed for the whole turn; heartbeat pulse varies brightness.
        let indicator_view = if matches!(self.mode, AppMode::Streaming | AppMode::ToolExecution) {
            let verb = if self.turn_verb.is_empty() { "Working" } else { &self.turn_verb };
            let elapsed_secs = status_state.streaming_started.map(|t| t.elapsed().as_secs()).unwrap_or(0);
            let elapsed_str = if elapsed_secs >= 3600 {
                format!("{}h {}m {}s", elapsed_secs / 3600, (elapsed_secs % 3600) / 60, elapsed_secs % 60)
            } else if elapsed_secs >= 60 {
                format!("{}m {}s", elapsed_secs / 60, elapsed_secs % 60)
            } else {
                format!("{}s", elapsed_secs)
            };
            let tok_out = status_state.tokens_out;
            let tok_str = if tok_out >= 1000 {
                format!("{:.1}k tokens", tok_out as f64 / 1000.0)
            } else if tok_out > 0 {
                format!("{} tokens", tok_out)
            } else {
                String::new()
            };
            let stats = if tok_str.is_empty() {
                format!(" ({})", elapsed_str)
            } else {
                format!(" ({} · \u{2193} {})", elapsed_str, tok_str)
            };
            // Heartbeat: 12-frame asterisk pulse, always running via heartbeat_frame.
            // Sequence breathes small→large→small for an organic feel.
            static HEARTBEAT: &[&str] = &["✶","✷","✸","✹","✺","✻","✼","✽","✼","✻","✺","✹"];
            let icon = HEARTBEAT[(status_state.heartbeat_frame / 3) % HEARTBEAT.len()];
            let verb_color = if status_state.pulse_tick < 3 { self.colors.fg } else { self.colors.dim };
            Some(View::text(format!(" {} {}\u{2026}{}", icon, verb, stats)).fg(verb_color).height(SizeConstraint::Fixed(1)))
        } else if let Some(ref msg) = self.last_run_summary {
            Some(View::text(format!(" {}", msg)).fg(self.colors.success).height(SizeConstraint::Fixed(1)))
        } else {
            None
        };

        // Below-spinner area: task list when available, otherwise tip line after 30s.
        // Task list: ⎿ rows — first on same line as ⎿, rest indented 5 spaces.
        // Icons: ◼ in_progress (verb color), ✔ completed (success), ◻ pending (dim).
        let below_spinner_view: Option<View> = if matches!(self.mode, AppMode::Streaming | AppMode::ToolExecution)
            && !self.task_list_items.is_empty()
        {
            let tasks = self.task_list_items.iter().take(8);
            let mut col = View::column();
            for (i, task) in tasks.enumerate() {
                let (icon, color) = match task.status {
                    TaskItemStatus::InProgress  => ("\u{25FC}", self.colors.fg),      // ◼
                    TaskItemStatus::Completed   => ("\u{2714}", self.colors.success),  // ✔
                    TaskItemStatus::Pending     => ("\u{25FB}", self.colors.dim),      // ◻
                };
                let line = if i == 0 {
                    format!("  \u{23BF} {} {}", icon, task.subject) // "  ⎿ ◼ subject"
                } else {
                    format!("     {} {}", icon, task.subject)        // "     ◼ subject"
                };
                col = col.child(View::text(line).fg(color).height(SizeConstraint::Fixed(1)));
            }
            Some(col)
        } else if matches!(self.mode, AppMode::Streaming | AppMode::ToolExecution) {
            // Fallback: tip line after 30s when no task list is present.
            let elapsed_secs = status_state.streaming_started.map(|t| t.elapsed().as_secs()).unwrap_or(0);
            if elapsed_secs >= 1800 {
                Some(View::text("  \u{23BF}  Tip: Use /clear to start fresh when switching topics and free up context".to_string()).fg(self.colors.dim).height(SizeConstraint::Fixed(1)))
            } else if elapsed_secs >= 30 {
                Some(View::text("  \u{23BF}  Tip: Use /btw to ask a quick side question without interrupting Claude's current work".to_string()).fg(self.colors.dim).height(SizeConstraint::Fixed(1)))
            } else {
                None
            }
        } else {
            None
        };

        let is_streaming = matches!(self.mode, AppMode::Streaming | AppMode::ToolExecution);
        let prompt = if self.queued_inputs.is_empty() {
            "\u{276F} ".to_string()
        } else {
            format!("[+{}] \u{276F} ", self.queued_inputs.len())
        };
        let ghost = self.autocomplete.ghost_text.as_deref();
        let input = render_input(&self.input, &self.colors, &prompt, is_streaming, status_state.spinner_frame, self.session_name.as_deref(), width, ghost);
        let footer = render_status(&status_state, &self.colors);

        let mut main = View::column()
            .width(SizeConstraint::Fixed(width))
            .height(SizeConstraint::Fixed(height));

        // Tab bar — shown only when more than one tab exists.
        if self.tabs.len() > 1 {
            let mut tab_row = View::row().height(SizeConstraint::Fixed(1));
            for (i, tab) in self.tabs.iter().enumerate() {
                let is_active = i == self.active_tab;
                let label = if is_active {
                    format!(" [{}] ", tab.label)
                } else {
                    format!("  {}  ", tab.label)
                };
                let fg = if is_active { self.colors.fg } else { self.colors.dim };
                let bold = is_active;
                let v = if bold {
                    View::text(label).fg(fg).bold()
                } else {
                    View::text(label).fg(fg)
                };
                tab_row = tab_row.child(v);
            }
            main = main.child(tab_row);
        }

        main = main.child(output);

        // Tree-style swarm panel -- only shown inline during active streaming (not collapsed)
        // Background tasks are collapsed by default; user opens via ↓/Ctrl+B.
        if !self.swarm_agents.is_empty() && !self.bg_panel_active
            && matches!(self.mode, AppMode::Streaming | AppMode::ToolExecution)
        {
            main = main.child(self.render_swarm_panel());
        }

        // Teammate preview panel -- toggled with Ctrl+Shift+O
        if self.teammate_preview_visible && !self.teammate_inbox.is_empty() {
            main = main.child(self.render_teammate_panel());
        }

        if let Some(v) = indicator_view {
            main = main.child(v);
        }

        if let Some(v) = below_spinner_view {
            main = main.child(v);
        }

        // Autocomplete popup goes between output and input (above the separator)
        if self.mode == AppMode::Input && self.autocomplete.visible {
            main = main.child(crate::components::autocomplete::render_autocomplete(&self.autocomplete, &self.colors));
        }

        // Queued message list: show all queued items above the input (dimmed), JS-style.
        // Uses a gutter bar (┆) prefix matching the JS Claude Code visual.
        for msg in self.queued_inputs.iter().take(5) {
            let cut = msg.char_indices().nth(60).map(|(i, _)| i).unwrap_or(msg.len());
            let truncated = if cut < msg.len() {
                format!("  ┆ {}…", &msg[..cut])
            } else {
                format!("  ┆ {}", msg)
            };
            main = main.child(View::text(truncated).fg(self.colors.dim).height(SizeConstraint::Fixed(1)));
        }

        // Clipboard image hint removed — polling was blocking the event loop.

        main = main.child(input);

        // Interactive background panel — JS-style, at bottom between input and status bar
        let has_bg_items = !self.swarm_agents.is_empty() || !self.bg_tasks.is_empty();
        if self.bg_panel_active && has_bg_items {
            main = main.child(self.render_background_panel());
        }

        main = main.child(footer);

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
                // Full-screen diff dialog: replace the entire layout.
                let diff_view = View::column()
                    .width(SizeConstraint::Fixed(width))
                    .height(SizeConstraint::Fixed(height))
                    .child(render_diff_dialog(&self.diff_dialog, &self.colors, height));
                return diff_view;
            }
            AppMode::PermissionPrompt => {
                // Permission is now rendered inline in the output area.
                // Key handling is still in AppMode::PermissionPrompt.
            }
            AppMode::Transcript => {
                // Full-screen transcript: replace the entire layout with the overlay.
                let messages = self.active_tab().output.messages.get();
                let transcript_view = View::column()
                    .width(SizeConstraint::Fixed(width))
                    .height(SizeConstraint::Fixed(height))
                    .child(render_transcript(&messages, &self.transcript, &self.colors, height));
                return transcript_view;
            }
            AppMode::Elicitation => {
                main = main.child(render_elicitation(&self.elicitation, &self.colors, status_state.spinner_frame));
            }
            AppMode::MessageSelector => {
                let visible_max = (height as usize).saturating_sub(6).min(20);
                let total = self.message_selector_items.len();
                // Scroll window around the selected index.
                let scroll_start = if self.message_selector_index >= visible_max {
                    self.message_selector_index - visible_max + 1
                } else { 0 };
                let mut items: Vec<View> = Vec::new();
                for (i, (_, role, preview)) in self.message_selector_items.iter().enumerate().skip(scroll_start).take(visible_max) {
                    let marker = if i == self.message_selector_index { "> " } else { "  " };
                    let color = if i == self.message_selector_index { self.colors.fg } else { self.colors.dim };
                    items.push(View::text(format!("{}{}: {}", marker, role, preview)).fg(color));
                }
                if total > visible_max {
                    items.push(View::text(format!("  ... {} more", total - visible_max)).fg(self.colors.dim).italic());
                }
                items.push(View::empty());
                items.push(View::text("  Enter: rewind   Esc: cancel   j/k: navigate").fg(self.colors.dim).italic());
                let overlay = View::column()
                    .border(true)
                    .border_color(self.colors.accent)
                    .border_title(format!(" Rewind ({} messages) ", total))
                    .padding(1)
                    .children(items);
                main = main.child(overlay);
            }
            AppMode::PluginDialog => {
                let mut overlay = View::column();
                overlay = overlay.child(View::text("Plugin Manager".to_string()).fg(self.colors.fg).height(SizeConstraint::Fixed(1)));
                overlay = overlay.child(View::text("---".to_string()).fg(self.colors.dim).height(SizeConstraint::Fixed(1)));
                for (i, (name, enabled)) in self.plugin_list.iter().enumerate() {
                    let marker = if i == self.plugin_selected { "> " } else { "  " };
                    let status = if *enabled { "[x]" } else { "[ ]" };
                    let color = if i == self.plugin_selected { self.colors.fg } else { self.colors.dim };
                    overlay = overlay.child(View::text(format!("{}{} {}", marker, status, name)).fg(color).height(SizeConstraint::Fixed(1)));
                }
                overlay = overlay.child(View::text("Space to toggle, Esc to close".to_string()).fg(self.colors.dim).height(SizeConstraint::Fixed(1)));
                main = main.child(overlay);
            }
            _ => {}
        }

        // Help overlay — rendered on top of everything when toggled.
        if self.help_visible {
            let help_lines = [
                ("Enter",       "Send message"),
                ("Shift+Enter", "New line"),
                ("Ctrl+C",      "Interrupt / abort"),
                ("Ctrl+D",      "Exit"),
                ("Ctrl+O",      "Expand/collapse last tool output"),
                ("Ctrl+R",      "History search"),
                ("Ctrl+T",      "Toggle todo panel"),
                ("Ctrl+G",      "Open external editor"),
                ("Ctrl+S",      "Stash / unstash input"),
                ("Ctrl+V",      "Paste image from clipboard"),
                ("Ctrl+L",      "Compact conversation"),
                ("Ctrl+Y",      "Copy last response"),
                ("Ctrl+_",      "Undo / rewind to message"),
                ("Ctrl+F",      "Kill running agents"),
                ("Alt+P",       "Model picker"),
                ("Alt+O",       "Toggle fast mode"),
                ("Alt+T",       "Toggle thinking display"),
                ("Alt+Shift+T", "Theme picker"),
                ("Shift+Tab",   "Cycle permission mode"),
                ("Ctrl+Shift+B","Toggle brief mode"),
                ("Ctrl+Alt+C",  "Toggle copy mode"),
                ("Tab",         "Autocomplete slash command"),
                ("Esc",         "Dismiss overlay / cancel"),
            ];
            let mut items: Vec<View> = Vec::new();
            for (key, desc) in &help_lines {
                items.push(View::row().padding_h(1)
                    .child(View::text(format!("  {:16}", key)).fg(self.colors.accent).bold())
                    .child(View::text(desc.to_string()).fg(self.colors.dim))
                );
            }
            items.push(View::empty());
            items.push(View::text("  Slash commands: /help /model /theme /config /cost /diff /compact /exit").fg(self.colors.dim).italic().padding_h(1));
            items.push(View::text("  Press ? or Esc to dismiss").fg(self.colors.dim).italic().padding_h(1));
            let overlay = View::column()
                .border(true)
                .border_color(self.colors.accent)
                .border_title(" Keyboard Shortcuts ".to_string())
                .padding(1)
                .children(items);
            main = main.child(overlay);
        }

        main
    }
    
    fn rasterize(&self, width: u16, height: u16) -> CellBuffer {
        let view = self.render(width, height);
        let layout = compute_layout(&view, width, height);
        rasterize(&view, &layout, width, height)
    }

    /// Public render for testing — returns the View tree for inspection.
    pub fn test_render(&self, width: u16, height: u16) -> View {
        self.render(width, height)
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
                // Promote pending done summary if still in Input mode (no ToolUse fired).
                if let Some(s) = self.summary_pending.take() {
                    if self.mode == AppMode::Input {
                        self.last_run_summary = Some(s);
                    }
                }
                // Clipboard image polling removed — arboard::get_image() can block
                // the event loop on macOS when the pasteboard daemon is slow.
                // Image detection now happens on-demand in handle_clipboard_paste().
                mark_dirty();
            }
            UiEvent::Agent(agent_evt) => self.handle_agent_event(agent_evt),
            UiEvent::Paste(text) => {
                if matches!(self.mode, AppMode::Input) {
                    self.insert_text_at_cursor(&text);
                    mark_dirty();
                }
            }
        }
    }
    
    fn handle_key(&mut self, key: KeyEvent) {
        let mode = self.mode;
        use crossterm::event::{KeyCode, KeyModifiers};
        
        if key.code == KeyCode::Char('q') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit.set(true);
            return;
        }

        // Help overlay: Esc or ? dismisses it.
        if self.help_visible {
            if matches!(key.code, KeyCode::Esc | KeyCode::Char('?')) {
                self.help_visible = false;
                mark_dirty();
                return;
            }
        }

        // Interactive background panel keyboard handling (post-ctrl+b).
        // Unified panel: bg_tasks items come first, then swarm_agents.
        let total_bg_items = self.bg_tasks.len() + self.swarm_agents.len();
        if self.bg_panel_active && mode == AppMode::Input && total_bg_items > 0 {
            match key.code {
                KeyCode::Up => {
                    if self.selected_agent_idx > 0 {
                        self.selected_agent_idx -= 1;
                    }
                    mark_dirty();
                    return;
                }
                KeyCode::Down => {
                    if self.selected_agent_idx + 1 < total_bg_items {
                        self.selected_agent_idx += 1;
                    }
                    mark_dirty();
                    return;
                }
                KeyCode::Esc | KeyCode::Left => {
                    self.bg_panel_active = false;
                    mark_dirty();
                    return;
                }
                KeyCode::Enter => {
                    // View selected item details
                    let idx = self.selected_agent_idx;
                    if idx < self.bg_tasks.len() {
                        // Viewing a bg_task (bash or agent)
                        let task = &self.bg_tasks[idx];
                        let info = format!(
                            "Task: {} | Type: {:?} | Status: {}",
                            task.description, task.task_type, task.status.label(),
                        );
                        self.active_tab_mut().output.push(Message::System(info));
                    } else {
                        // Viewing a swarm agent
                        let agent_idx = idx - self.bg_tasks.len();
                        if let Some(agent) = self.swarm_agents.get(agent_idx) {
                            let info = format!(
                                "Agent: {} | Status: {:?} | {} tool uses | {} tokens\nLast action: {}",
                                agent.name,
                                agent.status,
                                agent.tool_uses,
                                agent.tokens,
                                if agent.last_action.is_empty() { "(none)" } else { &agent.last_action },
                            );
                            self.active_tab_mut().output.push(Message::System(info));
                        }
                    }
                    mark_dirty();
                    return;
                }
                KeyCode::Char('x') if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    // Stop selected item
                    let idx = self.selected_agent_idx;
                    if idx < self.bg_tasks.len() {
                        // Stop a bg_task (bash or agent)
                        let task = &mut self.bg_tasks[idx];
                        if task.status.is_running() {
                            task.status = BgTaskStatus::Stopped;
                            let desc = task.description.clone();
                            // If it's a bash task with an abort handle, abort the tokio task
                            if let Some(ref kill_tx) = self.bg_kill_tx {
                                let _ = kill_tx.send(task.id.clone());
                            }
                            self.active_tab_mut().output.push(Message::System(
                                format!("Stopped: {}", desc)
                            ));
                        }
                    } else {
                        // Stop a swarm agent
                        let agent_idx = idx - self.bg_tasks.len();
                        if agent_idx < self.swarm_agents.len() {
                            self.swarm_agents[agent_idx].status = crate::events::SwarmAgentState::Failed;
                            let agent_name = self.swarm_agents[agent_idx].name.clone();
                            self.active_tab_mut().output.push(Message::System(
                                format!("Stopped agent: {}", agent_name)
                            ));
                        }
                    }
                    // Clamp selection
                    let new_total = self.bg_tasks.len() + self.swarm_agents.len();
                    if self.selected_agent_idx >= new_total && new_total > 0 {
                        self.selected_agent_idx = new_total - 1;
                    }
                    mark_dirty();
                    return;
                }
                _ => {} // Fall through to normal handling
            }
        }

        // Ctrl+C: context-dependent interrupt (JS: app:interrupt)
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            match mode {
                AppMode::Input => {
                    let text = self.input.get_text();
                    if text.trim().is_empty() {
                        // Require double Ctrl+C within 1s to quit (JS behaviour).
                        let now = std::time::Instant::now();
                        let double_press = self.last_ctrl_c
                            .map(|t| now.duration_since(t).as_millis() < 1000)
                            .unwrap_or(false);
                        if double_press {
                            self.should_quit.set(true);
                        } else {
                            self.last_ctrl_c = Some(now);
                            self.active_tab_mut().output.push(Message::System(
                                "Press Ctrl+C again to exit.".to_string()
                            ));
                            mark_dirty();
                        }
                    } else {
                        self.input.clear();
                        self.autocomplete.clear();
                        self.last_ctrl_c = None;
                        mark_dirty();
                    }
                }
                AppMode::Streaming | AppMode::ToolExecution => {
                    self.abort_flag.store(true, Ordering::Release);
                    // Clear queue so queued messages don't auto-fire after an abort.
                    self.queued_inputs.clear();
                    self.return_to_input();
                }
                AppMode::HistorySearch => {
                    self.mode = AppMode::Input;
                    mark_dirty();
                }
                _ => {
                    self.mode = AppMode::Input;
                    mark_dirty();
                }
            }
            return;
        }

        // Ctrl+D: exit application (JS: app:exit)
        if key.code == KeyCode::Char('d') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.should_quit.set(true);
            return;
        }

        match mode {
            AppMode::Input => {
                // Handle autocomplete navigation FIRST (before keybinding resolution)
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
                                // Replace only the trigger token (/ or @) and everything after it,
                                // preserving any text before the trigger.
                                let current = self.input.lines.get();
                                let line = current.first().map(|s| s.as_str()).unwrap_or("");
                                let prefix_pos = line.rfind('/').or_else(|| line.rfind('@')).unwrap_or(0);
                                let before = &line[..prefix_pos];
                                let new_line = format!("{}{}", before, cmd);
                                let cursor_col = new_line.len();
                                self.input.lines.set(vec![new_line]);
                                self.input.cursor_col.set(cursor_col);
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
                        _ => {
                            // Any other key dismisses autocomplete and falls through
                            self.autocomplete.clear();
                        }
                    }
                }

                // Up/Down: history when single-line, cursor when multi-line
                if key.code == KeyCode::Up && key.modifiers == KeyModifiers::NONE {
                    let lines = self.input.lines.get();
                    if lines.len() > 1 {
                        self.input.handle_key(key);
                        mark_dirty();
                    } else {
                        self.handle_action(Action::HistoryPrev);
                    }
                    return;
                }
                if key.code == KeyCode::Down && key.modifiers == KeyModifiers::NONE {
                    // If input is empty and bg items exist, open the background panel
                    let has_bg = !self.bg_tasks.is_empty() || !self.swarm_agents.is_empty();
                    if self.input.get_text().trim().is_empty() && has_bg && !self.bg_panel_active {
                        self.bg_panel_active = true;
                        self.selected_agent_idx = 0;
                        mark_dirty();
                        return;
                    }
                    let lines = self.input.lines.get();
                    if lines.len() > 1 {
                        self.input.handle_key(key);
                        mark_dirty();
                    } else {
                        self.handle_action(Action::HistoryNext);
                    }
                    return;
                }

                // Resolve keybinding actions
                let ctx = KeybindingContext::Input;
                if let Some(action) = self.keybindings.resolve(ctx, &key) {
                    self.handle_action(action);
                    return;
                }

                // In vim normal mode, delegate all keys to InputState::handle_key
                if self.input.vim_mode && self.input.vim_normal.get() {
                    self.input.handle_key(key);
                    mark_dirty();
                    return;
                }

                // Handle regular character input (not captured by keybindings)
                if let Some(ch) = match key.code {
                    crossterm::event::KeyCode::Char(c) => Some(c),
                    crossterm::event::KeyCode::Backspace => {
                        self.input.handle_key(key);
                        let current_text = self.input.get_text();
                        self.autocomplete.update_query(current_text, &self.skill_items);
                        mark_dirty();
                        None
                    }
                    _ => {
                        self.input.handle_key(key);
                        mark_dirty();
                        None
                    }
                } {
                    // Insert character
                    let row = self.input.cursor_row.get();
                    let col = self.input.cursor_col.get();
                    self.input.lines.update(|lines| {
                        if let Some(line) = lines.get_mut(row) {
                            let byte_idx = line.char_indices()
                                .nth(col)
                                .map(|(b, _)| b)
                                .unwrap_or(line.len());
                            line.insert(byte_idx, ch);
                        }
                    });
                    self.input.cursor_col.update(|c| *c += 1);
                    let current_text = self.input.get_text();
                    self.autocomplete.update_query(current_text, &self.skill_items);
                    mark_dirty();
                }
            }
            AppMode::Settings => {
                use crossterm::event::KeyCode;
                if self.settings.filter_active {
                    match key.code {
                        KeyCode::Esc => { self.settings.toggle_filter(); mark_dirty(); }
                        KeyCode::Enter => { self.settings.toggle_filter(); mark_dirty(); }
                        KeyCode::Backspace => { self.settings.filter_pop(); mark_dirty(); }
                        KeyCode::Char(ch) => { self.settings.filter_push(ch); mark_dirty(); }
                        _ => {}
                    }
                } else {
                    match key.code {
                        KeyCode::Esc | KeyCode::Char('q') => {
                            if self.settings.dirty {
                                self.settings.persist();
                                self.settings.dirty = false;
                            }
                            self.mode = AppMode::Input;
                            mark_dirty();
                        }
                        KeyCode::Up | KeyCode::Char('k') => { self.settings.select_up(); mark_dirty(); }
                        KeyCode::Down | KeyCode::Char('j') => { self.settings.select_down(); mark_dirty(); }
                        KeyCode::Char('/') => { self.settings.toggle_filter(); mark_dirty(); }
                        KeyCode::Char(' ') => {
                            // JS: space = toggle/accept selected setting
                            if let Some((key, value)) = self.settings.toggle_selected() {
                                // Propagate live changes to the agent loop.
                                match key.as_str() {
                                    "effortLevel" => {
                                        self.effort_level = Some(value.clone());
                                        let _ = self.user_tx.send(UserMessage::Control(
                                            ControlCommand::ChangeEffort(value),
                                        ));
                                    }
                                    "fastMode" => {
                                        let enabled = value == "on";
                                        self.fast_mode = enabled;
                                        self.status.fast_mode = enabled;
                                        let _ = self.user_tx.send(UserMessage::Control(
                                            ControlCommand::ToggleFastMode(enabled),
                                        ));
                                    }
                                    _ => {}
                                }
                            }
                            mark_dirty();
                        }
                        KeyCode::Enter => {
                            // JS: enter = confirm and close settings
                            if self.settings.dirty {
                                self.settings.persist();
                                self.settings.dirty = false;
                            }
                            self.mode = AppMode::Input;
                            mark_dirty();
                        }
                        _ => {}
                    }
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
                            self.apply_theme(theme);
                        }
                        self.mode = AppMode::Input; mark_dirty();
                    }
                    _ => {}
                }
            }
            // HistorySearch: ctrl+r=next, esc/tab=accept, enter=execute
            AppMode::HistorySearch => {
                match key.code {
                    KeyCode::Char('r') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        self.history_search.select_down();
                        mark_dirty();
                    }
                    KeyCode::Esc | KeyCode::Tab => {
                        // Accept: put text in input, don't submit
                        if let Some(text) = self.history_search.confirm() {
                            self.input.set_text(&text);
                        }
                        self.mode = AppMode::Input; mark_dirty();
                    }
                    KeyCode::Enter => {
                        // Execute: put in input and submit
                        if let Some(text) = self.history_search.confirm() {
                            self.mode = AppMode::Input;
                            self.input.push_history(text.clone());
                            self.input.clear();
                            self.autocomplete.clear();
                            self.submit_input(text);
                        } else {
                            self.mode = AppMode::Input;
                        }
                        mark_dirty();
                    }
                    KeyCode::Up => { self.history_search.select_up(); mark_dirty(); }
                    KeyCode::Down => { self.history_search.select_down(); mark_dirty(); }
                    KeyCode::Char(c) if key.modifiers == KeyModifiers::NONE || key.modifiers == KeyModifiers::SHIFT => {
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
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => { self.mode = AppMode::Input; mark_dirty(); }
                    KeyCode::Char('t') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        self.mode = AppMode::Input; mark_dirty();
                    }
                    KeyCode::Up | KeyCode::Char('k') => { self.todo_panel.select_up(); mark_dirty(); }
                    KeyCode::Down | KeyCode::Char('j') => { self.todo_panel.select_down(); mark_dirty(); }
                    KeyCode::Char(' ') | KeyCode::Enter => {
                        self.todo_panel.toggle_selected(); mark_dirty();
                    }
                    KeyCode::Char('a') => {
                        self.todo_panel.add_item("New task".to_string()); mark_dirty();
                    }
                    KeyCode::Char('d') | KeyCode::Delete => {
                        self.todo_panel.delete_selected(); mark_dirty();
                    }
                    _ => {}
                }
            }
            AppMode::DiffDialog => {
                match key.code {
                    KeyCode::Char('y') | KeyCode::Enter => {
                        let _ = self.user_tx.send(UserMessage::DiffResponse(true));
                        self.mode = AppMode::Input; mark_dirty();
                    }
                    KeyCode::Char('n') => {
                        let _ = self.user_tx.send(UserMessage::DiffResponse(false));
                        self.mode = AppMode::Input; mark_dirty();
                    }
                    KeyCode::Esc => {
                        let _ = self.user_tx.send(UserMessage::DiffResponse(false));
                        self.mode = AppMode::Input; mark_dirty();
                    }
                    KeyCode::Up | KeyCode::Char('k') => { self.diff_dialog.scroll_up(); mark_dirty(); }
                    KeyCode::Down | KeyCode::Char('j') => { self.diff_dialog.scroll_down(); mark_dirty(); }
                    KeyCode::PageUp => { self.diff_dialog.page_up(20); mark_dirty(); }
                    KeyCode::PageDown => { self.diff_dialog.page_down(20); mark_dirty(); }
                    KeyCode::Char('q') => {
                        self.mode = AppMode::Input; mark_dirty();
                    }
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
                        // Agent is still running — return to ToolExecution so new input is queued.
                        self.mode = AppMode::ToolExecution; mark_dirty();
                    }
                    KeyCode::Char('a') | KeyCode::Char('A') => {
                        if let Some(tool_id) = self.pending_tool_id.get() {
                            let _ = self.permission_tx.send((tool_id, PermissionResponse::AllowAlways));
                        }
                        self.pending_tool_id.set(None);
                        self.mode = AppMode::ToolExecution; mark_dirty();
                    }
                    KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                        if let Some(tool_id) = self.pending_tool_id.get() {
                            let _ = self.permission_tx.send((tool_id, PermissionResponse::Deny));
                        }
                        self.pending_tool_id.set(None);
                        self.mode = AppMode::ToolExecution; mark_dirty();
                    }
                    KeyCode::Char('d') | KeyCode::Char('D') => {
                        if let Some(tool_id) = self.pending_tool_id.get() {
                            let _ = self.permission_tx.send((tool_id, PermissionResponse::DenyAlways));
                        }
                        self.pending_tool_id.set(None);
                        self.mode = AppMode::ToolExecution; mark_dirty();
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
                    KeyCode::BackTab => {
                        self.permission.selected = (self.permission.selected + 3) % 4;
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
                        self.mode = AppMode::ToolExecution; mark_dirty();
                    }
                    KeyCode::Char('e') if key.modifiers.contains(crossterm::event::KeyModifiers::CONTROL) => {
                        self.permission.toggle_explanation();
                        mark_dirty();
                    }
                    _ => {}
                }
            }
            AppMode::Transcript => {
                use crossterm::event::KeyCode;
                match key.code {
                    KeyCode::Esc => { self.mode = AppMode::Input; mark_dirty(); }
                    KeyCode::Char('o') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        self.mode = AppMode::Input; mark_dirty();
                    }
                    KeyCode::Up | KeyCode::Char('k') => { self.transcript.scroll_up(); mark_dirty(); }
                    KeyCode::Down | KeyCode::Char('j') => { self.transcript.scroll_down(); mark_dirty(); }
                    _ => {}
                }
            }
            AppMode::UserQuestionPrompt => {
                use crossterm::event::KeyCode;
                match key.code {
                    KeyCode::Enter => {
                        let text = self.input.get_text();
                        let answer = format!("__user_question_answer:{}", text);
                        let _ = self.user_tx.send(UserMessage::Prompt(answer));
                        self.input.clear();
                        self.mode = AppMode::Input;
                        mark_dirty();
                    }
                    KeyCode::Esc => {
                        self.input.clear();
                        self.mode = AppMode::Input;
                        mark_dirty();
                    }
                    KeyCode::Backspace => {
                        self.input.handle_key(key);
                        mark_dirty();
                    }
                    KeyCode::Char(c) => {
                        let row = self.input.cursor_row.get();
                        let col = self.input.cursor_col.get();
                        self.input.lines.update(|lines| {
                            if let Some(line) = lines.get_mut(row) {
                                let byte_idx = line.char_indices()
                                    .nth(col)
                                    .map(|(b, _)| b)
                                    .unwrap_or(line.len());
                                line.insert(byte_idx, c);
                            }
                        });
                        self.input.cursor_col.update(|c| *c += 1);
                        mark_dirty();
                    }
                    _ => {
                        self.input.handle_key(key);
                        mark_dirty();
                    }
                }
            }
            AppMode::Elicitation => {
                use crossterm::event::KeyCode;
                match key.code {
                    KeyCode::Esc => {
                        self.elicitation.cancel();
                        self.mode = AppMode::Input;
                        mark_dirty();
                    }
                    KeyCode::Enter => {
                        self.elicitation.submit();
                        self.mode = AppMode::Input;
                        mark_dirty();
                    }
                    KeyCode::Tab => {
                        if key.modifiers.contains(KeyModifiers::SHIFT) {
                            self.elicitation.prev_field();
                        } else {
                            self.elicitation.next_field();
                        }
                        mark_dirty();
                    }
                    KeyCode::BackTab => {
                        self.elicitation.prev_field();
                        mark_dirty();
                    }
                    KeyCode::Char(' ') => {
                        // Space toggles checkboxes, cycles selects
                        match self.elicitation.form_fields.get(self.elicitation.selected_field) {
                            Some(crate::components::overlays::elicitation::FormField::Checkbox { .. }) => {
                                self.elicitation.toggle_checkbox();
                            }
                            Some(crate::components::overlays::elicitation::FormField::Select { .. }) => {
                                self.elicitation.cycle_select();
                            }
                            Some(crate::components::overlays::elicitation::FormField::TextInput { .. }) => {
                                self.elicitation.push_char(' ');
                            }
                            None => {}
                        }
                        mark_dirty();
                    }
                    KeyCode::Backspace => {
                        self.elicitation.pop_char();
                        mark_dirty();
                    }
                    KeyCode::Left => {
                        // For select fields, cycle backward (reuse cycle for simplicity)
                        if let Some(crate::components::overlays::elicitation::FormField::Select { options, selected, .. }) =
                            self.elicitation.form_fields.get_mut(self.elicitation.selected_field)
                        {
                            if !options.is_empty() {
                                if *selected == 0 {
                                    *selected = options.len() - 1;
                                } else {
                                    *selected -= 1;
                                }
                            }
                            mark_dirty();
                        }
                    }
                    KeyCode::Right => {
                        if let Some(crate::components::overlays::elicitation::FormField::Select { .. }) =
                            self.elicitation.form_fields.get(self.elicitation.selected_field)
                        {
                            self.elicitation.cycle_select();
                            mark_dirty();
                        }
                    }
                    KeyCode::Up => {
                        self.elicitation.prev_field();
                        mark_dirty();
                    }
                    KeyCode::Down => {
                        self.elicitation.next_field();
                        mark_dirty();
                    }
                    KeyCode::Char(c) => {
                        if self.elicitation.is_text_input_focused() {
                            self.elicitation.push_char(c);
                            mark_dirty();
                        }
                    }
                    _ => {}
                }
            }
            AppMode::MessageSelector => {
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => {
                        self.message_selector_index = self.message_selector_index.saturating_sub(1);
                        mark_dirty();
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        if self.message_selector_index + 1 < self.message_selector_items.len() {
                            self.message_selector_index += 1;
                        }
                        mark_dirty();
                    }
                    KeyCode::Enter => {
                        if let Some((uuid, _, _)) = self.message_selector_items.get(self.message_selector_index) {
                            let uuid = uuid.clone();
                            let _ = self.user_tx.send(UserMessage::Control(ControlCommand::RewindConversation(uuid)));
                            self.active_tab_mut().output.push(Message::System("Conversation rewound.".to_string()));
                        }
                        self.mode = AppMode::Input;
                        mark_dirty();
                    }
                    KeyCode::Esc => {
                        self.mode = AppMode::Input;
                        mark_dirty();
                    }
                    _ => {}
                }
                return;
            }
            AppMode::PluginDialog => {
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => {
                        self.plugin_selected = self.plugin_selected.saturating_sub(1);
                        mark_dirty();
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        if self.plugin_selected + 1 < self.plugin_list.len() {
                            self.plugin_selected += 1;
                        }
                        mark_dirty();
                    }
                    KeyCode::Char(' ') => {
                        let idx = self.plugin_selected;
                        let msg = if let Some(p) = self.plugin_list.get_mut(idx) {
                            p.1 = !p.1;
                            let state = if p.1 { "enabled" } else { "disabled" };
                            Some(format!("Plugin '{}' {}", p.0, state))
                        } else {
                            None
                        };
                        if let Some(msg) = msg {
                            self.active_tab_mut().output.push(Message::System(msg));
                        }
                        mark_dirty();
                    }
                    KeyCode::Esc => {
                        self.mode = AppMode::Input;
                        mark_dirty();
                    }
                    _ => {}
                }
                return;
            }
            // Streaming/ToolExecution: input is always live — user can type and
            // queue the next request. Scroll keys and Esc (abort) still work.
            AppMode::Streaming | AppMode::ToolExecution => {
                // Check ctrl+key combos FIRST before falling into Char(c) input
                if key.modifiers.contains(KeyModifiers::CONTROL) {
                    match key.code {
                        KeyCode::Char('b') => {
                            // ctrl+b: background the current task (JS: task:background)
                            self.active_tab_mut().output.push(Message::System("Task moved to background.".to_string()));
                            self.background_notify.notify_one();
                            self.bg_panel_active = true;
                            self.selected_agent_idx = 0;
                            self.return_to_input();
                            return;
                        }
                        KeyCode::Char('f') => {
                            // ctrl+f: kill all agents
                            self.handle_action(Action::KillAgents);
                            return;
                        }
                        _ => {} // fall through to other streaming handlers
                    }
                }

                match key.code {
                    KeyCode::Esc => {
                        self.abort_flag.store(true, Ordering::Release);
                        self.queued_inputs.clear();
                        self.return_to_input();
                    }
                    KeyCode::Enter => {
                        let text = self.input.get_text();
                        if !text.trim().is_empty() {
                            self.input.push_history(text.clone());
                            self.input.clear();
                            self.autocomplete.clear();
                            self.submit_input(text);
                        }
                        mark_dirty();
                    }
                    KeyCode::Backspace => {
                        self.input.handle_key(key);
                        mark_dirty();
                    }
                    // Only type non-ctrl chars into input during streaming
                    KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                        let row = self.input.cursor_row.get();
                        let col = self.input.cursor_col.get();
                        self.input.lines.update(|lines| {
                            if let Some(line) = lines.get_mut(row) {
                                let byte_idx = line.char_indices()
                                    .nth(col)
                                    .map(|(b, _)| b)
                                    .unwrap_or(line.len());
                                line.insert(byte_idx, c);
                            }
                        });
                        self.input.cursor_col.update(|c| *c += 1);
                        mark_dirty();
                    }
                    _ => { self.input.handle_key(key); mark_dirty(); }
                }
            }
            _ => {}
        }
    }

    fn handle_mouse(&mut self, _mouse: MouseEvent) {
        // Mouse events not captured — terminal handles scroll natively.
    }
    
    fn handle_action(&mut self, action: Action) {
        match action {
            Action::Submit => {
                let text = self.input.get_text();
                if !text.trim().is_empty() {
                    self.input.push_history(text.clone());
                    self.input.clear();
                    self.autocomplete.clear();
                    self.submit_input(text);
                }
                mark_dirty();
            }
            Action::NewLine => {
                self.input.save_undo();
                self.input.lines.update(|lines| {
                    let row = self.input.cursor_row.get();
                    let col = self.input.cursor_col.get();
                    if let Some(line) = lines.get_mut(row) {
                        let byte_idx = line.char_indices()
                            .nth(col)
                            .map(|(b, _)| b)
                            .unwrap_or(line.len());
                        let rest = line[byte_idx..].to_string();
                        line.truncate(byte_idx);
                        lines.insert(row + 1, rest);
                    }
                });
                self.input.cursor_row.update(|r| *r += 1);
                self.input.cursor_col.set(0);
                mark_dirty();
            }
            Action::HistoryPrev => {
                // Navigate history up
                let history = self.input.history.get();
                if !history.is_empty() {
                    let idx = self.input.history_idx.get();
                    let new_idx = match idx {
                        None => Some(history.len().saturating_sub(1)),
                        Some(0) => Some(0),
                        Some(i) => Some(i - 1),
                    };
                    if let Some(i) = new_idx {
                        if let Some(entry) = history.get(i) {
                            self.input.set_text(entry);
                            self.input.history_idx.set(new_idx);
                        }
                    }
                }
                mark_dirty();
            }
            Action::HistoryNext => {
                let history = self.input.history.get();
                if let Some(idx) = self.input.history_idx.get() {
                    if idx + 1 < history.len() {
                        let new_idx = idx + 1;
                        if let Some(entry) = history.get(new_idx) {
                            self.input.set_text(entry);
                            self.input.history_idx.set(Some(new_idx));
                        }
                    } else {
                        self.input.clear();
                        self.input.history_idx.set(None);
                    }
                }
                mark_dirty();
            }
            Action::ThemePickerOpen => { self.mode = AppMode::ThemePicker; mark_dirty(); }
            Action::ModelPicker => { self.mode = AppMode::ModelPicker; mark_dirty(); }
            Action::HistorySearchOpen => {
                self.history_search.history = self.input.history.get();
                self.history_search.query.clear();
                self.history_search.matches.clear();
                self.history_search.selected = 0;
                self.mode = AppMode::HistorySearch; mark_dirty();
            }
            Action::ToggleTodos => {
                if self.mode == AppMode::TodoPanel {
                    self.mode = AppMode::Input;
                } else {
                    self.mode = AppMode::TodoPanel;
                }
                mark_dirty();
            }
            Action::Quit | Action::Exit => { self.should_quit.set(true); }
            Action::ScrollUp | Action::ScrollDown | Action::ScrollToTop | Action::ScrollToBottom => {}
            Action::AbortStreaming => {
                self.abort_flag.store(true, Ordering::Release);
                self.mode = AppMode::Input; mark_dirty();
            }
            Action::Cancel | Action::CloseOverlay => {
                if self.vim_mode {
                    // In vim mode, Esc enters normal mode (don't clear input)
                    self.input.vim_normal.set(true);
                } else {
                    // JS: chat:cancel clears the current input text
                    self.input.clear();
                    self.autocomplete.clear();
                }
                mark_dirty();
            }
            Action::Stash => {
                self.input.stash_toggle();
                mark_dirty();
            }
            Action::TextUndo => {
                self.input.undo();
                mark_dirty();
            }
            Action::TextRedo => {
                self.input.redo();
                mark_dirty();
            }
            Action::ExternalEditor => {
                self.pending_editor = true;
                mark_dirty();
            }
            Action::ToggleTranscript => {
                // Suspend TUI, print conversation to stdout, wait for Enter, resume.
                let _ = Self::teardown_terminal();
                let messages = self.active_tab().output.messages.get();
                for msg in messages.iter() {
                    match msg {
                        Message::User(text) => println!("> {}", text),
                        Message::Assistant(text) | Message::AssistantStreaming(text) => println!("{}", text),
                        Message::System(text) => println!("{}", text),
                        Message::Error(text) => println!("ERROR: {}", text),
                        Message::Thinking { text, .. } => println!("(thinking) {}", text),
                        Message::ToolUse { tool_name, description, .. } => {
                            println!("[Tool: {}] {}", tool_name, description)
                        }
                        Message::ToolResult { output, .. } => {
                            println!("{}", output)
                        }
                        Message::PermissionPrompt { tool_name, .. } => {
                            println!("[Permission: {}]", tool_name)
                        }
                        Message::Image { .. } | Message::Separator => {}
                    }
                }
                println!("---");
                println!("Press Enter to return...");
                let mut line = String::new();
                stdin().read_line(&mut line).ok();
                let _ = Self::setup_terminal();
                self.mode = AppMode::Input;
                mark_dirty();
            }
            Action::Paste => {
                self.handle_clipboard_paste();
                mark_dirty();
            }
            Action::ToggleBrief => {
                self.brief_mode = !self.brief_mode;
                self.status.brief_mode = self.brief_mode;
                let _ = self.user_tx.send(UserMessage::Control(ControlCommand::SetBriefMode(self.brief_mode)));
                let state = if self.brief_mode { "ON" } else { "OFF" };
                self.active_tab_mut().output.push(Message::System(format!("Brief mode {}", state)));
                self.fire_config_change("brief_mode", state);
                mark_dirty();
            }
            Action::FastMode => {
                self.fast_mode = !self.fast_mode;
                self.status.fast_mode = self.fast_mode;
                let _ = self.user_tx.send(UserMessage::Control(
                    ControlCommand::ToggleFastMode(self.fast_mode),
                ));
                let state = if self.fast_mode { "ON" } else { "OFF" };
                self.active_tab_mut().output.push(Message::System(format!("Fast mode {}", state)));
                self.fire_config_change("fast_mode", state);
                mark_dirty();
            }
            Action::ThinkingToggle => {
                self.thinking_enabled = !self.thinking_enabled;
                let state = if self.thinking_enabled { "ON" } else { "OFF" };
                self.active_tab_mut().output.push(Message::System(format!("Thinking display {}", state)));
                mark_dirty();
            }
            Action::CopyLastResponse => {
                let messages = self.active_tab_mut().output.messages.get();
                let last_assistant = messages.iter().rev().find_map(|m| match m {
                    Message::Assistant(text) => Some(text.clone()),
                    _ => None,
                });
                if let Some(text) = last_assistant {
                    if let Ok(mut clipboard) = arboard::Clipboard::new() {
                        let _ = clipboard.set_text(&text);
                        self.active_tab_mut().output.push(Message::System("Copied last response to clipboard".to_string()));
                    } else {
                        self.active_tab_mut().output.push(Message::System("Failed to access clipboard".to_string()));
                    }
                } else {
                    self.active_tab_mut().output.push(Message::System("No assistant response to copy".to_string()));
                }
                mark_dirty();
            }
            Action::KillAgents => {
                self.abort_flag.store(true, Ordering::Release);
                // Mark all swarm agents as failed
                for agent in &mut self.swarm_agents {
                    agent.status = crate::events::SwarmAgentState::Failed;
                }
                self.bg_panel_active = false;
                self.active_tab_mut().output.push(Message::System("Agents killed".to_string()));
                self.queued_inputs.clear();
                self.return_to_input();
            }
            Action::ToggleVimMode => {
                self.vim_mode = !self.vim_mode;
                self.input.vim_mode = self.vim_mode;
                self.input.vim_normal.set(self.vim_mode);
                let state = if self.vim_mode { "ON" } else { "OFF" };
                self.active_tab_mut().output.push(Message::System(format!("Vim mode {}", state)));
                mark_dirty();
            }
            Action::Compact => {
                let _ = self.user_tx.send(UserMessage::Control(ControlCommand::CompactConversation(None)));
                self.active_tab_mut().output.push(Message::System("Compacting conversation...".to_string()));
                mark_dirty();
            }
            Action::ToggleCopyMode => {
                // Collect visible output as plain text and copy to clipboard.
                let msgs = self.active_tab_mut().output.messages.get();
                let text: String = msgs
                    .iter()
                    .filter_map(|m| match m {
                        Message::User(t) | Message::Assistant(t)
                        | Message::AssistantStreaming(t) | Message::Error(t)
                        | Message::System(t) => Some(t.as_str()),
                        Message::ToolResult { output, .. } => Some(output.as_str()),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                let line_count = text.lines().count();
                match arboard::Clipboard::new() {
                    Ok(mut cb) => match cb.set_text(&text) {
                        Ok(_) => self.active_tab_mut().output.push(Message::System(
                            format!("Copied {} lines to clipboard.", line_count),
                        )),
                        Err(e) => self.active_tab_mut().output.push(Message::System(
                            format!("Clipboard write failed: {}", e),
                        )),
                    },
                    Err(e) => self.active_tab_mut().output.push(Message::System(
                        format!("Clipboard unavailable: {}", e),
                    )),
                }
                mark_dirty();
            }
            Action::HelpToggle => {
                // Toggle help: if already showing help overlay, dismiss it; otherwise show it.
                if self.help_visible {
                    self.help_visible = false;
                } else {
                    self.help_visible = true;
                }
                mark_dirty();
            }
            Action::Undo => {
                // Build message list from output messages for selection.
                let msgs = self.active_tab().output.messages.get();
                self.message_selector_items = msgs.iter().enumerate().filter_map(|(i, msg)| {
                    match msg {
                        Message::User(text) => {
                            let preview = if text.len() > 60 {
                                format!("{}...", &text[..text.char_indices().nth(60).map(|(i,_)|i).unwrap_or(text.len())])
                            } else { text.clone() };
                            Some((format!("msg-{}", i), "You".to_string(), preview))
                        }
                        Message::Assistant(text) => {
                            let preview = if text.len() > 60 {
                                format!("{}...", &text[..text.char_indices().nth(60).map(|(i,_)|i).unwrap_or(text.len())])
                            } else { text.clone() };
                            Some((format!("msg-{}", i), "Assistant".to_string(), preview))
                        }
                        _ => None,
                    }
                }).collect();
                if self.message_selector_items.is_empty() {
                    self.active_tab_mut().output.push(Message::System("No messages to rewind to.".to_string()));
                } else {
                    self.message_selector_index = self.message_selector_items.len().saturating_sub(1);
                    self.mode = AppMode::MessageSelector;
                }
                mark_dirty();
            }
            Action::PushToTalk => {
                if !self.voice_hint_shown {
                    self.voice_hint_shown = true;
                    self.active_tab_mut().output.push(Message::System(
                        "Voice input requires the cpal audio feature and an STT endpoint. \
                         Type your message instead.".to_string(),
                    ));
                    mark_dirty();
                }
            }
            Action::AttachFile => {
                self.active_tab_mut().output.push(Message::System(
                    "Use /attach <path> to attach an image file, or Ctrl+V to paste an image from the clipboard.".to_string()
                ));
                mark_dirty();
            }
            Action::RemoveAttachment => {
                self.active_tab_mut().output.push(Message::System("No attachments to remove".to_string()));
                mark_dirty();
            }
            Action::ExpandLastSubMessage => {
                if !self.active_tab_mut().output.expand_last_sub_message() {
                    self.active_tab_mut().output.push(Message::System(
                        "No sub-agent message to expand.".to_string(),
                    ));
                }
                mark_dirty();
            }
            Action::TabNext | Action::TabPrev => {
                let n = self.tabs.len();
                if let Action::TabNext = action {
                    if self.active_tab + 1 >= n {
                        // Create a new tab at the end with empty conversation state.
                        let new_label = (n + 1).to_string();
                        self.tabs.push(ConversationTab::new(new_label));
                        self.active_tab = n;
                    } else {
                        self.active_tab += 1;
                    }
                } else if self.active_tab > 0 {
                    self.active_tab -= 1;
                }
                let tab_msg = format!("Tab {}/{}", self.active_tab + 1, self.tabs.len());
                self.active_tab_mut().output.push(Message::System(tab_msg));
                mark_dirty();
            }
            Action::CycleMode => {
                // Cycle: default → plan → auto → accept-edits → dont-ask → bypass-permissions → default
                let next = match self.permission_mode.as_str() {
                    "default" => "plan",
                    "plan" => "auto",
                    "auto" => "accept-edits",
                    "accept-edits" => "dont-ask",
                    "dont-ask" => "bypass-permissions",
                    _ => "default",
                };
                self.permission_mode = next.to_string();
                let label = match next {
                    "plan" => "Plan (read-only)",
                    "auto" => "Auto (automatically review and modify files)",
                    "accept-edits" => "Accept Edits (file edits auto-approved)",
                    "dont-ask" => "Don't Ask (automatically refuse everything that needs asking)",
                    "bypass-permissions" => "Bypass (all permission checks skipped)",
                    _ => "Default (ask before modifying files/running shell)",
                };
                self.active_tab_mut().output.push(Message::System(format!("Permission mode: {}", label)));
                let _ = self.user_tx.send(UserMessage::Control(
                    ControlCommand::ChangePermissionMode(next.to_string()),
                ));
                mark_dirty();
            }
            Action::CancelQueued => {
                if !self.queued_inputs.is_empty() {
                    self.queued_inputs.pop();
                    mark_dirty();
                }
            }
            Action::BackgroundTask => {
                if self.mode == AppMode::Streaming || self.mode == AppMode::ToolExecution {
                    // Background the current streaming task
                    self.active_tab_mut().output.push(Message::System("Task moved to background.".to_string()));
                    self.background_notify.notify_one();
                    self.bg_panel_active = true;
                    self.selected_agent_idx = 0;
                    self.return_to_input();
                } else if self.mode == AppMode::Input {
                    // Toggle the background tasks panel (view existing tasks)
                    let has_items = !self.bg_tasks.is_empty() || !self.swarm_agents.is_empty();
                    if has_items {
                        self.bg_panel_active = !self.bg_panel_active;
                        self.selected_agent_idx = 0;
                        mark_dirty();
                    }
                }
            }
            // These are handled in mode-specific key handlers, not via handle_action
            Action::AddTodo | Action::DeleteTodo | Action::ToggleStatus => {}
            Action::SelectUp | Action::SelectDown | Action::SelectConfirm => {}
            Action::AllowPermission | Action::DenyPermission | Action::AllowAlways | Action::DenyAlways => {}
            // Remaining actions that are already handled above or have no additional behavior
            Action::ToggleExplanation | Action::ToggleThinking => {}
            Action::ToggleBackgroundPanel => {
                self.bg_panel_force_visible = !self.bg_panel_force_visible;
                mark_dirty();
            }
            Action::ImagePaste => {
                self.handle_clipboard_paste();
                mark_dirty();
            }
            Action::ToggleTeammatePreview => {
                self.teammate_preview_visible = !self.teammate_preview_visible;
                mark_dirty();
            }
        }
    }
    
    fn handle_agent_event(&mut self, evt: AgentEvent) {
        match evt {
            AgentEvent::AssistantText(chunk) => {
                // Compute TTFT on the first text chunk after streaming starts.
                // Peek (don't take) so streaming_started stays alive for elapsed tracking.
                if self.status.ttft_ms.is_none() {
                    if let Some(started) = self.status.streaming_started {
                        let ms = started.elapsed().as_millis() as u64;
                        self.status.ttft_ms = Some(ms);
                        // Show TTFT for ~3 seconds (90 ticks at 33ms).
                        self.status.ttft_display_ticks = 90;
                    }
                }
                self.mode = AppMode::Streaming; mark_dirty();
                // Pick verb once at first text chunk if not already set (e.g. no preceding ToolUse).
                if self.status.streaming_started.is_none() {
                    self.status.streaming_started = Some(std::time::Instant::now());
                }
                self.pick_turn_verb();
                self.active_tab_mut().output.append_assistant_text(&chunk);
                self.status.is_busy = true;
            }
            AgentEvent::AssistantDone => {
                self.active_tab_mut().output.finalize_assistant();
                // Capture elapsed before return_to_input clears streaming_started.
                let elapsed_secs = self.status.streaming_started
                    .map(|t| t.elapsed().as_secs())
                    .unwrap_or(0);
                let elapsed_str = if elapsed_secs >= 3600 {
                    format!("{}h {}m {}s", elapsed_secs / 3600, (elapsed_secs % 3600) / 60, elapsed_secs % 60)
                } else if elapsed_secs >= 60 {
                    format!("{}m {}s", elapsed_secs / 60, elapsed_secs % 60)
                } else {
                    format!("{}s", elapsed_secs)
                };
                let past_verb = if self.turn_past_verb.is_empty() { "Worked" } else { &self.turn_past_verb };
                let summary = format!("✻ {} for {}", past_verb, elapsed_str);
                // Defer: only commit to last_run_summary on next Tick if no ToolUse fires first.
                self.summary_pending = Some(summary);
                self.return_to_input();
                if self.notifications_enabled {
                    // Terminal bell
                    let _ = std::io::stdout().write_all(b"\x07");
                    let _ = std::io::stdout().flush();
                    // macOS notification (fire and forget)
                    let _ = std::process::Command::new("osascript")
                        .args(["-e", "display notification \"Claude finished\" with title \"Claude Code\""])
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn();
                }
            }
            AgentEvent::Thinking { text } => {
                self.active_tab_mut().output.push(Message::Thinking { text, collapsed: false });
                mark_dirty();
            }
            AgentEvent::ToolUse { tool_id, tool_name, description, input_json } => {
                // Sync todo panel when the agent calls TodoWrite.
                if tool_name == "TodoWrite" {
                    if let Some(ref json_str) = input_json {
                        self.todo_panel.sync_from_json(json_str);
                    }
                }
                self.mode = AppMode::ToolExecution; mark_dirty();
                // Cancel any done summary — more work is coming.
                self.summary_pending = None;
                self.last_run_summary = None;
                self.active_tab_mut().output.push(Message::ToolUse {
                    tool_id,
                    tool_name,
                    description,
                    input_json,
                    status: ToolStatus::Running,
                });
                self.status.is_busy = true;
                if self.status.streaming_started.is_none() {
                    self.status.streaming_started = Some(std::time::Instant::now());
                    self.pick_turn_verb();
                }
            }
            AgentEvent::ToolResult { tool_id, tool_name, output, is_error } => {
                // Parse TaskList results to populate the below-spinner task panel.
                if tool_name == "TaskList" && !is_error {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&output) {
                        let arr = val.as_array()
                            .cloned()
                            .or_else(|| val.get("tasks").and_then(|t| t.as_array()).cloned())
                            .unwrap_or_default();
                        let items: Vec<TaskItem> = arr.iter().filter_map(|t| {
                            let id = t.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                            let subject = t.get("subject")
                                .or_else(|| t.get("title"))
                                .and_then(|v| v.as_str())
                                .unwrap_or("(untitled)")
                                .to_string();
                            let status_str = t.get("status").and_then(|v| v.as_str()).unwrap_or("pending");
                            let status = match status_str {
                                "in_progress" | "working" | "running" => TaskItemStatus::InProgress,
                                "completed" | "done" => TaskItemStatus::Completed,
                                _ => TaskItemStatus::Pending,
                            };
                            if subject.is_empty() { return None; }
                            Some(TaskItem { id, subject, status })
                        }).collect();
                        self.task_list_items = items;
                        mark_dirty();
                    }
                }
                self.active_tab_mut().output.update_tool_status(&tool_id, if is_error { ToolStatus::Error } else { ToolStatus::Done });
                self.active_tab_mut().output.push(Message::ToolResult { tool_id, tool_name, output, is_error, expanded: false });
            }
            AgentEvent::PermissionRequest { tool_id, tool_name, description, command, file_path } => {
                self.pending_tool_id.set(Some(tool_id.clone()));
                self.permission = PermissionState::new(tool_id.clone(), tool_name.clone(), description.clone(), command.clone(), file_path.clone());
                // Push inline permission message into the output stream.
                self.active_tab_mut().output.push(Message::PermissionPrompt {
                    tool_name,
                    description,
                    command,
                    file_path,
                });
                self.mode = AppMode::PermissionPrompt; mark_dirty();
            }
            AgentEvent::UsageUpdate { input_tokens, output_tokens, cost_usd } => {
                // Compute per-turn deltas before updating cumulative counts.
                self.status.delta_in = input_tokens.saturating_sub(self.status.prev_tokens_in);
                self.status.delta_out = output_tokens.saturating_sub(self.status.prev_tokens_out);
                self.status.prev_tokens_in = input_tokens;
                self.status.prev_tokens_out = output_tokens;
                self.status.tokens_in = input_tokens;
                self.status.tokens_out = output_tokens;
                self.status.cost_usd = cost_usd;
                // Accumulate context tokens across all turns for context window % tracking.
                self.context_tokens = self.context_tokens
                    .saturating_add(self.status.delta_in)
                    .saturating_add(self.status.delta_out);
                // Estimate context window usage (200k tokens for most models)
                let max_context: u64 = 200_000;
                let total = input_tokens.saturating_add(output_tokens);
                self.status.context_usage_percent =
                    (total as f32 / max_context as f32 * 100.0).min(100.0);
            }
            AgentEvent::ModelInfo(model) => {
                self.status.model = model.clone();
                self.model_picker.current = model;
            }
            AgentEvent::Error(e) => {
                self.active_tab_mut().output.push(Message::Error(e));
                // Clear queue on error — don't auto-replay queued messages after failure.
                self.queued_inputs.clear();
                self.return_to_input();
            }
            AgentEvent::Image { media_type, data } => {
                self.active_tab_mut().output.push(Message::Image { media_type, data });
            }
            AgentEvent::FileEditProposal { file_path, old_content, new_content } => {
                self.diff_dialog.file_path = file_path;
                self.diff_dialog.old_content = old_content;
                self.diff_dialog.new_content = new_content;
                self.diff_dialog.scroll = 0;
                self.diff_dialog.recompute();
                self.mode = AppMode::DiffDialog; mark_dirty();
            }
            AgentEvent::UserQuestionRequest { question, .. } => {
                self.active_tab_mut().output.push(Message::System(question));
                self.mode = AppMode::UserQuestionPrompt; mark_dirty();
            }
            AgentEvent::DiffResponse(_) => {}
            AgentEvent::SwarmStatus { agents } => {
                self.swarm_agents = agents;
                self.status.agent_count = self.swarm_agents.len();
                mark_dirty();
            }
            AgentEvent::SwarmAgentUpdate { agent_id, name, status, tool_uses, tokens, last_action } => {
                if let Some(entry) = self.swarm_agents.iter_mut().find(|a| a.name == agent_id || a.name == name) {
                    entry.status = status;
                    entry.tool_uses = tool_uses;
                    entry.tokens = tokens;
                    entry.last_action = last_action;
                } else {
                    use crate::events::SwarmAgentEntry;
                    self.swarm_agents.push(SwarmAgentEntry {
                        name: name.clone(),
                        status,
                        elapsed_secs: 0,
                        tool_uses,
                        tokens,
                        last_action,
                    });
                }
                self.status.agent_count = self.swarm_agents.len();
                mark_dirty();
            }
            AgentEvent::BackgroundTaskUpdate { id, description, task_type, status } => {
                if let Some(entry) = self.bg_tasks.iter_mut().find(|t| t.id == id) {
                    entry.description = description;
                    entry.status = status;
                } else {
                    self.bg_tasks.push(BgTaskEntry {
                        id,
                        description,
                        task_type,
                        status,
                        started_at: std::time::Instant::now(),
                    });
                }
                mark_dirty();
            }
            AgentEvent::HistoryMessage { is_user, text } => {
                if is_user {
                    self.active_tab_mut().output.push(Message::User(text));
                } else {
                    self.active_tab_mut().output.push(Message::Assistant(text));
                }
                mark_dirty();
            }
            AgentEvent::TeammateMessage { from, message } => {
                use crate::events::{TeammateInboxEntry, agent_color_idx};
                self.teammate_inbox.push(TeammateInboxEntry {
                    from: from.clone(),
                    color_idx: agent_color_idx(&from),
                    message,
                    timestamp: std::time::Instant::now(),
                });
                // Cap inbox at 50 entries.
                if self.teammate_inbox.len() > 50 {
                    self.teammate_inbox.remove(0);
                }
                mark_dirty();
            }
        }
    }
    
    /// Apply a theme: update colors, signal, and persist to settings file.
    fn apply_theme(&mut self, theme: Theme) {
        self.theme.set(theme);
        self.colors = theme.colors();
        // Persist to ~/.claude/settings.json
        let config_theme: claude_config::settings::Theme = theme.into();
        let path = claude_config::dirs::settings_file();
        let mut settings = claude_config::settings::Settings::load_from_file(&path)
            .ok()
            .flatten()
            .unwrap_or_default();
        settings.theme = Some(config_theme);
        if let Err(e) = settings.save_to_file(&path) {
            tracing::warn!("failed to persist theme: {e}");
        }
    }

    /// Transition from Streaming/ToolExecution back to Input and drain the
    /// next queued message (if any). Call this whenever the busy state ends —
    /// whether the agent finished, was backgrounded, or was aborted.
    fn return_to_input(&mut self) {
        self.mode = AppMode::Input;
        self.status.is_busy = false;
        self.status.streaming_started = None; // reset for next turn
        // Clear turn verb and task list so next turn picks fresh state.
        self.turn_verb.clear();
        self.turn_past_verb.clear();
        self.task_list_items.clear();
        // Remove terminal bg tasks; keep still-running ones visible.
        self.bg_tasks.retain(|t| t.status.is_running());
        if !self.queued_inputs.is_empty() {
            let next = self.queued_inputs.remove(0);
            self.submit_input(next);
        }
        mark_dirty();
    }

    /// Pick a random spinner verb pair for the current turn (called once at turn start).
    fn pick_turn_verb(&mut self) {
        if !self.turn_verb.is_empty() {
            return; // already picked for this turn
        }
        // Use current time as a simple random seed.
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as usize)
            .unwrap_or(42);
        self.turn_verb = SPINNER_VERBS[seed % SPINNER_VERBS.len()].to_string();
        self.turn_past_verb = PAST_VERBS[(seed / 7) % PAST_VERBS.len()].to_string();
    }

    fn submit_input(&mut self, text: String) {
        self.last_run_summary = None; // clear completion message on new submit
        self.summary_pending = None;
        let mode = self.mode;
        if mode == AppMode::Streaming || mode == AppMode::ToolExecution {
            // Queue the input — it will be sent when the agent finishes.
            self.queued_inputs.push(text);
            mark_dirty();
            return;
        }
        
        if text.starts_with('/') {
            if let Some(cmd) = SlashCommand::parse(&text) {
                match cmd {
                    SlashCommand::Exit => { self.should_quit.set(true); return; }
                    SlashCommand::Help => {
                        self.active_tab_mut().output.push(Message::System(crate::slash::HELP_TEXT.to_string()));
                        return;
                    }
                    SlashCommand::Clear => {
                        self.active_tab_mut().output.messages.set(Vec::new());
                        let _ = self.user_tx.send(UserMessage::Control(ControlCommand::ClearConversation));
                        self.active_tab_mut().output.push(Message::System("Conversation cleared.".to_string()));
                        return;
                    }
                    SlashCommand::Config => { self.mode = AppMode::Settings; mark_dirty(); return; }
                    SlashCommand::Theme => { self.mode = AppMode::ThemePicker; mark_dirty(); return; }
                    SlashCommand::Color(name) => {
                        if let Some(name) = name {
                            let theme = match name.to_lowercase().as_str() {
                                "dark" => Some(Theme::Dark),
                                "light" => Some(Theme::Light),
                                "dark-daltonized" | "dark-high-contrast" => Some(Theme::DarkDaltonized),
                                "light-daltonized" | "light-high-contrast" => Some(Theme::LightDaltonized),
                                "dark-ansi" => Some(Theme::DarkAnsi),
                                "light-ansi" => Some(Theme::LightAnsi),
                                "auto" => Some(Theme::Auto),
                                _ => None,
                            };
                            if let Some(t) = theme {
                                self.apply_theme(t);
                                self.active_tab_mut().output.push(Message::System(format!("Theme set to: {}", name)));
                            } else {
                                self.active_tab_mut().output.push(Message::System(
                                    "Unknown theme. Available: dark, light, dark-daltonized, light-daltonized, dark-ansi, light-ansi, auto".to_string()
                                ));
                            }
                        } else {
                            self.mode = AppMode::ThemePicker; mark_dirty();
                        }
                        return;
                    }
                    SlashCommand::Model(None) => { self.mode = AppMode::ModelPicker; mark_dirty(); return; }
                    SlashCommand::Model(Some(m)) => {
                        self.active_tab_mut().output.push(Message::System(format!("Switching model to: {}", m)));
                        let _ = self.user_tx.send(UserMessage::Control(ControlCommand::ChangeModel(m)));
                        mark_dirty();
                        return;
                    }
                    SlashCommand::Compact(focus) => {
                        let msg = if let Some(ref f) = focus {
                            format!("Compacting conversation (focus: {})...", f)
                        } else {
                            "Compacting conversation...".to_string()
                        };
                        self.active_tab_mut().output.push(Message::System(msg));
                        let _ = self.user_tx.send(UserMessage::Control(ControlCommand::CompactConversation(focus)));
                        mark_dirty();
                        return;
                    }
                    SlashCommand::Resume(id) => {
                        if let Some(id) = id {
                            self.active_tab_mut().output.push(Message::System(format!("Resuming session: {}", id)));
                            let _ = self.user_tx.send(UserMessage::Control(ControlCommand::ResumeSession(id)));
                        } else {
                            self.active_tab_mut().output.push(Message::System(
                                "Usage: /resume <session-id>  -- specify the session ID to resume".to_string()
                            ));
                        }
                        mark_dirty();
                        return;
                    }
                    SlashCommand::Rename(name) => {
                        if let Some(name) = name {
                            self.session_name = Some(name.clone());
                            let _ = self.user_tx.send(UserMessage::Control(ControlCommand::RenameSession(name.clone())));
                            self.active_tab_mut().output.push(Message::System(format!("Session renamed to: {}", name)));
                        } else {
                            self.active_tab_mut().output.push(Message::System(
                                "Usage: /rename <name>  -- give the current session a name".to_string()
                            ));
                        }
                        mark_dirty();
                        return;
                    }
                    SlashCommand::Copy(n) => {
                        let count = n.unwrap_or(1);
                        let messages = self.active_tab_mut().output.messages.get();
                        let assistant_texts: Vec<String> = messages
                            .iter()
                            .rev()
                            .filter_map(|m| match m {
                                Message::Assistant(text) => Some(text.clone()),
                                _ => None,
                            })
                            .take(count)
                            .collect::<Vec<_>>()
                            .into_iter()
                            .rev()
                            .collect();
                        if assistant_texts.is_empty() {
                            self.active_tab_mut().output.push(Message::System("No assistant responses to copy".to_string()));
                        } else {
                            let joined = assistant_texts.join("\n\n");
                            match arboard::Clipboard::new() {
                                Ok(mut clipboard) => {
                                    let _ = clipboard.set_text(&joined);
                                    self.active_tab_mut().output.push(Message::System(
                                        format!("Copied {} response(s) to clipboard", assistant_texts.len()),
                                    ));
                                }
                                Err(_) => {
                                    self.active_tab_mut().output.push(Message::System("Failed to access clipboard".to_string()));
                                }
                            }
                        }
                        return;
                    }
                    SlashCommand::Export(file) => {
                        let messages = self.active_tab_mut().output.messages.get();
                        let formatted: Vec<String> = messages
                            .iter()
                            .filter_map(|m| match m {
                                Message::User(text) => Some(format!("> {}", text)),
                                Message::Assistant(text) => Some(text.clone()),
                                Message::AssistantStreaming(text) => Some(text.clone()),
                                Message::ToolUse { tool_name, description, .. } => {
                                    Some(format!("[Tool: {}] {}", tool_name, description))
                                }
                                Message::ToolResult { output, .. } => Some(output.clone()),
                                Message::System(text) => Some(format!("--- {} ---", text)),
                                Message::Error(text) => Some(format!("ERROR: {}", text)),
                                Message::Thinking { text, .. } => Some(format!("(thinking) {}", text)),
                                Message::PermissionPrompt { tool_name, .. } => {
                                    Some(format!("[Permission: {}]", tool_name))
                                }
                                Message::Image { .. } | Message::Separator => None,
                            })
                            .collect();
                        let content = formatted.join("\n\n");
                        let path = if let Some(f) = file {
                            std::path::PathBuf::from(f)
                        } else {
                            let home = std::env::var("HOME")
                                .map(std::path::PathBuf::from)
                                .unwrap_or_else(|_| std::path::PathBuf::from("."));
                            let dir = home.join(".claude").join("exports");
                            let _ = std::fs::create_dir_all(&dir);
                            let ts = std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_secs();
                            dir.join(format!("conversation-{}.txt", ts))
                        };
                        match std::fs::write(&path, &content) {
                            Ok(_) => {
                                self.active_tab_mut().output.push(Message::System(
                                    format!("Exported conversation to {}", path.display()),
                                ));
                            }
                            Err(e) => {
                                self.active_tab_mut().output.push(Message::Error(
                                    format!("Failed to export: {}", e),
                                ));
                            }
                        }
                        return;
                    }
                    SlashCommand::Cost => {
                        let msg = format!(
                            "Token usage: \u{2191}{} \u{2193}{} | Cost: ${:.4}",
                            self.status.tokens_in,
                            self.status.tokens_out,
                            self.status.cost_usd,
                        );
                        self.active_tab_mut().output.push(Message::System(msg));
                        return;
                    }
                    SlashCommand::Status => {
                        let version = env!("CARGO_PKG_VERSION");
                        let model = &self.status.model;
                        let cwd = std::env::current_dir()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|_| "unknown".to_string());
                        let mem_mode = if self.status.memory_mode.is_empty() {
                            "file"
                        } else {
                            &self.status.memory_mode
                        };
                        let workspace_local = std::env::var("CLAUDERUST_WORKSPACE_LOCAL")
                            .map(|v| v == "true" || v == "1")
                            .unwrap_or(false);
                        let store = if workspace_local {
                            "project-local (.claude/)"
                        } else {
                            "global (~/.claude/projects/)"
                        };
                        let perm = &self.permission_mode;
                        let msg = format!(
                            "Version: {} | Model: {} | Memory: {} | Store: {} | Permissions: {} | CWD: {}",
                            version, model, mem_mode, store, perm, cwd,
                        );
                        self.active_tab_mut().output.push(Message::System(msg));
                        return;
                    }
                    SlashCommand::Context => {
                        self.show_context_breakdown();
                        return;
                    }
                    SlashCommand::Diff => {
                        match std::process::Command::new("git")
                            .args(["diff", "HEAD"])
                            .output()
                        {
                            Ok(output) => {
                                let diff_text = String::from_utf8_lossy(&output.stdout);
                                if diff_text.trim().is_empty() {
                                    self.active_tab_mut().output.push(Message::System(
                                        "No uncommitted changes.".to_string(),
                                    ));
                                } else {
                                    self.diff_dialog
                                        .load_unified_diff("uncommitted changes", &diff_text);
                                    self.mode = AppMode::DiffDialog;
                                    mark_dirty();
                                }
                            }
                            Err(e) => {
                                self.active_tab_mut().output.push(Message::Error(format!(
                                    "Failed to run git diff: {}",
                                    e
                                )));
                            }
                        }
                        return;
                    }
                    SlashCommand::Voice => {
                        self.active_tab_mut().output.push(Message::System(
                            "Voice input requires the cpal audio feature and an STT endpoint.\n\
                             Type your message instead.".to_string(),
                        ));
                        return;
                    }
                    SlashCommand::Desktop => {
                        self.active_tab_mut().output.push(Message::System(
                            "The desktop app is not available for the Rust port.\n\
                             Use the terminal CLI directly."
                                .to_string(),
                        ));
                        return;
                    }
                    SlashCommand::Attach(path) => {
                        if let Some(path) = path {
                            self.attach_image_file(&path);
                        } else {
                            self.active_tab_mut().output.push(Message::System(
                                "Usage: /attach <path>\n                                 Attach an image file (PNG, JPEG, GIF, WebP) to send to Claude.\n                                 You can also paste images from the clipboard with Ctrl+V.".to_string(),
                            ));
                        }
                        return;
                    }
                    SlashCommand::Vim => {
                        self.handle_action(Action::ToggleVimMode);
                        return;
                    }
                    SlashCommand::Brief => {
                        self.brief_mode = true;
                        self.status.brief_mode = true;
                        let _ = self.user_tx.send(UserMessage::Control(ControlCommand::SetBriefMode(true)));
                        self.active_tab_mut().output.push(Message::System("Brief mode ON -- responses will be concise".to_string()));
                        mark_dirty();
                        return;
                    }
                    SlashCommand::Verbose => {
                        self.brief_mode = false;
                        self.status.brief_mode = false;
                        let _ = self.user_tx.send(UserMessage::Control(ControlCommand::SetBriefMode(false)));
                        self.active_tab_mut().output.push(Message::System("Brief mode OFF -- responses will be detailed".to_string()));
                        mark_dirty();
                        return;
                    }
                    SlashCommand::Permissions => {
                        let rules: Vec<String> = self.settings.entries.iter()
                            .filter(|e| e.category == "Permissions"
                                || e.key.contains("permission")
                                || e.key.contains("allowedTool"))
                            .map(|e| format!("  {} = {}", e.label, e.value))
                            .collect();
                        let msg = if rules.is_empty() {
                            "Permissions:\n  No custom permission rules configured.\n  \
                             Tools require approval on first use.\n  \
                             Use /config to manage settings.".to_string()
                        } else {
                            format!("Permissions:\n{}", rules.join("\n"))
                        };
                        self.active_tab_mut().output.push(Message::System(msg));
                        return;
                    }
                    SlashCommand::Fast(toggle) => {
                        match toggle {
                            Some(v) => self.fast_mode = v,
                            None => self.fast_mode = !self.fast_mode,
                        }
                        self.status.fast_mode = self.fast_mode;
                        let _ = self.user_tx.send(UserMessage::Control(
                            ControlCommand::ToggleFastMode(self.fast_mode),
                        ));
                        let state = if self.fast_mode { "ON" } else { "OFF" };
                        self.active_tab_mut().output.push(Message::System(format!("Fast mode {}", state)));
                        mark_dirty();
                        return;
                    }
                    SlashCommand::Effort(level) => {
                        let valid = ["low", "medium", "med", "high", "max"];
                        match level {
                            Some(ref l) if valid.contains(&l.to_lowercase().as_str()) => {
                                let normalized = if l.eq_ignore_ascii_case("med") {
                                    "medium".to_string()
                                } else {
                                    l.to_lowercase()
                                };
                                self.effort_level = Some(normalized.clone());
                                let _ = self.user_tx.send(UserMessage::Control(
                                    ControlCommand::ChangeEffort(normalized.clone()),
                                ));
                                self.active_tab_mut().output.push(Message::System(
                                    format!("Effort level set to: {}", normalized),
                                ));
                            }
                            Some(l) => {
                                self.active_tab_mut().output.push(Message::System(
                                    format!("Unknown effort level '{}'. Valid: low, medium, high, max", l),
                                ));
                            }
                            None => {
                                self.active_tab_mut().output.push(Message::System(
                                    "Usage: /effort <low|medium|high|max>".to_string(),
                                ));
                            }
                        }
                        mark_dirty();
                        return;
                    }
                    SlashCommand::Rewind => {
                        let _ = self.user_tx.send(UserMessage::Control(ControlCommand::Undo));
                        self.active_tab_mut().output.push(Message::System("Undoing last file modifications...".to_string()));
                        return;
                    }
                    SlashCommand::Init => {
                        self.active_tab_mut().output.push(Message::System(
                            "Initializing CLAUDE.md for this project...".to_string()
                        ));
                        // Send as prompt so the agent creates CLAUDE.md
                        let _ = self.user_tx.send(UserMessage::Prompt(
                            "/init -- create a CLAUDE.md file for this project with guidelines".to_string()
                        ));
                        self.mode = AppMode::Streaming; mark_dirty();
                        self.status.is_busy = true;
                        self.status.streaming_started = Some(std::time::Instant::now());
                        self.status.ttft_ms = None;
                        return;
                    }
                    SlashCommand::Memory => {
                        let mem_mode = if self.status.memory_mode.is_empty() {
                            "file".to_string()
                        } else {
                            self.status.memory_mode.clone()
                        };
                        let workspace_local = std::env::var("CLAUDERUST_WORKSPACE_LOCAL")
                            .map(|v| v == "true" || v == "1")
                            .unwrap_or(false);
                        let store_location = if workspace_local {
                            "{project}/.claude/ (workspace-local, portable)"
                        } else {
                            "~/.claude/projects/{hash}/ (global)"
                        };
                        let msg = format!(
                            "Memory backend: {}\n\
                             Store: {}\n\
                             Env: CLAUDERUST_MEMORY_BACKEND={}\n\
                             Tools: MemoryStore, MemorySearch, MemoryGc\n\
                             Injection: per-turn via should_retrieve -> get_context",
                            mem_mode, store_location, mem_mode,
                        );
                        self.active_tab_mut().output.push(Message::System(msg));
                        mark_dirty();
                        return;
                    }
                    SlashCommand::Doctor => {
                        let version = env!("CARGO_PKG_VERSION");
                        let model = &self.status.model;
                        let cwd = std::env::current_dir()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|_| "unknown".to_string());
                        let home = std::env::var("HOME").unwrap_or_else(|_| "?".to_string());
                        let msg = format!(
                            "Doctor:\n  Version: {}\n  Model: {}\n  CWD: {}\n  Home: {}\n  Platform: {}",
                            version, model, cwd, home, std::env::consts::OS
                        );
                        self.active_tab_mut().output.push(Message::System(msg));
                        mark_dirty();
                        return;
                    }
                    SlashCommand::Tasks => {
                        let todo_count = self.todo_panel.items.len();
                        let done = self.todo_panel.items.iter().filter(|t| t.status == crate::components::overlays::todo_panel::TodoStatus::Completed).count();
                        self.active_tab_mut().output.push(Message::System(
                            format!("Tasks: {} total, {} done, {} remaining\nUse Ctrl+T to toggle the task panel.", todo_count, done, todo_count - done)
                        ));
                        mark_dirty();
                        return;
                    }
                    SlashCommand::Hooks => {
                        let mut lines = vec!["Hooks:".to_string()];
                        let settings_path = claude_config::dirs::settings_file();
                        match claude_config::settings::Settings::load_from_file(&settings_path) {
                            Ok(Some(s)) if s.hooks.is_some() => {
                                if let Some(hooks) = s.hooks.as_ref().and_then(|v| v.as_object()) {
                                    if hooks.is_empty() {
                                        lines.push("  No hooks configured.".to_string());
                                    } else {
                                        for (event, _) in hooks {
                                            lines.push(format!("  {event}"));
                                        }
                                    }
                                }
                            }
                            _ => lines.push("  No hooks configured.".to_string()),
                        }
                        lines.push(format!("\nConfigure in {} under \"hooks\".", settings_path.display()));
                        self.active_tab_mut().output.push(Message::System(lines.join("\n")));
                        mark_dirty();
                        return;
                    }
                    SlashCommand::Mcp => {
                        let mut lines = vec!["MCP Servers:".to_string()];
                        let settings_path = claude_config::dirs::settings_file();
                        match claude_config::settings::Settings::load_from_file(&settings_path) {
                            Ok(Some(s)) if s.mcp_servers.is_some() => {
                                if let Some(servers) = s.mcp_servers.as_ref() {
                                    if servers.is_empty() {
                                        lines.push("  No MCP servers configured.".to_string());
                                    } else {
                                        for (name, config) in servers {
                                            let transport = config.get("transport").and_then(|v| v.as_str()).unwrap_or("stdio");
                                            lines.push(format!("  {name} ({transport})"));
                                        }
                                    }
                                }
                            }
                            _ => lines.push("  No MCP servers configured.".to_string()),
                        }
                        lines.push(format!("\nConfigure in {} under \"mcpServers\".", settings_path.display()));
                        self.active_tab_mut().output.push(Message::System(lines.join("\n")));
                        mark_dirty();
                        return;
                    }
                    SlashCommand::Skills => {
                        // Send as prompt so the agent lists available skills
                        self.active_tab_mut().output.push(Message::User("/skills".to_string()));
                        let _ = self.user_tx.send(UserMessage::Prompt(
                            "/skills -- list all available slash commands and skills".to_string()
                        ));
                        self.mode = AppMode::Streaming; mark_dirty();
                        self.status.is_busy = true;
                        self.status.streaming_started = Some(std::time::Instant::now());
                        self.status.ttft_ms = None;
                        return;
                    }
                    SlashCommand::Unknown(ref cmd) if cmd == "plugins" => {
                        // Scan plugins directory
                        let plugins_dir = claude_config::dirs::plugins_dir();
                        let mut plugins = Vec::new();
                        if let Ok(entries) = std::fs::read_dir(&plugins_dir) {
                            for entry in entries.flatten() {
                                if let Some(name) = entry.file_name().to_str() {
                                    if !name.starts_with('.') {
                                        plugins.push((name.to_string(), true)); // default enabled
                                    }
                                }
                            }
                        }
                        plugins.sort_by(|a, b| a.0.cmp(&b.0));
                        if plugins.is_empty() {
                            self.active_tab_mut().output.push(Message::System(format!("No plugins found in {}", plugins_dir.display())));
                        } else {
                            self.plugin_list = plugins;
                            self.plugin_selected = 0;
                            self.mode = AppMode::PluginDialog;
                        }
                        mark_dirty();
                        return;
                    }
                    SlashCommand::Unknown(ref cmd) if cmd == "transcript" || cmd == "history" => {
                        self.mode = if self.mode == AppMode::Transcript {
                            AppMode::Input
                        } else {
                            self.transcript.scroll_offset = 0;
                            AppMode::Transcript
                        };
                        mark_dirty();
                        return;
                    }
                    SlashCommand::Feedback(msg) => {
                        let url = "https://github.com/anthropics/claude-code/issues";
                        let text = if let Some(ref m) = msg {
                            format!("Feedback: {m}\n\nPlease submit feedback at: {url}")
                        } else {
                            format!("Submit feedback or report bugs at:\n  {url}")
                        };
                        self.active_tab_mut().output.push(Message::System(text));
                        return;
                    }
                    SlashCommand::ReleaseNotes => {
                        let version = env!("CARGO_PKG_VERSION");
                        self.active_tab_mut().output.push(Message::System(
                            format!("Claude Code (Rust) v{version}\n\nChangelog: https://github.com/netadx1ai/claude-rust/releases")
                        ));
                        return;
                    }
                    SlashCommand::Ide => {
                        self.active_tab_mut().output.push(Message::System(
                            "IDE Integrations:\n  VS Code: Install the Claude Code extension\n  JetBrains: Use the Claude plugin\n  Neovim: See docs for LSP integration\n\nUse --ide flag to auto-connect on startup.".to_string()
                        ));
                        return;
                    }
                    SlashCommand::TerminalSetup => {
                        self.active_tab_mut().output.push(Message::System(
                            "Terminal Setup:\n  Recommended: iTerm2, Kitty, or Alacritty for best experience.\n  Enable 24-bit color for full theme support.\n  Set TERM=xterm-256color if colors look wrong.\n  Use /theme to change color scheme.".to_string()
                        ));
                        return;
                    }
                    SlashCommand::StatusLine => {
                        self.active_tab_mut().output.push(Message::System(
                            "Status Line: Shows model, token count, cost, and mode.\n  Customize via settings: theme, brief mode, fast mode.\n  Use /config to manage display settings.".to_string()
                        ));
                        return;
                    }
                    SlashCommand::Upgrade => {
                        let version = env!("CARGO_PKG_VERSION");
                        self.active_tab_mut().output.push(Message::System(
                            format!("Current version: v{version}\n\nTo upgrade, exit and run:\n  clauderust update")
                        ));
                        return;
                    }
                    SlashCommand::PrivacySettings => {
                        let tele = if self.settings.entries.iter().any(|e| e.key == "disableTelemetry") {
                            "Telemetry: see /config for settings"
                        } else {
                            "Telemetry: disabled"
                        };
                        self.active_tab_mut().output.push(Message::System(
                            format!("Privacy Settings:\n  {tele}\n  Session data: stored locally in ~/.claude/\n  API calls: sent to Anthropic API\n  No data shared with third parties.")
                        ));
                        return;
                    }
                    SlashCommand::AddDir(path) => {
                        if let Some(ref p) = path {
                            self.active_tab_mut().output.push(Message::System(
                                format!("Added directory: {p}\n  (Effective for this session. Use --add-dir flag for persistence.)")
                            ));
                        } else {
                            self.active_tab_mut().output.push(Message::System(
                                "Usage: /add-dir <path>\n  Add a directory to allowed tool paths for this session.".to_string()
                            ));
                        }
                        return;
                    }
                    _ => {
                        // Pass through to the agent — the skill registry will
                        // expand /simplify, /commit, /review, etc.
                        self.active_tab_mut().output.push(Message::User(text.clone()));
                        let _ = self.user_tx.send(UserMessage::Prompt(text));
                        self.mode = AppMode::Streaming; mark_dirty();
                        self.status.is_busy = true;
                        self.status.streaming_started = Some(std::time::Instant::now());
                        self.status.ttft_ms = None;
                    }
                }
            }
        } else {
            self.active_tab_mut().output.push(Message::User(text.clone()));
            let _ = self.user_tx.send(UserMessage::Prompt(text));
            self.mode = AppMode::Streaming; mark_dirty();
            self.status.is_busy = true;
            self.status.streaming_started = Some(std::time::Instant::now());
            self.status.ttft_ms = None;
        }
    }

    fn handle_clipboard_paste(&mut self) {
        if let Ok(mut clipboard) = arboard::Clipboard::new() {
            // Try image first
            if let Ok(img) = clipboard.get_image() {
                match Self::encode_clipboard_image_as_png(&img) {
                    Ok(b64) => {
                        let size_kb = b64.len() * 3 / 4 / 1024;
                        self.active_tab_mut().output.push(Message::User(format!(
                            "[Pasted image: {}x{}, ~{}KB]",
                            img.width, img.height, size_kb
                        )));
                        let _ = self.user_tx.send(UserMessage::ImagePaste {
                            media_type: "image/png".to_string(),
                            base64_data: b64,
                            prompt: Some("Describe this image.".to_string()),
                        });
                        self.mode = AppMode::Streaming;
                        self.status.is_busy = true;
                        self.status.streaming_started = Some(std::time::Instant::now());
                        self.status.ttft_ms = None;
                        mark_dirty();
                        return;
                    }
                    Err(e) => {
                        self.active_tab_mut().output.push(Message::Error(format!(
                            "Failed to encode clipboard image: {}", e
                        )));
                        mark_dirty();
                        return;
                    }
                }
            }
            // Fall back to text paste
            if let Ok(text) = clipboard.get_text() {
                if !text.is_empty() {
                    self.insert_text_at_cursor(&text);
                }
            }
        }
    }

    /// Encode an arboard clipboard image as a PNG, returning base64 data.
    fn encode_clipboard_image_as_png(img: &arboard::ImageData) -> Result<String> {
        use image::{ImageBuffer, RgbaImage};
        use base64::Engine;

        let rgba_buf: RgbaImage = ImageBuffer::from_raw(
            img.width as u32,
            img.height as u32,
            img.bytes.to_vec(),
        )
        .ok_or_else(|| anyhow::anyhow!("invalid clipboard image dimensions"))?;

        let mut png_bytes: Vec<u8> = Vec::new();
        let mut cursor = std::io::Cursor::new(&mut png_bytes);
        rgba_buf.write_to(&mut cursor, image::ImageFormat::Png)
            .map_err(|e| anyhow::anyhow!("PNG encode failed: {}", e))?;

        Ok(base64::engine::general_purpose::STANDARD.encode(&png_bytes))
    }

    /// Insert text at the current cursor position, handling newlines.
    fn insert_text_at_cursor(&mut self, text: &str) {
        self.input.save_undo();
        for ch in text.chars() {
            if ch == '\n' {
                self.input.lines.update(|lines| {
                    let row = self.input.cursor_row.get();
                    let col = self.input.cursor_col.get();
                    if let Some(line) = lines.get_mut(row) {
                        let byte_idx = line.char_indices()
                            .nth(col)
                            .map(|(b, _)| b)
                            .unwrap_or(line.len());
                        let rest = line[byte_idx..].to_string();
                        line.truncate(byte_idx);
                        lines.insert(row + 1, rest);
                    }
                });
                self.input.cursor_row.update(|r| *r += 1);
                self.input.cursor_col.set(0);
            } else {
                let row = self.input.cursor_row.get();
                let col = self.input.cursor_col.get();
                self.input.lines.update(|lines| {
                    if let Some(line) = lines.get_mut(row) {
                        let byte_idx = line.char_indices()
                            .nth(col)
                            .map(|(b, _)| b)
                            .unwrap_or(line.len());
                        line.insert(byte_idx, ch);
                    }
                });
                self.input.cursor_col.update(|c| *c += 1);
            }
        }
    }

    /// Attach an image file and send it to the agent as an ImagePaste message.
    fn attach_image_file(&mut self, path: &str) {
        use base64::Engine;

        let path = if path.starts_with('~') {
            if let Ok(home) = std::env::var("HOME") {
                path.replacen('~', &home, 1)
            } else {
                path.to_string()
            }
        } else {
            path.to_string()
        };

        let file_path = std::path::Path::new(&path);
        if !file_path.exists() {
            self.active_tab_mut().output.push(Message::Error(format!("File not found: {}", path)));
            mark_dirty();
            return;
        }

        // Detect media type from extension
        let media_type = match file_path.extension().and_then(|e| e.to_str())
            .map(|e| e.to_lowercase())
        {
            Some(ref ext) if ext == "png" => "image/png",
            Some(ref ext) if ext == "jpg" || ext == "jpeg" => "image/jpeg",
            Some(ref ext) if ext == "gif" => "image/gif",
            Some(ref ext) if ext == "webp" => "image/webp",
            _ => {
                self.active_tab_mut().output.push(Message::Error(
                    "Unsupported file type. Supported: PNG, JPEG, GIF, WebP.".to_string(),
                ));
                mark_dirty();
                return;
            }
        };

        match std::fs::read(file_path) {
            Ok(data) => {
                let size_kb = data.len() / 1024;
                let b64 = base64::engine::general_purpose::STANDARD.encode(&data);
                let filename = file_path.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("image");

                self.active_tab_mut().output.push(Message::User(
                    format!("[Attached: {} (~{}KB)]", filename, size_kb),
                ));
                let _ = self.user_tx.send(UserMessage::ImagePaste {
                    media_type: media_type.to_string(),
                    base64_data: b64,
                    prompt: Some(format!("I've attached the image file '{}'.", filename)),
                });
                self.mode = AppMode::Streaming;
                self.status.is_busy = true;
                self.status.streaming_started = Some(std::time::Instant::now());
                self.status.ttft_ms = None;
                mark_dirty();
            }
            Err(e) => {
                self.active_tab_mut().output.push(Message::Error(format!("Failed to read file: {}", e)));
                mark_dirty();
            }
        }
    }

    /// Render the unified "Background tasks" panel (post-ctrl+b, JS-style).
    /// Shows both bash tasks and agent tasks with grouped sections.
    fn render_background_panel(&self) -> View {
        use crate::events::SwarmAgentState;

        // Build flat selectable items list: bash tasks first, then agents
        let bash_tasks: Vec<&BgTaskEntry> = self.bg_tasks.iter()
            .filter(|t| t.task_type == BgTaskType::LocalBash)
            .collect();
        let agent_tasks: Vec<&BgTaskEntry> = self.bg_tasks.iter()
            .filter(|t| t.task_type == BgTaskType::LocalAgent)
            .collect();

        let total_items = bash_tasks.len() + agent_tasks.len() + self.swarm_agents.len();

        // Count running items for subtitle
        let running_shells = bash_tasks.iter().filter(|t| t.status.is_running()).count();
        let running_agents = agent_tasks.iter().filter(|t| t.status.is_running()).count()
            + self.swarm_agents.iter().filter(|a| a.status == SwarmAgentState::Running).count();

        let mut panel = View::column();

        // Header: "Background tasks" (accent, bold)
        panel = panel.child(View::text("Background tasks".to_string()).fg(self.colors.accent).bold());

        // Subtitle: "N active shells · N active agents" (JS-style)
        let mut subtitle_parts = Vec::new();
        if running_shells > 0 {
            subtitle_parts.push(format!("{} active shell{}", running_shells, if running_shells == 1 { "" } else { "s" }));
        }
        if running_agents > 0 {
            subtitle_parts.push(format!("{} active agent{}", running_agents, if running_agents == 1 { "" } else { "s" }));
        }
        if subtitle_parts.is_empty() {
            subtitle_parts.push("No tasks currently running".to_string());
        }
        panel = panel.child(View::text(subtitle_parts.join(" \u{00B7} ")).fg(self.colors.dim));

        // Blank line
        panel = panel.child(View::text(String::new()));

        // Track the global item index for selection cursor
        let mut item_idx = 0usize;

        // Section: Shells (bash tasks)
        if !bash_tasks.is_empty() {
            for task in bash_tasks.iter().take(8) {
                let is_selected = item_idx == self.selected_agent_idx;
                let prefix = if is_selected { "  \u{276F} " } else { "    " };
                let (status_label, status_color) = match task.status {
                    BgTaskStatus::Running => ("running", self.colors.dim),
                    BgTaskStatus::Completed => ("done", self.colors.success),
                    BgTaskStatus::Failed => ("error", self.colors.error),
                    BgTaskStatus::Stopped => ("stopped", self.colors.dim),
                };
                let name_color = if is_selected { self.colors.fg } else { self.colors.dim };
                // Truncate long commands
                let desc: String = task.description.chars().take(80).collect();
                let ellipsis = if task.description.len() > 80 { "\u{2026}" } else { "" };
                let spans = vec![
                    crate::core::view::Span {
                        text: prefix.to_string(),
                        style: crate::core::view::SpanStyle { fg: Some(self.colors.dim), ..Default::default() },
                    },
                    crate::core::view::Span {
                        text: format!("{}{}", desc, ellipsis),
                        style: crate::core::view::SpanStyle { fg: Some(name_color), bold: is_selected, ..Default::default() },
                    },
                    crate::core::view::Span {
                        text: format!(" ({})", status_label),
                        style: crate::core::view::SpanStyle { fg: Some(status_color), ..Default::default() },
                    },
                ];
                panel = panel.child(View::from_spans(spans));
                item_idx += 1;
            }
        }

        // Section: Local agents (bg_tasks with type LocalAgent + swarm_agents)
        let has_agents = !agent_tasks.is_empty() || !self.swarm_agents.is_empty();
        if has_agents {
            // Agent bg_tasks
            for task in agent_tasks.iter().take(8) {
                let is_selected = item_idx == self.selected_agent_idx;
                let prefix = if is_selected { "  \u{276F} " } else { "    " };
                let (status_label, status_color) = match task.status {
                    BgTaskStatus::Running => ("running", self.colors.dim),
                    BgTaskStatus::Completed => ("done", self.colors.success),
                    BgTaskStatus::Failed => ("error", self.colors.error),
                    BgTaskStatus::Stopped => ("stopped", self.colors.dim),
                };
                let name_color = if is_selected { self.colors.fg } else { self.colors.dim };
                let desc: String = task.description.chars().take(80).collect();
                let ellipsis = if task.description.len() > 80 { "\u{2026}" } else { "" };
                let spans = vec![
                    crate::core::view::Span {
                        text: prefix.to_string(),
                        style: crate::core::view::SpanStyle { fg: Some(self.colors.dim), ..Default::default() },
                    },
                    crate::core::view::Span {
                        text: format!("{}{}", desc, ellipsis),
                        style: crate::core::view::SpanStyle { fg: Some(name_color), bold: is_selected, ..Default::default() },
                    },
                    crate::core::view::Span {
                        text: format!(" ({})", status_label),
                        style: crate::core::view::SpanStyle { fg: Some(status_color), ..Default::default() },
                    },
                ];
                panel = panel.child(View::from_spans(spans));
                item_idx += 1;
            }

            // Swarm agents (live sub-agents)
            for agent in self.swarm_agents.iter().take(8) {
                let is_selected = item_idx == self.selected_agent_idx;
                let prefix = if is_selected { "  \u{276F} " } else { "    " };
                let status_str = match agent.status {
                    SwarmAgentState::Running => "running",
                    SwarmAgentState::Done    => "done",
                    SwarmAgentState::Failed  => "stopped",
                };
                let status_color = match agent.status {
                    SwarmAgentState::Running => self.colors.dim,
                    SwarmAgentState::Done    => self.colors.success,
                    SwarmAgentState::Failed  => self.colors.error,
                };
                let name_color = if is_selected { self.colors.fg } else { self.colors.dim };
                let spans = vec![
                    crate::core::view::Span {
                        text: prefix.to_string(),
                        style: crate::core::view::SpanStyle { fg: Some(self.colors.dim), ..Default::default() },
                    },
                    crate::core::view::Span {
                        text: agent.name.clone(),
                        style: crate::core::view::SpanStyle { fg: Some(name_color), bold: is_selected, ..Default::default() },
                    },
                    crate::core::view::Span {
                        text: format!(" ({})", status_str),
                        style: crate::core::view::SpanStyle { fg: Some(status_color), ..Default::default() },
                    },
                ];
                panel = panel.child(View::from_spans(spans));
                item_idx += 1;
            }
        }

        // Empty state
        if total_items == 0 {
            panel = panel.child(View::text("  No tasks currently running".to_string()).fg(self.colors.dim));
        }

        // Blank line before footer
        panel = panel.child(View::text(String::new()));
        // Footer hints (JS-style)
        panel = panel.child(
            View::text("\u{2191}/\u{2193} to select \u{00B7} Enter to view \u{00B7} x to stop \u{00B7} Esc to close".to_string())
                .fg(self.colors.dim)
        );

        panel
    }

    /// Render the tree-style swarm panel (pre-ctrl+b, agents running inline).
    fn render_swarm_panel(&self) -> View {
        use crate::events::SwarmAgentState;

        let n = self.swarm_agents.len();
        let _running = self.swarm_agents.iter().filter(|a| a.status == SwarmAgentState::Running).count();
        let header_text = format!(" Running {} agent{}... (ctrl+o to expand output)", n, if n == 1 { "" } else { "s" });
        let header = View::text(header_text).fg(self.colors.accent).bold();

        let mut panel = View::column().child(header);

        let visible: Vec<_> = self.swarm_agents.iter().take(8).enumerate().collect();
        let last_idx = visible.len().saturating_sub(1);

        for (i, agent) in &visible {
            let is_last = *i == last_idx;
            let tree_prefix = if is_last { " \u{2514}\u{2500} " } else { " \u{251C}\u{2500} " };
            let cont_prefix = if is_last { "    " } else { " \u{2502}  " };

            let (icon, icon_color) = match agent.status {
                SwarmAgentState::Running => ("\u{25FC}", self.colors.spinner),
                SwarmAgentState::Done    => ("\u{2714}", self.colors.success),
                SwarmAgentState::Failed  => ("\u{2718}", self.colors.error),
            };
            let agent_color = self.colors.subagent_colors[i % self.colors.subagent_colors.len()];

            // Stats: tool uses and token count.
            let stats = {
                let tok = if agent.tokens >= 1000 {
                    format!("{:.1}k tokens", agent.tokens as f64 / 1000.0)
                } else {
                    format!("{} tokens", agent.tokens)
                };
                if agent.tool_uses > 0 {
                    format!(" \u{00B7} {} tool uses \u{00B7} {}", agent.tool_uses, tok)
                } else {
                    String::new()
                }
            };

            // Agent name row: "├─ ◼ AgentName · N tool uses · X.Xk tokens"
            let name_spans = vec![
                crate::core::view::Span {
                    text: tree_prefix.to_string(),
                    style: crate::core::view::SpanStyle { fg: Some(self.colors.dim), ..Default::default() },
                },
                crate::core::view::Span {
                    text: format!("{} ", icon),
                    style: crate::core::view::SpanStyle { fg: Some(icon_color), bold: true, ..Default::default() },
                },
                crate::core::view::Span {
                    text: agent.name.clone(),
                    style: crate::core::view::SpanStyle { fg: Some(agent_color), bold: true, ..Default::default() },
                },
                crate::core::view::Span {
                    text: stats,
                    style: crate::core::view::SpanStyle { fg: Some(self.colors.dim), ..Default::default() },
                },
            ];
            panel = panel.child(View::from_spans(name_spans));

            // Last-action row: "│  ⎿  last action text"
            let action_text = if agent.last_action.is_empty() {
                String::new()
            } else {
                let truncated: String = agent.last_action.chars().take(60).collect();
                format!("{} \u{23BF}  {}", cont_prefix, truncated)
            };
            if !action_text.is_empty() {
                panel = panel.child(View::text(action_text).fg(self.colors.dim));
            }
        }

        // Footer hint.
        panel = panel.child(
            View::text("   (ctrl+b to run in background)".to_string()).fg(self.colors.dim)
        );

        panel
    }

    /// Render background-task panel (ctrl+b tasks). Only called when bg_tasks is non-empty.
    fn render_bg_panel(&self) -> View {
        let mut panel = View::column();

        if self.bg_tasks.is_empty() {
            panel = panel.child(View::text(" No background tasks".to_string()).fg(self.colors.dim));
            return panel;
        }

        let n_running = self.bg_tasks.iter().filter(|t| t.status.is_running()).count();
        let header = if n_running > 0 {
            format!(" {} background task{} running", n_running, if n_running == 1 { "" } else { "s" })
        } else {
            " Background tasks".to_string()
        };
        panel = panel.child(View::text(header).fg(self.colors.accent).bold());

        for (i, task) in self.bg_tasks.iter().enumerate() {
            let is_last = i == self.bg_tasks.len() - 1;
            let tree = if is_last { " \u{2514}\u{2500} " } else { " \u{251C}\u{2500} " };
            let (icon, icon_color) = match task.status {
                BgTaskStatus::Running => ("\u{25FC}", self.colors.spinner),
                BgTaskStatus::Completed => ("\u{2714}", self.colors.success),
                BgTaskStatus::Failed => ("\u{2718}", self.colors.error),
                BgTaskStatus::Stopped => ("\u{25A0}", self.colors.dim),
            };
            let status = task.status.label();
            let spans = vec![
                crate::core::view::Span {
                    text: tree.to_string(),
                    style: crate::core::view::SpanStyle { fg: Some(self.colors.dim), ..Default::default() },
                },
                crate::core::view::Span {
                    text: format!("{} ", icon),
                    style: crate::core::view::SpanStyle { fg: Some(icon_color), bold: true, ..Default::default() },
                },
                crate::core::view::Span {
                    text: task.description.clone(),
                    style: crate::core::view::SpanStyle { fg: Some(self.colors.fg), ..Default::default() },
                },
                crate::core::view::Span {
                    text: format!(" \u{2014} {}", status),
                    style: crate::core::view::SpanStyle { fg: Some(self.colors.dim), ..Default::default() },
                },
            ];
            panel = panel.child(View::from_spans(spans));
        }

        panel
    }


    /// Render the teammate message preview panel (Ctrl+Shift+O).
    fn render_teammate_panel(&self) -> View {
        let mut panel = View::column();

        let n = self.teammate_inbox.len();
        let header = format!(" Teammate Messages ({})", n);
        panel = panel.child(View::text(header).fg(self.colors.accent).bold());

        let visible: Vec<_> = self.teammate_inbox.iter().rev().take(8).collect();
        let last_idx = visible.len().saturating_sub(1);

        for (i, entry) in visible.iter().enumerate() {
            let is_last = i == last_idx;
            let tree = if is_last { " \u{2514}\u{2500} " } else { " \u{251C}\u{2500} " };
            let agent_color = self.colors.subagent_colors[entry.color_idx % self.colors.subagent_colors.len()];
            let msg_truncated: String = entry.message.chars().take(60).collect();
            let spans = vec![
                crate::core::view::Span {
                    text: tree.to_string(),
                    style: crate::core::view::SpanStyle { fg: Some(self.colors.dim), ..Default::default() },
                },
                crate::core::view::Span {
                    text: format!("{}: ", entry.from),
                    style: crate::core::view::SpanStyle { fg: Some(agent_color), bold: true, ..Default::default() },
                },
                crate::core::view::Span {
                    text: msg_truncated,
                    style: crate::core::view::SpanStyle { fg: Some(self.colors.dim), ..Default::default() },
                },
            ];
            panel = panel.child(View::from_spans(spans));
        }

        panel
    }

    fn run_external_editor(&mut self) {
        // Generate a unique temp file with .md extension for syntax highlighting
        let random_suffix: u32 = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| (d.as_nanos() % 100_000) as u32)
            .unwrap_or(0);
        let temp_path = std::env::temp_dir()
            .join(format!("clauderust_edit_{:05}.md", random_suffix));
        let current_text = self.input.get_text();
        if let Err(e) = std::fs::write(&temp_path, &current_text) {
            self.active_tab_mut().output.push(Message::System(
                format!("Failed to write temp file: {}", e),
            ));
            return;
        }

        let editor = std::env::var("VISUAL")
            .or_else(|_| std::env::var("EDITOR"))
            .unwrap_or_else(|_| "vi".to_string());

        // Restore terminal so the editor can run normally
        let _ = Self::teardown_terminal();

        // Split editor string to handle editors with args (e.g. "code --wait")
        let parts: Vec<&str> = editor.split_whitespace().collect();
        let status = if let Some((cmd, args)) = parts.split_first() {
            std::process::Command::new(cmd)
                .args(args)
                .arg(&temp_path)
                .status()
        } else {
            std::process::Command::new("vi")
                .arg(&temp_path)
                .status()
        };

        // Re-enter TUI mode
        let _ = Self::setup_terminal();

        match status {
            Ok(exit) if exit.success() => {
                if let Ok(contents) = std::fs::read_to_string(&temp_path) {
                    let trimmed = contents.trim_end_matches('\n');
                    self.input.set_text(trimmed);
                }
            }
            Ok(exit) => {
                self.active_tab_mut().output.push(Message::System(
                    format!("Editor exited with status: {}", exit),
                ));
            }
            Err(e) => {
                self.active_tab_mut().output.push(Message::System(
                    format!("Failed to launch editor '{}': {}", editor, e),
                ));
            }
        }

        let _ = std::fs::remove_file(&temp_path);
        mark_dirty();
    }

    fn apply_setting(&mut self, _key: &str, _value: &str) {
        // Settings are persisted via SettingsState::persist() when the overlay closes.
    }

    /// Show a detailed context window usage breakdown as a system message.
    fn show_context_breakdown(&mut self) {
        let max_tokens: u64 = 200_000;
        let total_used = self.status.tokens_in.saturating_add(self.status.tokens_out);
        let system_est = (self.status.tokens_in as f64 * 0.06) as u64;
        let tool_est = (self.status.tokens_in as f64 * 0.14) as u64;
        let conv_est = self
            .status
            .tokens_in
            .saturating_sub(system_est)
            .saturating_sub(tool_est)
            + self.status.tokens_out;
        let available = max_tokens.saturating_sub(total_used);
        let pct = |n: u64| -> u64 {
            if max_tokens == 0 {
                0
            } else {
                (n as f64 / max_tokens as f64 * 100.0).round() as u64
            }
        };
        let sep = "\u{2501}".repeat(30);
        let breakdown = format!(
            "Context Window Usage\n\
             {sep}\n\
             System prompt:     {sys:>6} tokens ({sys_p}%)\n\
             Conversation:      {conv:>6} tokens ({conv_p}%)\n\
             Tool results:      {tool:>6} tokens ({tool_p}%)\n\
             Available:        {avail:>6} tokens ({avail_p}%)\n\
             {sep}\n\
             Total: {total:>6} tokens",
            sep = sep,
            sys = system_est,
            sys_p = pct(system_est),
            conv = conv_est,
            conv_p = pct(conv_est),
            tool = tool_est,
            tool_p = pct(tool_est),
            avail = available,
            avail_p = pct(available),
            total = max_tokens,
        );
        self.active_tab_mut().output.push(Message::System(breakdown));
    }

    /// Run the TUI event loop. The `_terminal` parameter is accepted for API
    /// compatibility with code that previously passed a ratatui Terminal — it is
    /// ignored because v2 manages the terminal internally via crossterm.
    pub async fn run(mut self, _terminal: impl std::any::Any, agent_rx: mpsc::UnboundedReceiver<AgentEvent>) -> Result<()> {
        Self::install_panic_hook();
        if self.disable_colors || std::env::var("NO_COLOR").is_ok() {
            crate::core::buffer::DISABLE_COLORS.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(ref theme_name) = self.syntax_theme_override {
            self.colors.syntax_theme_override = Some(theme_name.clone());
        }
        let (detected_width, term_height) = terminal_size()?;
        let mut term_width = self.terminal_width_override
            .filter(|&w| w > 0)
            .map(|w| w as u16)
            .unwrap_or(detected_width);
        let mut term_height = term_height;
        let mut stdout = stdout();
        let mut events = spawn_event_reader(agent_rx);
        
        mark_dirty();
        let initial = self.rasterize(term_width, term_height);
        initial.inline_draw(0, &mut stdout)?;
        let title = Self::terminal_title(&AppMode::Input, "");
        write!(stdout, "\x1b]0;{}\x07", title)?;
        stdout.flush()?;
        let mut prev_buffer = initial;
        let mut prev_title = title;

        let mut app = self;

        // Spawn a background task to handle SIGCONT (resume after Ctrl+Z/SIGTSTP).
        // When the process is resumed, re-initialize the terminal and trigger a full redraw.
        #[cfg(unix)]
        {
            use tokio::signal::unix::{signal, SignalKind};
            tokio::spawn(async move {
                // SIGCONT = 18 on Linux, 19 on macOS
                let sigcont = if cfg!(target_os = "macos") { 19 } else { 18 };
                let mut stream = signal(SignalKind::from_raw(sigcont))
                    .expect("failed to register SIGCONT handler");
                loop {
                    stream.recv().await;
                    let _ = Self::setup_terminal();
                    mark_dirty();
                }
            });
        }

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

            // Handle pending external editor (must happen synchronously)
            if app.pending_editor {
                app.pending_editor = false;
                app.run_external_editor();
                let new_buffer = app.rasterize(term_width, term_height);
                new_buffer.inline_draw(prev_buffer.height, &mut stdout)?;
                stdout.flush()?;
                prev_buffer = new_buffer;
                continue;
            }

            if take_dirty() {
                let new_buffer = app.rasterize(term_width, term_height);
                new_buffer.inline_diff_draw(&prev_buffer, prev_buffer.height, &mut stdout)?;
                let title = Self::terminal_title(&app.mode, &app.status.model);
                if title != prev_title {
                    write!(stdout, "\x1b]0;{}\x07", title)?;
                    prev_title = title;
                }
                stdout.flush()?;
                prev_buffer = new_buffer;
            }
        }
        
        App::teardown_terminal()?;

        // Print exit tip — show session resume command (JS behaviour).
        let resume_id = if !app.session_id.is_empty() {
            app.session_id.clone()
        } else {
            app.session_name.clone().unwrap_or_default()
        };
        if !resume_id.is_empty() {
            eprintln!("\n  clauderust --resume {}  (to resume this session)", resume_id);
        }
        eprintln!("  clauderust  (to start a new session)\n");

        Ok(())
    }
}

/// Format elapsed seconds as a human-readable duration.
fn format_elapsed(secs: u64) -> String {
    if secs < 60 {
        format!("{}s", secs)
    } else {
        format!("{}m{}s", secs / 60, secs % 60)
    }
}

/// Return a text label for an agent state.
fn status_label(state: &crate::events::SwarmAgentState) -> &'static str {
    use crate::events::SwarmAgentState;
    match state {
        SwarmAgentState::Running => "running",
        SwarmAgentState::Done => "done",
        SwarmAgentState::Failed => "failed",
    }
}
