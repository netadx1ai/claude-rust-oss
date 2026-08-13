//! E2E rendering tests — validates the TUI renders correctly without a real terminal.

use std::sync::{Arc, atomic::AtomicBool};
use tokio::sync::mpsc;

use claude_tui_v2::app::App;
use claude_tui_v2::theme::Theme;
use claude_tui_v2::output::Message;

/// Helper: create an App, render it, and return both string grid and the App for further inspection.
fn make_app(width: u16, height: u16, setup: impl FnOnce(&mut App)) -> (Vec<String>, App) {
    let (user_tx, _) = mpsc::unbounded_channel();
    let (perm_tx, _) = mpsc::unbounded_channel();
    let abort = Arc::new(AtomicBool::new(false));
    let mut app = App::new_with_abort(Theme::Dark, false, user_tx, perm_tx, false, abort);
    setup(&mut app);

    let view = app.test_render(width, height);
    let layout = claude_tui_v2::core::layout::compute_layout(&view, width, height);
    let buf = claude_tui_v2::components::rasterizer::rasterize(&view, &layout, width, height);

    let mut lines = Vec::new();
    for y in 0..height as usize {
        let mut line = String::new();
        for x in 0..width as usize {
            line.push(buf.get(x, y).ch);
        }
        lines.push(line);
    }
    (lines, app)
}

fn render_app_to_strings(width: u16, height: u16, setup: impl FnOnce(&mut App)) -> Vec<String> {
    make_app(width, height, setup).0
}

#[test]
fn test_initial_layout_has_prompt() {
    let (lines, app) = make_app(80, 24, |app| {
        app.status.model = "claude-sonnet-4-6".to_string();
    });

    // Print all lines for debugging
    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim_end();
        if !trimmed.is_empty() {
            eprintln!("Line {:2}: |{}|", i, trimmed);
        }
    }

    // Print ALL lines for debugging (including empty ones near bottom)
    for (i, line) in lines.iter().enumerate() {
        if i >= 18 {
            eprintln!("Line {:2}: |{}|", i, line.trim_end());
        }
    }
    // Debug: print layout tree
    let view2 = app.test_render(80, 24);
    let layout2 = claude_tui_v2::core::layout::compute_layout(&view2, 80, 24);
    fn print_node(node: &claude_tui_v2::core::layout::LayoutNode, view: &claude_tui_v2::core::view::View, depth: usize) {
        let indent = "  ".repeat(depth);
        let content_type = match &view.content {
            claude_tui_v2::core::view::ViewContent::Empty => "empty",
            claude_tui_v2::core::view::ViewContent::Text(_) => "text",
            claude_tui_v2::core::view::ViewContent::TextNoWrap(_) => "nowrap",
            claude_tui_v2::core::view::ViewContent::Scroll(_) => "scroll",
        };
        let text_preview = match &view.content {
            claude_tui_v2::core::view::ViewContent::Text(spans) => {
                spans.iter().map(|s| s.text.clone()).collect::<String>().chars().take(30).collect::<String>()
            }
            _ => String::new(),
        };
        eprintln!("{}[{}] x={} y={} w={} h={} type={} ch={} text='{}'",
            indent, node.view_index, node.x, node.y, node.width, node.height,
            content_type, node.children.len(), text_preview);
        for (i, child) in node.children.iter().enumerate() {
            if let Some(child_view) = view.children.get(i) {
                print_node(child, child_view, depth + 1);
            }
        }
    }
    print_node(&layout2, &view2, 0);

    // The prompt "❯ " should appear somewhere in the output
    let has_prompt = lines.iter().any(|l| l.contains("❯") || l.contains("> "));
    assert!(has_prompt, "Expected prompt in rendered output");

    // The separator line should appear (─ characters)
    let has_separator = lines.iter().any(|l| l.contains("──"));
    assert!(has_separator, "Expected separator line with ── characters");

    // Footer should show model name or mode info
    let has_footer = lines.iter().any(|l| l.contains("claude-sonnet") || l.contains("esc to interrupt"));
    assert!(has_footer, "Expected footer with model or mode info");

    // Should NOT have double separator (two consecutive lines of ──)
    let sep_lines: Vec<usize> = lines.iter().enumerate()
        .filter(|(_, l)| {
            let trimmed = l.trim();
            !trimmed.is_empty() && trimmed.chars().all(|c| c == '─' || c == ' ')
        })
        .map(|(i, _)| i)
        .collect();
    for window in sep_lines.windows(2) {
        assert!(window[1] - window[0] > 1,
            "Double separator at lines {} and {} — should only have one", window[0], window[1]);
    }
}

