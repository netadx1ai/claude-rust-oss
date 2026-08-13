use crate::app_mode::AppMode;
use crate::core::view::{SizeConstraint, View};
use crate::theme::ThemeColors;

pub struct StatusState {
    pub model: String,
    pub mode: AppMode,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub cost_usd: f64,
    pub spinner_frame: usize,
    pub is_busy: bool,
    pub hint: Option<String>,
    pub tick_counter: usize,
    /// Context window usage as a percentage (0.0--100.0). Shown when > 0.
    pub context_usage_percent: f32,
    /// Per-turn token deltas (computed on each UsageUpdate).
    pub delta_in: u64,
    pub delta_out: u64,
    /// Previous token counts for computing deltas.
    pub prev_tokens_in: u64,
    pub prev_tokens_out: u64,
    /// TTFT tracking: instant when streaming mode started.
    pub streaming_started: Option<std::time::Instant>,
    /// TTFT value to display (computed on first AssistantText after streaming starts).
    pub ttft_ms: Option<u64>,
    /// Ticks remaining to show TTFT in the status bar (~3 seconds at 33ms tick).
    pub ttft_display_ticks: usize,
    /// Whether brief mode is active (shown as indicator in status bar).
    pub brief_mode: bool,
    /// Whether fast mode is currently enabled.
    pub fast_mode: bool,
    /// Current effort level (shown when not "default"/"high").
    pub effort_level: Option<String>,
    /// Current permission mode (shown when not "default").
    pub permission_mode: String,
    /// Slow quote index — advances every ~6s (180 ticks at 33ms).
    pub quote_frame: usize,
    /// Internal counter driving quote advancement.
    pub quote_tick: usize,
    /// Flash countdown set when quote changes (~500ms = 15 ticks). Used for transition glow.
    pub quote_flash: usize,
    /// Heartbeat pulse counter cycling 0..90 (~3s period). Brief bright at 0.
    pub pulse_tick: usize,
    /// Ever-increasing tick counter for smooth color cycling (never resets).
    pub color_frame: usize,
    /// Always-running frame counter for the ✻ heartbeat icon (never stops, never resets).
    pub heartbeat_frame: usize,
    /// Number of active background agents (shown as badge in status bar).
    pub agent_count: usize,
    /// Number of running background bash tasks.
    pub bash_count: usize,
    /// Whether the background panel is currently active (for hint text).
    pub bg_panel_active: bool,
    /// Memory backend mode (shown as badge when memorix active).
    pub memory_mode: String,
}

impl Default for StatusState {
    fn default() -> Self {
        Self {
            model: String::new(),
            mode: AppMode::Input,
            tokens_in: 0,
            tokens_out: 0,
            cost_usd: 0.0,
            spinner_frame: 0,
            is_busy: false,
            hint: None,
            tick_counter: 0,
            context_usage_percent: 0.0,
            delta_in: 0,
            delta_out: 0,
            prev_tokens_in: 0,
            prev_tokens_out: 0,
            streaming_started: None,
            ttft_ms: None,
            ttft_display_ticks: 0,
            brief_mode: false,
            fast_mode: false,
            effort_level: None,
            permission_mode: "default".to_string(),
            quote_frame: 0,
            quote_tick: 0,
            quote_flash: 0,
            pulse_tick: 0,
            color_frame: 0,
            heartbeat_frame: 0,
            agent_count: 0,
            bash_count: 0,
            bg_panel_active: false,
            memory_mode: String::new(),
        }
    }
}

impl StatusState {
    pub fn tick(&mut self) {
        // Always-running counters — heartbeat icon never stops.
        self.color_frame = self.color_frame.wrapping_add(1);
        self.heartbeat_frame = self.heartbeat_frame.wrapping_add(1);

        if self.is_busy {
            self.tick_counter += 1;
            // Advance spinner every 29 ticks (~960ms at 33ms tick rate)
            if self.tick_counter >= 29 {
                self.tick_counter = 0;
                self.spinner_frame = (self.spinner_frame + 1) % 2;
            }

            // Heartbeat pulse: bright flash at the top of every ~3s cycle (90 ticks).
            self.pulse_tick = (self.pulse_tick + 1) % 90;

            // Quote advances every ~6s (180 ticks). Brief glow on change.
            self.quote_tick += 1;
            if self.quote_tick >= 180 {
                self.quote_tick = 0;
                self.quote_frame = self.quote_frame.wrapping_add(1);
                self.quote_flash = 15; // ~500ms transition glow
            }
            if self.quote_flash > 0 {
                self.quote_flash -= 1;
            }
        }
        // Count down TTFT display timer.
        if self.ttft_display_ticks > 0 {
            self.ttft_display_ticks -= 1;
            if self.ttft_display_ticks == 0 {
                self.ttft_ms = None;
            }
        }
    }

