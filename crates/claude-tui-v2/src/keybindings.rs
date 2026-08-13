//! Configurable keybinding system for the TUI.
//!
//! Provides a [`KeybindingManager`] that maps key combinations to [`Action`]s
//! within specific [`KeybindingContext`]s. Default bindings match the JS
//! version of Claude Code, and users can override them via
//! `~/.claude/keybindings.json`.

use std::collections::HashMap;
use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde::{Deserialize, Serialize};
use tracing::{debug, warn};

// ── Actions ────────────────────────────────────────────────────────────

/// An action that can be triggered by a keybinding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    Submit,
    Cancel,
    Quit,
    Exit,
    ScrollUp,
    ScrollDown,
    ScrollToTop,
    ScrollToBottom,
    HistoryPrev,
    HistoryNext,
    ToggleVimMode,
    AbortStreaming,
    AllowPermission,
    DenyPermission,
    AllowAlways,
    DenyAlways,
    Compact,
    ToggleThinking,
    CopyLastResponse,
    NewLine,
    // ── New actions (JS parity) ──────────────────────────────────
    ToggleTodos,
    ToggleTranscript,
    ToggleBrief,
    CycleMode,
    ModelPicker,
    FastMode,
    ThinkingToggle,
    Undo,
    ExternalEditor,
    Stash,
    KillAgents,
    ToggleExplanation,
    SelectUp,
    SelectDown,
    SelectConfirm,
    CloseOverlay,
    TabNext,
    TabPrev,
    AttachFile,
    RemoveAttachment,
    HelpToggle,
    HistorySearchOpen,
    ThemePickerOpen,
    AddTodo,
    DeleteTodo,
    ToggleStatus,
    Paste,
    PushToTalk,
    /// Toggle copy mode (disable mouse capture for terminal text selection).
    ToggleCopyMode,
    /// Background the current task (Ctrl+B in JS Claude Code).
    BackgroundTask,
    /// Expand or collapse the last sub-agent / tool-output message inline.
    ExpandLastSubMessage,
    /// Remove the last item from the queued inputs list.
    CancelQueued,
    /// Toggle the background task manager panel.
    ToggleBackgroundPanel,
    /// Paste an image from clipboard into the composer.
    ImagePaste,
    /// Toggle the teammate / pair-programming preview panel.
    ToggleTeammatePreview,
    /// Text-level undo (undo last input edit, not message rewind).
    TextUndo,
    /// Text-level redo.
    TextRedo,
}

// ── Key combo ──────────────────────────────────────────────────────────

/// A key combination: a key code plus optional modifiers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeyCombo {
    pub code: KeyCode,
    pub modifiers: KeyModifiers,
}

impl KeyCombo {
    pub const fn new(code: KeyCode, modifiers: KeyModifiers) -> Self {
        Self { code, modifiers }
    }

    pub const fn plain(code: KeyCode) -> Self {
        Self::new(code, KeyModifiers::NONE)
    }

    pub const fn ctrl(code: KeyCode) -> Self {
        Self::new(code, KeyModifiers::CONTROL)
    }

    pub const fn shift(code: KeyCode) -> Self {
        Self::new(code, KeyModifiers::SHIFT)
    }

    pub const fn alt(code: KeyCode) -> Self {
        Self::new(code, KeyModifiers::ALT)
    }

    /// Ctrl+Shift modifier combo.
    pub fn ctrl_shift(code: KeyCode) -> Self {
        Self::new(
            code,
            KeyModifiers::CONTROL.union(KeyModifiers::SHIFT),
        )
    }

    /// Returns `true` if the given crossterm key event matches this combo.
    pub fn matches(&self, event: &KeyEvent) -> bool {
        self.code == event.code && event.modifiers == self.modifiers
    }
}

// ── Context ────────────────────────────────────────────────────────────

