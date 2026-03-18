use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::{LdSend, LdSquare, LdSlash};
use dioxus_free_icons::Icon;
use crate::state::{AppState, ChatMessage, RunState, ToastKind, SLASH_COMMANDS};
use crate::types::{AgUiMessage, MessageRole, RunEvent};
use crate::storage::save_messages;

#[component]
pub fn Composer(state: AppState, base_url: String, auth_token: Option<String>) -> Element {
    let mut input = use_signal(String::new);
    let mut show_autocomplete = use_signal(|| false);
    let mut autocomplete_idx = use_signal(|| 0usize);

    let run_state = state.run_state.read().clone();
    let is_running = matches!(run_state, RunState::Running | RunState::WaitingPermission);

    let input_text = input.read().clone();
    let is_slash = input_text.starts_with('/');

    // Filter slash commands for autocomplete
    let filtered_cmds: Vec<_> = if is_slash {
        let q = input_text.to_lowercase();
        SLASH_COMMANDS.iter().filter(|c| c.name.starts_with(&q)).collect()
    } else {
        vec![]
    };

    let base_url_send = base_url.clone();
    let auth_token_send = auth_token.clone();
    let base_url_abort = base_url.clone();
    let auth_token_abort = auth_token.clone();

    let mut do_send = move |base_url: String, auth_token: Option<String>| {
        let text = input.read().clone();
        if text.is_empty() { return; }

        // Handle slash commands locally
        if text.starts_with('/') {
            input.set(String::new());
            show_autocomplete.set(false);
            handle_slash_command(state, &text);
            return;
        }

        input.set(String::new());
        show_autocomplete.set(false);

        let msg_id = uuid::Uuid::new_v4().to_string();
        state.messages.write().push(ChatMessage {
            id: msg_id.clone(),
            role: MessageRole::User,
            content: text.clone(),
            tool_calls: vec![],
            is_streaming: false,
            thinking: None,
        });

        let ag_messages: Vec<AgUiMessage> = state.messages.read().iter().map(|m| {
            AgUiMessage {
                id: m.id.clone(),
                role: m.role.clone(),
                content: m.content.clone(),
            }
        }).collect();

        let thread_id = state.active_thread_id.read().clone().unwrap_or_default();
        state.run_state.set(RunState::Running);
        state.usage.write().input_tokens = 0;
        state.usage.write().output_tokens = 0;

        wasm_bindgen_futures::spawn_local(async move {
            let result = crate::ag_ui_client::run_session(
                base_url,
                auth_token,
                thread_id.clone(),
                ag_messages,
                move |event| {
                    handle_run_event(state, event);
                },
            ).await;

            match result {
                Ok(()) => {
                    let rs = state.run_state.peek().clone();
                    if rs == RunState::Running {
                        state.run_state.set(RunState::Finished);
                    }
                }
                Err(e) => {
                    state.run_state.set(RunState::Error(format!("{}", e)));
                    state.add_toast(format!("Request failed: {}", e), ToastKind::Error);
                }
            }

            // Persist messages
            save_messages(&thread_id, &state.messages.read());
        });
    };

    rsx! {
        div { class: "relative",
            // Slash command autocomplete
            if *show_autocomplete.read() && !filtered_cmds.is_empty() {
                div { class: "absolute bottom-full left-0 right-0 bg-slate-800 border border-slate-700 rounded-t-lg max-h-48 overflow-y-auto animate-slide-up shadow-lg z-20",
                    for (i, cmd) in filtered_cmds.iter().enumerate() {
                        {
                            let sel = *autocomplete_idx.read();
                            let is_sel = i == sel;
                            let bg = if is_sel { "bg-indigo-500/20" } else { "hover:bg-slate-700/50" };
                            let name = cmd.name.to_string();
                            let name_click = name.clone();
                            let desc = cmd.description.to_string();

                            rsx! {
                                button {
                                    key: "{name}",
                                    class: "w-full flex items-center gap-3 px-4 py-2 text-left transition-colors {bg}",
                                    onclick: move |_| {
                                        input.set(name_click.clone());
                                        show_autocomplete.set(false);
                                    },
                                    span { class: "text-sm text-indigo-400 font-mono font-semibold", "{name}" }
                                    span { class: "text-xs text-slate-500", "{desc}" }
                                }
                            }
                        }
                    }
                }
            }

            // Input bar
            div { class: "flex items-end gap-2 px-4 py-3 border-t border-slate-700/50 bg-slate-950",
                // Slash command button
                button {
                    class: "flex items-center justify-center w-10 h-10 text-slate-500 hover:text-indigo-400 hover:bg-slate-800 rounded-lg transition-colors flex-shrink-0",
                    title: "Commands (Ctrl+K)",
                    onclick: move |_| {
                        state.show_command_palette.set(true);
                    },
                    Icon { icon: LdSlash, width: 16, height: 16 }
                }

                textarea {
                    class: "flex-1 bg-slate-800 text-slate-200 border border-slate-700 rounded-lg px-3 py-2.5 resize-none outline-none focus:border-indigo-500 text-sm leading-relaxed transition-colors",
                    rows: "3",
                    placeholder: if is_running { "Waiting for response..." } else { "Type a message or / for commands..." },
                    value: "{input}",
                    disabled: is_running,
                    aria_label: "Message input",
                    oninput: move |e| {
                        let val = e.value();
                        input.set(val.clone());
                        if val.starts_with('/') {
                            show_autocomplete.set(true);
                            autocomplete_idx.set(0);
                        } else {
                            show_autocomplete.set(false);
                        }
                    },
                    onkeydown: {
                        let base_url_key = base_url_send.clone();
                        let auth_token_key = auth_token_send.clone();
                        move |e: Event<KeyboardData>| {
                            // Autocomplete navigation
                            if *show_autocomplete.read() && !filtered_cmds.is_empty() {
                                match e.key() {
                                    Key::ArrowDown => {
                                        let max = filtered_cmds.len().saturating_sub(1);
                                        let cur = *autocomplete_idx.read();
                                        autocomplete_idx.set(if cur >= max { 0 } else { cur + 1 });
                                        e.prevent_default();
                                        return;
                                    }
                                    Key::ArrowUp => {
                                        let max = filtered_cmds.len().saturating_sub(1);
                                        let cur = *autocomplete_idx.read();
                                        autocomplete_idx.set(if cur == 0 { max } else { cur - 1 });
                                        e.prevent_default();
                                        return;
                                    }
                                    Key::Tab | Key::Enter => {
                                        let sel = *autocomplete_idx.read();
                                        if let Some(cmd) = filtered_cmds.get(sel) {
                                            input.set(cmd.name.to_string());
                                            show_autocomplete.set(false);
                                        }
                                        e.prevent_default();
                                        return;
                                    }
                                    Key::Escape => {
                                        show_autocomplete.set(false);
                                        e.prevent_default();
                                        return;
                                    }
                                    _ => {}
                                }
                            }

                            // Normal input handling
                            if e.key() == Key::Enter && !e.modifiers().shift() {
                                e.prevent_default();
                                do_send(base_url_key.clone(), auth_token_key.clone());
                            }
                        }
                    },
                }

                // Send or Stop button
                if is_running {
                    button {
                        class: "flex items-center justify-center w-10 h-10 bg-red-600 hover:bg-red-500 text-white rounded-lg transition-colors flex-shrink-0",
                        title: "Stop (Ctrl+C)",
                        onclick: move |_| {
                            let url = base_url_abort.clone();
                            let tok = auth_token_abort.clone();
                            let tid = state.active_thread_id.read().clone().unwrap_or_default();
                            state.run_state.set(RunState::Finished);
                            state.add_toast("Aborted".to_string(), ToastKind::Warning);
                            wasm_bindgen_futures::spawn_local(async move {
                                let _ = crate::api::abort_session(&url, &tok, &tid).await;
                            });
                        },
                        Icon { icon: LdSquare, width: 14, height: 14 }
                    }
                } else {
                    button {
                        class: "flex items-center justify-center w-10 h-10 bg-indigo-600 hover:bg-indigo-500 text-white rounded-lg transition-colors flex-shrink-0",
                        onclick: {
                            let base_url_btn = base_url_send.clone();
                            let auth_token_btn = auth_token_send.clone();
                            move |_| do_send(base_url_btn.clone(), auth_token_btn.clone())
                        },
                        Icon { icon: LdSend, width: 16, height: 16 }
                    }
                }
            }
        }
    }
}

