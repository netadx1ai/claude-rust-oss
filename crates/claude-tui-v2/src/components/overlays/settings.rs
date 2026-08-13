use crate::core::view::View;
use crate::theme::ThemeColors;

/// The kind of setting entry — determines how space/enter interacts with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingKind {
    /// Boolean toggle (on/off). Space/Enter flips the value.
    Toggle,
    /// Cycle through a fixed list of string options.
    Select(Vec<String>),
    /// Managed externally (e.g. model picker). Shows value but enter does nothing inline.
    Managed,
}

#[derive(Debug, Clone)]
pub struct SettingEntry {
    /// The JSON field name in Settings (camelCase), used as the persistence key.
    pub key: String,
    /// Human-readable label shown in the UI.
    pub label: String,
    /// Category header for grouping.
    pub category: &'static str,
    /// Current display value.
    pub value: String,
    /// Interaction type.
    pub kind: SettingKind,
}

pub struct SettingsState {
    /// All setting entries (unfiltered).
    pub entries: Vec<SettingEntry>,
    /// Index into `filtered_indices` (not into `entries` directly).
    pub selected: usize,
    /// Indices into `entries` that match the current filter.
    pub filtered_indices: Vec<usize>,
    /// Whether the search/filter input is active.
    pub filter_active: bool,
    /// Current filter query string.
    pub filter_query: String,
    /// Flag set when a setting was changed and needs persistence.
    pub dirty: bool,
}

impl Default for SettingsState {
    fn default() -> Self {
        let entries = build_default_entries();
        let filtered_indices: Vec<usize> = (0..entries.len()).collect();
        Self {
            entries,
            selected: 0,
            filtered_indices,
            filter_active: false,
            filter_query: String::new(),
            dirty: false,
        }
    }
}

