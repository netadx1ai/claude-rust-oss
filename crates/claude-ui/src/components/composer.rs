use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::LdSend;
use dioxus_free_icons::Icon;
use crate::state::{AppState, ChatMessage, RunState};
use crate::types::{AgUiMessage, MessageRole, RunEvent};

#[component]
pub fn Composer(state: AppState, base_url: String, auth_token: Option<String>) -> Element {
    let mut input = use_signal(String::new);

    let base_url_key = base_url.clone();
    let auth_token_key = auth_token.clone();
    let base_url_btn = base_url.clone();
    let auth_token_btn = auth_token.clone();

    let mut do_send = move |base_url: String, auth_token: Option<String>| {
        let text = input.read().clone();
        if text.is_empty() { return; }
        input.set(String::new());

        let msg_id = uuid::Uuid::new_v4().to_string();
        state.messages.write().push(ChatMessage {
            id: msg_id.clone(),
            role: MessageRole::User,
            content: text.clone(),
            tool_calls: vec![],
            is_streaming: false,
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

        wasm_bindgen_futures::spawn_local(async move {
            let result = crate::ag_ui_client::run_session(
                base_url,
                auth_token,
                thread_id,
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
                }
            }
        });
    };

    rsx! {
        div { class: "flex items-end gap-2 px-4 py-3 border-t border-slate-700/50 bg-slate-950",
            textarea {
                class: "flex-1 bg-slate-800 text-slate-200 border border-slate-700 rounded-lg px-3 py-2.5 resize-none outline-none focus:border-indigo-500 text-sm leading-relaxed transition-colors",
                rows: "3",
                placeholder: "Type a message...",
                value: "{input}",
                oninput: move |e| input.set(e.value()),
                onkeydown: move |e: Event<KeyboardData>| {
                    if e.key() == Key::Enter && !e.modifiers().shift() {
                        e.prevent_default();
                        do_send(base_url_key.clone(), auth_token_key.clone());
                    }
                },
            }
            button {
                class: "flex items-center justify-center w-10 h-10 bg-indigo-600 hover:bg-indigo-500 text-white rounded-lg transition-colors flex-shrink-0",
                onclick: move |_| do_send(base_url_btn.clone(), auth_token_btn.clone()),
                Icon { icon: LdSend, width: 16, height: 16 }
            }
        }
    }
}

fn handle_run_event(mut state: AppState, event: RunEvent) {
    match event {
        RunEvent::TextMessageStart { message_id, role } => {
            state.messages.write().push(ChatMessage {
                id: message_id,
                role,
                content: String::new(),
                tool_calls: vec![],
                is_streaming: true,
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
        RunEvent::ToolCallEnd { tool_call_id } => {
            let mut msgs = state.messages.write();
            for msg in msgs.iter_mut() {
                if let Some(tc) = msg.tool_calls.iter_mut().find(|t| t.id == tool_call_id) {
                    tc.finished = true;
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
            state.run_state.set(RunState::Error(message));
        }
        RunEvent::Custom { name, value } if name == "permission_required" => {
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
        _ => {}
    }
}
