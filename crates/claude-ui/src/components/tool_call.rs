use dioxus::prelude::*;
use crate::state::ToolCall;

#[component]
pub fn ToolCallBlock(tool: ToolCall) -> Element {
    let mut expanded = use_signal(|| false);
    let cls = if *expanded.read() {
        "tool-call expanded"
    } else {
        "tool-call"
    };
    let tool_name = tool.name.clone();
    let tool_input = tool.input.clone();
    let tool_finished = tool.finished;

    rsx! {
        div { class: "{cls}",
            div {
                class: "tool-header",
                onclick: move |_| {
                    let v = *expanded.read();
                    expanded.set(!v);
                },
                span { class: "tool-name", "⚙ {tool_name}" }
                span { class: "tool-toggle",
                    if *expanded.read() { "▲" } else { "▼" }
                }
                if tool_finished {
                    span { class: "tool-done", "✓" }
                }
            }
            div { class: "tool-body",
                pre { "{tool_input}" }
            }
        }
    }
}