/// Build the full set of 30+ setting entries with sensible defaults.
fn build_default_entries() -> Vec<SettingEntry> {
    vec![
        // Appearance
        SettingEntry {
            key: "theme".into(),
            label: "Theme".into(),
            category: "Appearance",
            value: "dark".into(),
            kind: SettingKind::Select(vec![
                "auto".into(),
                "dark".into(),
                "light".into(),
                "darkHighContrast".into(),
                "lightHighContrast".into(),
                "darkAnsi".into(),
                "lightAnsi".into(),
            ]),
        },
        SettingEntry {
            key: "editorMode".into(),
            label: "Editor Mode".into(),
            category: "Appearance",
            value: "normal".into(),
            kind: SettingKind::Select(vec![
                "normal".into(),
                "vim".into(),
                "emacs".into(),
            ]),
        },
        SettingEntry {
            key: "syntaxHighlightingDisabled".into(),
            label: "Syntax Highlighting Disabled".into(),
            category: "Appearance",
            value: "off".into(),
            kind: SettingKind::Toggle,
        },
        SettingEntry {
            key: "syntaxHighlightingTheme".into(),
            label: "Syntax Highlighting Theme".into(),
            category: "Appearance",
            value: "(default)".into(),
            kind: SettingKind::Managed,
        },
        SettingEntry {
            key: "disableColors".into(),
            label: "Disable Colors".into(),
            category: "Appearance",
            value: "off".into(),
            kind: SettingKind::Toggle,
        },
        SettingEntry {
            key: "diffDisplayMode".into(),
            label: "Diff Display Mode".into(),
            category: "Appearance",
            value: "auto".into(),
            kind: SettingKind::Select(vec!["terminal".into(), "auto".into()]),
        },
        // Behavior
        SettingEntry {
            key: "thinkingEnabled".into(),
            label: "Extended Thinking".into(),
            category: "Behavior",
            value: "on".into(),
            kind: SettingKind::Toggle,
        },
        SettingEntry {
            key: "fastMode".into(),
            label: "Fast Mode".into(),
            category: "Behavior",
            value: "off".into(),
            kind: SettingKind::Toggle,
        },
        SettingEntry {
            key: "verbose".into(),
            label: "Verbose".into(),
            category: "Behavior",
            value: "off".into(),
            kind: SettingKind::Toggle,
        },
        SettingEntry {
            key: "autoCompactEnabled".into(),
            label: "Auto Compact".into(),
            category: "Behavior",
            value: "on".into(),
            kind: SettingKind::Toggle,
        },
        SettingEntry {
            key: "fileCheckpointingEnabled".into(),
            label: "File Checkpointing".into(),
            category: "Behavior",
            value: "on".into(),
            kind: SettingKind::Toggle,
        },
        SettingEntry {
            key: "defaultPermissionMode".into(),
            label: "Default Permission Mode".into(),
            category: "Behavior",
            value: "default".into(),
            kind: SettingKind::Select(vec![
                "default".into(),
                "allowApproved".into(),
                "plan".into(),
                "full".into(),
            ]),
        },
        SettingEntry {
            key: "outputStyle".into(),
            label: "Output Style".into(),
            category: "Behavior",
            value: "normal".into(),
            kind: SettingKind::Select(vec![
                "concise".into(),
                "normal".into(),
                "verbose".into(),
            ]),
        },
        SettingEntry {
            key: "autoAcceptEdits".into(),
            label: "Auto Accept Edits".into(),
            category: "Behavior",
            value: "off".into(),
            kind: SettingKind::Toggle,
        },
        SettingEntry {
            key: "tokenSaver".into(),
            label: "Token Saver".into(),
            category: "Behavior",
            value: "off".into(),
            kind: SettingKind::Toggle,
        },
        // Model
        SettingEntry {
            key: "model".into(),
            label: "Model".into(),
            category: "Model",
            value: "(default)".into(),
            kind: SettingKind::Managed,
        },
        SettingEntry {
            key: "smallModel".into(),
            label: "Small Model".into(),
            category: "Model",
            value: "(default)".into(),
            kind: SettingKind::Managed,
        },
        SettingEntry {
            key: "effortLevel".into(),
            label: "Effort Level".into(),
            category: "Model",
            value: "high".into(),
            kind: SettingKind::Select(vec![
                "low".into(),
                "medium".into(),
                "high".into(),
                "max".into(),
            ]),
        },
        // Notifications
        SettingEntry {
            key: "notificationsEnabled".into(),
            label: "Notifications".into(),
            category: "Notifications",
            value: "on".into(),
            kind: SettingKind::Toggle,
        },
        SettingEntry {
            key: "printStats".into(),
            label: "Print Token Stats".into(),
            category: "Notifications",
            value: "off".into(),
            kind: SettingKind::Toggle,
        },
        SettingEntry {
            key: "richRenderingEnabled".into(),
            label: "Rich Markdown Rendering".into(),
            category: "Notifications",
            value: "on".into(),
            kind: SettingKind::Toggle,
        },
        // Privacy
        SettingEntry {
            key: "disableTelemetry".into(),
            label: "Disable Telemetry".into(),
            category: "Privacy",
            value: "off".into(),
            kind: SettingKind::Toggle,
        },
        SettingEntry {
            key: "disableErrorReporting".into(),
            label: "Disable Error Reporting".into(),
            category: "Privacy",
            value: "off".into(),
            kind: SettingKind::Toggle,
        },
        // Limits
        SettingEntry {
            key: "maxTurns".into(),
            label: "Max Turns".into(),
            category: "Limits",
            value: "(unlimited)".into(),
            kind: SettingKind::Managed,
        },
        SettingEntry {
            key: "maxAutoTurns".into(),
            label: "Max Auto Turns".into(),
            category: "Limits",
            value: "(unlimited)".into(),
            kind: SettingKind::Managed,
        },
        SettingEntry {
            key: "maxToolConcurrency".into(),
            label: "Max Tool Concurrency".into(),
            category: "Limits",
            value: "(default)".into(),
            kind: SettingKind::Managed,
        },
        // Auto Features
        SettingEntry {
            key: "autoMemoryEnabled".into(),
            label: "Auto Memory".into(),
            category: "Auto Features",
            value: "off".into(),
            kind: SettingKind::Toggle,
        },
        SettingEntry {
            key: "promptSuggestionEnabled".into(),
            label: "Prompt Suggestions".into(),
            category: "Auto Features",
            value: "on".into(),
            kind: SettingKind::Toggle,
        },
        SettingEntry {
            key: "autoUpdateEnabled".into(),
            label: "Auto Update".into(),
            category: "Auto Features",
            value: "on".into(),
            kind: SettingKind::Toggle,
        },
        SettingEntry {
            key: "includeCoAuthoredBy".into(),
            label: "Include Co-Authored-By".into(),
            category: "Auto Features",
            value: "on".into(),
            kind: SettingKind::Toggle,
        },
        // Advanced
        SettingEntry {
            key: "vimMode".into(),
            label: "Vim Mode (input)".into(),
            category: "Advanced",
            value: "off".into(),
            kind: SettingKind::Toggle,
        },
        SettingEntry {
            key: "showThinkingSummaries".into(),
            label: "Show Thinking Summaries".into(),
            category: "Advanced",
            value: "off".into(),
            kind: SettingKind::Toggle,
        },
        SettingEntry {
            key: "briefOnly".into(),
            label: "Brief Only".into(),
            category: "Advanced",
            value: "off".into(),
            kind: SettingKind::Toggle,
        },
    ]
}