/// Handle slash commands locally.
fn handle_slash_command(mut state: AppState, text: &str) {
    let cmd = text.split_whitespace().next().unwrap_or("");
    match cmd {
        "/clear" | "/reset" | "/new" => {
            state.messages.write().clear();
            state.run_state.set(RunState::Idle);
            state.usage.write().input_tokens = 0;
            state.usage.write().output_tokens = 0;
            state.add_toast("Conversation cleared".to_string(), ToastKind::Info);
        }
        "/settings" | "/config" => {
            state.show_settings.set(true);
        }
        "/theme" => {
            let current = state.settings.read().theme.clone();
            let new_theme = match current {
                crate::state::Theme::Dark => crate::state::Theme::Light,
                crate::state::Theme::Light => crate::state::Theme::Dark,
            };
            state.settings.write().theme = new_theme.clone();
            crate::storage::save_settings(&state.settings.read());
            super::settings::apply_theme(&new_theme);
            state.add_toast(format!("Theme: {:?}", new_theme), ToastKind::Info);
        }
        "/cost" => {
            let u = state.usage.read();
            let msg = format!("Tokens: {}in / {}out | Cost: ${:.4}", u.input_tokens, u.output_tokens, u.cost_usd);
            state.add_toast(msg, ToastKind::Info);
        }
        "/help" | "/?" => {
            state.show_command_palette.set(true);
        }
        "/export" => {
            export_conversation(state);
        }
        "/status" => {
            let tid = state.active_thread_id.read().clone().unwrap_or_else(|| "none".to_string());
            let rs = format!("{:?}", state.run_state.read().clone());
            let short_tid: String = tid.chars().take(8).collect();
            state.add_toast(format!("Thread: {} | State: {}", short_tid, rs), ToastKind::Info);
        }
        _ => {
            state.add_toast(format!("Unknown command: {}", cmd), ToastKind::Warning);
        }
    }
}

