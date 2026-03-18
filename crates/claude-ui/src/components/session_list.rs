use dioxus::prelude::*;
use crate::state::AppState;

#[component]
pub fn SessionList(state: AppState) -> Element {
    let sessions = state.sessions.read().clone();
    let mut st = state.clone();

    rsx! {
        div { class: "session-list",
            div { class: "session-list-header",
                h3 { "Sessions" }
                button {
                    class: "new-session-btn",
                    onclick: move |_| {
                        let thread_id = uuid::Uuid::new_v4().to_string();
                        st.active_thread_id.set(Some(thread_id));
                        st.messages.write().clear();
                        st.run_state.set(crate::state::RunState::Idle);
                    },
                    "New Session"
                }
            }
            for session in sessions.iter() {
                {
                    let tid = session.thread_id.clone();
                    let tid_for_click = tid.clone();
                    let thread_id_short = if tid.len() >= 8 {
                        format!("{}...", &tid[..8])
                    } else {
                        tid.clone()
                    };
                    let state_str = session.state.clone();
                    let mut st2 = state.clone();
                    rsx! {
                        div {
                            key: "{tid}",
                            class: "session-item",
                            onclick: move |_| {
                                st2.active_thread_id.set(Some(tid_for_click.clone()));
                                st2.messages.write().clear();
                            },
                            div { class: "session-id", "{thread_id_short}" }
                            span { class: "state-badge {state_str}", "{state_str}" }
                        }
                    }
                }
            }
            if sessions.is_empty() {
                p { class: "empty-hint", "No sessions yet. Start a new one." }
            }
        }
    }
}