impl SettingsState {
    /// Load current values from a Settings struct into entries.
    pub fn load_from_settings(&mut self, s: &claude_config::settings::Settings) {
        for entry in &mut self.entries {
            let val = match entry.key.as_str() {
                "theme" => s
                    .theme
                    .as_ref()
                    .map(|t| format!("{:?}", t).to_lowercase()),
                "editorMode" => s
                    .editor_mode
                    .as_ref()
                    .map(|e| format!("{:?}", e).to_lowercase()),
                "syntaxHighlightingDisabled" => {
                    s.syntax_highlighting_disabled.map(bool_display)
                }
                "disableColors" => s.disable_colors.map(bool_display),
                "diffDisplayMode" => s.diff_display_mode.clone(),
                "thinkingEnabled" => s.thinking_enabled.map(bool_display),
                "fastMode" => s.fast_mode.map(bool_display),
                "verbose" => s.verbose.map(bool_display),
                "autoCompactEnabled" => s.auto_compact_enabled.map(bool_display),
                "fileCheckpointingEnabled" => {
                    s.file_checkpointing_enabled.map(bool_display)
                }
                "defaultPermissionMode" => s
                    .default_permission_mode
                    .as_ref()
                    .map(|p| format!("{:?}", p).to_lowercase()),
                "outputStyle" => s.output_style.clone(),
                "autoAcceptEdits" => s.auto_accept_edits.map(bool_display),
                "tokenSaver" => s.token_saver.map(bool_display),
                "model" => s.model.clone(),
                "smallModel" => s.small_model.clone(),
                "effortLevel" => s.effort_level.clone(),
                "notificationsEnabled" => s.notifications_enabled.map(bool_display),
                "printStats" => s.print_stats.map(bool_display),
                "richRenderingEnabled" => s.rich_rendering_enabled.map(bool_display),
                "disableTelemetry" => s.disable_telemetry.map(bool_display),
                "disableErrorReporting" => {
                    s.disable_error_reporting.map(bool_display)
                }
                "maxTurns" => s.max_turns.map(|v| v.to_string()),
                "maxAutoTurns" => s.max_auto_turns.map(|v| v.to_string()),
                "maxToolConcurrency" => {
                    s.max_tool_concurrency.map(|v| v.to_string())
                }
                "autoMemoryEnabled" => s.auto_memory_enabled.map(bool_display),
                "promptSuggestionEnabled" => {
                    s.prompt_suggestion_enabled.map(bool_display)
                }
                "autoUpdateEnabled" => s.auto_update_enabled.map(bool_display),
                "includeCoAuthoredBy" => {
                    s.include_co_authored_by.map(bool_display)
                }
                "vimMode" => s.vim_mode.map(bool_display),
                "showThinkingSummaries" => {
                    s.show_thinking_summaries.map(bool_display)
                }
                "briefOnly" => s.brief_only.map(bool_display),
                "syntaxHighlightingTheme" => s.syntax_highlighting_theme.clone(),
                _ => None,
            };
            if let Some(v) = val {
                entry.value = v;
            }
        }
        self.rebuild_filter();
    }

    /// Write changed settings to `~/.claude/settings.json`.
    pub fn persist(&self) {
        let path = claude_config::dirs::settings_file();
        let mut settings = claude_config::settings::Settings::load_from_file(&path)
            .ok()
            .flatten()
            .unwrap_or_default();

        for entry in &self.entries {
            apply_entry_to_settings(&mut settings, entry);
        }

        if let Err(e) = settings.save_to_file(&path) {
            tracing::warn!("failed to persist settings: {e}");
        }
    }

    pub fn select_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    pub fn select_down(&mut self) {
        if self.selected + 1 < self.filtered_indices.len() {
            self.selected += 1;
        }
    }

    /// Activate or deactivate the search/filter bar.
    pub fn toggle_filter(&mut self) {
        self.filter_active = !self.filter_active;
        if !self.filter_active {
            self.filter_query.clear();
            self.rebuild_filter();
        }
    }

    /// Append a character to the filter query.
    pub fn filter_push(&mut self, ch: char) {
        self.filter_query.push(ch);
        self.rebuild_filter();
    }

