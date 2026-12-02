#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod analysis;
mod app;
mod arrangement;
mod audio;
mod builtin;
mod devices;
mod document;
mod editor;
mod live;
mod plugin_instance;
mod studio;
mod wave;
#[cfg(windows)]
mod windows;

fn main() -> std::process::ExitCode {
    app::run()
}
