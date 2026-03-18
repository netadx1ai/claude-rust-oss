use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::LdSearch;
use dioxus_free_icons::Icon;
use crate::state::{AppState, SLASH_COMMANDS};

#[component]
pub fn CommandPalette(state: AppState, on_command: EventHandler<String>) -> Element {
    let show = *state.show_command_palette.read();
    if !show {
        return rsx! {};
    }

    let mut query = use_signal(String::new);
    let q = query.read().to_lowercase();

    let filtered: Vec<_> = SLASH_COMMANDS.iter().filter(|cmd| {
        q.is_empty()
            || cmd.name.contains(&q.as_str())
            || cmd.description.to_lowercase().contains(&q)
    }).collect();

    let mut selected = use_signal(|| 0usize);

    rsx! {
        div {
            class: "command-palette-backdrop animate-fade-in",
            onclick: move |_| state.show_command_palette.set(false),
            role: "dialog",
            aria_label: "Command palette",

            div {
                class: "bg-slate-800 border border-slate-700 rounded-xl w-[90%] max-w-md shadow-2xl overflow-hidden animate-slide-down",
                onclick: move |e| e.stop_propagation(),

                // Search input
                div { class: "flex items-center gap-2 px-4 py-3 border-b border-slate-700/50",
                    Icon { icon: LdSearch, width: 16, height: 16, class: "text-slate-500" }
                    input {
                        class: "flex-1 bg-transparent text-slate-200 outline-none text-sm placeholder-slate-500",
                        placeholder: "Type a command...",
                        value: "{query}",
                        autofocus: true,
                        oninput: move |e| {
                            query.set(e.value());
                            selected.set(0);
                        },
                        onkeydown: move |e: Event<KeyboardData>| {
                            match e.key() {
                                Key::ArrowDown => {
                                    let max = filtered.len().saturating_sub(1);
                                    let cur = *selected.read();
                                    selected.set(if cur >= max { 0 } else { cur + 1 });
                                    e.prevent_default();
                                }
                                Key::ArrowUp => {
                                    let max = filtered.len().saturating_sub(1);
                                    let cur = *selected.read();
                                    selected.set(if cur == 0 { max } else { cur - 1 });
                                    e.prevent_default();
                                }
                                Key::Enter => {
                                    let sel = *selected.read();
                                    if let Some(cmd) = filtered.get(sel) {
                                        on_command.call(cmd.name.to_string());
                                        state.show_command_palette.set(false);
                                    }
                                    e.prevent_default();
                                }
                                Key::Escape => {
                                    state.show_command_palette.set(false);
                                    e.prevent_default();
                                }
                                _ => {}
                            }
                        },
                    }
                    kbd { class: "text-xs text-slate-500 bg-slate-700 px-1.5 py-0.5 rounded", "Esc" }
                }

                // Command list
                div { class: "max-h-64 overflow-y-auto",
                    if filtered.is_empty() {
                        div { class: "px-4 py-6 text-center text-slate-500 text-sm",
                            "No commands found"
                        }
                    }
                    for (i, cmd) in filtered.iter().enumerate() {
                        {
                            let sel = *selected.read();
                            let is_selected = i == sel;
                            let bg = if is_selected { "bg-indigo-500/20" } else { "hover:bg-slate-700/50" };
                            let name = cmd.name.to_string();
                            let name_click = name.clone();
                            let desc = cmd.description.to_string();
                            let cat = cmd.category.to_string();

                            rsx! {
                                button {
                                    key: "{name}",
                                    class: "w-full flex items-center justify-between px-4 py-2.5 text-left transition-colors {bg}",
                                    onclick: move |_| {
                                        on_command.call(name_click.clone());
                                        state.show_command_palette.set(false);
                                    },
                                    div { class: "flex flex-col",
                                        span { class: "text-sm text-slate-200 font-mono", "{name}" }
                                        span { class: "text-xs text-slate-500", "{desc}" }
                                    }
                                    span { class: "text-xs text-slate-600 bg-slate-800 px-2 py-0.5 rounded", "{cat}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
