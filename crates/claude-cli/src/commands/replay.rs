//! `clauderust replay <session-id>` — replay a recorded remote session.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use chrono::Utc;
use tokio::sync::mpsc;

use claude_core::events::RelayEnvelope;
use claude_tui::app::App;
use claude_tui::events::AgentEvent as TuiAgentEvent;
use claude_tui::theme::Theme;

/// Replay a recorded session from `~/.claude/sessions/<id>/remote-events.jsonl`.
pub async fn run(session_id: String, speed: f32) -> Result<()> {
    let record_path = claude_config::dirs::claude_dir()
        .join("sessions")
        .join(&session_id)
        .join("remote-events.jsonl");

    if !record_path.exists() {
        anyhow::bail!(
            "no recording found for session {}.\n\
             Expected file: {}",
            session_id,
            record_path.display()
        );
    }

    let contents = std::fs::read_to_string(&record_path)?;
    let envelopes: Vec<RelayEnvelope> = contents
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();

    if envelopes.is_empty() {
        anyhow::bail!("recording is empty: {}", record_path.display());
    }

    // Set up TUI.
    let (user_tx, _user_rx) = mpsc::unbounded_channel::<claude_tui::slash::UserMessage>();
    let (perm_tx, _perm_rx) =
        mpsc::unbounded_channel::<(String, claude_tui::permission::PermissionResponse)>();
    let (tui_tx, tui_rx) = mpsc::unbounded_channel::<TuiAgentEvent>();

    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let settings = claude_config::settings::SettingsManager::load(&cwd)
        .map(|m| m.merged)
        .unwrap_or_default();
    let theme: Theme = settings.theme.map(Theme::from).unwrap_or_default();
    let vim_mode = matches!(
        settings.editor_mode,
        Some(claude_config::settings::EditorMode::Vim)
    );

    let abort = Arc::new(AtomicBool::new(false));
    let terminal = App::setup_terminal()?;
    let notifications_enabled = settings.notifications_enabled.unwrap_or(false);
    let mut app = App::new_with_abort(
        theme,
        vim_mode,
        user_tx,
        perm_tx,
        notifications_enabled,
        abort.clone(),
    );
    app.set_readonly(true);
    app.status.model = format!("replay:{}", session_id);

    // Spawn replay task.
    let abort_replay = abort.clone();
    let speed = speed.max(0.1); // prevent division by zero / infinite loop
    tokio::spawn(async move {
        let mut prev_ts = envelopes.first().map(|e| e.ts).unwrap_or_else(Utc::now);

        for envelope in &envelopes {
            if abort_replay.load(Ordering::Relaxed) {
                break;
            }

            // Compute time delta and sleep.
            let delta = envelope.ts - prev_ts;
            let sleep_ms =
                (delta.num_milliseconds().max(0) as f64 / speed as f64) as u64;
            if sleep_ms > 0 {
                tokio::time::sleep(Duration::from_millis(sleep_ms.min(5_000))).await;
            }
            prev_ts = envelope.ts;

            // Extract AgentEvent from RelayEvent::Agent.
            use claude_core::events::RelayEvent;
            if let RelayEvent::Agent { inner } = &envelope.event {
                if let Some(tui_event) = agent_event_to_tui(inner.clone()) {
                    if tui_tx.send(tui_event).is_err() {
                        break;
                    }
                }
            }
        }

        // Signal completion.
        let _ = tui_tx.send(TuiAgentEvent::AssistantDone);
    });

    app.run(terminal, tui_rx).await?;
    Ok(())
}

fn agent_event_to_tui(event: claude_core::events::AgentEvent) -> Option<TuiAgentEvent> {
    use claude_core::events::AgentEvent;
    match event {
        AgentEvent::StreamingText { text } => Some(TuiAgentEvent::AssistantText(text)),
        AgentEvent::StreamingThinking { thinking: _ } => {
            // Ignore thinking events - we just show quotes and timer
            None
        },
        AgentEvent::ToolUseStarted { id, name, input } => {
            let desc = format!(
                "{} {}",
                name,
                serde_json::to_string(&input)
                    .unwrap_or_default()
                    .chars()
                    .take(200)
                    .collect::<String>()
            );
            let input_json = serde_json::to_string(&input).ok();
            Some(TuiAgentEvent::ToolUse {
                tool_id: id,
                tool_name: name,
                description: desc,
                input_json,
            })
        }
        AgentEvent::ToolUseCompleted { id, name, result } => {
            let output = match &result.content {
                claude_api::types::ToolResultContent::Text(t) => {
                    t.chars().take(2000).collect::<String>()
                }
                claude_api::types::ToolResultContent::Blocks(blocks) => {
                    format!("[{} content blocks]", blocks.len())
                }
            };
            Some(TuiAgentEvent::ToolResult {
                tool_id: id,
                tool_name: name,
                output,
                is_error: result.is_error,
            })
        }
        AgentEvent::ToolUsePermissionNeeded { id, name, input } => {
            Some(TuiAgentEvent::PermissionRequest {
                tool_id: id,
                tool_name: name.clone(),
                description: format!("Tool {} needs permission", name),
                command: input.get("command").and_then(|v| v.as_str()).map(String::from),
                file_path: input.get("file_path").and_then(|v| v.as_str()).map(String::from),
            })
        }
        AgentEvent::UsageUpdate { usage } => Some(TuiAgentEvent::UsageUpdate {
            input_tokens: usage.input_tokens,
            output_tokens: usage.output_tokens,
            cost_usd: 0.0,
        }),
        AgentEvent::Error { message } => Some(TuiAgentEvent::Error(message)),
        AgentEvent::Completed { .. } => Some(TuiAgentEvent::AssistantDone),
        AgentEvent::TurnStarted { .. }
        | AgentEvent::TurnCompleted { .. }
        | AgentEvent::Compacting
        | AgentEvent::CompactionDone
        | AgentEvent::UserQuestionNeeded { .. } => None,
    }
}
