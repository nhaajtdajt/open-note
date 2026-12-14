//! Open Note itself: a port of `src/OpenNote` (App, Services, Views) on the toolkit in `ui`.

pub mod ai_client;
pub mod app;
pub mod note_manager;
pub mod tray;
pub mod views;

pub use app::App;

use opennote_core::AppIdentity;
use opennote_platform::{agent_pipe, dialogs, single_instance};
use std::path::PathBuf;

/// Program.cs: the app, or with `--agent` the command.
pub fn main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--agent") {
        return agent_command(args[1..].to_vec());
    }
    app::start(args)
}

pub fn agent_command(args: Vec<String>) -> i32 {
    let (data, custom) = data_directory(&args);
    let data = data.to_string_lossy().into_owned();
    agent_pipe::run_client(&single_instance::without_data_argument(&args), &data, &single_instance::instance_id(&data), custom)
}

/// The data folder, and whether it was given with `--data`.
fn data_directory(args: &[String]) -> (PathBuf, bool) {
    match single_instance::parse_data_directory(args) {
        Some(given) => (given.into(), true),
        None => (single_instance::default_data_directory(AppIdentity::FOLDER, !AppIdentity::IS_LAB), false),
    }
}

fn couldnt_start(reason: &str, data: &std::path::Path) {
    let text = format!("Open Note couldn't start:\n{reason}\n\nYour notes are untouched in {}.", data.display());
    dialogs::show_error(None, AppIdentity::NAME, &text);
}
