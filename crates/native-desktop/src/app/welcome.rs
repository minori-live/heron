use super::{Destination, Shell};
use crate::i18n::message;
use heron_native_ui::{
    brand::logo,
    icons::{Icon, glyph},
    palette,
};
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

fn eyebrow(name: &'static str) -> impl IntoElement {
    text(move || message(name).to_uppercase())
        .text_size(px(12.))
        .font_weight(FontWeight::BOLD)
        .text_color(|| rgb(palette().accent))
}
fn launch(
    label: &'static str,
    icon: Icon,
    primary: bool,
    pressed: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .w_full()
        .h(px(56.))
        .justify_center()
        .px(px(18.))
        .rounded(px(27.))
        .border_1()
        .border_color(move || {
            rgb(if primary {
                palette().text
            } else {
                palette().border
            })
        })
        .bg(move || {
            rgb(if primary {
                palette().text
            } else {
                palette().sunken
            })
        })
        .on_press(pressed)
        .child(
            view()
                .w_full()
                .flex_row()
                .items_center()
                .gap(px(10.))
                .child(
                    text(move || message(label))
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || {
                            rgb(if primary {
                                palette().canvas
                            } else {
                                palette().text
                            })
                        }),
                )
                .child(dynamic(move || {
                    glyph(
                        icon,
                        16.,
                        if primary {
                            palette().canvas
                        } else {
                            palette().text
                        },
                    )
                })),
        )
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
                .border_b_1()
                .border_color(|| rgb(palette().border))
                .child(
                    view()
                        .flex_row()
                        .gap(px(5.))
                        .items_center()
                        .child(logo(18.))
                        .child(
                            text("Heron")
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(13.)),
                        ),
                )
                .child(
                    view()
                        .gap(px(9.))
                        .child(
                            text(|| message("Welcome to Heron"))
                                .text_size(px(22.))
                                .font_weight(FontWeight::BOLD),
                        )
                        .child(copy(
                            "Make yourself at home before starting your first session.",
                            9.,
                        )),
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
                .items_center()
                .justify_between()
                .pt(px(20.))
                .gap(px(12.))
                .child(
                    copy(
                        "You can change these choices anytime in System settings.",
                        9.,
                    )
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
                        .h(px(26.))
                        .px(px(20.))
                        .rounded(px(16.))
                        .bg(|| rgb(palette().text))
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
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(|| rgb(palette().canvas)),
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

pub(super) fn rule() -> impl IntoElement {
    view()
        .h(px(1.))
        .w_full()
        .bg(|| rgb(palette().border))
        .flex_shrink_0()
}

fn atmosphere(illustrated: bool) -> impl IntoElement {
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
                    h * 0.69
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
            format!(
                r##"<g fill="none" stroke="#{edge:06x}" opacity=".14" transform="translate({cx},{cy})"><circle r="55"/><circle r="147"/><circle r="230"/></g>{wave}"##,
                edge = p.strong,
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

pub(super) fn projects(shell: Rc<Shell>) -> impl IntoElement {
    let recent = shell.recent;
    let studio = shell.clone();
    let live = shell.clone();
    let browse = shell.clone();
    let panel = view()
        .style_with(|s| {
            if window().width.0 <= 900. {
                s.w_full()
            } else {
                s.w(px(((window().width.0
                    - 2. * (window().width.0 * 0.055).clamp(34., 76.)
                    - (window().width.0 * 0.06).clamp(32., 96.))
                    * 0.4)
                    .max(330.)))
            }
        })
        .p(move || px((window().width.0 * 0.03).clamp(22., 38.)))
        .gap(px(0.))
        .rounded(px(18.))
        .shadow_lg()
        .border_1()
        .border_color(|| rgb(palette().border))
        .bg(|| rgb(palette().surface))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(10.))
                .child(
                    view()
                        .w(px(24.))
                        .h(px(24.))
                        .items_center()
                        .justify_center()
                        .rounded(px(12.))
                        .border_1()
                        .border_color(|| rgb(palette().accent))
                        .child(dynamic(|| glyph(Icon::Plus, 13., palette().accent))),
                )
                .child(eyebrow("Start here")),
        )
        .child(
            text(|| message("New project"))
                .mt(px(26.))
                .mb(px(9.))
                .text_size(px(38.))
                .font_weight(FontWeight::BOLD),
        )
        .child(copy(
            "Open an empty timeline and make the first sound.",
            13.,
        ))
        .child(
            view()
                .mt(px(28.))
                .child(launch("New Studio", Icon::ArrowRight, true, move || {
                    studio.pick_kind(true, false)
                })),
        )
        .child(view().mt(px(10.)).mb(px(30.)).child(launch(
            "New Live",
            Icon::ArrowRight,
            false,
            move || live.pick_kind(true, true),
        )))
        .child(rule())
        .child(
            view()
                .mt(px(28.))
                .mb(px(16.))
                .h(px(32.))
                .flex_row()
                .items_center()
                .justify_between()
                .child(eyebrow("Continue creating"))
                .child(
                    button().on_press(move || browse.pick(false)).child(
                        text(|| message("Open a project"))
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(|| rgb(palette().accent)),
                    ),
                ),
        )
        .child(dynamic(move || {
            let paths = recent.get();
            let shell = shell.clone();
            if paths.is_empty() {
                return view()
                    .w_full()
                    .rounded(px(12.))
                    .bg(|| rgb(palette().sunken))
                    .p(px(18.))
                    .child(copy(
                        "Your recent projects will appear here when you start creating.",
                        14.,
                    ))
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
        }));
    let hero=view().flex_1().min_w(px(0.)).gap(px(16.))
        .child(view().flex_row().items_center().gap(px(8.)).child(logo(24.)).child(text("Heron").text_size(px(16.)).font_weight(FontWeight::BOLD).text_color(||rgb(palette().muted))))
        .child(view().h(move||px((window().height.0*0.10).min(110.))))
        .child(text(||message("From sketch to stage.").to_uppercase()).text_size(px(12.)).font_weight(FontWeight::BOLD).text_color(||rgb(palette().midi)))
        .child(view().child(text(||message("Make sound")).text_size(move ||px((window().width.0*0.076).clamp(42.,98.))).line_height(move||px((window().width.0*0.076).clamp(42.,98.))).font_weight(FontWeight::BOLD))
            .child(text(||message("your own.")).italic().text_size(move ||px((window().width.0*0.076).clamp(42.,98.))).line_height(move||px((window().width.0*0.076).clamp(42.,98.))).font_weight(FontWeight::BOLD).text_color(||rgb(palette().action_hover))))
        .child(copy("A free, open-source workspace for recording, arranging, and mixing music on Windows, macOS, and Linux.",17.).line_height(px(27.)).max_w(px(560.)))
        .child(view().h(move||px((window().height.0*0.21).clamp(130.,230.))));

    scroll().flex_1().child(
        view()
            .min_h(move || px(window().height.0 - 36.))
            .style_with(|s| {
                let pad = (window().width.0 * 0.055).clamp(24., 76.);
                let s = s.p(px(pad)).gap(px(pad));
                if window().width.0 <= 900. {
                    s
                } else {
                    s.flex_row().items_center()
                }
            })
            .child(atmosphere(true))
            .child(hero)
            .child(panel),
    )
}
