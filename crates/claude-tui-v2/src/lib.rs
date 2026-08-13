#![allow(dead_code, unused_imports, unused_variables)]

pub mod app_mode;
pub mod core;
pub mod components;
pub mod events;
pub mod keybindings;
pub mod theme;
pub mod slash;
pub mod permission;

pub use app_mode::AppMode;
pub use components::app::{App, UserInputTx, PermissionTx};
pub use events::{AgentEvent, UiEvent};
pub use keybindings::{Action, KeybindingContext, KeybindingManager};
pub use slash::{ControlCommand, SlashCommand, UserMessage};
pub use theme::{Theme, ThemeColors};
pub use permission::{PermissionResponse, PermissionState};
pub use components::output::{Message, OutputState};

// Compat re-exports so `claude_tui::app::App`, `claude_tui::output::Message` etc. work.
pub mod app {
    pub use crate::components::app::{App, UserInputTx, PermissionTx};
    pub use crate::app_mode::AppMode;
}

pub mod output {
    pub use crate::components::output::{Message, OutputState, ToolStatus};
}
