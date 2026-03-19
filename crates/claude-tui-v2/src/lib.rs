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