/// Contexts in which keybindings are active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeybindingContext {
    /// Always active regardless of mode.
    Global,
    /// Active when the user is editing a prompt.
    Input,
    /// Active while the assistant is streaming.
    Streaming,
    /// Active when a permission dialog is shown.
    PermissionPrompt,
    /// Active in the settings overlay.
    Settings,
    // ── New contexts (JS parity) ─────────────────────────────────
    /// Active when autocomplete suggestions are visible.
    Autocomplete,
    /// Active when the help overlay is shown.
    Help,
    /// Active when viewing the transcript.
    Transcript,
    /// Active during history search (Ctrl+R style).
    HistorySearch,
    /// Active when the theme picker overlay is shown.
    ThemePicker,
    /// Active when the model picker overlay is shown.
    ModelPickerCtx,
    /// Active when the todo panel is shown.
    TodoPanel,
    /// Active when viewing a diff dialog.
    DiffDialog,
    /// Active when tab bar has focus.
    Tabs,
    /// Active when managing file attachments.
    Attachments,
    /// Active in the footer / status area.
    Footer,
    /// Active when navigating between messages.
    MessageSelector,
    /// Active in a generic selection list.
    Select,
    /// Active in a plugin context.
    Plugin,
    /// Active when the background task manager panel is open (Ctrl+T todo variant).
    Task,
}

// ── Single binding ─────────────────────────────────────────────────────

/// A single keybinding: maps a key combo to an action.
pub struct Keybinding {
    pub key: KeyCombo,
    pub action: Action,
    pub description: &'static str,
}

// ── Manager ────────────────────────────────────────────────────────────

/// Manages all keybindings, organized by context.
///
/// Resolution priority: context-specific bindings are checked first, then
/// [`KeybindingContext::Global`] bindings.
pub struct KeybindingManager {
    bindings: HashMap<KeybindingContext, Vec<Keybinding>>,
}

