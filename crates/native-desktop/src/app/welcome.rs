use super::{Destination, Shell};
use crate::i18n::message;
use heron_native_ui::{
    brand::logo,
    feedback,
    icons::{Icon, glyph},
    motion, palette,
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
                    feedback::primary(button())
                        .h(px(24.))
                        .px(px(20.))
                        .rounded(px(16.))
                        .bg(|| rgb(palette().emphasis))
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
        let h = (b.height.0 - 38.).max(1.);
        let p = palette();
        let rings = if illustrated {
            let radius = (w * 0.18).min(260.);
            format!(
                r##"<g fill="none" stroke="#{edge:06x}" opacity=".14" transform="translate({cx},{cy})"><circle r="{inner}"/><circle r="{middle}"/><circle r="{radius}"/></g>"##,
                edge = p.strong,
                cx = w * 0.34,
                cy = h * 0.08,
                inner = radius * 0.24,
                middle = radius * 0.64,
            )
        } else {
            String::new()
        };
        let markup = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">
              <defs>
                <radialGradient id="audio" cx="0" cy="0" r=".7" gradientTransform="translate(.16 .22) scale(.48 .7)">
                  <stop stop-color="#{a:06x}" stop-opacity=".13"/><stop offset="1" stop-color="#{a:06x}" stop-opacity="0"/>
                </radialGradient>
                <radialGradient id="record" cx="0" cy="0" r=".7" gradientTransform="translate(.9 .78) scale(.4 .6)">
                  <stop stop-color="#{r:06x}" stop-opacity=".09"/><stop offset="1" stop-color="#{r:06x}" stop-opacity="0"/>
                </radialGradient>
                <radialGradient id="midi" cx="0" cy="0" r=".7" gradientTransform="translate(.46 1) scale(.56 .7)">
                  <stop stop-color="#{m:06x}" stop-opacity=".12"/><stop offset="1" stop-color="#{m:06x}" stop-opacity="0"/>
                </radialGradient>
              </defs>
              <rect width="100%" height="100%" fill="url(#midi)"/>
              <rect width="100%" height="100%" fill="url(#record)"/>
              <rect width="100%" height="100%" fill="url(#audio)"/>
              {rings}
            </svg>"##,
            a = p.action,
            r = p.record,
            m = p.midi
        );
        view()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .pointer_events(PointerEvents::None)
            .child(
                svg(ImageSrc::svg_markup(&markup))
                    .absolute()
                    .w(px(w))
                    .h(px(h)),
            )
            .child(illustrated.then(|| wave(w, h)))
    })
}

