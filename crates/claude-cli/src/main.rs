//! Main entry point for the `claude` binary.

mod cli;
mod commands;
mod print_mode;
mod repl;
mod remote_viewer;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    cli::run().await
}