    pub fn set_hint(&mut self, hint: impl Into<String>) {
        self.hint = Some(hint.into());
    }

    pub fn clear_hint(&mut self) {
        self.hint = None;
    }
}

static SPINNER_FRAMES: &[&str] = &["⠂", "⠐"];

/// Render the footer status bar — single line matching JS layout:
/// `▸▸ [mode] (shift+tab to cycle) · esc to interrupt`
///
/// Also shows cost/token info on the right side when available.
/// When `context_usage_percent > 0`, a visual bar is rendered:
/// `[████████░░] 80% context used`
pub fn render_status(state: &StatusState, colors: &ThemeColors) -> View {
    // Left side: mode indicator + context hints
    let left_text = match state.mode {
        AppMode::Input => {
            if state.is_busy {
                let spinner = SPINNER_FRAMES[state.spinner_frame % SPINNER_FRAMES.len()];
                format!("{} {} · esc to interrupt", spinner, state.model)
            } else {
                let (prefix, suffix) = match state.permission_mode.as_str() {
                    "plan" => ("plan mode (read-only) (shift+tab to cycle) · ", ""),
                    "auto" => ("auto permissions on (shift+tab to cycle) · ", ""),
                    "accept-edits" => ("accept-edits on (shift+tab to cycle) · ", ""),
                    "dont-ask" => ("dont-ask on (shift+tab to cycle) · ", ""),
                    "bypass-permissions" => ("bypass permissions on (shift+tab to cycle) · ", ""),
                    _ => ("", " (shift+tab to cycle)"),
                };
                format!("✻ {}{}{}", prefix, state.model, suffix)
            }
        }
        AppMode::Streaming | AppMode::ToolExecution => {
            let spinner = SPINNER_FRAMES[state.spinner_frame % SPINNER_FRAMES.len()];
            let secs = state.streaming_started.map(|t| t.elapsed().as_secs()).unwrap_or(0);
            let elapsed = if secs >= 60 {
                format!(" {}m {}s", secs / 60, secs % 60)
            } else {
                format!(" {}s", secs)
            };
            let label = if matches!(state.mode, AppMode::ToolExecution) { "running..." } else { "thinking..." };
            format!("{} {}{} · esc to interrupt", spinner, label, elapsed)
        }
        AppMode::PermissionPrompt => "y Allow · n Deny · a Always · d Never".to_string(),
        _ => {
            let hints = get_mode_hints(state.mode);
            format!("{}", hints)
        }
    };

    // Pick color based on mode
    let left_color = if state.is_busy {
        match state.mode {
            AppMode::Streaming => colors.rainbow_shimmer[state.spinner_frame % 7],
            _ => colors.claude,
        }
    } else {
        colors.dim
    };

    let left = View::text(format!(" {}", left_text)).fg(left_color);

    // Brief mode badge
    let brief_badge = if state.brief_mode {
        Some(View::text(" [BRIEF] ".to_string()).fg(colors.claude).bold())
    } else {
        None
    };

    // Fast mode badge
    let fast_badge = if state.fast_mode {
        Some(View::text(" [FAST] ".to_string()).fg(colors.fast_mode).bold())
    } else {
        None
    };

    // Mode badge — show current AppMode when it's not the default Input mode
    let mode_badge = match state.mode {
        AppMode::Input => None,
        AppMode::Streaming => Some(View::text(" [STREAMING] ".to_string()).fg(colors.accent).bold()),
        AppMode::ToolExecution => Some(View::text(" [TOOL] ".to_string()).fg(colors.accent).bold()),
        AppMode::PermissionPrompt => Some(View::text(" [PERMISSION] ".to_string()).fg(colors.accent).bold()),
        AppMode::Settings => Some(View::text(" [SETTINGS] ".to_string()).fg(colors.dim)),
        AppMode::ModelPicker => Some(View::text(" [MODEL] ".to_string()).fg(colors.dim)),
        AppMode::ThemePicker => Some(View::text(" [THEME] ".to_string()).fg(colors.dim)),
        AppMode::HistorySearch => Some(View::text(" [SEARCH] ".to_string()).fg(colors.dim)),
        AppMode::TodoPanel => Some(View::text(" [TODO] ".to_string()).fg(colors.dim)),
        AppMode::DiffDialog => Some(View::text(" [DIFF] ".to_string()).fg(colors.dim)),
        AppMode::Transcript => Some(View::text(" [TRANSCRIPT] ".to_string()).fg(colors.dim)),
        AppMode::Elicitation => Some(View::text(" [ELICITATION] ".to_string()).fg(colors.dim)),
        _ => None,
    };

    // Background task badges — JS-style "N bashes · ↓ to manage" / "N agents"
    let agent_badge = {
        let mut parts = Vec::new();
        if state.bash_count > 0 {
            parts.push(format!("{} bash{}", state.bash_count, if state.bash_count == 1 { "" } else { "es" }));
        }
        if state.agent_count > 0 {
            parts.push(format!("{} agent{}", state.agent_count, if state.agent_count == 1 { "" } else { "s" }));
        }
        if !parts.is_empty() {
            let hint = if state.bg_panel_active {
                "" // panel is already open
            } else if state.is_busy {
                " \u{00B7} \u{2193} to manage"
            } else {
                " \u{00B7} Enter to view tasks"
            };
            Some(View::text(format!(" {} {}", parts.join(" \u{00B7} "), hint)).fg(colors.accent))
        } else {
            None
        }
    };

    // Memorix badge — shown when memorix memory backend is active
    let memorix_badge = if !state.memory_mode.is_empty() && state.memory_mode != "file" {
        Some(View::text(format!(" [{}] ", state.memory_mode.to_uppercase())).fg(colors.accent))
    } else {
        None
    };

    // Effort level badge — shown when not the default ("high")
    let effort_badge = match &state.effort_level {
        Some(level) if level != "high" && !level.is_empty() => {
            let label = format!(" [EFFORT:{}] ", level.to_uppercase());
            Some(View::text(label).fg(colors.accent))
        }
        _ => None,
    };

    // Right side: TTFT + tokens + cost — always visible when > 0
    let mut right_parts: Vec<View> = Vec::new();

    // TTFT display
    if let Some(ms) = state.ttft_ms {
        let secs = ms as f64 / 1000.0;
        right_parts.push(View::text(format!("TTFT:{:.1}s ", secs)).fg(colors.dim));
    }

    // Token counts with deltas
    if state.tokens_in > 0 || state.tokens_out > 0 {
        let mut tok = format!("\u{2191}{}", state.tokens_in);
        if state.delta_in > 0 {
            tok.push_str(&format!("+{}", state.delta_in));
        }
        tok.push_str(&format!(" \u{2193}{}", state.tokens_out));
        if state.delta_out > 0 {
            tok.push_str(&format!("+{}", state.delta_out));
        }
        right_parts.push(View::text(format!("{} ", tok)).fg(colors.dim));
    }

    // Cost — highlighted when > $0.01
    if state.cost_usd > 0.0 {
        let cost_color = if state.cost_usd > 0.01 { colors.fg } else { colors.dim };
        right_parts.push(View::text(format!("${:.4} ", state.cost_usd)).fg(cost_color));
    }

    // Context usage bar: [████████░░] 80% context used
    let context_bar = if state.context_usage_percent > 0.0 {
        let pct = state.context_usage_percent.clamp(0.0, 100.0);
        let filled = ((pct / 100.0) * 10.0).round() as usize;
        let empty = 10_usize.saturating_sub(filled);
        let fill_str: String = "█".repeat(filled);
        let empty_str: String = "░".repeat(empty);
        Some(
            View::row()
                .child(View::text(" [".to_string()).fg(colors.dim))
                .child(View::text(fill_str).fg(colors.rate_limit_fill))
                .child(View::text(empty_str).fg(colors.rate_limit_empty))
                .child(View::text(format!("] {}% context used", pct as u32)).fg(colors.dim)),
        )
    } else {
        None
    };

    let mut row = View::row().height(SizeConstraint::Fixed(1)).child(left);

    if let Some(badge) = brief_badge {
        row = row.child(badge);
    }

    if let Some(badge) = fast_badge {
        row = row.child(badge);
    }

    if let Some(badge) = mode_badge {
        row = row.child(badge);
    }

    if let Some(badge) = effort_badge {
        row = row.child(badge);
    }

    if let Some(badge) = agent_badge {
        row = row.child(badge);
    }

    if let Some(badge) = memorix_badge {
        row = row.child(badge);
    }

    if let Some(bar) = context_bar {
        row = row.child(bar);
    }

    row = row.child(View::text(" ".to_string()).flex_grow(1.0));
    for part in right_parts {
        row = row.child(part);
    }

    row
}

fn get_mode_hints(mode: AppMode) -> &'static str {
    match mode {
        AppMode::Settings => "↑/↓ Navigate · Enter Toggle · q Close",
        AppMode::ModelPicker => "↑/↓ Navigate · Enter Select · q Close",
        AppMode::ThemePicker => "↑/↓ Navigate · Enter Select · q Close",
        AppMode::HistorySearch => "↑/↓ Navigate · Enter Select · Esc Cancel",
        AppMode::TodoPanel => "j/k Navigate · Space Toggle · a Add · d Delete · q Close",
        AppMode::DiffDialog => "y Accept · n Reject · ↑/↓ Scroll",
        AppMode::Transcript => "↑/↓ Scroll · Esc Close",
        _ => "",
    }
}