// Keep both SVG layers cached. NSH's animator moves the playhead and pulses
// the soft trace independently, without a per-frame callback or SVG parse.
fn wave(w: f32, h: f32) -> impl IntoElement {
    let (left, top, width, height) = if w <= 900. {
        (-w * 0.03, 300., w, 220.)
    } else {
        let height = (h * 0.29).max(180.);
        (-w * 0.03, h * 0.98 - height, (w * 0.61).min(840.), height)
    };
    let p = palette();
    let markup = include_str!("welcome-wave.svg")
        .replace("WIDTH", &width.to_string())
        .replace("HEIGHT", &height.to_string())
        .replace("SIGNAL", &format!("#{:06x}", p.action))
        .replace("EDGE", &format!("#{:06x}", p.strong));
    let layer = |front, back| {
        svg(ImageSrc::svg_markup(
            &markup.replace("FRONT", front).replace("BACK", back),
        ))
        .absolute()
        .w(px(width))
        .h(px(height))
    };
    let running = computed(|| {
        !reduce_motion()
            && nsh_core::element::desktop::window_state()
                .is_none_or(|state| state.visible && !state.minimized)
    });
    let position = animated_value(380.);
    let beat = animated_value(0.);
    let sweep = Animation::timing(
        &position,
        720.,
        Timing::new(8000., Easing::Linear).frame_rate(60.),
    )
    .looped(None);
    let pulse = Animation::timing(
        &beat,
        1.,
        Timing::new(2000., Easing::Linear).frame_rate(30.),
    )
    .looped(None);
    let x = position.interpolate(&[0., 760.], &[0., width]);
    let beats = [
        0., 0.04, 0.16, 0.25, 0.29, 0.41, 0.5, 0.54, 0.66, 0.75, 0.79, 0.91, 1.,
    ];
    let lift = beat.interpolate(
        &beats,
        &[0., -5., 1., 0., 3.5, -1., 0., -4., 1., 0., 3., -1., 0.],
    );
    let glow = beat.interpolate(
        &beats,
        &[
            0.36, 0.56, 0.38, 0.36, 0.49, 0.38, 0.36, 0.51, 0.38, 0.36, 0.48, 0.38, 0.36,
        ],
    );
    effect(move || {
        if running.get() {
            position.set(20.);
            sweep.start();
            pulse.start();
        } else {
            position.set(380.);
            beat.set(0.);
        }
        let sweep = sweep.clone();
        let pulse = pulse.clone();
        cleanup(move || {
            sweep.stop();
            pulse.stop()
        });
    });
    view()
        .absolute()
        .left(px(left))
        .top(px(top))
        .w(px(width))
        .h(px(height))
        .opacity(0.42)
        .child(layer("0", "1").bind_translate_y(&lift).bind_opacity(&glow))
        .child(layer("1", "0"))
        .child(
            view()
                .absolute()
                .top(px(height * 0.05))
                .bind_translate_x(&x)
                .w(px(1.))
                .h(px(height * 0.9))
                .bg(rgb(p.action_hover))
                .child(
                    view()
                        .absolute()
                        .top(px(-5.))
                        .left(px(-4.5))
                        .size(px(10.))
                        .rounded(px(5.))
                        .bg(rgb(p.action_hover)),
                ),
        )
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
                .border_dashed()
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
        scroll()
            .w_full()
            .max_h(|| px((window().height.0 * 0.31).min(260.)))
            .child(
                view().gap(px(6.)).p(px(2.)).child(
                    paths
                        .into_iter()
                        .map(|path| {
                            let open = shell.clone();
                            let name = path
                                .file_stem()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned();
                            let location = path.display().to_string();
                            let p = palette();
                            let mut arrow = view().style_with(motion::fast).child(glyph(
                                Icon::ArrowRight,
                                17.,
                                p.faint,
                            ));
                            if !reduce_motion() {
                                arrow = arrow
                                    .group_hover(|s| s.translate_x(px(3.)))
                                    .group_focus_visible(|s| s.translate_x(px(3.)));
                            }
                            button()
                                .group()
                                .cursor_pointer()
                                .flex_row()
                                .items_center()
                                .gap(px(12.))
                                .w_full()
                                .px(px(10.))
                                .py(px(11.))
                                .rounded(px(10.))
                                .border_1()
                                .border_color(rgba(0))
                                .style_with(motion::fast)
                                .hover(move |s| s.bg(rgb(p.raised)).border_color(rgb(p.border)))
                                .active(move |s| s.bg(rgb(p.hover)))
                                .focus_visible(feedback::focus_ring)
                                .accessibility_label(name.clone())
                                .tooltip(feedback::tip(text(location.clone())))
                                .on_press(move || open.request(Destination::Open(path.clone())))
                                .child(
                                    view()
                                        .size(px(34.))
                                        .flex_shrink_0()
                                        .items_center()
                                        .justify_center()
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .rounded(px(10.))
                                        .bg(rgb(p.raised))
                                        .child(glyph(Icon::Folder, 17., p.subtle)),
                                )
                                .child(
                                    view()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .gap(px(3.))
                                        .child(
                                            text(name)
                                                .truncate()
                                                .text_size(px(14.))
                                                .font_weight(FontWeight::SEMIBOLD),
                                        )
                                        .child(
                                            text(location)
                                                .truncate()
                                                .text_size(px(12.))
                                                .text_color(rgb(p.faint)),
                                        ),
                                )
                                .child(arrow)
                        })
                        .collect::<Vec<_>>(),
                ),
            )
            .into_element()
    })
}
