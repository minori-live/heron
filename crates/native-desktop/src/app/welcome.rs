use super::{Destination, Shell};
use crate::i18n::message;
use heron_native_ui::{brand::logo, palette};
use nsh_base::button;
use nsh_core::{
    element::{ImageSrc, set_color_scheme, svg},
    platform::Appearance,
    prelude::*,
    storage::Storage,
};
use std::{rc::Rc, sync::Arc};

pub(super) fn restore_appearance() -> Signal<String> {
    let mode = signal(Storage::get_item("appearance").unwrap_or_else(|| "system".into()));
    effect(move || {
        set_color_scheme(match mode.get().as_str() {
            "light" => Appearance::Light,
            "dark" => Appearance::Dark,
            _ => Appearance::System,
        })
    });
    mode
}

pub(super) fn copy(label: &'static str, size: f32) -> nsh_core::element::Text {
    text(move || message(label))
        .text_size(px(size))
        .text_color(|| rgb(palette().muted))
}

pub(super) fn setup(
    mode: Signal<String>,
    done: Signal<bool>,
    diagnostics: Arc<crate::diagnostics::Diagnostics>,
    status: Signal<String>,
    shell: Rc<Shell>,
) -> impl IntoElement {
    let consent = signal(diagnostics.consent_state());
    let busy = signal(false);
    let content = view()
        .w(move || {
            px((window().width.0 - 2. * (window().width.0 * 0.05).clamp(20., 64.)).clamp(1., 680.))
        })
        .child(
            view()
                .flex_row()
                .gap(px(16.))
                .items_center()
                .pb(px(20.))
                .border_b(px(2.))
                .border_color(|| rgb(palette().border))
                .child(
                    view()
                        .flex_row()
                        .gap(px(7.))
                        .items_center()
                        .child(logo(16.))
                        .child(
                            text("Heron")
                                .font_weight(FontWeight(750))
                                .text_size(px(11.)),
                        ),
                )
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(8.))
                        .child(
                            text(|| message("Welcome to Heron"))
                                .text_size(px(22.))
                                .line_height(px(33.))
                                .letter_spacing(px(-0.66))
                                .font_weight(FontWeight(750)),
                        )
                        .child(
                            copy(
                                "Make yourself at home before starting your first session.",
                                9.,
                            )
                            .line_height(px(13.5)),
                        ),
                ),
        )
        .child(super::appearance::section(
            "Color theme",
            "Changes apply immediately across every project and are remembered on this device.",
            super::appearance::themes(mode, status),
        ))
        .child(super::appearance::section(
            "Language",
            "Menus, dialogs, mixer, studio, and settings copy update immediately across the app.",
            crate::i18n::preferences(status),
        ))
        .child(super::appearance::section(
            "Crash reports",
            "Choose whether to help improve Heron by sharing diagnostics.",
            diagnostics.consent_control(consent, busy, status),
        ))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_between()
                .pt(px(20.))
                .gap(px(16.))
                .child(
                    copy(
                        "You can change these choices anytime in System settings.",
                        9.,
                    )
                    .mt(px(8.))
                    .line_height(px(13.5))
                    .min_w(px(200.))
                    .flex_1(),
                )
                .child(dynamic(move || {
                    let shell = shell.clone();
                    let caption = message(if consent.get().unwrap_or(false) {
                        "Save and restart"
                    } else {
                        "Continue"
                    });
                    button()
                        .h(px(24.))
                        .px(px(20.))
                        .rounded(px(16.))
                        .bg(|| rgb(palette().emphasis))
                        .hover(|s| s.bg(rgb(palette().emphasis_hover)))
                        .app_class("active:opacity-75 disabled:opacity-45 focus-visible:outline-2")
                        .items_center()
                        .justify_center()
                        .disabled(move || busy.get() || consent.get().is_err())
                        .accessibility_label(caption.clone())
                        .on_press(
                            move || match Storage::set_item("welcome-complete", "true") {
                                Ok(()) => {
                                    let restart = consent.get_untracked().unwrap_or(false);
                                    done.set(true);
                                    if restart {
                                        shell.request(Destination::Restart);
                                    }
                                }
                                Err(e) => status.set(e.to_string()),
                            },
                        )
                        .child(
                            text(caption)
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(|| rgb(palette().emphasis_text)),
                        )
                })),
        );
    scroll().flex_1().child(
        view()
            .w_full()
            .min_h(move || px(window().height.0 - 36.))
            .items_center()
            .py(move || px((window().width.0 * 0.05).clamp(20., 64.)))
            .child(atmosphere(false))
            .child(content),
    )
}

