use dioxus::prelude::*;
use crate::state::AppState;
use super::{
    message::MessageBubble,
    composer::Composer,
    permission::PermissionModal,
    status_bar::StatusBar,
};

#[component]
pub fn Thread(state: AppState, base_url: String, auth_token: Option<String>) -> Element {
    let messages = state.messages.read().clone();

    rsx! {
        div { class: "thread",
            StatusBar { state: state.clone() }
            div { class: "messages",
                for msg in messages.iter() {
                    MessageBubble { key: "{msg.id}", msg: msg.clone() }
                }
            }
            Composer {
                state: state.clone(),
                base_url: base_url.clone(),
                auth_token: auth_token.clone(),
            }
            PermissionModal {
                state: state.clone(),
                base_url: base_url.clone(),
                auth_token: auth_token.clone(),
            }
        }
    }
}
