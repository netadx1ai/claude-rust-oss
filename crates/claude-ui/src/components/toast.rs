use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::{LdX, LdCircleCheck, LdCircleAlert, LdInfo};
use dioxus_free_icons::Icon;
use crate::state::{AppState, ToastKind};

#[component]
pub fn ToastContainer(state: AppState) -> Element {
    let toasts = state.toasts.read().clone();

    // Auto-dismiss toasts older than 5 seconds via a periodic effect
    use_effect(move || {
        #[cfg(target_arch = "wasm32")]
        {
            let mut toasts_sig = state.toasts;
            wasm_bindgen_futures::spawn_local(async move {
                gloo_timers::future::TimeoutFuture::new(1000).await;
                let now = js_sys::Date::now();
                let before_len = toasts_sig.read().len();
                toasts_sig.write().retain(|t| now - t.created_at <= 5000.0);
                let _ = before_len; // suppress unused
            });
        }
    });

    if toasts.is_empty() {
        return rsx! {};
    }

    rsx! {
        div { class: "toast-container",
            for toast in toasts.iter() {
                {
                    let (border_color, icon_color) = match toast.kind {
                        ToastKind::Info => ("border-indigo-500/50", "text-indigo-400"),
                        ToastKind::Success => ("border-emerald-500/50", "text-emerald-400"),
                        ToastKind::Error => ("border-red-500/50", "text-red-400"),
                        ToastKind::Warning => ("border-yellow-500/50", "text-yellow-400"),
                    };
                    let msg = toast.message.clone();
                    let tid = toast.id.clone();
                    let kind = toast.kind.clone();

                    rsx! {
                        div {
                            key: "{tid}",
                            class: "flex items-center gap-2 bg-slate-800 border {border_color} rounded-lg px-4 py-3 shadow-lg text-sm animate-slide-down min-w-[250px] max-w-sm",
                            span { class: "{icon_color}",
                                match kind {
                                    ToastKind::Info => rsx! { Icon { icon: LdInfo, width: 16, height: 16 } },
                                    ToastKind::Success => rsx! { Icon { icon: LdCircleCheck, width: 16, height: 16 } },
                                    ToastKind::Error => rsx! { Icon { icon: LdCircleAlert, width: 16, height: 16 } },
                                    ToastKind::Warning => rsx! { Icon { icon: LdCircleAlert, width: 16, height: 16 } },
                                }
                            }
                            span { class: "flex-1 text-slate-200", "{msg}" }
                            button {
                                class: "text-slate-500 hover:text-slate-300",
                                onclick: {
                                    let tid_click = tid.clone();
                                    move |_| {
                                        state.toasts.write().retain(|t| t.id != tid_click);
                                    }
                                },
                                Icon { icon: LdX, width: 14, height: 14 }
                            }
                        }
                    }
                }
            }
        }
    }
}
