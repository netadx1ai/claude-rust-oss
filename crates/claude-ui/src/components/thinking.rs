use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::{LdBrain, LdChevronDown, LdChevronUp};
use dioxus_free_icons::Icon;

#[component]
pub fn ThinkingBlock(text: String, is_streaming: bool) -> Element {
    let mut expanded = use_signal(|| false);
    let is_exp = *expanded.read();

    let block_class = if is_exp {
        "thinking-block expanded"
    } else {
        "thinking-block"
    };

    rsx! {
        div { class: "my-1",
            button {
                class: "flex items-center gap-1.5 text-xs text-violet-400 hover:text-violet-300 transition-colors",
                onclick: move |_| expanded.set(!is_exp),
                Icon { icon: LdBrain, width: 12, height: 12 }
                span { "Thinking" }
                if is_streaming {
                    span { class: "flex gap-0.5 ml-1",
                        span { class: "typing-dot" }
                        span { class: "typing-dot" }
                        span { class: "typing-dot" }
                    }
                }
                if is_exp {
                    Icon { icon: LdChevronUp, width: 12, height: 12 }
                } else {
                    Icon { icon: LdChevronDown, width: 12, height: 12 }
                }
            }
            if is_exp {
                div { class: "{block_class}",
                    pre { class: "whitespace-pre-wrap text-xs", "{text}" }
                }
            }
        }
    }
}
