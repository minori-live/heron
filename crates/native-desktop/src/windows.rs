use nsh_platform_windows::{
    AppOptions, AppView, Bundle,
    windows::Win32::UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        WindowsAndMessaging::{DispatchMessageW, GetMessageW, MSG, TranslateMessage},
    },
};
use std::process::ExitCode;

pub fn run(bundle: Bundle, options: AppOptions) -> ExitCode {
    // NSH's standalone Windows runner creates a second UI thread and exits the
    // process directly. An embedded AppView shares Heron's plugin/COM owner.
    // SAFETY: configure the calling process before creating the first HWND.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let view = match AppView::new(None, options) {
        Ok(view) => view,
        Err(error) => {
            eprintln!("Could not open the Heron window: {error}");
            return ExitCode::FAILURE;
        }
    };
    view.load(bundle.into());
    // The TSX <Window> is the user-facing window. Keep the embedded host hidden.
    let mut msg = MSG::default();
    loop {
        // SAFETY: MSG is writable; retrieving every message for this UI thread
        // also dispatches CLAP timer callbacks and VST3-owned child windows.
        let result = unsafe { GetMessageW(&mut msg, None, 0, 0) }.0;
        if result <= 0 {
            view.stop();
            return if result == 0 && msg.wParam.0 == 0 {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
        // SAFETY: this MSG was populated by GetMessageW on the owning thread.
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
