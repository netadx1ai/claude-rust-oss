use dioxus::prelude::*;
use crate::state::AppState;
use crate::storage::load_instances;
use crate::components::sidebar::Sidebar;
use crate::components::session_list::SessionList;
use crate::components::thread::Thread;

#[component]
pub fn App() -> Element {
    let mut state = AppState::new();

    use_effect(move || {
        let instances = load_instances();
        state.instances.set(instances);
    });

    let active_idx = *state.active_instance_idx.read();
    let active_thread = state.active_thread_id.read().clone();
    let instances = state.instances.read().clone();

    let (base_url, auth_token) = if let Some(idx) = active_idx {
        if let Some(inst) = instances.get(idx) {
            (inst.url.clone(), inst.auth_token.clone())
        } else {
            (String::new(), None)
        }
    } else {
        (String::new(), None)
    };

    let mut state_ham = state.clone();

    rsx! {
        div { class: "app-layout",
            button {
                class: "hamburger",
                onclick: move |_| {
                    let v = *state_ham.sidebar_collapsed.read();
                    state_ham.sidebar_collapsed.set(!v);
                },
                "☰"
            }
            Sidebar { state: state.clone() }
            div { class: "main-content",
                if active_idx.is_some() && active_thread.is_none() {
                    SessionList { state: state.clone() }
                } else if active_thread.is_some() {
                    Thread {
                        state: state.clone(),
                        base_url,
                        auth_token,
                    }
                } else {
                    div { class: "welcome",
                        h2 { "Select or add a claude-rust instance" }
                        p { "Use the sidebar to connect to a remote clauderust AG-UI server." }
                    }
                }
            }
        }
    }
}
