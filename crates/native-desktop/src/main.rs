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
mod midi_preferences;
mod plugin_instance;
mod plugin_picker;
mod plugin_routing;
mod preferences;
mod studio;
mod tasks;
mod updates;
mod wave;
#[cfg(windows)]
mod windows;

static RESTART: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn main() -> std::process::ExitCode {
    let exit = run();
    if exit == std::process::ExitCode::SUCCESS && RESTART.load(std::sync::atomic::Ordering::Acquire)
    {
        let result =
            std::env::current_exe().and_then(|path| std::process::Command::new(path).spawn());
        if let Err(error) = result {
            eprintln!("Could not restart Heron: {error}");
            return std::process::ExitCode::FAILURE;
        }
    }
    exit
}

fn run() -> std::process::ExitCode {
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
