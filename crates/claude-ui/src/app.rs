use dioxus::prelude::*;
use crate::state::AppState;
use crate::storage::{load_instances, load_settings};
use crate::components::sidebar::Sidebar;
use crate::components::session_list::SessionList;
use crate::components::thread::Thread;
use crate::components::settings::SettingsPanel;
use crate::components::command_palette::CommandPalette;
use crate::components::toast::ToastContainer;

#[component]
pub fn App() -> Element {
    let mut state = AppState::init();

    // Load persisted data on mount
    use_effect(move || {
        let instances = load_instances();
        state.instances.set(instances);

        let settings = load_settings();
        // Apply saved theme
        crate::components::settings::apply_theme(&settings.theme);
        state.settings.set(settings);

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

    // Global keyboard events from JS (dispatched as CustomEvent)
    #[cfg(target_arch = "wasm32")]
    {
        use_effect(move || {
            use wasm_bindgen::prelude::*;
            use wasm_bindgen::JsCast;

            let doc = web_sys::window().and_then(|w| w.document());
            if let Some(doc) = doc {
                // Command palette: Ctrl+K
                let state_cmd = state;
                let cb_cmd = Closure::<dyn Fn()>::new(move || {
                    state_cmd.show_command_palette.set(true);
                });
                let _ = doc.add_event_listener_with_callback(
                    "claude-ui:command-palette",
                    cb_cmd.as_ref().unchecked_ref(),
                );
                cb_cmd.forget();

                // Search: Ctrl+F
                let state_search = state;
                let cb_search = Closure::<dyn Fn()>::new(move || {
                    state_search.show_search.set(true);
                });
                let _ = doc.add_event_listener_with_callback(
                    "claude-ui:search",
                    cb_search.as_ref().unchecked_ref(),
                );
                cb_search.forget();

                // Escape: close overlays
                let state_esc = state;
                let cb_esc = Closure::<dyn Fn()>::new(move || {
                    if *state_esc.show_command_palette.read() {
                        state_esc.show_command_palette.set(false);
                    } else if *state_esc.show_settings.read() {
                        state_esc.show_settings.set(false);
                    } else if *state_esc.show_search.read() {
                        state_esc.show_search.set(false);
                        state_esc.search_query.set(String::new());
                    }
                });
                let _ = doc.add_event_listener_with_callback(
                    "claude-ui:escape",
                    cb_esc.as_ref().unchecked_ref(),
                );
                cb_esc.forget();
            }
        });
    }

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
        div {
            class: "flex h-screen overflow-hidden relative",
            role: "application",

            // Skip to content link (accessibility)
            a {
                class: "sr-only focus:not-sr-only focus:absolute focus:z-50 focus:bg-indigo-600 focus:text-white focus:px-4 focus:py-2 focus:rounded",
                href: "#messages-area",
                "Skip to messages"
            }

            // Hamburger — mobile only
            button {
                class: "fixed top-3 left-3 z-50 bg-slate-800 border border-slate-700 rounded-md text-slate-200 px-2.5 py-1.5 text-lg cursor-pointer md:hidden",
                aria_label: "Toggle sidebar",
                onclick: move |_| {
                    state.sidebar_collapsed.set(!collapsed);
                },
                "\u{2630}"
            }

            // Mobile backdrop
            if !collapsed {
                div {
                    class: "fixed inset-0 bg-black/40 z-30 md:hidden",
                    onclick: move |_| state.sidebar_collapsed.set(true),
                }
            }

            Sidebar { state }

            div { class: "flex-1 flex flex-col overflow-hidden",
                if active_idx.is_some() && active_thread.is_none() {
                    SessionList { state }
                } else if active_thread.is_some() {
                    Thread {
                        state,
                        base_url: base_url.clone(),
                        auth_token: auth_token.clone(),
                    }
                } else {
                    // Welcome screen
                    div { class: "flex flex-col items-center justify-center h-full gap-4 text-slate-500 p-8 text-center",
                        div { class: "text-5xl mb-2", "\u{1F916}" }
                        h2 { class: "text-slate-200 text-lg font-semibold",
                            "Welcome to claude-ui"
                        }
                        p { class: "text-sm max-w-sm",
                            "Connect to a claude-rust AG-UI server using the sidebar."
                        }
                        div { class: "flex flex-col gap-1 text-xs text-slate-600 mt-4",
                            p { "Ctrl+K — Command palette" }
                            p { "Ctrl+F — Search messages" }
                            p { "/ — Slash commands" }
                        }
                    }
                }
            }

            // Overlays
            SettingsPanel { state }
            CommandPalette {
                state,
                on_command: move |cmd: String| {
                    crate::components::composer::handle_slash_command_from_palette(state, &cmd);
                },
            }
            ToastContainer { state }
        }
    }
}