impl Default for KeybindingManager {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl KeybindingManager {
    /// Create a manager populated with the default keybindings that match the
    /// JS version of Claude Code.
    pub fn with_defaults() -> Self {
        let mut bindings: HashMap<KeybindingContext, Vec<Keybinding>> = HashMap::new();

        // ── Global ─────────────────────────────────────────────────
        bindings.insert(
            KeybindingContext::Global,
            vec![
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('c')),
                    action: Action::Quit,
                    description: "Quit the application",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('d')),
                    action: Action::Exit,
                    description: "Exit (EOF)",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::PageUp),
                    action: Action::ScrollUp,
                    description: "Scroll output up",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::PageDown),
                    action: Action::ScrollDown,
                    description: "Scroll output down",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Home),
                    action: Action::ScrollToTop,
                    description: "Scroll to top of output",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::End),
                    action: Action::ScrollToBottom,
                    description: "Scroll to bottom of output",
                },
                Keybinding {
                    key: KeyCombo::ctrl_shift(KeyCode::Char('O')),
                    action: Action::ToggleTeammatePreview,
                    description: "Toggle teammate / pair-programming preview panel",
                },
            ],
        );

        // ── Input ──────────────────────────────────────────────────
        bindings.insert(
            KeybindingContext::Input,
            vec![
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Enter),
                    action: Action::Submit,
                    description: "Submit the current prompt",
                },
                Keybinding {
                    key: KeyCombo::shift(KeyCode::Enter),
                    action: Action::NewLine,
                    description: "Insert a new line",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Esc),
                    action: Action::Cancel,
                    description: "Cancel / toggle vim normal mode",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('l')),
                    action: Action::Compact,
                    description: "Compact conversation",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('t')),
                    action: Action::ToggleTodos,
                    description: "Toggle todos panel",
                },
                // Alt+T fallback: macOS Terminal.app intercepts Ctrl+T (transpose chars).
                Keybinding {
                    key: KeyCombo::alt(KeyCode::Char('t')),
                    action: Action::ToggleTodos,
                    description: "Toggle todos panel (alt fallback)",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('o')),
                    action: Action::ExpandLastSubMessage,
                    description: "Expand/collapse last sub-agent message",
                },
                Keybinding {
                    key: KeyCombo::ctrl_shift(KeyCode::Char('B')),
                    action: Action::ToggleBrief,
                    description: "Toggle brief mode",
                },
                Keybinding {
                    key: KeyCombo::shift(KeyCode::BackTab),
                    action: Action::CycleMode,
                    description: "Cycle through modes",
                },
                Keybinding {
                    key: KeyCombo::alt(KeyCode::Char('p')),
                    action: Action::ModelPicker,
                    description: "Open model picker",
                },
                Keybinding {
                    key: KeyCombo::alt(KeyCode::Char('o')),
                    action: Action::FastMode,
                    description: "Toggle fast mode",
                },
                Keybinding {
                    key: KeyCombo::alt(KeyCode::Char('t')),
                    action: Action::ThinkingToggle,
                    description: "Toggle thinking display",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('_')),
                    action: Action::Undo,
                    description: "Undo last edit",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('g')),
                    action: Action::ExternalEditor,
                    description: "Open external editor",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('s')),
                    action: Action::Stash,
                    description: "Stash current input",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('z')),
                    action: Action::TextUndo,
                    description: "Undo last text edit",
                },
                Keybinding {
                    key: KeyCombo::ctrl_shift(KeyCode::Char('Z')),
                    action: Action::TextRedo,
                    description: "Redo last text edit",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('f')),
                    action: Action::KillAgents,
                    description: "Kill running agents",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('e')),
                    action: Action::ToggleExplanation,
                    description: "Toggle explanation panel",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('y')),
                    action: Action::CopyLastResponse,
                    description: "Copy last response",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('r')),
                    action: Action::HistorySearchOpen,
                    description: "Open history search",
                },
                Keybinding {
                    key: KeyCombo::alt(KeyCode::Char('T')),
                    action: Action::ThemePickerOpen,
                    description: "Open theme picker",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('v')),
                    action: Action::ImagePaste,
                    description: "Paste an image from clipboard into the composer",
                },
                Keybinding {
                    key: KeyCombo::new(
                        KeyCode::Char('c'),
                        KeyModifiers::CONTROL.union(KeyModifiers::ALT),
                    ),
                    action: Action::ToggleCopyMode,
                    description: "Toggle copy mode (disable mouse capture for text selection)",
                },
                Keybinding {
                    key: KeyCombo::ctrl_shift(KeyCode::Char('O')),
                    action: Action::ExpandLastSubMessage,
                    description: "Expand/collapse last sub-agent message",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('x')),
                    action: Action::CancelQueued,
                    description: "Cancel last queued message",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('b')),
                    action: Action::BackgroundTask,
                    description: "Toggle background tasks panel",
                },
            ],
        );

        // ── Streaming ──────────────────────────────────────────────
        bindings.insert(
            KeybindingContext::Streaming,
            vec![Keybinding {
                key: KeyCombo::plain(KeyCode::Esc),
                action: Action::AbortStreaming,
                description: "Abort streaming response",
            }],
        );

        // ── Permission prompt ──────────────────────────────────────
        bindings.insert(
            KeybindingContext::PermissionPrompt,
            vec![
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Char('y')),
                    action: Action::AllowPermission,
                    description: "Allow once",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Char('Y')),
                    action: Action::AllowPermission,
                    description: "Allow once",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Char('n')),
                    action: Action::DenyPermission,
                    description: "Deny",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Char('N')),
                    action: Action::DenyPermission,
                    description: "Deny",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Char('a')),
                    action: Action::AllowAlways,
                    description: "Allow always",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Char('d')),
                    action: Action::DenyAlways,
                    description: "Deny always",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Esc),
                    action: Action::DenyPermission,
                    description: "Deny (Escape)",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Enter),
                    action: Action::Submit,
                    description: "Confirm selected option",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('e')),
                    action: Action::ToggleExplanation,
                    description: "Toggle permission explanation",
                },
            ],
        );

        // ── Settings ───────────────────────────────────────────────
        bindings.insert(
            KeybindingContext::Settings,
            vec![
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Esc),
                    action: Action::Cancel,
                    description: "Close settings overlay",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Up),
                    action: Action::SelectUp,
                    description: "Navigate up in settings",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Down),
                    action: Action::SelectDown,
                    description: "Navigate down in settings",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Enter),
                    action: Action::SelectConfirm,
                    description: "Toggle / edit setting",
                },
            ],
        );

        // ── Autocomplete ───────────────────────────────────────────
        bindings.insert(
            KeybindingContext::Autocomplete,
            vec![
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Up),
                    action: Action::SelectUp,
                    description: "Previous suggestion",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Down),
                    action: Action::SelectDown,
                    description: "Next suggestion",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Tab),
                    action: Action::SelectConfirm,
                    description: "Accept suggestion",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Esc),
                    action: Action::CloseOverlay,
                    description: "Dismiss autocomplete",
                },
            ],
        );

        // ── Help ───────────────────────────────────────────────────
        bindings.insert(
            KeybindingContext::Help,
            vec![
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Esc),
                    action: Action::CloseOverlay,
                    description: "Close help",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Char('q')),
                    action: Action::CloseOverlay,
                    description: "Close help",
                },
            ],
        );

        // ── Transcript ─────────────────────────────────────────────
        bindings.insert(
            KeybindingContext::Transcript,
            vec![
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Esc),
                    action: Action::CloseOverlay,
                    description: "Close transcript",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('o')),
                    action: Action::ToggleTranscript,
                    description: "Toggle transcript",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Up),
                    action: Action::SelectUp,
                    description: "Previous message",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Down),
                    action: Action::SelectDown,
                    description: "Next message",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Enter),
                    action: Action::SelectConfirm,
                    description: "Expand/collapse message",
                },
            ],
        );

        // ── HistorySearch ──────────────────────────────────────────
        bindings.insert(
            KeybindingContext::HistorySearch,
            vec![
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Esc),
                    action: Action::CloseOverlay,
                    description: "Cancel search",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Enter),
                    action: Action::SelectConfirm,
                    description: "Use selected history entry",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Up),
                    action: Action::SelectUp,
                    description: "Previous match",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Down),
                    action: Action::SelectDown,
                    description: "Next match",
                },
            ],
        );

        // ── ThemePicker ────────────────────────────────────────────
        bindings.insert(
            KeybindingContext::ThemePicker,
            vec![
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Esc),
                    action: Action::CloseOverlay,
                    description: "Close theme picker",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Up),
                    action: Action::SelectUp,
                    description: "Previous theme",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Down),
                    action: Action::SelectDown,
                    description: "Next theme",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Enter),
                    action: Action::SelectConfirm,
                    description: "Apply theme",
                },
            ],
        );

        // ── TodoPanel ──────────────────────────────────────────
        bindings.insert(
            KeybindingContext::TodoPanel,
            vec![
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Esc),
                    action: Action::CloseOverlay,
                    description: "Close todo panel",
                },
                Keybinding {
                    key: KeyCombo::ctrl(KeyCode::Char('t')),
                    action: Action::CloseOverlay,
                    description: "Toggle todo panel",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Up),
                    action: Action::SelectUp,
                    description: "Previous todo",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Down),
                    action: Action::SelectDown,
                    description: "Next todo",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Char(' ')),
                    action: Action::ToggleStatus,
                    description: "Toggle todo status",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Enter),
                    action: Action::SelectConfirm,
                    description: "Edit todo content",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Char('a')),
                    action: Action::AddTodo,
                    description: "Add new todo",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Char('d')),
                    action: Action::DeleteTodo,
                    description: "Delete selected todo",
                },
            ],
        );

        // ── ModelPicker ────────────────────────────────────────────
        bindings.insert(
            KeybindingContext::ModelPickerCtx,
            vec![
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Esc),
                    action: Action::CloseOverlay,
                    description: "Close model picker",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Up),
                    action: Action::SelectUp,
                    description: "Previous model",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Down),
                    action: Action::SelectDown,
                    description: "Next model",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Enter),
                    action: Action::SelectConfirm,
                    description: "Select model",
                },
            ],
        );

        // ── DiffDialog ─────────────────────────────────────────────
        bindings.insert(
            KeybindingContext::DiffDialog,
            vec![
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Esc),
                    action: Action::CloseOverlay,
                    description: "Close diff view",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Char('y')),
                    action: Action::AllowPermission,
                    description: "Accept changes",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Char('n')),
                    action: Action::DenyPermission,
                    description: "Reject changes",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Enter),
                    action: Action::Submit,
                    description: "Accept changes",
                },
            ],
        );

        // ── Tabs ───────────────────────────────────────────────────
        bindings.insert(
            KeybindingContext::Tabs,
            vec![
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Left),
                    action: Action::TabPrev,
                    description: "Previous tab",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Right),
                    action: Action::TabNext,
                    description: "Next tab",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Enter),
                    action: Action::SelectConfirm,
                    description: "Focus selected tab",
                },
            ],
        );

        // ── Attachments ────────────────────────────────────────────
        bindings.insert(
            KeybindingContext::Attachments,
            vec![
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Esc),
                    action: Action::CloseOverlay,
                    description: "Close attachments panel",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Enter),
                    action: Action::AttachFile,
                    description: "Add attachment",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Delete),
                    action: Action::RemoveAttachment,
                    description: "Remove attachment",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Up),
                    action: Action::SelectUp,
                    description: "Previous attachment",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Down),
                    action: Action::SelectDown,
                    description: "Next attachment",
                },
            ],
        );

        // ── Footer ─────────────────────────────────────────────────
        bindings.insert(
            KeybindingContext::Footer,
            vec![Keybinding {
                key: KeyCombo::plain(KeyCode::F(1)),
                action: Action::HelpToggle,
                description: "Toggle help display",
            }],
        );

        // ── MessageSelector ────────────────────────────────────────
        bindings.insert(
            KeybindingContext::MessageSelector,
            vec![
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Up),
                    action: Action::SelectUp,
                    description: "Previous message",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Down),
                    action: Action::SelectDown,
                    description: "Next message",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Enter),
                    action: Action::SelectConfirm,
                    description: "Select message",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Esc),
                    action: Action::CloseOverlay,
                    description: "Exit message selection",
                },
            ],
        );

        // ── Select ─────────────────────────────────────────────────
        bindings.insert(
            KeybindingContext::Select,
            vec![
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Up),
                    action: Action::SelectUp,
                    description: "Previous item",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Down),
                    action: Action::SelectDown,
                    description: "Next item",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Enter),
                    action: Action::SelectConfirm,
                    description: "Confirm selection",
                },
                Keybinding {
                    key: KeyCombo::plain(KeyCode::Esc),
                    action: Action::CloseOverlay,
                    description: "Cancel selection",
                },
            ],
        );

        // ── Plugin ─────────────────────────────────────────────────
        bindings.insert(
            KeybindingContext::Plugin,
            vec![Keybinding {
                key: KeyCombo::plain(KeyCode::Esc),
                action: Action::CloseOverlay,
                description: "Close plugin view",
            }],
        );

        // ── Task ───────────────────────────────────────────────────
        bindings.insert(
            KeybindingContext::Task,
            vec![Keybinding {
                key: KeyCombo::ctrl(KeyCode::Char('b')),
                action: Action::BackgroundTask,
                description: "Background the current task",
            }],
        );

        Self { bindings }
    }

    /// Attempt to load custom keybindings from `~/.claude/keybindings.json`.
    ///
    /// Custom bindings *override* defaults for the same context+key combo; they
    /// do not replace the entire table.
    pub fn load_custom_bindings(&mut self) {
        let path = claude_config::dirs::claude_dir().join("keybindings.json");
        self.load_from_file(&path);
    }

    /// Load custom bindings from a specific file path.
    fn load_from_file(&mut self, path: &Path) {
        let content = match std::fs::read_to_string(path) {
            Ok(c) => c,
            Err(_) => {
                debug!("no custom keybindings file at {}", path.display());
                return;
            }
        };

        let custom: Vec<CustomKeybinding> = match serde_json::from_str(&content) {
            Ok(v) => v,
            Err(e) => {
                warn!(
                    "failed to parse keybindings file {}: {}",
                    path.display(),
                    e
                );
                return;
            }
        };

        for ck in custom {
            let Some(context) = parse_context(&ck.context) else {
                warn!("unknown keybinding context: {:?}", ck.context);
                continue;
            };
            let Some(action) = parse_action(&ck.action) else {
                warn!("unknown keybinding action: {:?}", ck.action);
                continue;
            };
            let Some(key) = parse_key_combo(&ck.key) else {
                warn!("unparseable key combo: {:?}", ck.key);
                continue;
            };

            // Remove any existing binding with the same key in that context.
            if let Some(bindings) = self.bindings.get_mut(&context) {
                for b in bindings.iter() {
                    if b.key.matches_combo(&key) {
                        warn!(
                            "custom keybinding {:?} -> {:?} shadows default {:?} -> {:?} in {:?}",
                            ck.key, ck.action, ck.key, b.action, ck.context
                        );
                    }
                }
                bindings.retain(|b| !b.key.matches_combo(&key));
            }

            let entry = self.bindings.entry(context).or_default();
            entry.push(Keybinding {
                key,
                action,
                description: "custom",
            });

            debug!(
                "loaded custom keybinding: {:?} -> {:?} in {:?}",
                ck.key, ck.action, ck.context
            );
        }
    }

    /// Resolve a key event to an action.
    ///
    /// Checks the given context first, then falls back to
    /// [`KeybindingContext::Global`].
    pub fn resolve(&self, context: KeybindingContext, event: &KeyEvent) -> Option<Action> {
        // Check context-specific bindings first.
        if let Some(bindings) = self.bindings.get(&context) {
            for binding in bindings {
                if binding.key.matches(event) {
                    return Some(binding.action);
                }
            }
        }

        // Fallback to global bindings.
        if context != KeybindingContext::Global {
            if let Some(global_bindings) = self.bindings.get(&KeybindingContext::Global) {
                for binding in global_bindings {
                    if binding.key.matches(event) {
                        return Some(binding.action);
                    }
                }
            }
        }

        None
    }

    /// List all bindings for a given context (including global).
    pub fn bindings_for(&self, context: KeybindingContext) -> Vec<&Keybinding> {
        let mut result: Vec<&Keybinding> = Vec::new();
        if let Some(bindings) = self.bindings.get(&context) {
            result.extend(bindings.iter());
        }
        if context != KeybindingContext::Global {
            if let Some(global_bindings) = self.bindings.get(&KeybindingContext::Global) {
                result.extend(global_bindings.iter());
            }
        }
        result
    }
}

