use dioxus::prelude::*;

mod types;
mod app;
mod state;
mod storage;
mod api;
mod ag_ui_client;
mod components;

fn main() {
    dioxus::launch(app::App);
}
