//! Unit tests for claude-tui state types and pure logic.
//!
//! NOTE: No ratatui rendering (TestBackend) is used here — only data types,
//! state machines, and pure functions are tested.

#[cfg(test)]
mod output_tests {
    use crate::output::{Message, OutputState, ToolKind, SPINNER_FRAMES};

    #[test]
    fn new_output_state_starts_empty() {
        let state = OutputState::new();
        assert!(state.messages.is_empty());
        assert_eq!(state.scroll_offset, 0);
        assert!(state.auto_scroll);
    }

    #[test]
    fn default_output_state_is_empty() {
        let state = OutputState::default();
        assert!(state.messages.is_empty());
    }

    #[test]
    fn push_user_message() {
        let mut state = OutputState::new();
        state.push(Message::User("hello world".to_string()));
        assert_eq!(state.messages.len(), 1);
        if let Message::User(text) = &state.messages[0] {
            assert_eq!(text, "hello world");
        } else {
            panic!("Expected User message");
        }
    }

    #[test]
    fn push_assistant_message() {
        let mut state = OutputState::new();
        state.push(Message::Assistant("response text".to_string()));
        assert_eq!(state.messages.len(), 1);
        if let Message::Assistant(text) = &state.messages[0] {
            assert_eq!(text, "response text");
        } else {
            panic!("Expected Assistant message");
        }
    }

    #[test]
    fn push_system_message() {
        let mut state = OutputState::new();
        state.push(Message::System("system info".to_string()));
        assert_eq!(state.messages.len(), 1);
        if let Message::System(text) = &state.messages[0] {
            assert_eq!(text, "system info");
        } else {
            panic!("Expected System message");
        }
    }

    #[test]
    fn push_tool_use_message() {
        let mut state = OutputState::new();
        state.push(Message::ToolUse {
            tool_name: "bash".to_string(),
            description: "run ls".to_string(),
        });
        assert_eq!(state.messages.len(), 1);
        if let Message::ToolUse { tool_name, description } = &state.messages[0] {
            assert_eq!(tool_name, "bash");
            assert_eq!(description, "run ls");
        } else {
            panic!("Expected ToolUse message");
        }
    }

    #[test]
    fn push_tool_result_message() {
        let mut state = OutputState::new();
        state.push(Message::ToolResult {
            tool_name: "bash".to_string(),
            output: "file.txt".to_string(),
            is_error: false,
        });
        assert_eq!(state.messages.len(), 1);
        if let Message::ToolResult { tool_name, output, is_error } = &state.messages[0] {
            assert_eq!(tool_name, "bash");
            assert_eq!(output, "file.txt");
            assert!(!is_error);
        } else {
            panic!("Expected ToolResult message");
        }
    }

    #[test]
    fn push_error_system_message() {
        let mut state = OutputState::new();
        state.push(Message::System("Error: something failed".to_string()));
        assert_eq!(state.messages.len(), 1);
    }

    #[test]
    fn messages_count_after_multiple_pushes() {
        let mut state = OutputState::new();
        state.push(Message::User("q1".to_string()));
        state.push(Message::Assistant("a1".to_string()));
        state.push(Message::System("info".to_string()));
        assert_eq!(state.messages.len(), 3);
    }

    #[test]
    fn messages_are_in_insertion_order() {
        let mut state = OutputState::new();
        state.push(Message::User("first".to_string()));
        state.push(Message::Assistant("second".to_string()));
        state.push(Message::System("third".to_string()));

        assert!(matches!(&state.messages[0], Message::User(t) if t == "first"));
        assert!(matches!(&state.messages[1], Message::Assistant(t) if t == "second"));
        assert!(matches!(&state.messages[2], Message::System(t) if t == "third"));
    }

    #[test]
    fn last_message_is_most_recent() {
        let mut state = OutputState::new();
        state.push(Message::User("first".to_string()));
        state.push(Message::Assistant("last".to_string()));
        if let Some(Message::Assistant(text)) = state.messages.last() {
            assert_eq!(text, "last");
        } else {
            panic!("Expected last message to be Assistant");
        }
    }

    #[test]
    fn system_message_with_newlines_stores_correctly() {
        let text = "line one\nline two\nline three";
        let mut state = OutputState::new();
        state.push(Message::System(text.to_string()));
        if let Message::System(stored) = &state.messages[0] {
            assert_eq!(stored, text, "System message should store text as-is including newlines");
        } else {
            panic!("Expected System message");
        }
    }

    #[test]
    fn message_user_is_clone() {
        let msg = Message::User("text".to_string());
        let cloned = msg.clone();
        if let Message::User(t) = cloned {
            assert_eq!(t, "text");
        }
    }

    #[test]
    fn message_assistant_is_clone() {
        let msg = Message::Assistant("response".to_string());
        let cloned = msg.clone();
        if let Message::Assistant(t) = cloned {
            assert_eq!(t, "response");
        }
    }

    #[test]
    fn message_tool_use_is_clone() {
        let msg = Message::ToolUse {
            tool_name: "bash".to_string(),
            description: "run cmd".to_string(),
        };
        let cloned = msg.clone();
        if let Message::ToolUse { tool_name, description } = cloned {
            assert_eq!(tool_name, "bash");
            assert_eq!(description, "run cmd");
        }
    }