// ── Combo helper ───────────────────────────────────────────────────────

impl KeyCombo {
    /// Returns `true` if another combo has the same key and modifiers.
    fn matches_combo(&self, other: &KeyCombo) -> bool {
        self.code == other.code && self.modifiers == other.modifiers
    }
}

// ── Custom keybinding JSON schema ──────────────────────────────────────

/// Schema for entries in `~/.claude/keybindings.json`.
///
/// Example:
/// ```json
/// [
///   { "context": "input", "key": "ctrl+enter", "action": "submit" },
///   { "context": "global", "key": "ctrl+q", "action": "quit" }
/// ]
/// ```
#[derive(Debug, Deserialize, Serialize)]
struct CustomKeybinding {
    context: String,
    key: String,
    action: String,
}

fn parse_context(s: &str) -> Option<KeybindingContext> {
    match s.to_lowercase().as_str() {
        "global" => Some(KeybindingContext::Global),
        "input" => Some(KeybindingContext::Input),
        "streaming" => Some(KeybindingContext::Streaming),
        "permission" | "permissionprompt" | "permission_prompt" => {
            Some(KeybindingContext::PermissionPrompt)
        }
        "settings" => Some(KeybindingContext::Settings),
        "autocomplete" => Some(KeybindingContext::Autocomplete),
        "help" => Some(KeybindingContext::Help),
        "transcript" => Some(KeybindingContext::Transcript),
        "historysearch" | "history_search" => Some(KeybindingContext::HistorySearch),
        "themepicker" | "theme_picker" => Some(KeybindingContext::ThemePicker),
        "modelpicker" | "model_picker" => Some(KeybindingContext::ModelPickerCtx),
        "todopanel" | "todo_panel" => Some(KeybindingContext::TodoPanel),
        "diffdialog" | "diff_dialog" => Some(KeybindingContext::DiffDialog),
        "tabs" => Some(KeybindingContext::Tabs),
        "attachments" => Some(KeybindingContext::Attachments),
        "footer" => Some(KeybindingContext::Footer),
        "messageselector" | "message_selector" => Some(KeybindingContext::MessageSelector),
        "select" => Some(KeybindingContext::Select),
        "plugin" => Some(KeybindingContext::Plugin),
        "task" => Some(KeybindingContext::Task),
        _ => None,
    }
}