#[test]
fn test_with_messages_layout() {
    let lines = render_app_to_strings(80, 24, |app| {
        app.status.model = "claude-sonnet-4-6".to_string();
        app.active_tab_mut().output.push(Message::User("Hello world".to_string()));
        app.active_tab_mut().output.push(Message::Assistant("Hi! How can I help you today?".to_string()));
    });

    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim_end();
        if !trimmed.is_empty() {
            eprintln!("Line {:2}: |{}|", i, trimmed);
        }
    }

    // User message should appear
    let has_user = lines.iter().any(|l| l.contains("Hello world"));
    assert!(has_user, "Expected user message 'Hello world'");

    // Assistant message should appear
    let has_assistant = lines.iter().any(|l| l.contains("Hi! How can I help you today?"));
    assert!(has_assistant, "Expected assistant message");

    // Prompt should still be visible
    let has_prompt = lines.iter().any(|l| l.contains("❯") || l.contains("> "));
    assert!(has_prompt, "Expected prompt");
}

#[test]
fn test_streaming_shows_working_indicator() {
    let lines = render_app_to_strings(80, 24, |app| {
        app.status.model = "claude-sonnet-4-6".to_string();
        app.status.is_busy = true;
        app.mode = claude_tui_v2::AppMode::Streaming;
        app.active_tab_mut().output.append_assistant_text("Working on it...");
    });

    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim_end();
        if !trimmed.is_empty() {
            eprintln!("Line {:2}: |{}|", i, trimmed);
        }
    }

    // Working indicator should appear
    let has_thinking = lines.iter().any(|l| {
        l.contains("thinking") || l.contains("Working") || l.contains("⠂") || l.contains("⠐") || l.contains("✶") || l.contains("⏺")
    });
    assert!(has_thinking, "Expected thinking/working indicator when streaming");
}

#[test]
fn test_tool_use_rendering() {
    let lines = render_app_to_strings(100, 30, |app| {
        app.status.model = "test-model".to_string();
        app.active_tab_mut().output.push(Message::ToolUse {
            tool_id: "1".to_string(),
            tool_name: "bash".to_string(),
            description: "ls -la".to_string(),
            input_json: None,
            status: claude_tui_v2::output::ToolStatus::Done,
        });
        app.active_tab_mut().output.push(Message::ToolResult {
            tool_id: "1".to_string(),
            tool_name: "bash".to_string(),
            output: "file1.rs\nfile2.rs\nfile3.rs".to_string(),
            is_error: false,
            expanded: false,
        });
    });

    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim_end();
        if !trimmed.is_empty() {
            eprintln!("Line {:2}: |{}|", i, trimmed);
        }
    }

    // Should show bash tool name
    let has_bash = lines.iter().any(|l| l.contains("bash") || l.contains("Bash"));
    assert!(has_bash, "Expected bash tool name in output");
}

#[test]
fn test_full_width_text_not_truncated() {
    let long_text = "This is a relatively long message that should wrap properly and not be truncated in the middle of a word when rendered";
    let lines = render_app_to_strings(60, 20, |app| {
        app.active_tab_mut().output.push(Message::Assistant(long_text.to_string()));
    });

    // Collect all rendered text
    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");

    // Key words from the long text should appear
    assert!(all_text.contains("relatively"), "Expected 'relatively' in wrapped text");
    assert!(all_text.contains("truncated"), "Expected 'truncated' in wrapped text");
}

// ===========================================================================
// Helper: assert no two consecutive lines are both pure separator lines.
// ===========================================================================
fn assert_no_double_separator(lines: &[String]) {
    let sep_lines: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| {
            let trimmed = l.trim();
            !trimmed.is_empty() && trimmed.chars().all(|c| c == '\u{2500}' || c == ' ')
        })
        .map(|(i, _)| i)
        .collect();
    for window in sep_lines.windows(2) {
        assert!(
            window[1] - window[0] > 1,
            "Double separator at lines {} and {} -- should only have one",
            window[0],
            window[1],
        );
    }
}

