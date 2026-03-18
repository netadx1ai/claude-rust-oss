use dioxus::prelude::*;

mod types;
mod app;
mod state;
mod storage;
mod api;
mod ag_ui_client;
mod components {
    pub mod sidebar;
    pub mod session_list;
    pub mod thread;
    pub mod message;
    pub mod tool_call;
    pub mod composer;
    pub mod permission;
    pub mod status_bar;
}

fn main() {
    dioxus::launch(app::App);
}
