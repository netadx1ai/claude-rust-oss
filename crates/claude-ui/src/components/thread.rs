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
        div { class: "flex flex-col h-full overflow-hidden",
            StatusBar { state }
            div { class: "flex flex-col flex-1 overflow-y-auto px-4 py-4 gap-3 scroll-smooth",
                for msg in messages.iter() {
                    MessageBubble { key: "{msg.id}", msg: msg.clone() }
                }
            }
            Composer {
                state,
                base_url: base_url.clone(),
                auth_token: auth_token.clone(),
            }
            PermissionModal {
                state,
                base_url: base_url.clone(),
                auth_token: auth_token.clone(),
            }
        }
    }
}