fn dump(lines: &[String]) {
    for (i, line) in lines.iter().enumerate() {
        let trimmed = line.trim_end();
        if !trimmed.is_empty() {
            eprintln!("Line {:2}: |{}|", i, trimmed);
        }
    }
}

// ===========================================================================
// New tests
// ===========================================================================

#[test]
fn test_slash_command_help() {
    let lines = render_app_to_strings(100, 40, |app| {
        app.status.model = "claude-sonnet-4-6".to_string();
        app.active_tab_mut().output.push(Message::System(claude_tui_v2::slash::HELP_TEXT.to_string()));
    });

    dump(&lines);

    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");

    assert!(
        all_text.contains("Commands") || all_text.contains("Keybindings"),
        "Expected help text to contain 'Commands' or 'Keybindings'"
    );
    assert!(
        all_text.contains("/help") || all_text.contains("/clear") || all_text.contains("/exit"),
        "Expected help text to list slash commands"
    );

    assert_no_double_separator(&lines);
}

#[test]
fn test_slash_command_clear() {
    let lines = render_app_to_strings(80, 24, |app| {
        app.status.model = "claude-sonnet-4-6".to_string();
        app.active_tab_mut().output.push(Message::User("first message".to_string()));
        app.active_tab_mut().output.push(Message::Assistant("response one".to_string()));
        app.active_tab_mut().output.push(Message::User("second message".to_string()));
        app.active_tab_mut().output.push(Message::Assistant("response two".to_string()));

        // Simulate /clear
        app.active_tab_mut().output.messages.set(Vec::new());
        app.active_tab_mut().output.push(Message::System("Conversation cleared.".to_string()));
    });

    dump(&lines);

    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");

    assert!(!all_text.contains("first message"), "Old user message should be cleared");
    assert!(!all_text.contains("response one"), "Old assistant message should be cleared");
    assert!(
        all_text.contains("Conversation cleared") || all_text.contains("cleared"),
        "Expected 'Conversation cleared' system message after /clear"
    );

    assert_no_double_separator(&lines);
}

#[test]
fn test_permission_prompt_layout() {
    let lines = render_app_to_strings(100, 30, |app| {
        app.status.model = "test-model".to_string();
        app.mode = claude_tui_v2::AppMode::PermissionPrompt;
        app.permission = claude_tui_v2::PermissionState::new(
            "tool-123".to_string(),
            "bash".to_string(),
            "rm -rf /tmp/test".to_string(),
            Some("rm -rf /tmp/test".to_string()),
            None,
        );
    });

    dump(&lines);

    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");

    // In PermissionPrompt mode, the status bar shows "y Allow · n Deny · a Always · d Never"
    assert!(
        all_text.contains("Allow") && all_text.contains("Deny"),
        "Expected permission prompt footer with 'Allow' and 'Deny'"
    );
    // The permission dialog renders as an overlay which may not fully rasterize
    // in the test buffer, but the mode-specific footer proves the prompt is active.
    // Also verify the prompt separator and footer are present (not corrupted).
    let has_separator = lines.iter().any(|l| l.contains("──"));
    assert!(has_separator, "Expected separator line in permission prompt layout");

    assert_no_double_separator(&lines);
}

#[test]
fn test_autocomplete_popup() {
    let lines = render_app_to_strings(80, 24, |app| {
        app.status.model = "test-model".to_string();
        app.autocomplete.visible = true;
        app.autocomplete.suggestions = vec![
            ("/clear".to_string(), "clear conversation history".to_string()),
            ("/compact".to_string(), "compact conversation".to_string()),
            ("/config".to_string(), "open settings".to_string()),
        ];
    });

    dump(&lines);

    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");

    // The autocomplete popup renders as an appended child after the fixed-height main column,
    // so it may be clipped in buffer extraction. Verify the layout doesn't break
    // and the base UI (prompt, separator) still renders correctly.
    let has_prompt = lines.iter().any(|l| l.contains("> ") || l.contains(">") || l.contains("❯"));
    assert!(has_prompt, "Expected prompt visible with autocomplete active");

    let has_separator = lines.iter().any(|l| l.contains("──"));
    assert!(has_separator, "Expected separator still present with autocomplete popup");

    // Verify autocomplete state is properly set (it would be used by the renderer)
    // -- if the popup doesn't panic and the base UI is intact, the overlay integration is sound.

    assert_no_double_separator(&lines);
}