fn parse_action(s: &str) -> Option<Action> {
    match s.to_lowercase().as_str() {
        "submit" => Some(Action::Submit),
        "cancel" => Some(Action::Cancel),
        "quit" => Some(Action::Quit),
        "exit" => Some(Action::Exit),
        "scrollup" | "scroll_up" => Some(Action::ScrollUp),
        "scrolldown" | "scroll_down" => Some(Action::ScrollDown),
        "scrolltotop" | "scroll_to_top" => Some(Action::ScrollToTop),
        "scrolltobottom" | "scroll_to_bottom" => Some(Action::ScrollToBottom),
        "historyprev" | "history_prev" => Some(Action::HistoryPrev),
        "historynext" | "history_next" => Some(Action::HistoryNext),
        "togglevimmode" | "toggle_vim_mode" => Some(Action::ToggleVimMode),
        "abortstreaming" | "abort_streaming" | "abort" => Some(Action::AbortStreaming),
        "allowpermission" | "allow_permission" | "allow" => Some(Action::AllowPermission),
        "denypermission" | "deny_permission" | "deny" => Some(Action::DenyPermission),
        "allowalways" | "allow_always" => Some(Action::AllowAlways),
        "denyalways" | "deny_always" => Some(Action::DenyAlways),
        "compact" => Some(Action::Compact),
        "togglerthinking" | "toggle_thinking" => Some(Action::ToggleThinking),
        "copylastresponse" | "copy_last_response" | "copy" => Some(Action::CopyLastResponse),
        "newline" | "new_line" => Some(Action::NewLine),
        "toggletodos" | "toggle_todos" => Some(Action::ToggleTodos),
        "toggletranscript" | "toggle_transcript" => Some(Action::ToggleTranscript),
        "togglebrief" | "toggle_brief" => Some(Action::ToggleBrief),
        "cyclemode" | "cycle_mode" => Some(Action::CycleMode),
        "modelpicker" | "model_picker" => Some(Action::ModelPicker),
        "fastmode" | "fast_mode" => Some(Action::FastMode),
        "thinkingtoggle" | "thinking_toggle" => Some(Action::ThinkingToggle),
        "undo" => Some(Action::Undo),
        "externaleditor" | "external_editor" => Some(Action::ExternalEditor),
        "stash" => Some(Action::Stash),
        "textundo" | "text_undo" => Some(Action::TextUndo),
        "textredo" | "text_redo" => Some(Action::TextRedo),
        "killagents" | "kill_agents" => Some(Action::KillAgents),
        "toggleexplanation" | "toggle_explanation" => Some(Action::ToggleExplanation),
        "selectup" | "select_up" => Some(Action::SelectUp),
        "selectdown" | "select_down" => Some(Action::SelectDown),
        "selectconfirm" | "select_confirm" => Some(Action::SelectConfirm),
        "closeoverlay" | "close_overlay" => Some(Action::CloseOverlay),
        "tabnext" | "tab_next" => Some(Action::TabNext),
        "tabprev" | "tab_prev" => Some(Action::TabPrev),
        "attachfile" | "attach_file" => Some(Action::AttachFile),
        "removeattachment" | "remove_attachment" => Some(Action::RemoveAttachment),
        "helptoggle" | "help_toggle" => Some(Action::HelpToggle),
        "historysearchopen" | "history_search_open" => Some(Action::HistorySearchOpen),
        "themepickeropen" | "theme_picker_open" => Some(Action::ThemePickerOpen),
        "addtodo" | "add_todo" => Some(Action::AddTodo),
        "deletetodo" | "delete_todo" => Some(Action::DeleteTodo),
        "togglestatus" | "toggle_status" => Some(Action::ToggleStatus),
        "paste" => Some(Action::Paste),
        "pushtotalk" | "push_to_talk" => Some(Action::PushToTalk),
        "togglecopymode" | "toggle_copy_mode" => Some(Action::ToggleCopyMode),
        "backgroundtask" | "background_task" => Some(Action::BackgroundTask),
        "expandlastsubmessage" | "expand_last_sub_message" => Some(Action::ExpandLastSubMessage),
        "cancelqueued" | "cancel_queued" => Some(Action::CancelQueued),
        "togglebackgroundpanel" | "toggle_background_panel" => Some(Action::ToggleBackgroundPanel),
        "imagepaste" | "image_paste" => Some(Action::ImagePaste),
        "toggleteammatepreview" | "toggle_teammate_preview" => Some(Action::ToggleTeammatePreview),
        _ => None,
    }
}

