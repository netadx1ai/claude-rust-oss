use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::LdSend;
use dioxus_free_icons::Icon;
use crate::state::AppState;

#[component]
pub fn Composer(state: AppState, base_url: String, auth_token: Option<String>) -> Element {
    let mut input = use_signal(String::new);

    let mut do_send = move || {
        let text = input.read().clone();
        if text.is_empty() { return; }
        input.set(String::new());
        let msg_id = uuid::Uuid::new_v4().to_string();
        state.messages.write().push(crate::state::ChatMessage {
            id: msg_id,
            role: crate::types::MessageRole::User,
            content: text,
            tool_calls: vec![],
            is_streaming: false,
        });
    };

    rsx! {
        div { class: "flex items-end gap-2 px-4 py-3 border-t border-slate-700/50 bg-slate-950",
            textarea {
                class: "flex-1 bg-slate-800 text-slate-200 border border-slate-700 rounded-lg px-3 py-2.5 resize-none outline-none focus:border-indigo-500 text-sm leading-relaxed transition-colors",
                rows: "3",
                placeholder: "Type a message...",
                value: "{input}",
                oninput: move |e| input.set(e.value()),
                onkeydown: move |e: Event<KeyboardData>| {
                    if e.key() == Key::Enter && !e.modifiers().shift() {
                        e.prevent_default();
                        do_send();
                    }
                },
            }
            button {
                class: "flex items-center justify-center w-10 h-10 bg-indigo-600 hover:bg-indigo-500 text-white rounded-lg transition-colors flex-shrink-0",
                onclick: move |_| do_send(),
                Icon { icon: LdSend, width: 16, height: 16 }
            }
        }
    }
}