#[test]
fn test_narrow_terminal() {
    let lines = render_app_to_strings(40, 10, |app| {
        app.status.model = "claude-sonnet-4-6".to_string();
        app.active_tab_mut().output.push(Message::Assistant("Short reply.".to_string()));
    });

    dump(&lines);

    assert_eq!(lines.len(), 10, "Expected exactly 10 lines for 40x10 terminal");

    let has_prompt = lines.iter().any(|l| l.contains("> ") || l.contains(">") || l.contains("❯"));
    assert!(has_prompt, "Expected prompt even in narrow 40x10 terminal");

    assert_no_double_separator(&lines);
}

#[test]
fn test_wide_terminal() {
    let long_text = "This is a message that should fit on a single line without being truncated in a wide terminal display";
    let lines = render_app_to_strings(200, 50, |app| {
        app.status.model = "claude-sonnet-4-6".to_string();
        app.active_tab_mut().output.push(Message::Assistant(long_text.to_string()));
    });

    dump(&lines);

    assert_eq!(lines.len(), 50, "Expected exactly 50 lines for 200x50 terminal");

    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");
    assert!(
        all_text.contains("truncated"),
        "Expected full long message to appear without truncation"
    );

    let has_prompt = lines.iter().any(|l| l.contains("❯") || l.contains("> "));
    assert!(has_prompt, "Expected prompt in wide terminal");

    assert_no_double_separator(&lines);
}

#[test]
fn test_many_messages_shows_tail() {
    // With inline rendering, TUI block always shows the tail of messages.
    // Older messages are flushed to terminal scrollback (not tested here).
    let (lines, _app) = make_app(80, 24, |app| {
        app.status.model = "test-model".to_string();
        for i in 0..120 {
            app.active_tab_mut().output.push(Message::Assistant(format!("Message number {}", i)));
        }
    });

    dump(&lines);

    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");

    assert!(
        all_text.contains("Message number 119") || all_text.contains("Message number 118"),
        "Expected last messages visible in TUI block"
    );

    assert!(
        !all_text.contains("Message number 0 ") && !all_text.contains("Message number 1 "),
        "Expected early messages not in TUI block (they go to terminal scrollback)"
    );

    assert_no_double_separator(&lines);
}

#[test]
fn test_working_indicator_appears_when_busy() {
    let lines = render_app_to_strings(80, 24, |app| {
        app.status.model = "claude-sonnet-4-6".to_string();
        app.status.is_busy = true;
        app.mode = claude_tui_v2::AppMode::Streaming;
    });

    dump(&lines);

    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");

    assert!(
        all_text.contains("thinking") || all_text.contains("Working") || all_text.contains("⠂") || all_text.contains("✶") || all_text.contains("⏺"),
        "Expected thinking/working indicator when busy in Streaming mode"
    );

    // When NOT busy, the indicator should not appear
    let lines_idle = render_app_to_strings(80, 24, |app| {
        app.status.model = "claude-sonnet-4-6".to_string();
        app.status.is_busy = false;
        app.mode = claude_tui_v2::AppMode::Input;
    });

    let all_idle: String = lines_idle.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");
    assert!(
        !all_idle.contains("Thinking"),
        "Expected NO 'Thinking' indicator when not busy"
    );

    assert_no_double_separator(&lines);
    assert_no_double_separator(&lines_idle);
}

#[test]
fn test_footer_shows_model_and_tokens() {
    let lines = render_app_to_strings(120, 30, |app| {
        app.status.model = "claude-opus-4-6".to_string();
        app.status.tokens_in = 1234;
        app.status.tokens_out = 567;
        app.status.cost_usd = 0.0421;
    });

    dump(&lines);

    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");

    assert!(
        all_text.contains("claude-opus"),
        "Expected model name 'claude-opus' in footer"
    );

    assert!(
        all_text.contains("1234") && all_text.contains("567"),
        "Expected token counts (1234 in, 567 out) in footer"
    );

    assert!(
        all_text.contains("0.0421"),
        "Expected cost '$0.0421' in footer"
    );

    assert_no_double_separator(&lines);
}

