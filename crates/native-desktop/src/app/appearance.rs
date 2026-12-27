use crate::i18n::message;
use heron_native_ui::{icons::Icon, option_card, palette};
use nsh_core::{
    element::{ImageSrc, svg},
    prelude::*,
    storage::Storage,
};

fn sample(mode: &'static str) -> impl IntoElement {
    let fill = |light: &str, dark: &str, name: &str| match mode {
        "light" => format!("#{light}"),
        "dark" => format!("#{dark}"),
        _ => format!("url(#{name})"),
    };
    let mut defs = String::new();
    let mut colors = Vec::new();
    for (name, light, dark) in [
        ("canvas", "f3f3f4", "1d2029"),
        ("side", "ffffff", "121318"),
        ("line", "d0d2d8", "30333d"),
        ("accent", "17777c", "72c3c7"),
    ] {
        defs.push_str(&format!(r##"<linearGradient id="{name}"><stop offset=".5" stop-color="#{light}"/><stop offset=".5" stop-color="#{dark}"/></linearGradient>"##));
        colors.push(fill(light, dark, name));
    }
    let mark = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="72" viewBox="0 0 200 72" preserveAspectRatio="none"><defs>{defs}</defs><rect width="200" height="72" fill="{}"/><rect width="50" height="72" fill="{}"/><rect x="61" y="22" width="74" height="5" rx="2.5" fill="{}"/><rect x="61" y="33" width="128" height="5" rx="2.5" fill="{}"/><rect x="61" y="44" width="96" height="5" rx="2.5" fill="{}"/></svg>"##,
        colors[0], colors[1], colors[3], colors[2], colors[2]
    );
    view()
        .w_full()
        .h(px(72.))
        .rounded(px(6.))
        .border_1()
        .border_color(|| rgb(palette().border))
        .overflow_hidden()
        .child(svg(ImageSrc::svg_markup(&mark)).w_full().h_full())
}

pub(super) fn themes(mode: Signal<String>, status: Signal<String>) -> impl IntoElement {
    view().flex_row().flex_wrap().w_full().gap(px(9.)).child(
        [
            (
                "light",
                "Light",
                "A soft neutral-gray workspace for bright rooms.",
                Icon::Sun,
            ),
            (
                "dark",
                "Dark",
                "Low-glare graphite surfaces for long sessions.",
                Icon::Moon,
            ),
            (
                "system",
                "Follow system",
                "Switch automatically with your operating system.",
                Icon::Monitor,
            ),
        ]
        .map(|(id, label, desc, icon)| {
            view().flex_1().min_w(px(120.)).child(option_card(
                move || message(label),
                move || message(desc),
                icon,
                move || mode.get() == id,
                Some(sample(id).into_element()),
                move || match Storage::set_item("appearance", id) {
                    Ok(()) => mode.set(id.into()),
                    Err(e) => status.set(e.to_string()),
                },
            ))
        })
        .into_iter()
        .collect::<Vec<_>>(),
    )
}

pub(super) fn section(
    title: &'static str,
    description: &'static str,
    content: impl IntoElement,
) -> impl IntoElement {
    view()
        .py(px(16.))
        .gap(px(12.))
        .border_b_1()
        .border_color(|| rgb(palette().border))
        .child(
            view()
                .gap(px(5.))
                .child(
                    text(move || message(title))
                        .text_size(px(12.))
                        .font_weight(FontWeight::BOLD),
                )
                .child(super::welcome::copy(description, 9.)),
        )
        .child(content)
}
