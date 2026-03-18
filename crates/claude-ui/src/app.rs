use dioxus::prelude::*;
use crate::state::AppState;
use crate::storage::load_instances;
use crate::components::sidebar::Sidebar;
use crate::components::session_list::SessionList;
use crate::components::thread::Thread;

#[component]
pub fn App() -> Element {
    let mut state = AppState::init();

    use_effect(move || {
        let instances = load_instances();
        state.instances.set(instances);

        // Collapse sidebar on mobile by default
        #[cfg(target_arch = "wasm32")]
        {
            let window = web_sys::window();
            if let Some(w) = window {
                if let Ok(width) = w.inner_width() {
                    if let Some(w_val) = width.as_f64() {
                        if w_val < 768.0 {
                            state.sidebar_collapsed.set(true);
                        }
                    }
                }
            }
        }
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

    let collapsed = *state.sidebar_collapsed.read();

    rsx! {
        div { class: "flex h-screen overflow-hidden relative",
            // Hamburger — mobile only
            button {
                class: "fixed top-3 left-3 z-50 bg-slate-800 border border-slate-700 rounded-md text-slate-200 px-2.5 py-1.5 text-lg cursor-pointer md:hidden",
                onclick: move |_| {
                    state.sidebar_collapsed.set(!collapsed);
                },
                "\u{2630}"
            }
            Sidebar { state }
            div { class: "flex-1 flex flex-col overflow-hidden",
                if active_idx.is_some() && active_thread.is_none() {
                    SessionList { state }
                } else if active_thread.is_some() {
                    Thread {
                        state,
                        base_url,
                        auth_token,
                    }
                } else {
                    div { class: "flex flex-col items-center justify-center h-full gap-3 text-slate-500 p-8 text-center",
                        h2 { class: "text-slate-200 text-lg font-semibold",
                            "Select or add a claude-rust instance"
                        }
                        p { class: "text-sm max-w-sm",
                            "Use the sidebar to connect to a remote clauderust AG-UI server."
                        }
                    }
                }
            }
        }
    }
}