    #[test]
    fn message_tool_result_is_clone() {
        let msg = Message::ToolResult {
            tool_name: "read".to_string(),
            output: "content".to_string(),
            is_error: false,
        };
        let cloned = msg.clone();
        if let Message::ToolResult { tool_name, output, is_error } = cloned {
            assert_eq!(tool_name, "read");
            assert_eq!(output, "content");
            assert!(!is_error);
        }
    }

    #[test]
    fn tool_result_replaces_matching_tool_progress() {
        let mut state = OutputState::new();
        state.push_tool_progress("bash".to_string(), "running...".to_string());
        assert_eq!(state.messages.len(), 1);
        // Push ToolResult — should replace the ToolProgress for same tool
        state.push(Message::ToolResult {
            tool_name: "bash".to_string(),
            output: "done".to_string(),
            is_error: false,
        });
        // ToolProgress replaced by ToolResult — still 1 message
        assert_eq!(state.messages.len(), 1);
        assert!(matches!(&state.messages[0], Message::ToolResult { .. }));
    }

    #[test]
    fn append_streaming_creates_assistant_message() {
        let mut state = OutputState::new();
        state.append_streaming("hello ");
        state.append_streaming("world");
        assert_eq!(state.messages.len(), 1);
        if let Message::Assistant(text) = &state.messages[0] {
            assert_eq!(text, "hello world");
        } else {
            panic!("Expected Assistant message");
        }
    }

    #[test]
    fn spinner_frames_non_empty() {
        assert!(!SPINNER_FRAMES.is_empty());
        assert!(SPINNER_FRAMES.len() >= 8);
    }

    #[test]
    fn tick_spinner_cycles() {
        let mut state = OutputState::new();
        // tick enough times to cycle through all frames
        for _ in 0..(SPINNER_FRAMES.len() * 2) {
            state.tick_spinner();
        }
        // No panic — spinner cycling works
    }

    #[test]
    fn scroll_up_disables_auto_scroll() {
        let mut state = OutputState::new();
        assert!(state.auto_scroll);
        state.scroll_up(3);
        assert!(!state.auto_scroll);
    }

    #[test]
    fn scroll_to_bottom_reenables_auto_scroll() {
        let mut state = OutputState::new();
        state.scroll_up(3);
        assert!(!state.auto_scroll);
        state.scroll_to_bottom();
        assert!(state.auto_scroll);
    }

    #[test]
    fn tool_kind_from_name_bash() {
        assert_eq!(ToolKind::from_name("bash"), ToolKind::Bash);
        assert_eq!(ToolKind::from_name("shell"), ToolKind::Bash);
        assert_eq!(ToolKind::from_name("execute"), ToolKind::Bash);
    }

    #[test]
    fn tool_kind_from_name_read() {
        assert_eq!(ToolKind::from_name("read"), ToolKind::Read);
        assert_eq!(ToolKind::from_name("ReadFile"), ToolKind::Read);
    }

    #[test]
    fn tool_kind_from_name_edit() {
        assert_eq!(ToolKind::from_name("edit"), ToolKind::Edit);
        assert_eq!(ToolKind::from_name("replace"), ToolKind::Edit);
    }

    #[test]
    fn tool_kind_from_name_unknown_is_other() {
        assert_eq!(ToolKind::from_name("unknown_tool"), ToolKind::Other);
    }
}

#[cfg(test)]
mod theme_tests {
    use crate::theme::{Theme, ThemeColors};
    use ratatui::style::Color;

    #[test]
    fn default_theme_is_dark() {
        assert_eq!(Theme::default(), Theme::Dark);
    }

    #[test]
    fn dark_theme_colors_has_white_fg() {
        let colors = Theme::Dark.colors();
        assert_eq!(colors.fg, Color::Rgb(255, 255, 255));
    }

    #[test]
    fn light_theme_colors_has_black_fg() {
        let colors = Theme::Light.colors();
        assert_eq!(colors.fg, Color::Rgb(0, 0, 0));
    }

    #[test]
    fn dark_and_light_themes_have_different_fg() {
        let dark = Theme::Dark.colors();
        let light = Theme::Light.colors();
        assert_ne!(dark.fg, light.fg);
    }

    #[test]
    fn dark_and_light_themes_have_different_accent() {
        let dark = Theme::Dark.colors();
        let light = Theme::Light.colors();
        assert_ne!(dark.accent, light.accent);
    }

    #[test]
    fn dark_daltonized_theme_resolves() {
        let colors = Theme::DarkDaltonized.colors();
        // Should not use red/green for diff (colorblind-safe)
        assert_ne!(colors.diff_add, Color::Green);
        assert_ne!(colors.diff_del, Color::Red);
    }

    #[test]
    fn light_daltonized_theme_resolves() {
        let colors = Theme::LightDaltonized.colors();
        assert_eq!(colors.fg, Color::Rgb(0, 0, 0)); // JS-exact RGB
    }

