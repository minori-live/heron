use base64::{Engine, engine::general_purpose::STANDARD};
use nsh_core::{
    element::{ImageSrc, image},
    prelude::*,
};
use std::sync::LazyLock;

/// The same OFL faces and versions used by the desktop renderer.
pub fn register_fonts() {
    spawn(async {
        for data in [
            include_bytes!("../fonts/inter-latin-wght-normal.woff2").as_slice(),
            include_bytes!("../fonts/inter-latin-wght-italic.woff2").as_slice(),
            include_bytes!("../fonts/cascadia-mono-latin-wght-normal.woff2").as_slice(),
        ] {
            if let Err(error) = nsh_core::element::register_font(data.to_vec()).await {
                eprintln!("Could not load Heron interface font: {error}");
            }
        }
    });
}

pub fn logo(pixels: f32) -> impl IntoElement {
    static LOGO: LazyLock<String> = LazyLock::new(|| {
        format!(
            "data:image/png;base64,{}",
            STANDARD.encode(include_bytes!(
                "../../../packages/ui/src/assets/heron-logo.png"
            ))
        )
    });
    image(ImageSrc::from(LOGO.as_str()))
        .w(px(pixels))
        .h(px(pixels))
        .flex_shrink_0()
}
