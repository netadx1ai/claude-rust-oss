use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::{LdWrench, LdChevronUp, LdChevronDown, LdCheck, LdCircleAlert, LdCopy};
use dioxus_free_icons::Icon;
use crate::state::ToolCall;
use super::diff_viewer::DiffViewer;

#[component]
pub fn ToolCallBlock(tool: ToolCall) -> Element {
    let mut expanded = use_signal(|| false);
    let tool_name = tool.name.clone();
    let tool_input = tool.input.clone();
    let tool_result = tool.result.clone();
    let tool_finished = tool.finished;
    let is_error = tool.is_error;
    let is_expanded = *expanded.read();

    // Detect if this is a file edit tool (for diff rendering)
    let is_edit_tool = tool_name == "Edit" || tool_name == "Write";

    // Try to pretty-print JSON input
    let display_input = if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&tool_input) {
        serde_json::to_string_pretty(&parsed).unwrap_or(tool_input.clone())
    } else {
        tool_input.clone()
    };

    let status_icon = if is_error {
        rsx! { Icon { icon: LdCircleAlert, width: 13, height: 13, class: "text-red-400" } }
    } else if tool_finished {
        rsx! { Icon { icon: LdCheck, width: 13, height: 13, class: "text-emerald-400" } }
    } else {
        rsx! {
            span { class: "w-3 h-3 border-2 border-indigo-400 border-t-transparent rounded-full animate-spin inline-block" }
        }
    };

    rsx! {
        div { class: "bg-slate-950 border border-slate-700/50 rounded-lg p-2.5 text-sm mt-2 animate-fade-in",
            // Header
            div {
                class: "flex items-center justify-between cursor-pointer select-none",
                onclick: move |_| expanded.set(!is_expanded),
                div { class: "flex items-center gap-1.5",
                    Icon { icon: LdWrench, width: 13, height: 13, class: "text-indigo-400" }
                    span { class: "font-semibold text-indigo-400", "{tool_name}" }
                    {status_icon}
                }
                div { class: "flex items-center gap-1",
                    if is_expanded {
                        Icon { icon: LdChevronUp, width: 14, height: 14, class: "text-slate-500" }
                    } else {
                        Icon { icon: LdChevronDown, width: 14, height: 14, class: "text-slate-500" }
                    }
                }
            }

            // Expanded content
            if is_expanded {
                div { class: "mt-2 flex flex-col gap-2",
                    // Input
                    div { class: "relative",
                        div { class: "flex items-center justify-between mb-1",
                            span { class: "text-xs text-slate-500 font-medium", "Input" }
                            CopySmall { text: display_input.clone() }
                        }
                        pre { class: "text-slate-300 text-xs whitespace-pre-wrap break-all bg-slate-900 rounded-md p-2 max-h-48 overflow-y-auto",
                            "{display_input}"
                        }
                    }

                    // Result
                    if let Some(ref result) = tool_result {
                        div {
                            div { class: "flex items-center justify-between mb-1",
                                span {
                                    class: if is_error { "text-xs text-red-400 font-medium" } else { "text-xs text-emerald-400 font-medium" },
                                    if is_error { "Error" } else { "Output" }
                                }
                                CopySmall { text: result.clone() }
                            }
                            if is_edit_tool && result.contains("---") && result.contains("+++") {
                                DiffViewer { diff_text: result.clone() }
                            } else {
                                pre {
                                    class: "text-xs whitespace-pre-wrap break-all rounded-md p-2 max-h-64 overflow-y-auto",
                                    class: if is_error { "text-red-300 bg-red-950/30" } else { "text-slate-300 bg-slate-900" },
                                    "{result}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn CopySmall(text: String) -> Element {
    rsx! {
        button {
            class: "text-slate-600 hover:text-slate-400 transition-colors",
            onclick: move |_| {
                #[cfg(target_arch = "wasm32")]
                {
                    let t = text.clone();
                    if let Some(window) = web_sys::window() {
                        let _ = window.navigator().clipboard().write_text(&t);
                    }
                }
            },
            Icon { icon: LdCopy, width: 11, height: 11 }
        }
    }
}
