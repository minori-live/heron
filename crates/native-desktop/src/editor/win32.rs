use super::Editor;
use heron_audio_host::runtime::embedded::{EmbeddedAudioHost, EmbeddedEditorHostRegistration};
use nsh_core::prelude::{run_on_main_thread, timer};
use nsh_platform_windows::windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};
use std::{rc::Rc, sync::Arc, time::Duration};

const CLASS: PCWSTR = w!("HeronPluginEditorWindow");

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_CLOSE {
        // SAFETY: this is our owned window's user-data slot. NSH reads the flag
        // on the same thread and detaches the plug-in before destroying the HWND.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 1);
        }
        return LRESULT(0);
    }
    // SAFETY: forward the parameters received from Windows without modification.
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

fn window(handle: usize) -> HWND {
    HWND(handle as *mut _)
}

fn create(name: &str, key: String, audio: &EmbeddedAudioHost) -> Result<usize, String> {
    let parent = nsh_platform_windows::element_bounds(nsh_core::ROOT_ID)
        .ok_or("Studio window is unavailable")?
        .window;
    let title: Vec<_> = name.encode_utf16().chain([0]).collect();
    // SAFETY: class and title pointers are valid during registration/creation.
    // The owner and all calls touching this HWND stay on the main thread.
    unsafe {
        let instance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let class = WNDCLASSW {
            hInstance: instance.into(),
            lpszClassName: CLASS,
            lpfnWndProc: Some(window_proc),
            hCursor: LoadCursorW(None, IDC_ARROW).map_err(|e| e.to_string())?,
            ..Default::default()
        };
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            CLASS,
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            720,
            520,
            Some(parent),
            None,
            Some(instance.into()),
            None,
        )
        .map_err(|e| e.to_string())?;
        let handle = hwnd.0 as usize;
        let (width, height, scale) = match client(hwnd) {
            Ok(size) => size,
            Err(error) => {
                let _ = DestroyWindow(hwnd);
                return Err(error);
            }
        };
        let registration = EmbeddedEditorHostRegistration {
            instance_id: key,
            parent_window: handle,
            width,
            height,
            display_scale: scale,
            top_inset: 0,
        };
        if let Err(error) = audio.register_editor_host(registration) {
            let _ = DestroyWindow(hwnd);
            return Err(error.to_string());
        }
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        Ok(handle)
    }
}

fn client(hwnd: HWND) -> Result<(u32, u32, f64), String> {
    let mut rect = RECT::default();
    // SAFETY: hwnd belongs to this thread, rect is writable.
    let scale = unsafe {
        GetClientRect(hwnd, &mut rect).map_err(|e| e.to_string())?;
        f64::from(GetDpiForWindow(hwnd).max(96)) / 96.0
    };
    Ok((
        (f64::from(rect.right - rect.left) / scale).round() as u32,
        (f64::from(rect.bottom - rect.top) / scale).round() as u32,
        scale,
    ))
}

fn update(
    handle: usize,
    key: &str,
    audio: &EmbeddedAudioHost,
    last: Option<(u32, u32, f64)>,
) -> Result<Option<(u32, u32, f64)>, String> {
    let hwnd = window(handle);
    // SAFETY: this task stops before destroying the registered parent.
    if unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } != 0 {
        return Ok(None);
    }
    let dims = client(hwnd)?;
    let requested = audio
        .drain_editor_host_events()
        .into_iter()
        .rev()
        .find(|event| event.instance_id == key);
    if let Some(event) = requested {
        let mut frame = RECT::default();
        let mut content = RECT::default();
        // SAFETY: this UI task owns hwnd. Both output rectangles remain live
        // until SetWindowPos has applied the requested client size.
        unsafe {
            GetWindowRect(hwnd, &mut frame).map_err(|e| e.to_string())?;
            GetClientRect(hwnd, &mut content).map_err(|e| e.to_string())?;
            let width = (f64::from(event.width) * dims.2).round() as i32 + frame.right
                - frame.left
                - content.right;
            let height = (f64::from(event.height) * dims.2).round() as i32 + frame.bottom
                - frame.top
                - content.bottom;
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                width,
                height,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .map_err(|e| e.to_string())?;
        }
    } else if last != Some(dims) && dims.0 > 0 && dims.1 > 0 {
        audio
            .resize_editor_host(key, dims.0, dims.1, 0, dims.2)
            .map_err(|e| e.to_string())?;
    }
    Ok(Some(dims))
}

pub(super) fn destroy(handle: usize) {
    // SAFETY: the plug-in has detached, the owner calls this on the UI thread.
    let _ = unsafe { DestroyWindow(window(handle)) };
}

pub(super) async fn present(editor: Rc<Editor>, id: String) {
    editor.busy.set(true);
    let result = async {
        let audio = Arc::clone(&editor.audio);
        let key = id.clone();
        let name = editor.name.get_untracked();
        let handle = run_on_main_thread(move || create(&name, key, &audio.host))
            .await
            .map_err(|e| e.to_string())??;
        editor.parent.set(Some(handle));
        editor.open_native(&id).await?;
        editor
            .status
            .set(format!("{} editor attached", editor.name.get_untracked()));
        editor.busy.set(false);
        let mut last = None;
        while editor.active.get_untracked().as_deref() == Some(&id) {
            timer(Duration::from_millis(33)).await;
            if editor.busy.get_untracked() || editor.parent.get() != Some(handle) {
                continue;
            }
            let audio = Arc::clone(&editor.audio);
            let key = id.clone();
            last = run_on_main_thread(move || update(handle, &key, &audio.host, last))
                .await
                .map_err(|e| e.to_string())??;
            if last.is_none() {
                editor.close();
                break;
            }
        }
        Ok::<_, String>(())
    }
    .await;
    if let Err(error) = result {
        editor.status.set(error);
        if let Err(error) = editor.detach(id).await {
            editor.status.set(error);
        }
        editor.busy.set(false);
    }
}