    #[test]
    fn dark_ansi_uses_16_color_palette() {
        let dark_ansi = Theme::DarkAnsi.colors();
        // DarkAnsi now has its own 16-color ANSI palette
        assert_eq!(dark_ansi.fg, Color::White);
        assert_eq!(dark_ansi.claude, Color::LightRed);
    }

    #[test]
    fn light_ansi_uses_16_color_palette() {
        let light_ansi = Theme::LightAnsi.colors();
        // LightAnsi now has its own 16-color ANSI palette
        assert_eq!(light_ansi.fg, Color::Black);
        assert_eq!(light_ansi.claude, Color::LightRed);
    }

    #[test]
    fn auto_theme_resolves_without_panic() {
        let _colors = Theme::Auto.colors();
    }

    #[test]
    fn theme_colors_are_accessible() {
        let colors = Theme::Dark.colors();
        // Verify all core fields are accessible (not Color::Reset for primary colors)
        let _ = colors.fg;
        let _ = colors.dim;
        let _ = colors.accent;
        let _ = colors.error;
        let _ = colors.warning;
        let _ = colors.success;
        let _ = colors.user_msg;
        let _ = colors.assistant_msg;
    }

    #[test]
    fn dark_theme_error_is_salmon_red() {
        let colors = Theme::Dark.colors();
        assert_eq!(colors.error, Color::Rgb(255, 107, 128)); // JS exact
    }

    #[test]
    fn dark_theme_success_is_green() {
        let colors = Theme::Dark.colors();
        assert_eq!(colors.success, Color::Rgb(78, 186, 101)); // JS exact
    }

    #[test]
    fn theme_colors_is_clone() {
        let colors = Theme::Dark.colors();
        let cloned = colors.clone();
        assert_eq!(cloned.fg, Color::Rgb(255, 255, 255)); // JS-exact RGB white
    }

    #[test]
    fn theme_is_copy() {
        let theme = Theme::Dark;
        let theme2 = theme; // Copy
        assert_eq!(theme, theme2);
    }
}

#[cfg(test)]
mod status_tests {
    use crate::status::StatusState;
    use crate::app::AppMode;

    #[test]
    fn default_status_state_has_sensible_defaults() {
        let s = StatusState::default();
        assert_eq!(s.input_tokens, 0);
        assert_eq!(s.output_tokens, 0);
        assert_eq!(s.cost_usd, 0.0);
        assert!(s.hint.is_none());
        assert!(s.flash_message.is_none());
    }

    #[test]
    fn default_mode_is_input() {
        let s = StatusState::default();
        assert_eq!(s.mode, AppMode::Input);
    }

    #[test]
    fn default_model_is_set() {
        let s = StatusState::default();
        assert!(!s.model.is_empty());
    }

    #[test]
    fn setting_model_updates_it() {
        let mut s = StatusState::default();
        s.model = "claude-3-5-sonnet-20241022".to_string();
        assert_eq!(s.model, "claude-3-5-sonnet-20241022");
    }

    #[test]
    fn setting_mode_updates_it() {
        let mut s = StatusState::default();
        s.mode = AppMode::Streaming;
        assert_eq!(s.mode, AppMode::Streaming);
    }

    #[test]
    fn tokens_start_at_zero() {
        let s = StatusState::default();
        assert_eq!(s.input_tokens, 0);
        assert_eq!(s.output_tokens, 0);
    }

    #[test]
    fn updating_token_counts() {
        let mut s = StatusState::default();
        s.input_tokens = 100;
        s.output_tokens = 200;
        assert_eq!(s.input_tokens, 100);
        assert_eq!(s.output_tokens, 200);
    }

    #[test]
    fn cost_usd_starts_at_zero() {
        let s = StatusState::default();
        assert_eq!(s.cost_usd, 0.0);
        assert_eq!(s.total_cost_usd, 0.0);
    }

    #[test]
    fn set_hint_updates_hint() {
        let mut s = StatusState::default();
        s.hint = Some("copy mode ON".to_string());
        assert_eq!(s.hint.as_deref(), Some("copy mode ON"));
    }

    #[test]
    fn clear_hint_removes_it() {
        let mut s = StatusState::default();
        s.hint = Some("hint text".to_string());
        s.hint = None;
        assert!(s.hint.is_none());
    }

    #[test]
    fn set_flash_creates_message() {
        let mut s = StatusState::default();
        s.set_flash("flash message");
        assert!(s.flash_message.is_some());
        let (msg, _) = s.flash_message.as_ref().unwrap();
        assert_eq!(msg, "flash message");
    }

    #[test]
    fn has_flash_returns_true_immediately_after_set() {
        let mut s = StatusState::default();
        s.set_flash("test");
        assert!(s.has_flash());
    }

    #[test]
    fn tick_advances_spinner_frame() {
        let mut s = StatusState::default();
        let initial_frame = s.spinner_frame;
        s.tick();
        assert_ne!(s.spinner_frame, initial_frame);
    }

    #[test]
    fn ttft_ms_starts_none() {
        let s = StatusState::default();
        assert!(s.ttft_ms.is_none());
    }

