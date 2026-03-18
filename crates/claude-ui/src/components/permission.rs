use dioxus::prelude::*;
use crate::state::AppState;

#[component]
pub fn PermissionModal(state: AppState, base_url: String, auth_token: Option<String>) -> Element {
    let perm = state.pending_permission.read().clone();
    let Some(req) = perm else {
        return rsx! {};
    };

    let tool_name = req.tool_name.clone();
    let input_preview = req.input_preview.clone();
    let tool_call_id_approve = req.tool_call_id.clone();
    let tool_call_id_reject = req.tool_call_id.clone();

    let tid_approve = state.active_thread_id.read().clone().unwrap_or_default();
    let tid_reject = tid_approve.clone();
    let url_approve = base_url.clone();
    let url_reject = base_url.clone();
    let tok_approve = auth_token.clone();
    let tok_reject = auth_token.clone();
    let mut state_approve = state.clone();
    let mut state_reject = state.clone();

    rsx! {
        div { class: "permission-overlay",
            div { class: "permission-card",
                h3 { "Permission Required" }
                p { "Tool: " strong { "{tool_name}" } }
                pre { class: "perm-input", "{input_preview}" }
                div { class: "perm-buttons",
                    button {
                        class: "approve-btn",
                        onclick: move |_| {
                            state_approve.pending_permission.set(None);
                            let tid = tid_approve.clone();
                            let tcid = tool_call_id_approve.clone();
                            let url = url_approve.clone();
                            let tok = tok_approve.clone();
                            wasm_bindgen_futures::spawn_local(async move {
                                let _ = crate::api::send_perm(&url, &tok, &tid, &tcid, true).await;
                            });
                        },
                        "Approve"
                    }
                    button {
                        class: "reject-btn",
                        onclick: move |_| {
                            state_reject.pending_permission.set(None);
                            let tid = tid_reject.clone();
                            let tcid = tool_call_id_reject.clone();
                            let url = url_reject.clone();
                            let tok = tok_reject.clone();
                            wasm_bindgen_futures::spawn_local(async move {
                                let _ = crate::api::send_perm(&url, &tok, &tid, &tcid, false).await;
                            });
                        },
                        "Reject"
                    }
                }
            }
        }
    }
}
