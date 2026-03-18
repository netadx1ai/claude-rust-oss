use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::{LdWrench, LdChevronUp, LdChevronDown, LdCheck};
use dioxus_free_icons::Icon;
use crate::state::ToolCall;

#[component]
pub fn ToolCallBlock(tool: ToolCall) -> Element {
    let mut expanded = use_signal(|| false);
    let tool_name = tool.name.clone();
    let tool_input = tool.input.clone();
    let tool_finished = tool.finished;
    let is_expanded = *expanded.read();

    rsx! {
        div { class: "bg-slate-950 border border-slate-700/50 rounded-lg p-2.5 text-sm mt-2",
            div {
                class: "flex items-center justify-between cursor-pointer select-none",
                onclick: move |_| expanded.set(!is_expanded),
                div { class: "flex items-center gap-1.5",
                    Icon { icon: LdWrench, width: 13, height: 13, class: "text-indigo-400" }
                    span { class: "font-semibold text-indigo-400", "{tool_name}" }
                    if tool_finished {
                        Icon { icon: LdCheck, width: 13, height: 13, class: "text-emerald-400" }
                    }
                }
                if is_expanded {
                    Icon { icon: LdChevronUp, width: 14, height: 14, class: "text-slate-500" }
                } else {
                    Icon { icon: LdChevronDown, width: 14, height: 14, class: "text-slate-500" }
                }
            }
            if is_expanded {
                div { class: "mt-2 overflow-x-auto",
                    pre { class: "text-slate-300 text-xs whitespace-pre-wrap break-all", "{tool_input}" }
                }
            }
        }
    }
}