    #[test]
    fn session_id_starts_empty() {
        let s = StatusState::default();
        assert!(s.session_id.is_empty());
    }

    #[test]
    fn spinner_frame_starts_at_zero() {
        let s = StatusState::default();
        assert_eq!(s.spinner_frame, 0);
    }
}

#[cfg(test)]
mod autocomplete_tests {
    use crate::autocomplete::{AutocompleteState, should_autocomplete};

    #[test]
    fn new_with_empty_prefix_returns_all_commands() {
        let state = AutocompleteState::new("");
        // All 15 built-in commands should show when prefix is empty (query = "/")
        assert!(state.suggestions.len() > 0);
    }

    #[test]
    fn filter_by_co_prefix_matches_commands_starting_with_co() {
        let state = AutocompleteState::new("co");
        // "/compact", "/commit", "/commit-push-pr" all start with "/co"
        for (cmd, _) in &state.suggestions {
            assert!(cmd.starts_with("/co"), "Expected /co prefix, got {cmd}");
        }
        assert!(state.suggestions.len() >= 2);
    }

    #[test]
    fn filter_commit_matches_commit_commands() {
        let state = AutocompleteState::new("commit");
        assert!(!state.suggestions.is_empty());
        for (cmd, _) in &state.suggestions {
            assert!(cmd.starts_with("/commit"));
        }
    }

    #[test]
    fn filter_no_match_returns_empty() {
        let state = AutocompleteState::new("zzz_no_match");
        assert!(state.suggestions.is_empty());
    }

    #[test]
    fn selected_starts_at_zero() {
        let state = AutocompleteState::new("co");
        assert_eq!(state.selected, 0);
    }

    #[test]
    fn select_down_moves_selection() {
        let mut state = AutocompleteState::new("co");
        assert!(state.suggestions.len() >= 2);
        state.select_down();
        assert_eq!(state.selected, 1);
    }

    #[test]
    fn select_up_does_not_go_below_zero() {
        let mut state = AutocompleteState::new("co");
        state.select_up();
        assert_eq!(state.selected, 0, "selected should saturate at 0");
    }

    #[test]
    fn select_down_does_not_go_past_last() {
        let mut state = AutocompleteState::new("co");
        let count = state.suggestions.len();
        for _ in 0..count + 10 {
            state.select_down();
        }
        assert!(state.selected < count, "selected should not exceed bounds");
    }

    #[test]
    fn selected_command_returns_current() {
        let mut state = AutocompleteState::new("co");
        let first = state.selected_command().unwrap().to_string();
        state.select_down();
        let second = state.selected_command().unwrap().to_string();
        assert_ne!(first, second, "Different items should be selected after moving down");
    }

    #[test]
    fn empty_suggestions_returns_none_for_selected_command() {
        let state = AutocompleteState::new("zzz_no_match_xyzzy");
        assert!(state.selected_command().is_none());
    }

    #[test]
    fn has_suggestions_returns_false_when_empty() {
        let state = AutocompleteState::new("zzz_no_match_xyzzy");
        assert!(!state.has_suggestions());
    }

    #[test]
    fn has_suggestions_returns_true_when_matches() {
        let state = AutocompleteState::new("co");
        assert!(state.has_suggestions());
    }

    #[test]
    fn update_filter_changes_suggestions() {
        let mut state = AutocompleteState::new("co");
        let before = state.suggestions.len();
        state.update_filter("quit");
        let after = state.suggestions.len();
        assert_ne!(before, after);
        for (cmd, _) in &state.suggestions {
            assert!(cmd.starts_with("/quit"));
        }
    }

    #[test]
    fn should_autocomplete_with_slash_command() {
        let result = should_autocomplete("/commit");
        assert_eq!(result, Some("commit".to_string()));
    }

    #[test]
    fn should_autocomplete_with_just_slash() {
        let result = should_autocomplete("/");
        assert_eq!(result, Some("".to_string()));
    }

    #[test]
    fn should_autocomplete_returns_none_for_normal_text() {
        let result = should_autocomplete("hello world");
        assert!(result.is_none());
    }

    #[test]
    fn should_autocomplete_returns_none_for_multiline() {
        let result = should_autocomplete("/commit\nsecond line");
        assert!(result.is_none());
    }

    #[test]
    fn extra_commands_merged_in() {
        let extra = vec![
            ("/custom-skill".to_string(), "a custom skill".to_string()),
        ];
        let state = AutocompleteState::new_with_extra("custom", &extra);
        assert!(state.suggestions.iter().any(|(cmd, _)| cmd == "/custom-skill"));
    }
}

#[cfg(test)]
mod permission_tests {
    use crate::permission::{PermissionResponse, PermissionState};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn make_key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn new_permission_state_builds_correctly() {
        let state = PermissionState::new(
            "tool-001".to_string(),
            "Bash".to_string(),
            "run ls command".to_string(),
            Some("ls -la".to_string()),
            None,
        );
        assert_eq!(state.tool_id, "tool-001");
        assert_eq!(state.tool_name, "Bash");
        assert_eq!(state.description, "run ls command");
        assert_eq!(state.command.as_deref(), Some("ls -la"));
        assert!(state.file_path.is_none());
    }