/// Parse a key combo string like `"ctrl+c"`, `"shift+enter"`, `"esc"`, `"a"`.
fn parse_key_combo(s: &str) -> Option<KeyCombo> {
    let parts: Vec<&str> = s.split('+').collect();
    let mut modifiers = KeyModifiers::NONE;
    let mut key_part = "";

    for part in &parts {
        match part.to_lowercase().as_str() {
            "ctrl" | "control" => modifiers |= KeyModifiers::CONTROL,
            "shift" => modifiers |= KeyModifiers::SHIFT,
            "alt" | "meta" | "opt" | "option" => modifiers |= KeyModifiers::ALT,
            _ => key_part = part,
        }
    }

    let code = match key_part.to_lowercase().as_str() {
        "enter" | "return" => KeyCode::Enter,
        "esc" | "escape" => KeyCode::Esc,
        "tab" => KeyCode::Tab,
        "backtab" => KeyCode::BackTab,
        "backspace" => KeyCode::Backspace,
        "delete" | "del" => KeyCode::Delete,
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" | "page_up" => KeyCode::PageUp,
        "pagedown" | "page_down" => KeyCode::PageDown,
        "space" | " " => KeyCode::Char(' '),
        s if s.len() == 1 => KeyCode::Char(s.chars().next().unwrap()),
        s if s.starts_with('f') => {
            let n: u8 = s[1..].parse().ok()?;
            KeyCode::F(n)
        }
        _ => return None,
    };

    Some(KeyCombo::new(code, modifiers))
}

