use dioxus::prelude::*;
use dioxus_free_icons::icons::ld_icons::{LdCircle, LdLoader, LdCircleCheck, LdCircleAlert, LdShieldAlert};
use dioxus_free_icons::Icon;
use crate::state::{AppState, RunState};

#[component]
pub fn StatusBar(state: AppState) -> Element {
    let run_state = state.run_state.read().clone();

    let (color, text, icon_el) = match &run_state {
        RunState::Idle => (
            "text-slate-500",
            "Idle",
            rsx! { Icon { icon: LdCircle, width: 12, height: 12 } },
        ),
        RunState::Running => (
            "text-indigo-400",
            "Running...",
            rsx! { Icon { icon: LdLoader, width: 12, height: 12, class: "animate-spin" } },
        ),
        RunState::WaitingPermission => (
            "text-yellow-400",
            "Waiting for permission",
            rsx! { Icon { icon: LdShieldAlert, width: 12, height: 12 } },
        ),
        RunState::Finished => (
            "text-emerald-400",
            "Done",
            rsx! { Icon { icon: LdCircleCheck, width: 12, height: 12 } },
        ),
        RunState::Error(_) => (
            "text-red-400",
            "Error",
            rsx! { Icon { icon: LdCircleAlert, width: 12, height: 12 } },
        ),
    };

    rsx! {
        div { class: "flex items-center gap-1.5 px-4 py-1.5 text-xs border-b border-slate-700/50 bg-slate-950 {color}",
            {icon_el}
            span { "{text}" }
        }
    }
}
