//! Ratatui-based terminal UI for Claude Code.
//!
//! This crate provides the interactive TUI, replacing the React/Ink frontend
//! from the TypeScript version. It communicates with the core agent via
//! async channels — it does **not** depend on `claude-core` directly.

pub mod animation;
pub mod app;
pub mod autocomplete;
pub mod bottom_panel;
#[cfg(test)]
mod tests;
pub mod clipboard;
pub mod diff;
pub mod events;
pub mod input;
pub mod keybindings;
pub mod layout;
pub mod notify;
pub mod output;
pub mod permission;
pub mod slash;
pub mod status;
pub mod theme;
pub mod transcript;

pub use app::{App, AppMode};
pub use events::{AgentEvent, UiEvent};
pub use keybindings::{Action, KeybindingContext, KeybindingManager};
pub use slash::{ControlCommand, SlashCommand, UserMessage};
pub use theme::{Theme, ThemeColors};
