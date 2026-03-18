use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::{LdShieldCheck, LdShieldX};
use dioxus_free_icons::Icon;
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

    rsx! {
        div {
            class: "fixed inset-0 bg-black/60 flex items-center justify-center z-50 animate-fade-in",
            role: "dialog",
            aria_label: "Permission required",
            // Close on backdrop click (deny)
            onclick: move |_| {
                state.pending_permission.set(None);
                state.run_state.set(crate::state::RunState::Running);
                let tid = tid_reject.clone();
                let tcid = tool_call_id_reject.clone();
                let url = url_reject.clone();
                let tok = tok_reject.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    let _ = crate::api::send_perm(&url, &tok, &tid, &tcid, false).await;
                });
            },

            div {
                class: "bg-slate-800 border border-slate-700 p-6 rounded-xl max-w-md w-[90%] flex flex-col gap-3 animate-slide-up shadow-2xl",
                onclick: move |e| e.stop_propagation(),

                h3 { class: "text-base font-semibold text-slate-200", "Permission Required" }
                p { class: "text-slate-400 text-sm",
                    "Tool: "
                    strong { class: "text-indigo-400", "{tool_name}" }
                }
                pre { class: "bg-slate-950 border border-slate-700 rounded-md p-3 text-xs text-slate-300 overflow-x-auto max-h-48 overflow-y-auto",
                    "{input_preview}"
                }
                div { class: "flex gap-2",
                    button {
                        class: "flex-1 flex items-center justify-center gap-1.5 py-2.5 bg-emerald-600 hover:bg-emerald-500 text-white rounded-lg font-semibold text-sm transition-colors",
                        autofocus: true,
                        onclick: move |_| {
                            state.pending_permission.set(None);
                            state.run_state.set(crate::state::RunState::Running);
                            let tid = tid_approve.clone();
                            let tcid = tool_call_id_approve.clone();
                            let url = url_approve.clone();
                            let tok = tok_approve.clone();
                            wasm_bindgen_futures::spawn_local(async move {
                                let _ = crate::api::send_perm(&url, &tok, &tid, &tcid, true).await;
                            });
                        },
                        Icon { icon: LdShieldCheck, width: 16, height: 16 }
                        "Approve"
                    }
                    button {
                        class: "flex-1 flex items-center justify-center gap-1.5 py-2.5 bg-slate-700 hover:bg-slate-600 text-slate-300 rounded-lg font-semibold text-sm transition-colors",
                        onclick: move |e| {
                            e.stop_propagation();
                            state.pending_permission.set(None);
                            state.run_state.set(crate::state::RunState::Running);
                            let tid = state.active_thread_id.read().clone().unwrap_or_default();
                            let tcid = req.tool_call_id.clone();
                            let url = base_url.clone();
                            let tok = auth_token.clone();
                            wasm_bindgen_futures::spawn_local(async move {
                                let _ = crate::api::send_perm(&url, &tok, &tid, &tcid, false).await;
                            });
                        },
                        Icon { icon: LdShieldX, width: 16, height: 16 }
                        "Reject"
                    }
                }
                p { class: "text-xs text-slate-600 text-center", "Press Enter to approve, Escape to reject" }
            }
        }
    }
}