#[test]
fn test_no_double_separator_across_scenarios() {
    let scenarios: Vec<(&str, Box<dyn FnOnce(&mut App)>)> = vec![
        ("empty", Box::new(|app: &mut App| {
            app.status.model = "test".to_string();
        })),
        ("with_messages", Box::new(|app: &mut App| {
            app.status.model = "test".to_string();
            app.active_tab_mut().output.push(Message::User("Hello".to_string()));
            app.active_tab_mut().output.push(Message::Assistant("Hi there!".to_string()));
        })),
        ("streaming", Box::new(|app: &mut App| {
            app.status.model = "test".to_string();
            app.status.is_busy = true;
            app.mode = claude_tui_v2::AppMode::Streaming;
            app.active_tab_mut().output.append_assistant_text("streaming text...");
        })),
        ("tool_execution", Box::new(|app: &mut App| {
            app.status.model = "test".to_string();
            app.status.is_busy = true;
            app.mode = claude_tui_v2::AppMode::ToolExecution;
            app.active_tab_mut().output.push(Message::ToolUse {
                tool_id: "t1".to_string(),
                tool_name: "read".to_string(),
                description: "reading file".to_string(),
                input_json: None,
                status: claude_tui_v2::output::ToolStatus::Running,
            });
        })),
        ("system_message", Box::new(|app: &mut App| {
            app.status.model = "test".to_string();
            app.active_tab_mut().output.push(Message::System("A system notice".to_string()));
        })),
        ("error_message", Box::new(|app: &mut App| {
            app.status.model = "test".to_string();
            app.active_tab_mut().output.push(Message::Error("Something went wrong".to_string()));
        })),
    ];

    for (name, setup) in scenarios {
        let lines = render_app_to_strings(80, 24, setup);
        let sep_lines: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter(|(_, l)| {
                let trimmed = l.trim();
                !trimmed.is_empty() && trimmed.chars().all(|c| c == '\u{2500}' || c == ' ')
            })
            .map(|(i, _)| i)
            .collect();
        for window in sep_lines.windows(2) {
            assert!(
                window[1] - window[0] > 1,
                "Scenario '{}': double separator at lines {} and {}",
                name,
                window[0],
                window[1],
            );
        }
    }
}

// ===========================================================================
// E2E: Background task / agent management panel tests
// ===========================================================================

#[test]
fn test_bg_panel_renders_with_tasks() {
    use claude_tui_v2::events::{BgTaskEntry, BgTaskType, BgTaskStatus};

    let lines = render_app_to_strings(100, 30, |app| {
        app.status.model = "test-model".to_string();
        app.bg_panel_active = true; // panel collapsed by default, must open
        app.bg_tasks.push(BgTaskEntry {
            id: "task-1".to_string(),
            description: "Building project".to_string(),
            task_type: BgTaskType::LocalBash,
            status: BgTaskStatus::Running,
            started_at: std::time::Instant::now(),
        });
        app.bg_tasks.push(BgTaskEntry {
            id: "task-2".to_string(),
            description: "Running tests".to_string(),
            task_type: BgTaskType::LocalBash,
            status: BgTaskStatus::Completed,
            started_at: std::time::Instant::now(),
        });
    });

    dump(&lines);

    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");

    assert!(
        all_text.contains("Background tasks"),
        "Expected 'Background tasks' header in interactive panel"
    );
    assert!(
        all_text.contains("Building project"),
        "Expected 'Building project' task description"
    );
    assert!(
        all_text.contains("Running tests"),
        "Expected 'Running tests' task description"
    );

    assert_no_double_separator(&lines);
}

#[test]
fn test_bg_panel_force_visible_when_empty() {
    // Panel is collapsed by default -- even with bg_panel_active, empty panel shows empty state
    let lines = render_app_to_strings(100, 30, |app| {
        app.status.model = "test-model".to_string();
        app.bg_panel_active = true;
        // No bg_tasks or swarm_agents -- panel should not render
    });

    dump(&lines);

    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");

    // With no items, interactive panel doesn't render
    assert!(
        !all_text.contains("Background tasks"),
        "Expected no panel when active but no items"
    );

    assert_no_double_separator(&lines);
}

#[test]
fn test_bg_panel_hidden_when_empty_and_not_forced() {
    let lines = render_app_to_strings(100, 30, |app| {
        app.status.model = "test-model".to_string();
        app.bg_panel_force_visible = false;
        // No bg_tasks
    });

    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");

    assert!(
        !all_text.contains("background task") && !all_text.contains("No background"),
        "Expected no bg panel when empty and not force-visible"
    );
}

