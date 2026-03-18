use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::{LdX, LdSun, LdMoon};
use dioxus_free_icons::Icon;
use crate::state::{AppState, EffortLevel, Settings, Theme};
use crate::storage::save_settings;

#[component]
pub fn SettingsPanel(state: AppState) -> Element {
    let show = *state.show_settings.read();
    if !show {
        return rsx! {};
    }

    let settings = state.settings.read().clone();

    rsx! {
        div {
            class: "fixed inset-0 bg-black/60 flex items-center justify-center z-50 animate-fade-in",
            onclick: move |_| state.show_settings.set(false),
            role: "dialog",
            aria_label: "Settings",

            div {
                class: "bg-slate-800 border border-slate-700 rounded-xl max-w-lg w-[90%] p-6 flex flex-col gap-5 animate-slide-up shadow-2xl",
                onclick: move |e| e.stop_propagation(),

                // Header
                div { class: "flex items-center justify-between",
                    h2 { class: "text-base font-semibold text-slate-200", "Settings" }
                    button {
                        class: "text-slate-500 hover:text-slate-300 transition-colors",
                        onclick: move |_| state.show_settings.set(false),
                        Icon { icon: LdX, width: 18, height: 18 }
                    }
                }

                // Theme
                div { class: "flex flex-col gap-2",
                    label { class: "text-sm font-medium text-slate-400", "Theme" }
                    div { class: "flex gap-2",
                        ThemeButton {
                            label: "Dark",
                            active: settings.theme == Theme::Dark,
                            icon_type: "moon",
                            on_click: {
                                let mut settings_sig = state.settings;
                                move |_: Event<MouseData>| {
                                    let mut s = settings_sig.write();
                                    s.theme = Theme::Dark;
                                    save_settings(&s);
                                    apply_theme(&Theme::Dark);
                                }
                            },
                        }
                        ThemeButton {
                            label: "Light",
                            active: settings.theme == Theme::Light,
                            icon_type: "sun",
                            on_click: {
                                let mut settings_sig = state.settings;
                                move |_: Event<MouseData>| {
                                    let mut s = settings_sig.write();
                                    s.theme = Theme::Light;
                                    save_settings(&s);
                                    apply_theme(&Theme::Light);
                                }
                            },
                        }
                    }
                }

                // Model
                div { class: "flex flex-col gap-2",
                    label { class: "text-sm font-medium text-slate-400", "Model Override" }
                    input {
                        class: "bg-slate-950 border border-slate-700 rounded-md px-3 py-2 text-sm text-slate-200 outline-none focus:border-indigo-500 w-full",
                        placeholder: "Leave empty for server default",
                        value: "{settings.model}",
                        oninput: {
                            let mut settings_sig = state.settings;
                            move |e: Event<FormData>| {
                                let mut s = settings_sig.write();
                                s.model = e.value();
                                save_settings(&s);
                            }
                        },
                    }
                }

                // Effort Level
                div { class: "flex flex-col gap-2",
                    label { class: "text-sm font-medium text-slate-400", "Effort Level" }
                    div { class: "flex gap-2",
                        for level in [EffortLevel::Low, EffortLevel::Medium, EffortLevel::High, EffortLevel::Max] {
                            {
                                let is_active = settings.effort == level;
                                let label_text = level.as_str();
                                let bg = if is_active {
                                    "bg-indigo-600 text-white"
                                } else {
                                    "bg-slate-700 text-slate-400 hover:bg-slate-600"
                                };
                                let level_click = level.clone();
                                rsx! {
                                    button {
                                        key: "{label_text}",
                                        class: "px-3 py-1.5 rounded-md text-xs font-medium transition-colors {bg}",
                                        onclick: {
                                            let mut settings_sig = state.settings;
                                            move |_| {
                                                let mut s = settings_sig.write();
                                                s.effort = level_click.clone();
                                                save_settings(&s);
                                            }
                                        },
                                        "{label_text}"
                                    }
                                }
                            }
                        }
                    }
                }

                // Show Thinking
                div { class: "flex items-center justify-between",
                    div {
                        label { class: "text-sm font-medium text-slate-400", "Show Thinking" }
                        p { class: "text-xs text-slate-600", "Display model reasoning blocks" }
                    }
                    ToggleSwitch {
                        enabled: settings.show_thinking,
                        on_toggle: {
                            let mut settings_sig = state.settings;
                            move |_: Event<MouseData>| {
                                let mut s = settings_sig.write();
                                s.show_thinking = !s.show_thinking;
                                save_settings(&s);
                            }
                        },
                    }
                }

                // Auto-scroll
                div { class: "flex items-center justify-between",
                    div {
                        label { class: "text-sm font-medium text-slate-400", "Auto-scroll" }
                        p { class: "text-xs text-slate-600", "Scroll to bottom on new messages" }
                    }
                    ToggleSwitch {
                        enabled: settings.auto_scroll,
                        on_toggle: {
                            let mut settings_sig = state.settings;
                            move |_: Event<MouseData>| {
                                let mut s = settings_sig.write();
                                s.auto_scroll = !s.auto_scroll;
                                save_settings(&s);
                            }
                        },
                    }
                }

                // Keyboard shortcuts reference
                div { class: "border-t border-slate-700/50 pt-4",
                    h3 { class: "text-sm font-medium text-slate-400 mb-2", "Keyboard Shortcuts" }
                    div { class: "grid grid-cols-2 gap-1 text-xs",
                        ShortcutRow { keys: "Ctrl+K", desc: "Command palette" }
                        ShortcutRow { keys: "Ctrl+F", desc: "Search messages" }
                        ShortcutRow { keys: "Enter", desc: "Send message" }
                        ShortcutRow { keys: "Shift+Enter", desc: "New line" }
                        ShortcutRow { keys: "Escape", desc: "Close overlays" }
                        ShortcutRow { keys: "Ctrl+C", desc: "Abort streaming" }
                    }
                }
            }
        }
    }
}

