use dioxus::prelude::*;
use crate::types::MessageRole;
use crate::state::ChatMessage;
use super::tool_call::ToolCallBlock;

#[component]
pub fn MessageBubble(msg: ChatMessage) -> Element {
    let (align, bubble) = match msg.role {
        MessageRole::User => (
            "self-end",
            "bg-indigo-600 text-white rounded-2xl rounded-br-sm",
        ),
        MessageRole::Assistant => (
            "self-start",
            "bg-slate-800 text-slate-200 border border-slate-700/50 rounded-2xl rounded-bl-sm",
        ),
    };
    let content = msg.content.clone();
    let tool_calls = msg.tool_calls.clone();

    rsx! {
        div { class: "max-w-[85%] md:max-w-[75%] px-3.5 py-2.5 leading-relaxed {align} {bubble}",
            if !content.is_empty() {
                p { class: "whitespace-pre-wrap break-words", "{content}" }
            }
            for tool in tool_calls.iter() {
                ToolCallBlock { key: "{tool.id}", tool: tool.clone() }
            }
        }
    }
}