    /// Remove the last character from the filter query.
    pub fn filter_pop(&mut self) {
        self.filter_query.pop();
        self.rebuild_filter();
    }

    fn rebuild_filter(&mut self) {
        let q = self.filter_query.to_lowercase();
        self.filtered_indices = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                if q.is_empty() {
                    return true;
                }
                e.label.to_lowercase().contains(&q)
                    || e.key.to_lowercase().contains(&q)
                    || e.category.to_lowercase().contains(&q)
            })
            .map(|(i, _)| i)
            .collect();
        if self.filtered_indices.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.filtered_indices.len() {
            self.selected = self.filtered_indices.len() - 1;
        }
    }

    /// Activate the selected entry (space or enter). Returns (key, new_value) if changed.
    pub fn toggle_selected(&mut self) -> Option<(String, String)> {
        let real_idx = *self.filtered_indices.get(self.selected)?;
        let entry = self.entries.get_mut(real_idx)?;
        match &entry.kind {
            SettingKind::Toggle => {
                entry.value = if entry.value == "on" {
                    "off".into()
                } else {
                    "on".into()
                };
                self.dirty = true;
                Some((entry.key.clone(), entry.value.clone()))
            }
            SettingKind::Select(options) => {
                let options = options.clone();
                if let Some(idx) = options.iter().position(|o| o == &entry.value) {
                    let next = (idx + 1) % options.len();
                    entry.value = options[next].clone();
                } else if let Some(first) = options.first() {
                    entry.value = first.clone();
                }
                self.dirty = true;
                Some((entry.key.clone(), entry.value.clone()))
            }
            SettingKind::Managed => None,
        }
    }
}

fn bool_display(b: bool) -> String {
    if b { "on".into() } else { "off".into() }
}

/// Apply a single SettingEntry value back onto a Settings struct for persistence.
fn apply_entry_to_settings(
    s: &mut claude_config::settings::Settings,
    entry: &SettingEntry,
) {
    let v = &entry.value;
    match entry.key.as_str() {
        "theme" => {
            s.theme = match v.as_str() {
                "dark" => Some(claude_config::settings::Theme::Dark),
                "light" => Some(claude_config::settings::Theme::Light),
                "darkHighContrast" | "darkhighcontrast" => {
                    Some(claude_config::settings::Theme::DarkHighContrast)
                }
                "lightHighContrast" | "lighthighcontrast" => {
                    Some(claude_config::settings::Theme::LightHighContrast)
                }
                "darkAnsi" | "darkansi" => {
                    Some(claude_config::settings::Theme::DarkAnsi)
                }
                "lightAnsi" | "lightansi" => {
                    Some(claude_config::settings::Theme::LightAnsi)
                }
                "auto" => Some(claude_config::settings::Theme::Auto),
                _ => None,
            };
        }
        "editorMode" => {
            s.editor_mode = match v.as_str() {
                "normal" => Some(claude_config::settings::EditorMode::Normal),
                "vim" => Some(claude_config::settings::EditorMode::Vim),
                "emacs" => Some(claude_config::settings::EditorMode::Emacs),
                _ => None,
            };
        }
        "syntaxHighlightingDisabled" => {
            s.syntax_highlighting_disabled = Some(v == "on");
        }
        "disableColors" => {
            s.disable_colors = Some(v == "on");
        }
        "diffDisplayMode" => {
            s.diff_display_mode = Some(v.clone());
        }
        "thinkingEnabled" => {
            s.thinking_enabled = Some(v == "on");
        }
        "fastMode" => {
            s.fast_mode = Some(v == "on");
        }
        "verbose" => {
            s.verbose = Some(v == "on");
        }
        "autoCompactEnabled" => {
            s.auto_compact_enabled = Some(v == "on");
        }
        "fileCheckpointingEnabled" => {
            s.file_checkpointing_enabled = Some(v == "on");
        }
        "defaultPermissionMode" => {
            s.default_permission_mode = match v.as_str() {
                "default" => Some(claude_config::settings::PermissionMode::Default),
                "allowApproved" | "allowapproved" => {
                    Some(claude_config::settings::PermissionMode::AllowApproved)
                }
                "plan" => Some(claude_config::settings::PermissionMode::Plan),
                "full" => Some(claude_config::settings::PermissionMode::Full),
                _ => None,
            };
        }
        "outputStyle" => {
            s.output_style = Some(v.clone());
        }
        "autoAcceptEdits" => {
            s.auto_accept_edits = Some(v == "on");
        }
        "tokenSaver" => {
            s.token_saver = Some(v == "on");
        }
        "model" => {
            s.model = if v == "(default)" {
                None
            } else {
                Some(v.clone())
            };
        }
        "smallModel" => {
            s.small_model = if v == "(default)" {
                None
            } else {
                Some(v.clone())
            };
        }
        "effortLevel" => {
            s.effort_level = Some(v.clone());
        }
        "notificationsEnabled" => {
            s.notifications_enabled = Some(v == "on");
        }
        "printStats" => {
            s.print_stats = Some(v == "on");
        }
        "richRenderingEnabled" => {
            s.rich_rendering_enabled = Some(v == "on");
        }
        "disableTelemetry" => {
            s.disable_telemetry = Some(v == "on");
        }
        "disableErrorReporting" => {
            s.disable_error_reporting = Some(v == "on");
        }
        "maxTurns" => {
            s.max_turns = v.parse().ok();
        }
        "maxAutoTurns" => {
            s.max_auto_turns = v.parse().ok();
        }
        "maxToolConcurrency" => {
            s.max_tool_concurrency = v.parse().ok();
        }
        "autoMemoryEnabled" => {
            s.auto_memory_enabled = Some(v == "on");
        }
        "promptSuggestionEnabled" => {
            s.prompt_suggestion_enabled = Some(v == "on");
        }
        "autoUpdateEnabled" => {
            s.auto_update_enabled = Some(v == "on");
        }
        "includeCoAuthoredBy" => {
            s.include_co_authored_by = Some(v == "on");
        }
        "vimMode" => {
            s.vim_mode = Some(v == "on");
        }
        "showThinkingSummaries" => {
            s.show_thinking_summaries = Some(v == "on");
        }
        "briefOnly" => {
            s.brief_only = Some(v == "on");
        }
        "syntaxHighlightingTheme" => {
            s.syntax_highlighting_theme = if v == "(default)" {
                None
            } else {
                Some(v.clone())
            };
        }
        _ => {}
    }
}