// ── Tests ──────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_bindings_resolve_ctrl_c() {
        let mgr = KeybindingManager::with_defaults();
        let event = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(
            mgr.resolve(KeybindingContext::Input, &event),
            Some(Action::Quit)
        );
    }

    #[test]
    fn default_bindings_resolve_enter_in_input() {
        let mgr = KeybindingManager::with_defaults();
        let event = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(
            mgr.resolve(KeybindingContext::Input, &event),
            Some(Action::Submit)
        );
    }

    #[test]
    fn default_bindings_resolve_esc_in_streaming() {
        let mgr = KeybindingManager::with_defaults();
        let event = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(
            mgr.resolve(KeybindingContext::Streaming, &event),
            Some(Action::AbortStreaming)
        );
    }

    #[test]
    fn permission_y_allows() {
        let mgr = KeybindingManager::with_defaults();
        let event = KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE);
        assert_eq!(
            mgr.resolve(KeybindingContext::PermissionPrompt, &event),
            Some(Action::AllowPermission)
        );
    }

    #[test]
    fn parse_key_combo_works() {
        let combo = parse_key_combo("ctrl+c").unwrap();
        assert_eq!(combo.code, KeyCode::Char('c'));
        assert!(combo.modifiers.contains(KeyModifiers::CONTROL));

        let combo = parse_key_combo("enter").unwrap();
        assert_eq!(combo.code, KeyCode::Enter);
        assert_eq!(combo.modifiers, KeyModifiers::NONE);

        let combo = parse_key_combo("shift+enter").unwrap();
        assert_eq!(combo.code, KeyCode::Enter);
        assert!(combo.modifiers.contains(KeyModifiers::SHIFT));
    }

    #[test]
    fn parse_context_and_action() {
        assert_eq!(parse_context("global"), Some(KeybindingContext::Global));
        assert_eq!(parse_context("input"), Some(KeybindingContext::Input));
        assert_eq!(parse_action("submit"), Some(Action::Submit));
        assert_eq!(parse_action("quit"), Some(Action::Quit));
        assert_eq!(parse_action("scroll_up"), Some(Action::ScrollUp));
    }

    #[test]
    fn context_specific_overrides_global() {
        let mgr = KeybindingManager::with_defaults();
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        // In streaming context, Esc = AbortStreaming (not Cancel which would be global)
        assert_eq!(
            mgr.resolve(KeybindingContext::Streaming, &esc),
            Some(Action::AbortStreaming)
        );
    }

    #[test]
    fn new_contexts_resolve() {
        let mgr = KeybindingManager::with_defaults();
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        assert_eq!(
            mgr.resolve(KeybindingContext::Help, &esc),
            Some(Action::CloseOverlay)
        );
        assert_eq!(
            mgr.resolve(KeybindingContext::ModelPickerCtx, &esc),
            Some(Action::CloseOverlay)
        );
    }

    #[test]
    fn new_actions_parse() {
        assert_eq!(parse_action("toggle_todos"), Some(Action::ToggleTodos));
        assert_eq!(parse_action("model_picker"), Some(Action::ModelPicker));
        assert_eq!(parse_action("fast_mode"), Some(Action::FastMode));
        assert_eq!(parse_action("kill_agents"), Some(Action::KillAgents));
        assert_eq!(parse_action("exit"), Some(Action::Exit));
    }

    #[test]
    fn new_contexts_parse() {
        assert_eq!(parse_context("autocomplete"), Some(KeybindingContext::Autocomplete));
        assert_eq!(parse_context("help"), Some(KeybindingContext::Help));
        assert_eq!(parse_context("transcript"), Some(KeybindingContext::Transcript));
        assert_eq!(parse_context("themepicker"), Some(KeybindingContext::ThemePicker));
        assert_eq!(parse_context("plugin"), Some(KeybindingContext::Plugin));
    }

    #[test]
    fn meta_parses_as_alt() {
        let combo = parse_key_combo("meta+p").unwrap();
        assert!(combo.modifiers.contains(KeyModifiers::ALT));
        assert_eq!(combo.code, KeyCode::Char('p'));
    }
}
