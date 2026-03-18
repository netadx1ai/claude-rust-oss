use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::{LdPlus, LdRefreshCw, LdTrash2};
use dioxus_free_icons::Icon;
use crate::state::{AppState, ToastKind};
use crate::storage::load_messages;

#[component]
pub fn SessionList(state: AppState) -> Element {
    let sessions = state.sessions.read().clone();
    let instances = state.instances.read().clone();
    let active_idx = *state.active_instance_idx.read();

    let (base_url, auth_token) = if let Some(idx) = active_idx {
        if let Some(inst) = instances.get(idx) {
            (inst.url.clone(), inst.auth_token.clone())
        } else {
            (String::new(), None)
        }
    } else {
        (String::new(), None)
    };

    // Fetch sessions on mount
    let base_url_fetch = base_url.clone();
    let auth_token_fetch = auth_token.clone();
    use_effect(move || {
        let url = base_url_fetch.clone();
        let tok = auth_token_fetch.clone();
        if url.is_empty() { return; }
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(sessions) = crate::api::list_sessions(&url, &tok).await {
                state.sessions.set(sessions);
            }
        });
    });

    let base_url_refresh = base_url.clone();
    let auth_token_refresh = auth_token.clone();

    rsx! {
        div { class: "flex flex-col gap-2 p-4 overflow-y-auto flex-1",
            div { class: "flex items-center justify-between mb-2",
                h3 { class: "text-sm font-semibold text-slate-200", "Sessions" }
                div { class: "flex items-center gap-2",
                    // Refresh button
                    button {
                        class: "flex items-center gap-1 px-2 py-1.5 text-slate-500 hover:text-slate-300 hover:bg-slate-800 rounded-md text-xs transition-colors",
                        title: "Refresh sessions",
                        onclick: move |_| {
                            let url = base_url_refresh.clone();
                            let tok = auth_token_refresh.clone();
                            wasm_bindgen_futures::spawn_local(async move {
                                match crate::api::list_sessions(&url, &tok).await {
                                    Ok(sessions) => state.sessions.set(sessions),
                                    Err(e) => state.add_toast(format!("Refresh failed: {}", e), ToastKind::Error),
                                }
                            });
                        },
                        Icon { icon: LdRefreshCw, width: 12, height: 12 }
                    }
                    // New session button
                    button {
                        class: "flex items-center gap-1.5 px-3 py-1.5 bg-indigo-600 hover:bg-indigo-500 text-white rounded-md text-xs font-medium transition-colors",
                        onclick: move |_| {
                            let thread_id = uuid::Uuid::new_v4().to_string();
                            state.active_thread_id.set(Some(thread_id));
                            state.messages.write().clear();
                            state.run_state.set(crate::state::RunState::Idle);
                        },
                        Icon { icon: LdPlus, width: 12, height: 12 }
                        "New Session"
                    }
                }
            }

            for session in sessions.iter() {
                {
                    let tid = session.thread_id.clone();
                    let tid_click = tid.clone();
                    let tid_delete = tid.clone();
                    let short = if tid.len() >= 8 { format!("{}...", &tid[..8]) } else { tid.clone() };
                    let state_str = session.state.clone();
                    let badge_class = match state_str.as_str() {
                        "running" => "text-xs px-2 py-0.5 rounded-full font-semibold bg-emerald-500/20 text-emerald-400",
                        "waiting_permission" => "text-xs px-2 py-0.5 rounded-full font-semibold bg-yellow-500/20 text-yellow-400",
                        _ => "text-xs px-2 py-0.5 rounded-full font-semibold bg-slate-600/30 text-slate-400",
                    };
                    let url_del = base_url.clone();
                    let tok_del = auth_token.clone();

                    rsx! {
                        div {
                            key: "{tid}",
                            class: "flex items-center justify-between px-3.5 py-2.5 bg-slate-900 border border-slate-700/50 rounded-lg cursor-pointer hover:border-indigo-500/50 hover:bg-indigo-500/5 transition-colors group",
                            onclick: move |_| {
                                let t = tid_click.clone();
                                // Load persisted messages
                                let msgs = load_messages(&t);
                                state.messages.set(msgs);
                                state.active_thread_id.set(Some(t));
                                state.run_state.set(crate::state::RunState::Idle);
                            },
                            div { class: "flex items-center gap-2",
                                div { class: "text-sm text-slate-200 font-mono", "{short}" }
                                span { class: "{badge_class}", "{state_str}" }
                            }
                            button {
                                class: "text-slate-700 hover:text-red-400 opacity-0 group-hover:opacity-100 transition-all",
                                onclick: move |e| {
                                    e.stop_propagation();
                                    let url = url_del.clone();
                                    let tok = tok_del.clone();
                                    let tid = tid_delete.clone();
                                    wasm_bindgen_futures::spawn_local(async move {
                                        let _ = crate::api::delete_session(&url, &tok, &tid).await;
                                        state.sessions.write().retain(|s| s.thread_id != tid);
                                    });
                                },
                                Icon { icon: LdTrash2, width: 13, height: 13 }
                            }
                        }
                    }
                }
            }

            if sessions.is_empty() {
                div { class: "flex flex-col items-center gap-2 py-12 text-slate-500",
                    p { class: "text-sm", "No sessions yet" }
                    p { class: "text-xs text-slate-600", "Start a new one to begin chatting" }
                }
            }
        }
    }
}
