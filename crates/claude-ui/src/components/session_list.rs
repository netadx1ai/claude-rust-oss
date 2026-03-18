use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::LdPlus;
use dioxus_free_icons::Icon;
use crate::state::AppState;

#[component]
pub fn SessionList(state: AppState) -> Element {
    let sessions = state.sessions.read().clone();

    rsx! {
        div { class: "flex flex-col gap-2 p-4 overflow-y-auto flex-1",
            div { class: "flex items-center justify-between mb-2",
                h3 { class: "text-sm font-semibold text-slate-200", "Sessions" }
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
            for session in sessions.iter() {
                {
                    let tid = session.thread_id.clone();
                    let tid_click = tid.clone();
                    let short = if tid.len() >= 8 { format!("{}...", &tid[..8]) } else { tid.clone() };
                    let state_str = session.state.clone();
                    let badge_class = match state_str.as_str() {
                        "running" => "text-xs px-2 py-0.5 rounded-full font-semibold bg-emerald-500/20 text-emerald-400",
                        "waiting_permission" => "text-xs px-2 py-0.5 rounded-full font-semibold bg-yellow-500/20 text-yellow-400",
                        _ => "text-xs px-2 py-0.5 rounded-full font-semibold bg-slate-600/30 text-slate-400",
                    };
                    rsx! {
                        div {
                            key: "{tid}",
                            class: "flex items-center justify-between px-3.5 py-2.5 bg-slate-900 border border-slate-700/50 rounded-lg cursor-pointer hover:border-indigo-500/50 hover:bg-indigo-500/5 transition-colors",
                            onclick: move |_| {
                                state.active_thread_id.set(Some(tid_click.clone()));
                                state.messages.write().clear();
                            },
                            div { class: "text-sm text-slate-200 font-mono", "{short}" }
                            span { class: "{badge_class}", "{state_str}" }
                        }
                    }
                }
            }
            if sessions.is_empty() {
                p { class: "text-slate-500 text-sm text-center py-8", "No sessions yet. Start a new one." }
            }
        }
    }
}