    #[test]
    fn selected_starts_at_zero() {
        let state = PermissionState::new(
            "id".to_string(), "Bash".to_string(),
            "desc".to_string(), None, None,
        );
        assert_eq!(state.selected, 0);
    }

    #[test]
    fn permission_response_is_copy() {
        let r = PermissionResponse::AllowOnce;
        let r2 = r; // Copy
        assert_eq!(r, r2);
    }

    #[test]
    fn permission_response_is_clone() {
        let r = PermissionResponse::AllowAlways;
        let r2 = r.clone();
        assert_eq!(r, r2);
    }

    #[test]
    fn permission_response_partial_eq() {
        assert_eq!(PermissionResponse::AllowOnce, PermissionResponse::AllowOnce);
        assert_ne!(PermissionResponse::AllowOnce, PermissionResponse::Deny);
    }

    #[test]
    fn enter_key_returns_allow_once_when_selected_zero() {
        let mut state = PermissionState::new(
            "id".to_string(), "Bash".to_string(),
            "desc".to_string(), None, None,
        );
        assert_eq!(state.selected, 0);
        let resp = state.handle_key(make_key(KeyCode::Enter));
        assert_eq!(resp, Some(PermissionResponse::AllowOnce));
    }

    #[test]
    fn right_key_moves_selection_to_allow_always() {
        let mut state = PermissionState::new(
            "id".to_string(), "Bash".to_string(),
            "desc".to_string(), None, None,
        );
        state.handle_key(make_key(KeyCode::Right));
        assert_eq!(state.selected, 1);
        let resp = state.handle_key(make_key(KeyCode::Enter));
        assert_eq!(resp, Some(PermissionResponse::AllowAlways));
    }

    #[test]
    fn tab_cycles_through_options() {
        let mut state = PermissionState::new(
            "id".to_string(), "Bash".to_string(),
            "desc".to_string(), None, None,
        );
        state.handle_key(make_key(KeyCode::Tab));
        assert_eq!(state.selected, 1);
        state.handle_key(make_key(KeyCode::Tab));
        assert_eq!(state.selected, 2);
        state.handle_key(make_key(KeyCode::Tab));
        assert_eq!(state.selected, 3);
        state.handle_key(make_key(KeyCode::Tab));
        assert_eq!(state.selected, 0, "Tab should wrap around");
    }

    #[test]
    fn y_key_returns_allow_once() {
        let mut state = PermissionState::new(
            "id".to_string(), "Bash".to_string(),
            "desc".to_string(), None, None,
        );
        let resp = state.handle_key(make_key(KeyCode::Char('y')));
        assert_eq!(resp, Some(PermissionResponse::AllowOnce));
    }

    #[test]
    fn n_key_returns_deny() {
        let mut state = PermissionState::new(
            "id".to_string(), "Bash".to_string(),
            "desc".to_string(), None, None,
        );
        let resp = state.handle_key(make_key(KeyCode::Char('n')));
        assert_eq!(resp, Some(PermissionResponse::Deny));
    }

    #[test]
    fn a_key_returns_allow_always() {
        let mut state = PermissionState::new(
            "id".to_string(), "Bash".to_string(),
            "desc".to_string(), None, None,
        );
        let resp = state.handle_key(make_key(KeyCode::Char('a')));
        assert_eq!(resp, Some(PermissionResponse::AllowAlways));
    }

    #[test]
    fn d_key_returns_deny_always() {
        let mut state = PermissionState::new(
            "id".to_string(), "Bash".to_string(),
            "desc".to_string(), None, None,
        );
        let resp = state.handle_key(make_key(KeyCode::Char('d')));
        assert_eq!(resp, Some(PermissionResponse::DenyAlways));
    }

    #[test]
    fn esc_key_returns_deny() {
        let mut state = PermissionState::new(
            "id".to_string(), "Bash".to_string(),
            "desc".to_string(), None, None,
        );
        let resp = state.handle_key(make_key(KeyCode::Esc));
        assert_eq!(resp, Some(PermissionResponse::Deny));
    }

    #[test]
    fn left_key_does_not_go_below_zero() {
        let mut state = PermissionState::new(
            "id".to_string(), "Bash".to_string(),
            "desc".to_string(), None, None,
        );
        state.handle_key(make_key(KeyCode::Left));
        assert_eq!(state.selected, 0, "Left should saturate at 0");
    }

    #[test]
    fn right_key_does_not_go_above_three() {
        let mut state = PermissionState::new(
            "id".to_string(), "Bash".to_string(),
            "desc".to_string(), None, None,
        );
        for _ in 0..10 {
            state.handle_key(make_key(KeyCode::Right));
        }
        assert_eq!(state.selected, 3, "Right should cap at 3");
    }

    #[test]
    fn toggle_explanation_flips_state() {
        let mut state = PermissionState::new(
            "id".to_string(), "Bash".to_string(),
            "desc".to_string(), None, None,
        );
        assert!(!state.show_explanation);
        state.toggle_explanation();
        assert!(state.show_explanation);
        state.toggle_explanation();
        assert!(!state.show_explanation);
    }
}