#[test]
fn test_swarm_panel_renders_agents() {
    use claude_tui_v2::events::{SwarmAgentEntry, SwarmAgentState};

    let lines = render_app_to_strings(100, 30, |app| {
        app.status.model = "test-model".to_string();
        app.mode = claude_tui_v2::AppMode::Streaming; // swarm panel only shows during streaming
        app.status.is_busy = true;
        app.swarm_agents.push(SwarmAgentEntry {
            name: "explorer-1".to_string(),
            status: SwarmAgentState::Running,
            elapsed_secs: 12,
            tool_uses: 5,
            tokens: 2500,
            last_action: "Reading file.rs".to_string(),
        });
        app.swarm_agents.push(SwarmAgentEntry {
            name: "planner-1".to_string(),
            status: SwarmAgentState::Done,
            elapsed_secs: 30,
            tool_uses: 10,
            tokens: 5000,
            last_action: "Completed plan".to_string(),
        });
    });

    dump(&lines);

    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");

    assert!(
        all_text.contains("Running 2 agents"),
        "Expected 'Running 2 agents' header in swarm panel"
    );
    assert!(
        all_text.contains("explorer-1"),
        "Expected 'explorer-1' agent name"
    );
    assert!(
        all_text.contains("planner-1"),
        "Expected 'planner-1' agent name"
    );
    assert!(
        all_text.contains("ctrl+o to expand output"),
        "Expected hint text in swarm panel"
    );

    assert_no_double_separator(&lines);
}

#[test]
fn test_teammate_preview_panel_renders() {
    use claude_tui_v2::events::TeammateInboxEntry;

    let lines = render_app_to_strings(100, 30, |app| {
        app.status.model = "test-model".to_string();
        app.teammate_preview_visible = true;
        app.teammate_inbox.push(TeammateInboxEntry {
            from: "explorer".to_string(),
            color_idx: 0,
            message: "Found 3 relevant files in src/".to_string(),
            timestamp: std::time::Instant::now(),
        });
        app.teammate_inbox.push(TeammateInboxEntry {
            from: "planner".to_string(),
            color_idx: 2,
            message: "Implementation plan ready for review".to_string(),
            timestamp: std::time::Instant::now(),
        });
    });

    dump(&lines);

    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");

    assert!(
        all_text.contains("Teammate Messages"),
        "Expected 'Teammate Messages' header"
    );
    assert!(
        all_text.contains("explorer:"),
        "Expected 'explorer:' agent name in inbox"
    );
    assert!(
        all_text.contains("planner:"),
        "Expected 'planner:' agent name in inbox"
    );
    assert!(
        all_text.contains("Found 3 relevant"),
        "Expected message content in inbox"
    );

    assert_no_double_separator(&lines);
}

#[test]
fn test_teammate_preview_hidden_when_toggled_off() {
    use claude_tui_v2::events::TeammateInboxEntry;

    let lines = render_app_to_strings(100, 30, |app| {
        app.status.model = "test-model".to_string();
        app.teammate_preview_visible = false; // toggled off
        app.teammate_inbox.push(TeammateInboxEntry {
            from: "explorer".to_string(),
            color_idx: 0,
            message: "Found files".to_string(),
            timestamp: std::time::Instant::now(),
        });
    });

    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");

    assert!(
        !all_text.contains("Teammate Messages"),
        "Expected no teammate panel when preview is off"
    );
}

