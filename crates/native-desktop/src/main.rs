#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod analysis;
mod app;
mod arrangement;
mod audio;
mod builtin;
mod device_recovery;
mod devices;
mod diagnostics;
mod document;
mod editor;
mod i18n;
mod live;
mod plugin_instance;
mod plugin_routing;
mod preferences;
mod studio;
mod tasks;
mod updates;
mod wave;
#[cfg(windows)]
mod windows;

fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    {
        // NSH's thread-local Direct2D resources must be released on their
        // owner while Windows can still load graphics drivers. The process
        // entry thread waits for the entire GUI and plug-in owner to finish.
        match std::thread::Builder::new()
            .name("heron-ui".into())
            .spawn(app::run)
        {
            Ok(thread) => thread.join().unwrap_or(std::process::ExitCode::FAILURE),
            Err(error) => {
                eprintln!("Could not start Heron's UI: {error}");
                std::process::ExitCode::FAILURE
            }
        }
    }
    #[cfg(not(windows))]
    app::run()
}