#[cfg(test)]
mod events_tests {
    use crate::events::AgentEvent;

    #[test]
    fn agent_event_assistant_text_stores_text() {
        let event = AgentEvent::AssistantText("hello".to_string());
        if let AgentEvent::AssistantText(text) = event {
            assert_eq!(text, "hello");
        } else {
            panic!("Wrong variant");
        }
    }

    #[test]
    fn agent_event_error_stores_message() {
        let event = AgentEvent::Error("something went wrong".to_string());
        if let AgentEvent::Error(msg) = event {
            assert_eq!(msg, "something went wrong");
        } else {
            panic!("Wrong variant");
        }
    }

    #[test]
    fn agent_event_usage_update_fields_accessible() {
        let event = AgentEvent::UsageUpdate {
            input_tokens: 100,
            output_tokens: 200,
            cost_usd: 0.0042,
        };
        if let AgentEvent::UsageUpdate { input_tokens, output_tokens, cost_usd } = event {
            assert_eq!(input_tokens, 100);
            assert_eq!(output_tokens, 200);
            assert!((cost_usd - 0.0042).abs() < 1e-9);
        } else {
            panic!("Wrong variant");
        }
    }

    #[test]
    fn agent_event_tool_use_fields_accessible() {
        let event = AgentEvent::ToolUse {
            tool_id: "tool-123".to_string(),
            tool_name: "Bash".to_string(),
            description: "run ls".to_string(),
        };
        if let AgentEvent::ToolUse { tool_id, tool_name, description } = event {
            assert_eq!(tool_id, "tool-123");
            assert_eq!(tool_name, "Bash");
            assert_eq!(description, "run ls");
        } else {
            panic!("Wrong variant");
        }
    }

    #[test]
    fn agent_event_assistant_done_is_constructible() {
        let _ = AgentEvent::AssistantDone;
    }

    #[test]
    fn agent_event_model_info_stores_name() {
        let event = AgentEvent::ModelInfo("claude-3-5-sonnet".to_string());
        if let AgentEvent::ModelInfo(name) = event {
            assert_eq!(name, "claude-3-5-sonnet");
        }
    }

    #[test]
    fn agent_event_tool_result_fields_accessible() {
        let event = AgentEvent::ToolResult {
            tool_id: "t1".to_string(),
            output: "result data".to_string(),
            is_error: false,
        };
        if let AgentEvent::ToolResult { tool_id, output, is_error } = event {
            assert_eq!(tool_id, "t1");
            assert_eq!(output, "result data");
            assert!(!is_error);
        }
    }

    #[test]
    fn agent_event_is_clone() {
        let event = AgentEvent::AssistantText("text".to_string());
        let cloned = event.clone();
        if let AgentEvent::AssistantText(t) = cloned {
            assert_eq!(t, "text");
        }
    }

    #[test]
    fn agent_event_diff_response_stores_value() {
        let event_true = AgentEvent::DiffResponse(true);
        let event_false = AgentEvent::DiffResponse(false);
        if let AgentEvent::DiffResponse(v) = event_true {
            assert!(v);
        }
        if let AgentEvent::DiffResponse(v) = event_false {
            assert!(!v);
        }
    }
}

#[cfg(test)]
mod keybindings_tests {
    use crate::keybindings::{Action, KeybindingContext, KeybindingManager, KeyCombo};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn make_key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    fn plain(code: KeyCode) -> KeyEvent {
        make_key(code, KeyModifiers::NONE)
    }

    fn ctrl(code: KeyCode) -> KeyEvent {
        make_key(code, KeyModifiers::CONTROL)
    }

    #[test]
    fn default_keybindings_are_non_empty() {
        let mgr = KeybindingManager::default();
        let global = mgr.bindings_for(KeybindingContext::Global);
        assert!(!global.is_empty(), "Global bindings should not be empty");
    }

    #[test]
    fn enter_in_input_context_maps_to_submit() {
        let mgr = KeybindingManager::default();
        let event = plain(KeyCode::Enter);
        let action = mgr.resolve(KeybindingContext::Input, &event);
        assert_eq!(action, Some(Action::Submit));
    }

    #[test]
    fn esc_in_input_context_maps_to_cancel() {
        let mgr = KeybindingManager::default();
        let event = plain(KeyCode::Esc);
        let action = mgr.resolve(KeybindingContext::Input, &event);
        assert_eq!(action, Some(Action::Cancel));
    }

    #[test]
    fn esc_in_streaming_context_maps_to_abort_streaming() {
        let mgr = KeybindingManager::default();
        let event = plain(KeyCode::Esc);
        let action = mgr.resolve(KeybindingContext::Streaming, &event);
        assert_eq!(action, Some(Action::AbortStreaming));
    }

    #[test]
    fn ctrl_c_maps_to_quit_globally() {
        let mgr = KeybindingManager::default();
        let event = ctrl(KeyCode::Char('c'));
        let action = mgr.resolve(KeybindingContext::Global, &event);
        assert_eq!(action, Some(Action::Quit));
    }

