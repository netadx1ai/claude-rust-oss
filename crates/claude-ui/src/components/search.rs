use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::{LdSearch, LdX};
use dioxus_free_icons::Icon;
use crate::state::AppState;

#[component]
pub fn SearchBar(state: AppState) -> Element {
    let show = *state.show_search.read();
    if !show {
        return rsx! {};
    }

    let query = state.search_query.read().clone();
    let messages = state.messages.read().clone();
    let q_lower = query.to_lowercase();

    let match_count = if q_lower.is_empty() {
        0
    } else {
        messages.iter().filter(|m| m.content.to_lowercase().contains(&q_lower)).count()
    };

    rsx! {
        div { class: "flex items-center gap-2 px-4 py-2 border-b border-slate-700/50 bg-slate-900 animate-slide-down",
            Icon { icon: LdSearch, width: 14, height: 14, class: "text-slate-500" }
            input {
                class: "flex-1 bg-transparent text-slate-200 outline-none text-sm placeholder-slate-500",
                placeholder: "Search messages...",
                value: "{query}",
                autofocus: true,
                oninput: move |e| state.search_query.set(e.value()),
                onkeydown: move |e: Event<KeyboardData>| {
                    if e.key() == Key::Escape {
                        state.show_search.set(false);
                        state.search_query.set(String::new());
                        e.prevent_default();
                    }
                },
            }
            if !q_lower.is_empty() {
                span { class: "text-xs text-slate-500",
                    { let suffix = if match_count == 1 { "" } else { "es" }; format!("{match_count} match{suffix}") }
                }
            }
            button {
                class: "text-slate-500 hover:text-slate-300",
                onclick: move |_| {
                    state.show_search.set(false);
                    state.search_query.set(String::new());
                },
                Icon { icon: LdX, width: 14, height: 14 }
            }
        }
    }
}
