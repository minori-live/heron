use heron_audio_host::runtime::embedded::EmbeddedEditorHostRegistration;

/// Resolve only the auxiliary window that contains the mounted editor node.
pub(super) fn registration(
    node: nsh_core::NodeId,
    id: String,
) -> Result<EmbeddedEditorHostRegistration, String> {
    let (parent_window, width, height, display_scale) = native_frame(node)?;
    Ok(EmbeddedEditorHostRegistration {
        instance_id: id,
        parent_window,
        width,
        height,
        top_inset: 0,
        display_scale,
    })
}

#[cfg(windows)]
fn native_frame(node: nsh_core::NodeId) -> Result<(usize, u32, u32, f64), String> {
    let info = nsh_platform_windows::element_bounds(node).ok_or("Editor window is not mounted")?;
    Ok((
        info.window.0 as usize,
        info.bounds.size.width.0.round() as u32,
        info.bounds.size.height.0.round() as u32,
        f64::from(info.scale_factor),
    ))
}

#[cfg(target_os = "macos")]
fn native_frame(node: nsh_core::NodeId) -> Result<(usize, u32, u32, f64), String> {
    use nsh_platform_macos::objc2::{MainThreadMarker, rc::Retained};
    let mtm = MainThreadMarker::new().ok_or("Editor must run on the AppKit main thread")?;
    let view = nsh_platform_macos::native_view(mtm, node).ok_or("Editor view is not mounted")?;
    let window = view.window().ok_or("Editor has no window")?;
    let bounds = view.bounds();
    Ok((
        Retained::as_ptr(&view) as usize,
        bounds.size.width.round() as u32,
        bounds.size.height.round() as u32,
        window.backingScaleFactor(),
    ))
}

#[cfg(target_os = "linux")]
fn native_frame(node: nsh_core::NodeId) -> Result<(usize, u32, u32, f64), String> {
    use nsh_platform_linux::gtk4::prelude::*;
    let widget = nsh_platform_linux::native_view(node).ok_or("Editor widget is not mounted")?;
    let surface = widget
        .native()
        .and_then(|n| n.surface())
        .ok_or("Editor has no surface")?;
    let x11 = surface
        .downcast::<gdk4_x11::X11Surface>()
        .map_err(|_| "The native plug-in editor requires an X11 or XWayland window")?;
    Ok((
        x11.xid() as usize,
        widget.width() as u32,
        widget.height() as u32,
        f64::from(widget.scale_factor()),
    ))
}
