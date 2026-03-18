use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::{
    LdCircle, LdLoader, LdCircleCheck, LdCircleAlert, LdShieldAlert,
    LdSettings, LdCoins,
};
use dioxus_free_icons::Icon;
use crate::state::{AppState, RunState};

#[component]
pub fn StatusBar(state: AppState, base_url: String, auth_token: Option<String>) -> Element {
    let run_state = state.run_state.read().clone();
    let usage = state.usage.read().clone();

    let (color, text, icon_el) = match &run_state {
        RunState::Idle => (
            "text-slate-500",
            "Idle".to_string(),
            rsx! { Icon { icon: LdCircle, width: 12, height: 12 } },
        ),
        RunState::Running => (
            "text-indigo-400",
            "Running...".to_string(),
            rsx! { Icon { icon: LdLoader, width: 12, height: 12, class: "animate-spin" } },
        ),
        RunState::WaitingPermission => (
            "text-yellow-400",
            "Waiting for permission".to_string(),
            rsx! { Icon { icon: LdShieldAlert, width: 12, height: 12 } },
        ),
        RunState::Finished => (
            "text-emerald-400",
            "Done".to_string(),
            rsx! { Icon { icon: LdCircleCheck, width: 12, height: 12 } },
        ),
        RunState::Error(msg) => (
            "text-red-400",
            format!("Error: {}", if msg.len() > 40 { &msg[..40] } else { msg }),
            rsx! { Icon { icon: LdCircleAlert, width: 12, height: 12 } },
        ),
    };

    let has_usage = usage.input_tokens > 0 || usage.output_tokens > 0;
    let model_name = usage.model.clone().unwrap_or_default();

    rsx! {
        div {
            class: "flex items-center justify-between px-4 py-1.5 text-xs border-b border-slate-700/50 bg-slate-950",
            role: "status",
            aria_live: "polite",

            // Left: run state
            div { class: "flex items-center gap-1.5 {color}",
                {icon_el}
                span { "{text}" }
            }

            // Right: usage + settings
            div { class: "flex items-center gap-3",
                // Model name
                if !model_name.is_empty() {
                    span { class: "text-slate-600 hidden md:inline",
                        "{model_name}"
                    }
                }

                // Token usage
                if has_usage {
                    div { class: "flex items-center gap-1 text-slate-500",
                        Icon { icon: LdCoins, width: 11, height: 11 }
                        span { "{usage.input_tokens}↑ {usage.output_tokens}↓" }
                        if usage.cost_usd > 0.0 {
                            { let cost = format!("${:.4}", usage.cost_usd); rsx! { span { class: "text-emerald-500", "{cost}" } } }
                        }
                    }
                }

                // Settings button
                button {
                    class: "text-slate-500 hover:text-slate-300 transition-colors",
                    title: "Settings",
                    onclick: move |_| {
                        state.show_settings.set(true);
                    },
                    Icon { icon: LdSettings, width: 14, height: 14 }
                }
            }
        }
    }
}
