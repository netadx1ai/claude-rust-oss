use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::LdCopy;
use dioxus_free_icons::Icon;
use crate::types::MessageRole;
use crate::state::ChatMessage;
use super::tool_call::ToolCallBlock;
use super::thinking::ThinkingBlock;
use super::markdown::Markdown;

#[component]
pub fn MessageBubble(msg: ChatMessage, search_query: String, show_thinking: bool) -> Element {
    let is_user = msg.role == MessageRole::User;
    let (align, bubble) = if is_user {
        (
            "self-end",
            "bg-indigo-600 text-white rounded-2xl rounded-br-sm",
        )
    } else {
        (
            "self-start",
            "bg-slate-800 text-slate-200 border border-slate-700/50 rounded-2xl rounded-bl-sm",
        )
    };

    let content = msg.content.clone();
    let tool_calls = msg.tool_calls.clone();
    let thinking = msg.thinking.clone();
    let is_streaming = msg.is_streaming;

    // Highlight search matches
    let has_match = if !search_query.is_empty() {
        content.to_lowercase().contains(&search_query.to_lowercase())
    } else {
        false
    };
    let highlight_ring = if has_match { "ring-2 ring-yellow-400/50" } else { "" };

    rsx! {
        div { class: "max-w-[85%] md:max-w-[75%] px-3.5 py-2.5 leading-relaxed {align} {bubble} {highlight_ring} animate-slide-up",

            // Thinking block (collapsible)
            if let Some(ref think_text) = thinking {
                if show_thinking {
                    ThinkingBlock { text: think_text.clone(), is_streaming }
                }
            }

            // Content: markdown for assistant, plain for user
            if !content.is_empty() {
                if is_user {
                    p { class: "whitespace-pre-wrap break-words", "{content}" }
                } else {
                    Markdown { text: content.clone() }
                }
            }

            // Streaming indicator
            if is_streaming && content.is_empty() && thinking.is_none() {
                div { class: "flex gap-1 py-1",
                    span { class: "typing-dot" }
                    span { class: "typing-dot" }
                    span { class: "typing-dot" }
                }
            }

            // Tool calls
            for tool in tool_calls.iter() {
                ToolCallBlock { key: "{tool.id}", tool: tool.clone() }
            }

            // Copy button (assistant messages only)
            if !is_user && !content.is_empty() && !is_streaming {
                CopyButton { text: content }
            }
        }
    }
}

#[component]
fn CopyButton(text: String) -> Element {
    let mut copied = use_signal(|| false);

    rsx! {
        button {
            class: "flex items-center gap-1 mt-2 px-2 py-1 text-xs text-slate-500 hover:text-slate-300 hover:bg-slate-700/50 rounded transition-colors",
            onclick: move |_| {
                #[cfg(target_arch = "wasm32")]
                {
                    let t = text.clone();
                    if let Some(window) = web_sys::window() {
                        let nav = window.navigator();
                        let clipboard = nav.clipboard();
                        let _ = clipboard.write_text(&t);
                        copied.set(true);
                        let mut copied_sig = copied;
                        wasm_bindgen_futures::spawn_local(async move {
                            gloo_timers::future::TimeoutFuture::new(1500).await;
                            copied_sig.set(false);
                        });
                    }
                }
            },
            Icon { icon: LdCopy, width: 12, height: 12 }
            if *copied.read() {
                span { "Copied!" }
            } else {
                span { "Copy" }
            }
        }
    }
}