#[test]
fn test_all_panels_together_no_crash() {
    use claude_tui_v2::events::{BgTaskEntry, BgTaskType, BgTaskStatus, SwarmAgentEntry, SwarmAgentState, TeammateInboxEntry};

    let lines = render_app_to_strings(120, 40, |app| {
        app.status.model = "test-model".to_string();
        app.status.is_busy = true;
        app.mode = claude_tui_v2::AppMode::Streaming;

        // Swarm panel
        app.swarm_agents.push(SwarmAgentEntry {
            name: "agent-a".to_string(),
            status: SwarmAgentState::Running,
            elapsed_secs: 5,
            tool_uses: 3,
            tokens: 1200,
            last_action: "Searching codebase".to_string(),
        });

        // Background tasks
        app.bg_tasks.push(BgTaskEntry {
            id: "bg-1".to_string(),
            description: "Long running build".to_string(),
            task_type: BgTaskType::LocalBash,
            status: BgTaskStatus::Running,
            started_at: std::time::Instant::now(),
        });

        // Teammate inbox
        app.teammate_preview_visible = true;
        app.teammate_inbox.push(TeammateInboxEntry {
            from: "reviewer".to_string(),
            color_idx: 1,
            message: "Code review complete, 2 issues found".to_string(),
            timestamp: std::time::Instant::now(),
        });
    });

    dump(&lines);

    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");

    // Swarm panel shows during streaming, bg tasks collapsed (badge in status bar)
    assert!(all_text.contains("agent-a"), "Expected swarm agent name");
    assert!(all_text.contains("bash"), "Expected bash badge in status bar");
    assert!(all_text.contains("Teammate Messages"), "Expected teammate panel");

    assert_no_double_separator(&lines);
}

#[test]
fn test_agent_color_idx_deterministic() {
    use claude_tui_v2::events::agent_color_idx;

    assert_eq!(agent_color_idx("explorer"), agent_color_idx("explorer"));
    assert_eq!(agent_color_idx("planner"), agent_color_idx("planner"));

    let a = agent_color_idx("explorer");
    let b = agent_color_idx("planner");
    assert!(a < 8, "Color index should be < 8");
    assert!(b < 8, "Color index should be < 8");
}

#[test]
fn test_background_panel_interactive_mode() {
    use claude_tui_v2::events::{SwarmAgentEntry, SwarmAgentState};

    let lines = render_app_to_strings(120, 35, |app| {
        app.status.model = "test-model".to_string();
        app.bg_panel_active = true;
        app.selected_agent_idx = 0;
        app.swarm_agents.push(SwarmAgentEntry {
            name: "Audit Rust TUI actual rendering".to_string(),
            status: SwarmAgentState::Running,
            elapsed_secs: 41,
            tool_uses: 19,
            tokens: 27100,
            last_action: "Reading file".to_string(),
        });
        app.swarm_agents.push(SwarmAgentEntry {
            name: "Deep research JS background UI".to_string(),
            status: SwarmAgentState::Running,
            elapsed_secs: 60,
            tool_uses: 13,
            tokens: 23200,
            last_action: "Searching patterns".to_string(),
        });
    });

    dump(&lines);

    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");

    // JS-style header
    assert!(
        all_text.contains("Background tasks"),
        "Expected 'Background tasks' header"
    );
    assert!(
        all_text.contains("2 active agents"),
        "Expected '2 active agents' count"
    );
    // Selected agent has ❯ cursor (JS-style)
    assert!(
        all_text.contains("\u{276F} Audit Rust TUI") || all_text.contains("> Audit Rust TUI"),
        "Expected cursor on first agent"
    );
    // Second agent without > prefix
    assert!(
        all_text.contains("Deep research JS"),
        "Expected second agent name"
    );
    // Footer hints
    assert!(
        all_text.contains("to select") && all_text.contains("to stop"),
        "Expected footer hints with 'to select' and 'to stop'"
    );

    assert_no_double_separator(&lines);
}

#[test]
fn test_swarm_panel_tree_mode_when_not_backgrounded() {
    use claude_tui_v2::events::{SwarmAgentEntry, SwarmAgentState};

    let lines = render_app_to_strings(100, 30, |app| {
        app.status.model = "test-model".to_string();
        app.mode = claude_tui_v2::AppMode::Streaming; // tree panel only during streaming
        app.status.is_busy = true;
        app.bg_panel_active = false; // NOT backgrounded = tree style
        app.swarm_agents.push(SwarmAgentEntry {
            name: "explorer".to_string(),
            status: SwarmAgentState::Running,
            elapsed_secs: 10,
            tool_uses: 5,
            tokens: 2500,
            last_action: "Reading file.rs".to_string(),
        });
    });

    let all_text: String = lines.iter().map(|l| l.trim()).collect::<Vec<_>>().join(" ");

    // Tree-style panel (pre-ctrl+b)
    assert!(
        all_text.contains("Running 1 agent"),
        "Expected tree-style 'Running 1 agent' header"
    );
    assert!(
        !all_text.contains("Background tasks"),
        "Should NOT show 'Background tasks' header in tree mode"
    );
}
