use dioxus::prelude::*;
use crate::state::{AppState, RunState};

#[component]
pub fn StatusBar(state: AppState) -> Element {
    let run_state = state.run_state.read().clone();
    let (cls, text) = match &run_state {
        RunState::Idle => ("status-bar idle", "Idle"),
        RunState::Running => ("status-bar running", "Running..."),
        RunState::WaitingPermission => ("status-bar waiting", "Waiting for permission"),
        RunState::Finished => ("status-bar finished", "Done"),
        RunState::Error(_) => ("status-bar error", "Error"),
    };
    rsx! {
        div { class: "{cls}", "{text}" }
    }
}