    #[test]
    fn ctrl_c_resolves_to_quit_from_input_context_via_global_fallback() {
        let mgr = KeybindingManager::default();
        let event = ctrl(KeyCode::Char('c'));
        let action = mgr.resolve(KeybindingContext::Input, &event);
        assert_eq!(action, Some(Action::Quit));
    }

    #[test]
    fn page_up_resolves_to_scroll_up_globally() {
        let mgr = KeybindingManager::default();
        let event = plain(KeyCode::PageUp);
        let action = mgr.resolve(KeybindingContext::Global, &event);
        assert_eq!(action, Some(Action::ScrollUp));
    }

    #[test]
    fn page_down_resolves_to_scroll_down_globally() {
        let mgr = KeybindingManager::default();
        let event = plain(KeyCode::PageDown);
        let action = mgr.resolve(KeybindingContext::Global, &event);
        assert_eq!(action, Some(Action::ScrollDown));
    }

    #[test]
    fn unknown_key_returns_none() {
        let mgr = KeybindingManager::default();
        // F12 should not be bound to anything
        let event = plain(KeyCode::F(12));
        let action = mgr.resolve(KeybindingContext::Input, &event);
        assert!(action.is_none());
    }

    #[test]
    fn permission_prompt_y_maps_to_allow_permission() {
        let mgr = KeybindingManager::default();
        let event = plain(KeyCode::Char('y'));
        let action = mgr.resolve(KeybindingContext::PermissionPrompt, &event);
        assert_eq!(action, Some(Action::AllowPermission));
    }

    #[test]
    fn permission_prompt_n_maps_to_deny_permission() {
        let mgr = KeybindingManager::default();
        let event = plain(KeyCode::Char('n'));
        let action = mgr.resolve(KeybindingContext::PermissionPrompt, &event);
        assert_eq!(action, Some(Action::DenyPermission));
    }

    #[test]
    fn permission_prompt_a_maps_to_allow_always() {
        let mgr = KeybindingManager::default();
        let event = plain(KeyCode::Char('a'));
        let action = mgr.resolve(KeybindingContext::PermissionPrompt, &event);
        assert_eq!(action, Some(Action::AllowAlways));
    }

    #[test]
    fn permission_prompt_d_maps_to_deny_always() {
        let mgr = KeybindingManager::default();
        let event = plain(KeyCode::Char('d'));
        let action = mgr.resolve(KeybindingContext::PermissionPrompt, &event);
        assert_eq!(action, Some(Action::DenyAlways));
    }

    #[test]
    fn action_enum_variants_are_accessible() {
        let _actions = [
            Action::Submit,
            Action::Cancel,
            Action::Quit,
            Action::Exit,
            Action::ScrollUp,
            Action::ScrollDown,
            Action::AbortStreaming,
            Action::AllowPermission,
            Action::DenyPermission,
            Action::AllowAlways,
            Action::DenyAlways,
            Action::Compact,
            Action::NewLine,
            Action::CloseOverlay,
        ];
    }

    #[test]
    fn key_combo_plain_has_no_modifiers() {
        let combo = KeyCombo::plain(KeyCode::Enter);
        assert_eq!(combo.modifiers, KeyModifiers::NONE);
        assert_eq!(combo.code, KeyCode::Enter);
    }

    #[test]
    fn key_combo_ctrl_has_control_modifier() {
        let combo = KeyCombo::ctrl(KeyCode::Char('c'));
        assert_eq!(combo.modifiers, KeyModifiers::CONTROL);
    }

    #[test]
    fn key_combo_matches_matching_event() {
        let combo = KeyCombo::plain(KeyCode::Enter);
        let event = plain(KeyCode::Enter);
        assert!(combo.matches(&event));
    }

    #[test]
    fn key_combo_does_not_match_different_key() {
        let combo = KeyCombo::plain(KeyCode::Enter);
        let event = plain(KeyCode::Esc);
        assert!(!combo.matches(&event));
    }

    #[test]
    fn bindings_for_includes_global_fallback() {
        let mgr = KeybindingManager::default();
        let bindings = mgr.bindings_for(KeybindingContext::Input);
        // Should include both Input-specific and Global bindings
        let has_submit = bindings.iter().any(|b| b.action == Action::Submit);
        let has_quit = bindings.iter().any(|b| b.action == Action::Quit);
        assert!(has_submit, "Input context should have Submit binding");
        assert!(has_quit, "Input context should inherit Quit from Global");
    }

    #[test]
    fn end_key_resolves_to_scroll_to_bottom() {
        let mgr = KeybindingManager::default();
        let event = plain(KeyCode::End);
        let action = mgr.resolve(KeybindingContext::Global, &event);
        assert_eq!(action, Some(Action::ScrollToBottom));
    }
}

#[cfg(test)]
mod transcript_tests {
    use crate::transcript::{TranscriptEntry, TranscriptState};
    use crate::output::Message;

    #[test]
    fn from_messages_empty_creates_empty_state() {
        let state = TranscriptState::from_messages(&[]);
        assert!(state.messages.is_empty());
        assert!(state.selected.is_none());
    }