pub(super) fn atmosphere(illustrated: bool) -> impl IntoElement {
    dynamic(move || {
        let b = window();
        let w = b.width.0.max(1.);
        let h = (b.height.0 - 36.).max(1.);
        let p = palette();
        let wave = include_str!("welcome-wave.svg")
            .replace("SIGNAL", &format!("#{:06x}", p.action))
            .replace(
                "<svg ",
                &format!(
                    r#"<svg x="{}" y="{}" preserveAspectRatio="none" "#,
                    -w * 0.03,
                    if w <= 900. { 335. } else { h * 0.68 }
                ),
            )
            .replace(
                "width=\"760\" height=\"220\"",
                &format!(
                    r#"width="{}" height="{}""#,
                    (w * 0.61).min(840.),
                    (h * 0.29).max(180.)
                ),
            );
        let illustration = if illustrated {
            let playhead = if w <= 900. { 346. } else { h * 0.7 };
            format!(
                r##"<g fill="none" stroke="#{edge:06x}" opacity=".14" transform="translate({cx},{cy})"><circle r="48"/><circle r="128"/><circle r="202"/></g>{wave}<g fill="#{ink:06x}" opacity=".52" transform="translate({x},{playhead})"><circle r="4"/><rect width="1" height="190"/></g>"##,
                edge = p.strong,
                ink = p.action,
                x = w * 0.046,
                cx = w * 0.34,
                cy = h * 0.08
            )
        } else {
            String::new()
        };
        let markup = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><defs><radialGradient id="a" cx=".16" cy=".22" r=".62"><stop stop-color="#{a:06x}" stop-opacity=".13"/><stop offset="1" stop-color="#{a:06x}" stop-opacity="0"/></radialGradient><radialGradient id="b" cx=".6" cy="1" r=".7"><stop stop-color="#{m:06x}" stop-opacity=".11"/><stop offset="1" stop-color="#{m:06x}" stop-opacity="0"/></radialGradient></defs><rect width="100%" height="100%" fill="url(#a)"/><rect width="100%" height="100%" fill="url(#b)"/>{illustration}</svg>"##,
            a = p.action,
            m = p.midi
        );
        svg(ImageSrc::svg_markup(&markup))
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .w(px(w))
            .h(px(h))
    })
}

pub(super) fn recent(shell: Rc<Shell>) -> impl IntoElement {
    let recent = shell.recent;
    dynamic(move || {
        let paths = recent.get();
        let shell = shell.clone();
        if paths.is_empty() {
            return view()
                .w_full()
                .rounded(px(16.))
                .border_1()
                .border_color(|| rgb(palette().border))
                .bg(|| rgb(palette().raised))
                .p(px(18.))
                .child(
                    copy(
                        "Your recent projects will appear here when you start creating.",
                        14.,
                    )
                    .line_height(px(22.))
                    .text_color(|| rgb(palette().subtle)),
                )
                .into_element();
        }
        view()
            .gap_1()
            .child(
                paths
                    .into_iter()
                    .take(5)
                    .map(|path| {
                        let open = shell.clone();
                        let name = path
                            .file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        let location = path.display().to_string();
                        button()
                            .w_full()
                            .p(px(5.))
                            .on_press(move || open.request(Destination::Open(path.clone())))
                            .child(
                                view()
                                    .w_full()
                                    .gap_1()
                                    .child(
                                        text(name)
                                            .text_size(px(14.))
                                            .font_weight(FontWeight::SEMIBOLD),
                                    )
                                    .child(
                                        text(location)
                                            .truncate()
                                            .text_size(px(11.))
                                            .text_color(|| rgb(palette().subtle)),
                                    ),
                            )
                    })
                    .collect::<Vec<_>>(),
            )
            .into_element()
    })
}
