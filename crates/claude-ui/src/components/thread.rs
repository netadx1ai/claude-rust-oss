use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::LdArrowDown;
use dioxus_free_icons::Icon;
use crate::state::AppState;
use super::{
    message::MessageBubble,
    composer::Composer,
    permission::PermissionModal,
    status_bar::StatusBar,
    search::SearchBar,
};

#[component]
pub fn Thread(state: AppState, base_url: String, auth_token: Option<String>) -> Element {
    let messages = state.messages.read().clone();
    let search_query = state.search_query.read().clone();
    let show_thinking = state.settings.read().show_thinking;
    let auto_scroll = state.settings.read().auto_scroll;
    let _run_state = state.run_state.read().clone();
    let msg_count = messages.len();

    // Auto-scroll to bottom when new messages arrive or content streams
    let mut scroll_anchor = use_signal(|| true);

    // Scroll to bottom effect
    use_effect(move || {
        if auto_scroll && *scroll_anchor.read() {
            #[cfg(target_arch = "wasm32")]
            {
                if let Some(window) = web_sys::window() {
                    if let Some(doc) = window.document() {
                        if let Some(el) = doc.get_element_by_id("scroll-anchor") {
                            let opts = web_sys::ScrollIntoViewOptions::new();
                            opts.set_behavior(web_sys::ScrollBehavior::Smooth);
                            el.scroll_into_view_with_scroll_into_view_options(&opts);
                        }
                    }
                }
            }
        }
    });

    rsx! {
        div { class: "flex flex-col h-full overflow-hidden relative",
            StatusBar { state, base_url: base_url.clone(), auth_token: auth_token.clone() }

            SearchBar { state }

            // Messages area
            div {
                id: "messages-area",
                class: "flex flex-col flex-1 overflow-y-auto px-4 py-4 gap-3",
                onscroll: move |_| {
                    // Detect if user scrolled up (disable auto-scroll)
                    #[cfg(target_arch = "wasm32")]
                    {
                        if let Some(window) = web_sys::window() {
                            if let Some(doc) = window.document() {
                                if let Some(el) = doc.get_element_by_id("messages-area") {
                                    let scroll_top = el.scroll_top() as f64;
                                    let scroll_height = el.scroll_height() as f64;
                                    let client_height = el.client_height() as f64;
                                    let at_bottom = scroll_height - scroll_top - client_height < 100.0;
                                    scroll_anchor.set(at_bottom);
                                }
                            }
                        }
                    }
                },

                if messages.is_empty() {
                    div { class: "flex flex-col items-center justify-center flex-1 gap-3 text-slate-500",
                        div { class: "text-4xl", "\u{1F4AC}" }
                        p { class: "text-sm", "Start a conversation" }
                        p { class: "text-xs text-slate-600", "Type a message or press Ctrl+K for commands" }
                    }
                }

                for msg in messages.iter() {
                    MessageBubble {
                        key: "{msg.id}",
                        msg: msg.clone(),
                        search_query: search_query.clone(),
                        show_thinking,
                    }
                }

                // Scroll anchor
                div { id: "scroll-anchor" }
            }

            // Scroll-to-bottom button
            if !*scroll_anchor.read() && msg_count > 0 {
                button {
                    class: "scroll-bottom-btn bg-slate-800 border border-slate-700 rounded-full p-2 shadow-lg hover:bg-slate-700 transition-colors animate-fade-in",
                    onclick: move |_| {
                        scroll_anchor.set(true);
                        #[cfg(target_arch = "wasm32")]
                        {
                            if let Some(window) = web_sys::window() {
                                if let Some(doc) = window.document() {
                                    if let Some(el) = doc.get_element_by_id("scroll-anchor") {
                                        let opts = web_sys::ScrollIntoViewOptions::new();
                                        opts.set_behavior(web_sys::ScrollBehavior::Smooth);
                                        el.scroll_into_view_with_scroll_into_view_options(&opts);
                                    }
                                }
                            }
                        }
                    },
                    Icon { icon: LdArrowDown, width: 16, height: 16, class: "text-slate-400" }
                }
            }

            Composer {
                state,
                base_url: base_url.clone(),
                auth_token: auth_token.clone(),
            }
            PermissionModal {
                state,
                base_url: base_url.clone(),
                auth_token: auth_token.clone(),
            }
        }
    }
}