#[component]
fn ThemeButton(
    label: &'static str,
    active: bool,
    icon_type: &'static str,
    on_click: EventHandler<Event<MouseData>>,
) -> Element {
    let bg = if active {
        "bg-indigo-600 text-white border-indigo-500"
    } else {
        "bg-slate-700 text-slate-400 border-slate-600 hover:border-slate-500"
    };
    rsx! {
        button {
            class: "flex items-center gap-2 px-4 py-2 rounded-lg border text-sm transition-colors {bg}",
            onclick: move |e| on_click.call(e),
            if icon_type == "moon" {
                Icon { icon: LdMoon, width: 14, height: 14 }
            } else {
                Icon { icon: LdSun, width: 14, height: 14 }
            }
            "{label}"
        }
    }
}

#[component]
fn ToggleSwitch(enabled: bool, on_toggle: EventHandler<Event<MouseData>>) -> Element {
    let bg = if enabled { "bg-indigo-600" } else { "bg-slate-600" };
    let pos = if enabled { "translate-x-5" } else { "translate-x-0" };

    rsx! {
        button {
            class: "relative w-10 h-5 rounded-full transition-colors {bg}",
            onclick: move |e| on_toggle.call(e),
            role: "switch",
            aria_checked: "{enabled}",
            span {
                class: "absolute top-0.5 left-0.5 w-4 h-4 bg-white rounded-full transition-transform {pos}",
            }
        }
    }
}

#[component]
fn ShortcutRow(keys: &'static str, desc: &'static str) -> Element {
    rsx! {
        div { class: "flex items-center justify-between py-1",
            span { class: "text-slate-500", "{desc}" }
            kbd { class: "text-slate-400 bg-slate-700 px-1.5 py-0.5 rounded font-mono", "{keys}" }
        }
    }
}

pub fn apply_theme(theme: &Theme) {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            if let Some(html) = doc.document_element() {
                let _ = match theme {
                    Theme::Dark => {
                        html.class_list().remove_1("light").ok();
                        html.class_list().add_1("dark")
                    }
                    Theme::Light => {
                        html.class_list().remove_1("dark").ok();
                        html.class_list().add_1("light")
                    }
                };
            }
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = theme;
    }
}