pub fn render_settings(state: &SettingsState, colors: &ThemeColors) -> View {
    let mut items: Vec<View> = Vec::new();
    let mut last_category: Option<&str> = None;

    for (vi, &real_idx) in state.filtered_indices.iter().enumerate() {
        let entry = &state.entries[real_idx];
        let selected = vi == state.selected;

        // Category header.
        if last_category != Some(entry.category) {
            if last_category.is_some() {
                items.push(View::text(""));
            }
            items.push(
                View::text(format!("  {}", entry.category))
                    .fg(colors.accent)
                    .bold(),
            );
            last_category = Some(entry.category);
        }

        let indicator = if selected { "> " } else { "  " };
        let label_color = if selected { colors.accent } else { colors.fg };

        let value_display = match &entry.kind {
            SettingKind::Toggle => {
                if entry.value == "on" {
                    "[*]".into()
                } else {
                    "[ ]".into()
                }
            }
            SettingKind::Select(_) => format!("[{}]", entry.value),
            SettingKind::Managed => format!("({})", entry.value),
        };

        let kind_hint = match &entry.kind {
            SettingKind::Toggle => "",
            SettingKind::Select(_) => " <space to cycle>",
            SettingKind::Managed => " (managed)",
        };
        let hint_str = if selected { kind_hint } else { "" };

        items.push(
            View::row()
                .padding_h(1)
                .child(View::text(indicator.to_string()).fg(colors.accent))
                .child(View::text(entry.label.clone()).fg(label_color))
                .child(View::text(format!("  {}", value_display)).fg(colors.dim))
                .child(View::text(hint_str.to_string()).fg(colors.dim).dim()),
        );
    }

    let filter_view = if state.filter_active {
        View::row()
            .padding_h(1)
            .child(View::text("/ ".to_string()).fg(colors.accent))
            .child(View::text(state.filter_query.clone()).fg(colors.fg))
            .child(View::text("_".to_string()).fg(colors.accent))
    } else {
        View::text(
            "  / to search  |  space/enter to toggle  |  esc to close".to_string(),
        )
        .fg(colors.dim)
        .dim()
    };

    let count_text = format!("  {} settings", state.filtered_indices.len());

    View::column()
        .border(true)
        .border_color(colors.accent)
        .border_title(" Settings ".to_string())
        .padding(1)
        .children(items)
        .child(View::text(""))
        .child(View::text(count_text).fg(colors.dim).dim())
        .child(filter_view)
}
