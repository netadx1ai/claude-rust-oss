use dioxus::prelude::*;
use crate::state::AppState;

#[component]
pub fn Composer(state: AppState, base_url: String, auth_token: Option<String>) -> Element {
    let mut input = use_signal(String::new);
    let mut st = state.clone();

    let mut do_send = move || {
        let text = input.read().clone();
        if text.is_empty() { return; }
        input.set(String::new());
        let msg_id = uuid::Uuid::new_v4().to_string();
        st.messages.write().push(crate::state::ChatMessage {
            id: msg_id,
            role: crate::types::MessageRole::User,
            content: text,
            tool_calls: vec![],
            is_streaming: false,
        });
    };

    rsx! {
        div { class: "composer",
            textarea {
                rows: "3",
                placeholder: "Type a message...",
                value: "{input}",
                oninput: move |e| input.set(e.value()),
                onkeypress: move |e: Event<KeyboardData>| {
                    if e.key() == Key::Enter && !e.modifiers().shift() {
                        do_send();
                    }
                },
            }
            button {
                onclick: move |_| do_send(),
                "Send"
            }
        }
    }
}
