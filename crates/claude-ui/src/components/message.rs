use dioxus::prelude::*;
use crate::types::MessageRole;
use crate::state::ChatMessage;
use super::tool_call::ToolCallBlock;

#[component]
pub fn MessageBubble(msg: ChatMessage) -> Element {
    let cls = match msg.role {
        MessageRole::User => "message user",
        MessageRole::Assistant => "message assistant",
    };
    let content = msg.content.clone();
    let tool_calls = msg.tool_calls.clone();

    rsx! {
        div { class: "{cls}",
            if !content.is_empty() {
                p { class: "msg-text", "{content}" }
            }
            for tool in tool_calls.iter() {
                ToolCallBlock { key: "{tool.id}", tool: tool.clone() }
            }
        }
    }
}