fn export_conversation(state: AppState) {
    let messages = state.messages.read().clone();
    let mut output = String::new();
    for msg in &messages {
        let role = match msg.role {
            MessageRole::User => "User",
            MessageRole::Assistant => "Assistant",
        };
        output.push_str(&format!("## {}\n\n{}\n\n", role, msg.content));
    }

    #[cfg(target_arch = "wasm32")]
    {
        if let Some(window) = web_sys::window() {
            let _ = window.navigator().clipboard().write_text(&output);
        }
    }
    state.add_toast("Conversation copied to clipboard".to_string(), ToastKind::Success);
}

/// Handle a slash command triggered from the command palette.
pub fn handle_slash_command_from_palette(state: AppState, text: &str) {
    handle_slash_command(state, text);
}

pub fn handle_run_event(mut state: AppState, event: RunEvent) {
    match event {
        RunEvent::TextMessageStart { message_id, role } => {
            state.messages.write().push(ChatMessage {
                id: message_id,
                role,
                content: String::new(),
                tool_calls: vec![],
                is_streaming: true,
                thinking: None,
            });
        }
        RunEvent::TextMessageChunk { message_id, delta } => {
            let mut msgs = state.messages.write();
            if let Some(msg) = msgs.iter_mut().find(|m| m.id == message_id) {
                msg.content.push_str(&delta);
            }
        }
        RunEvent::TextMessageEnd { message_id } => {
            let mut msgs = state.messages.write();
            if let Some(msg) = msgs.iter_mut().find(|m| m.id == message_id) {
                msg.is_streaming = false;
            }
        }
        RunEvent::ToolCallStart { tool_call_id, tool_call_name, parent_message_id } => {
            let mut msgs = state.messages.write();
            if let Some(msg) = msgs.iter_mut().find(|m| m.id == parent_message_id) {
                msg.tool_calls.push(crate::state::ToolCall {
                    id: tool_call_id,
                    name: tool_call_name,
                    input: String::new(),
                    finished: false,
                    expanded: false,
                    result: None,
                    is_error: false,
                });
            }
        }
        RunEvent::ToolCallChunk { tool_call_id, delta } => {
            let mut msgs = state.messages.write();
            for msg in msgs.iter_mut() {
                if let Some(tc) = msg.tool_calls.iter_mut().find(|t| t.id == tool_call_id) {
                    tc.input.push_str(&delta);
                    break;
                }
            }
        }
        RunEvent::ToolCallEnd { tool_call_id, result, is_error } => {
            let mut msgs = state.messages.write();
            for msg in msgs.iter_mut() {
                if let Some(tc) = msg.tool_calls.iter_mut().find(|t| t.id == tool_call_id) {
                    tc.finished = true;
                    tc.result = result;
                    tc.is_error = is_error.unwrap_or(false);
                    break;
                }
            }
        }
        RunEvent::RunStarted { .. } => {
            state.run_state.set(RunState::Running);
        }
        RunEvent::RunFinished { .. } => {
            state.run_state.set(RunState::Finished);
        }
        RunEvent::RunError { message, .. } => {
            state.run_state.set(RunState::Error(message.clone()));
            state.add_toast(format!("Error: {}", message), ToastKind::Error);
        }
        RunEvent::Custom { name, value } => {
            match name.as_str() {
                "permission_required" => {
                    if let (Some(tcid), Some(tname)) = (
                        value.get("tool_call_id").and_then(|v| v.as_str()),
                        value.get("tool_name").and_then(|v| v.as_str()),
                    ) {
                        let input_preview = value.get("input")
                            .map(|v| serde_json::to_string_pretty(v).unwrap_or_default())
                            .unwrap_or_default();
                        state.pending_permission.set(Some(crate::state::PermissionRequest {
                            tool_call_id: tcid.to_string(),
                            tool_name: tname.to_string(),
                            input_preview,
                        }));
                        state.run_state.set(RunState::WaitingPermission);
                    }
                }
                "thinking_delta" => {
                    if let Some(delta) = value.get("delta").and_then(|v| v.as_str()) {
                        let mut msgs = state.messages.write();
                        if let Some(msg) = msgs.last_mut() {
                            if msg.role == MessageRole::Assistant {
                                let thinking = msg.thinking.get_or_insert_with(String::new);
                                thinking.push_str(delta);
                            }
                        }
                    }
                }
                "usage_update" => {
                    let mut usage = state.usage.write();
                    if let Some(input_tokens) = value.get("input_tokens").and_then(|v| v.as_u64()) {
                        usage.input_tokens = input_tokens;
                    }
                    if let Some(output_tokens) = value.get("output_tokens").and_then(|v| v.as_u64()) {
                        usage.output_tokens = output_tokens;
                    }
                    if let Some(cost) = value.get("cost_usd").and_then(|v| v.as_f64()) {
                        usage.cost_usd = cost;
                    }
                    if let Some(model) = value.get("model").and_then(|v| v.as_str()) {
                        usage.model = Some(model.to_string());
                    }
                }
                _ => {}
            }
        }
        _ => {}
    }
}
