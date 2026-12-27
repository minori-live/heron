use heron_audio_host::runtime::embedded::EmbeddedEditorHostRegistration;
use nsh_core::desktop::WindowState;

/// NSH reports points. The embedded host accepts Cocoa points or device
/// pixels on Win32 and X11. The editor's requested extent excludes our bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Frame {
    pub width: u32,
    pub height: u32,
    pub inset: u32,
    pub scale: f64,
}

impl Frame {
    pub fn from_window(window: &WindowState) -> Self {
        let size = window.content_bounds.size;
        let scale = window.scale_factor;
        let mut frame = Self::from_points(
            size.width.0,
            size.height.0,
            scale,
            if cfg!(target_os = "macos") { 1. } else { scale },
        );
        // GTK reports the content rectangle inside the top-level XID.
        // Its client-side decorations occupy additional space above it.
        if cfg!(target_os = "linux") {
            frame.inset += (window.content_bounds.origin.y.0 * scale).round() as u32;
        }
        frame
    }

    fn from_points(w: f32, h: f32, display: f32, units: f32) -> Self {
        let inset = (super::toolbar::height(w) * units).round() as u32;
        Self {
            width: (w * units).round().max(1.) as u32,
            height: ((h * units).round() as u32).saturating_sub(inset).max(1),
            inset,
            scale: f64::from(display),
        }
    }
}

pub(super) fn registration(
    node: nsh_core::NodeId,
    id: String,
    frame: Frame,
) -> Result<EmbeddedEditorHostRegistration, String> {
    Ok(EmbeddedEditorHostRegistration {
        instance_id: id,
        parent_window: handle(node)?,
        width: frame.width,
        height: frame.height,
        top_inset: frame.inset,
        display_scale: frame.scale,
    })
}

#[cfg(windows)]
fn handle(node: nsh_core::NodeId) -> Result<usize, String> {
    // The embedded ROOT_ID is hidden. Anchor the audio host's separate
    // owned popup to the visible NSH window containing this exact view.
    let info = nsh_platform_windows::element_bounds(node).ok_or("Editor window is not mounted")?;
    Ok(info.window.0 as usize)
}

#[cfg(target_os = "macos")]
fn handle(node: nsh_core::NodeId) -> Result<usize, String> {
    use nsh_platform_macos::objc2::{MainThreadMarker, rc::Retained};
    let mtm = MainThreadMarker::new().ok_or("Editor must run on the AppKit main thread")?;
    let view = nsh_platform_macos::native_view(mtm, node).ok_or("Editor view is not mounted")?;
    view.window().ok_or("Editor has no window")?;
    Ok(Retained::as_ptr(&view) as usize)
}

#[cfg(target_os = "linux")]
fn handle(node: nsh_core::NodeId) -> Result<usize, String> {
    use nsh_platform_linux::gtk4::prelude::*;
    let widget = nsh_platform_linux::native_view(node).ok_or("Editor widget is not mounted")?;
    let surface = widget
        .native()
        .and_then(|n| n.surface())
        .ok_or("Editor has no surface")?;
    let x11 = surface
        .downcast::<gdk4_x11::X11Surface>()
        .map_err(|_| "The native plug-in editor requires an X11 or XWayland window")?;
    Ok(x11.xid() as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_extent_excludes_chrome_and_keeps_native_units() {
        // Heron Gain at 250% and a wide EQ at 125%. Request and resize
        // must agree on units or the child is cropped after the first frame.
        let gain = Frame::from_points(380., 356., 2.5, 2.5);
        assert_eq!((gain.width, gain.height, gain.inset), (950, 650, 240));
        let eq = Frame::from_points(1120., 820., 1.25, 1.25);
        assert_eq!((eq.width, eq.height, eq.inset), (1400, 950, 75));
        let retina = Frame::from_points(1120., 820., 2., 1.);
        assert_eq!((retina.width, retina.height, retina.inset), (1120, 760, 60));
    }
}