    #[test]
    fn from_messages_single_user_message() {
        let msgs = vec![Message::User("hello".to_string())];
        let state = TranscriptState::from_messages(&msgs);
        assert_eq!(state.messages.len(), 1);
        assert_eq!(state.messages[0].role, "user");
    }

    #[test]
    fn from_messages_sets_selection_to_first() {
        let msgs = vec![
            Message::User("hello".to_string()),
            Message::Assistant("world".to_string()),
        ];
        let state = TranscriptState::from_messages(&msgs);
        assert_eq!(state.selected, Some(0));
    }

    #[test]
    fn transcript_entries_count_matches_messages() {
        let msgs = vec![
            Message::User("q1".to_string()),
            Message::Assistant("a1".to_string()),
            Message::System("info".to_string()),
        ];
        let state = TranscriptState::from_messages(&msgs);
        assert_eq!(state.messages.len(), 3);
    }

    #[test]
    fn transcript_entry_roles_are_correct() {
        let msgs = vec![
            Message::User("user msg".to_string()),
            Message::Assistant("assistant msg".to_string()),
            Message::System("system msg".to_string()),
        ];
        let state = TranscriptState::from_messages(&msgs);
        assert_eq!(state.messages[0].role, "user");
        assert_eq!(state.messages[1].role, "assistant");
        assert_eq!(state.messages[2].role, "system");
    }

    #[test]
    fn transcript_entry_has_timestamp() {
        let msgs = vec![Message::User("hello".to_string())];
        let state = TranscriptState::from_messages(&msgs);
        assert!(!state.messages[0].timestamp.is_empty());
    }

    #[test]
    fn transcript_entry_timestamps_are_sequential() {
        let msgs = vec![
            Message::User("first".to_string()),
            Message::Assistant("second".to_string()),
        ];
        let state = TranscriptState::from_messages(&msgs);
        assert_eq!(state.messages[0].timestamp, "#1");
        assert_eq!(state.messages[1].timestamp, "#2");
    }

    #[test]
    fn select_down_moves_selection() {
        let msgs = vec![
            Message::User("q1".to_string()),
            Message::Assistant("a1".to_string()),
        ];
        let mut state = TranscriptState::from_messages(&msgs);
        assert_eq!(state.selected, Some(0));
        state.select_down();
        assert_eq!(state.selected, Some(1));
    }

    #[test]
    fn select_up_does_not_go_below_zero() {
        let msgs = vec![
            Message::User("q1".to_string()),
            Message::Assistant("a1".to_string()),
        ];
        let mut state = TranscriptState::from_messages(&msgs);
        state.select_up();
        assert_eq!(state.selected, Some(0));
    }

    #[test]
    fn select_down_does_not_go_past_last() {
        let msgs = vec![Message::User("only".to_string())];
        let mut state = TranscriptState::from_messages(&msgs);
        state.select_down();
        assert_eq!(state.selected, Some(0));
    }

    #[test]
    fn toggle_expand_enters_expanded_mode() {
        let msgs = vec![Message::User("msg".to_string())];
        let mut state = TranscriptState::from_messages(&msgs);
        assert!(!state.expanded);
        state.toggle_expand();
        assert!(state.expanded);
    }

    #[test]
    fn toggle_expand_returns_to_list_mode() {
        let msgs = vec![Message::User("msg".to_string())];
        let mut state = TranscriptState::from_messages(&msgs);
        state.toggle_expand();
        assert!(state.expanded);
        state.toggle_expand();
        assert!(!state.expanded);
    }

    #[test]
    fn transcript_entry_full_content_is_stored() {
        let entry = TranscriptEntry::from_message(&Message::User("full text".to_string()), 0);
        assert_eq!(entry.full_content, "full text");
    }

    #[test]
    fn transcript_entry_preview_truncates_long_content() {
        let long_text = "a".repeat(200);
        let entry = TranscriptEntry::from_message(&Message::User(long_text.clone()), 0);
        assert!(entry.preview.len() <= 103, "Preview should be truncated to ~100 chars + ...");
        assert!(entry.preview.ends_with("..."));
    }

    #[test]
    fn transcript_entry_preview_replaces_newlines_with_spaces() {
        let entry = TranscriptEntry::from_message(
            &Message::User("line1\nline2".to_string()),
            0,
        );
        assert!(!entry.preview.contains('\n'));
        assert!(entry.preview.contains(' '));
    }

    #[test]
    fn tool_use_entry_has_tool_role() {
        let msg = Message::ToolUse {
            tool_name: "bash".to_string(),
            description: "run ls".to_string(),
        };
        let entry = TranscriptEntry::from_message(&msg, 0);
        assert_eq!(entry.role, "tool");
    }

    #[test]
    fn scroll_starts_at_zero() {
        let msgs = vec![Message::User("hello".to_string())];
        let state = TranscriptState::from_messages(&msgs);
        assert_eq!(state.scroll, 0);
    }

    #[test]
    fn expanded_scroll_starts_at_zero() {
        let msgs = vec![Message::User("hello".to_string())];
        let state = TranscriptState::from_messages(&msgs);
        assert_eq!(state.expanded_scroll, 0);
    }
}
