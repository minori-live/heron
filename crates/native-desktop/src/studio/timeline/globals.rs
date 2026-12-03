use super::{Beat, Grid, Session, Snapshot, TempoMap, cursor, lines, rail};
use crate::i18n::{caption, message};
use crate::studio::musical::markers::{self, Lane, Marker};
use heron_native_ui::palette;
use nsh_core::{element::input, prelude::*};
use std::rc::Rc;

pub(super) fn lanes(
    s: Rc<Session>,
    state: &Snapshot,
    g: Grid,
    marks: &[Beat],
    tempo: Rc<TempoMap>,
) -> impl IntoElement + use<> {
    let p = palette();
    let mut stack = view().flex_shrink_0();
    for (index, (lane, title, color, h)) in [
        (Lane::Tempo, "Tempo", p.tempo_lane, 112.),
        (Lane::Meter, "Meter", p.meter_lane, 64.),
        (Lane::Key, "Key", p.key_lane, 64.),
    ]
    .into_iter()
    .enumerate()
    {
        let events = markers::markers(lane, &state.musical);
        let Some(first) = events.first().copied() else {
            continue;
        };
        let signal = s.viewport.markers[index];
        let sel = signal.get();
        let current = events
            .iter()
            .copied()
            .find(|e| e.tick() == sel)
            .unwrap_or(first);
        let header = header(s.clone(), lane, title, color, h, current);
        let mut art = Painter::new();
        let min = events
            .iter()
            .filter_map(|e| {
                if let Marker::Tempo(t) = e {
                    Some(t.beats_per_minute)
                } else {
                    None
                }
            })
            .fold(80., f64::min);
        let max = events
            .iter()
            .filter_map(|e| {
                if let Marker::Tempo(t) = e {
                    Some(t.beats_per_minute)
                } else {
                    None
                }
            })
            .fold(160., f64::max);
        let create = s.clone();
        let mut field = view()
            .relative()
            .flex_1()
            .overflow_hidden()
            .bg(rgb(p.sunken))
            .on_press(move |e: &PressEvent| {
                let tick = g.tick(e.position.x.0);
                if e.clicks >= 2 {
                    let y = (1. - e.position.y.0 / h).clamp(0., 1.);
                    let marker = position(current, tick, Some(min + f64::from(y) * (max - min)));
                    update(&create, lane, None, Some(marker));
                    signal.set(tick);
                } else if let Some(point) = create.state.with_untracked(|st| {
                    markers::markers(lane, &st.as_ref()?.musical)
                        .into_iter()
                        .rev()
                        .find(|e| e.tick() <= tick)
                }) {
                    signal.set(point.tick());
                }
            })
            .child(lines(g, marks, h));
        let mut points = Vec::new();
        for (i, event) in events.iter().copied().enumerate() {
            let tick = event.tick();
            let x = g.x(tick).max(0.);
            let end = events
                .get(i + 1)
                .map_or(g.width, |v| g.x(v.tick()).min(g.width));
            if end <= x {
                continue;
            }
            let top = match event {
                Marker::Tempo(t) => {
                    (1. - ((t.beats_per_minute - min) / (max - min)).clamp(0., 1.) as f32) * h
                }
                _ => 11.,
            };
            let bottom = if lane == Lane::Tempo { h } else { h - 11. };
            art = art
                .fill_color(rgba(
                    color << 8
                        | if lane == Lane::Tempo {
                            38
                        } else if sel == tick {
                            51
                        } else {
                            26
                        },
                ))
                .fill_rect(x, top, end - x, (bottom - top).max(1.))
                .stroke_color(rgba(
                    color << 8
                        | if lane == Lane::Tempo {
                            255
                        } else if sel == tick {
                            153
                        } else {
                            82
                        },
                ))
                .line_width(1.)
                .begin_path()
                .move_to(x, top)
                .line_to(end, top)
                .stroke();
            if lane != Lane::Tempo {
                art = art
                    .begin_path()
                    .move_to(x, bottom)
                    .line_to(end, bottom)
                    .stroke();
            }
            let sy = if lane == Lane::Tempo {
                top.clamp(3., h - 13.) - 5.
            } else {
                top
            };
            let label = match event {
                Marker::Tempo(t) => format!("{:.0}", t.beats_per_minute),
                _ => event.label(),
            };
            let drag = s.clone();
            let remove = s.clone();
            points.push(
                view()
                    .absolute()
                    .left(px(x))
                    .top(px(if lane == Lane::Tempo { sy.max(0.) } else { 6. }))
                    .w(px((end - x).min(76.)))
                    .h(px(if lane == Lane::Tempo { 16. } else { h - 22. }))
                    .flex_row()
                    .items_start()
                    .gap(px(3.))
                    .focusable(true)
                    .label(label.clone())
                    .on_key_down(move |e: &KeyEvent| {
                        if matches!(e.key.as_ref(), "Delete" | "Backspace") && tick != 0 {
                            update(&remove, lane, Some(tick), None);
                            signal.set(0);
                        }
                    })
                    .on_press(move || signal.set(tick))
                    .on_pan_end(move |e: &PanEvent| {
                        if e.cancelled {
                            return;
                        }
                        let t = if tick == 0 {
                            0
                        } else {
                            tick.saturating_add_signed(g.delta(e.translation.x.0))
                                .max(1)
                        };
                        let value = if let Marker::Tempo(point) = event {
                            Some(
                                (point.beats_per_minute
                                    - f64::from(e.translation.y.0 / h) * (max - min))
                                    .clamp(1., 999.),
                            )
                        } else {
                            None
                        };
                        update(&drag, lane, Some(tick), Some(position(event, t, value)));
                        signal.set(t);
                    })
                    .child(
                        view()
                            .w(px(if sel == tick { 8. } else { 6. }))
                            .ml(px(-3.))
                            .h(px(if lane == Lane::Tempo { 9. } else { h - 12. }))
                            .border_1()
                            .border_color(rgb(if sel == tick { p.text } else { color }))
                            .rounded(px(2.))
                            .bg(rgb(color)),
                    )
                    .child(
                        text(label)
                            .mt(px(if lane == Lane::Tempo { -5. } else { 9. }))
                            .font_family("Cascadia Mono")
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(if lane == Lane::Tempo { 6. } else { 8. }))
                            .text_color(rgb(if lane == Lane::Tempo { p.text } else { color })),
                    ),
            );
        }
        field = field.child(
            canvas(art)
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .w(px(g.width))
                .h(px(h))
                .pointer_events(nsh_core::PointerEvents::None),
        );
        field = field.child(points);
        if lane == Lane::Tempo {
            field = field
                .child(
                    view().absolute().left(px(7.)).top(px(2.)).child(
                        text(format!("{max:.0}"))
                            .font_family("Cascadia Mono")
                            .text_size(px(6.))
                            .text_color(rgb(p.muted)),
                    ),
                )
                .child(
                    view().absolute().bottom(px(2.)).left(px(7.)).child(
                        text(format!("{min:.0}"))
                            .font_family("Cascadia Mono")
                            .text_size(px(6.))
                            .text_color(rgb(p.muted)),
                    ),
                );
        }
        stack = stack.child(
            view()
                .h(px(h))
                .flex_row()
                .border_b_1()
                .border_color(rgb(p.border))
                .child(header)
                .child(field.child(cursor(&s, tempo.clone(), g, h))),
        );
    }
    stack
}
fn position(mut marker: Marker, tick: u64, value: Option<f64>) -> Marker {
    match &mut marker {
        Marker::Tempo(t) => {
            t.tick = tick;
            if let Some(bpm) = value {
                t.beats_per_minute = (bpm * 100.).round() / 100.;
            }
        }
        Marker::Meter(m) => m.tick = tick,
        Marker::Key(k) => k.tick = tick,
    };
    marker
}
fn update(s: &Rc<Session>, lane: Lane, old: Option<u64>, new: Option<Marker>) {
    let Some(state) = s.state.get_untracked() else {
        return;
    };
    match markers::edit(lane, &state.musical, old, new) {
        Ok(cmd) => s.edit(cmd),
        Err(e) => s.status.set(e),
    }
}
fn pick(
    label: &'static str,
    current: String,
    options: Vec<(String, String)>,
    update: impl Fn(&str) + 'static,
) -> impl IntoElement {
    use nsh_base::{SelectItem, select};
    let p = palette();
    let value = options
        .iter()
        .find(|(k, _)| *k == current)
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let items = options
        .into_iter()
        .map(|(k, v)| SelectItem::new(k, v))
        .collect::<Vec<_>>();
    select()
        .items(items)
        .value(Some(SharedString::from(current)))
        .accessibility_label(message(label))
        .trigger(
            view()
                .h(px(24.))
                .w_full()
                .px(px(7.))
                .flex_row()
                .items_center()
                .rounded(px(5.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface))
                .child(
                    text(value)
                        .flex_1()
                        .font_family("Cascadia Mono")
                        .text_size(px(8.)),
                )
                .child(text("⌄").text_color(rgb(p.subtle)).text_size(px(9.))),
        )
        .item_class("px-2 py-1 focus:bg-neutral-500/20")
        .popup_class("rounded border bg-neutral-100 dark:bg-neutral-800")
        .on_change(move |v: &Option<SharedString>| {
            if let Some(v) = v {
                update(v.as_ref())
            }
        })
}
fn header(
    s: Rc<Session>,
    lane: Lane,
    title: &'static str,
    color: u32,
    h: f32,
    current: Marker,
) -> impl IntoElement {
    use heron_dsp_runtime::tempo::TimeSignatureEvent;
    use heron_project_document::midi::KeySignature;
    let p = palette();
    let field = |label: &'static str, initial: String, submit: Box<dyn Fn(&str)>| {
        let val = signal(initial);
        input()
            .flex_1()
            .min_w(px(0.))
            .h(px(24.))
            .px(px(6.))
            .font_family("Cascadia Mono")
            .text_size(px(8.))
            .label(message(label))
            .value(val)
            .bg(rgb(p.surface))
            .on_change(move |v: &str| val.set(v.into()))
            .on_submit(move |v: &str| submit(v))
    };
    let tools = s.panels.markers;
    let mut body = view()
        .w(px(rail()))
        .h(px(h))
        .px(px(10.))
        .py(px(if lane == Lane::Tempo { 8. } else { 6. }))
        .gap(px(3.))
        .relative()
        .bg(rgb(super::tint(p.track_header, color, 7)))
        .border_r_1()
        .border_color(rgb(p.border))
        .child(
            view()
                .absolute()
                .left(px(0.))
                .top(px(0.))
                .bottom(px(0.))
                .w(px(3.))
                .bg(rgb(color)),
        )
        .child(
            view()
                .on_press(move || tools.set(!tools.get_untracked()))
                .child(
                    text(message("Global track").to_uppercase())
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(6.))
                        .text_color(rgb(color)),
                )
                .child(
                    caption(title)
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(10.)),
                ),
        )
        .child(view().flex_1());
    let mut controls = view().flex_row().items_center().gap(px(4.));
    let input_box = || {
        view()
            .flex_1()
            .min_w(px(0.))
            .h(px(25.))
            .flex_row()
            .items_center()
            .overflow_hidden()
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
    };
    match current {
        Marker::Tempo(t) => {
            body = body.child(
                text(message("Selected").to_uppercase())
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(6.))
                    .text_color(rgb(p.subtle)),
            );
            controls = controls.child(
                input_box()
                    .child(field(
                        "Tempo",
                        format!("{:.2}", t.beats_per_minute),
                        Box::new(move |v| {
                            if let Ok(v) = v.trim().parse::<f64>()
                                && v.is_finite()
                            {
                                update(
                                    &s,
                                    lane,
                                    Some(t.tick),
                                    Some(position(current, t.tick, Some(v.clamp(20., 300.)))),
                                )
                            }
                        }),
                    ))
                    .child(
                        view()
                            .px(px(6.))
                            .h_full()
                            .justify_center()
                            .border_l_1()
                            .border_color(rgb(p.border))
                            .child(
                                text("BPM")
                                    .text_size(px(6.))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(color)),
                            ),
                    ),
            );
        }
        Marker::Meter(m) => {
            let n = s.clone();
            controls = controls
                .child(input_box().child(field(
                    "Meter numerator",
                    m.numerator.to_string(),
                    Box::new(move |v| {
                        if let Ok(numerator) = v.trim().parse::<u8>() {
                            update(
                                &n,
                                lane,
                                Some(m.tick),
                                Some(Marker::Meter(TimeSignatureEvent {
                                    numerator: numerator.clamp(1, 32),
                                    ..m
                                })),
                            )
                        }
                    }),
                )))
                .child(text("/").text_size(px(13.)))
                .child(
                    view().flex_1().min_w(px(0.)).child(pick(
                        "Meter denominator",
                        m.denominator.to_string(),
                        [1, 2, 4, 8, 16, 32]
                            .map(|i| (i.to_string(), i.to_string()))
                            .to_vec(),
                        move |v| {
                            if let Ok(denominator) = v.parse() {
                                update(
                                    &s,
                                    lane,
                                    Some(m.tick),
                                    Some(Marker::Meter(TimeSignatureEvent { denominator, ..m })),
                                )
                            }
                        },
                    )),
                );
        }
        Marker::Key(k) => {
            let keys = [false, true]
                .into_iter()
                .flat_map(|minor| (-7..=7).map(move |fifths| KeySignature { fifths, minor, ..k }))
                .collect::<Vec<_>>();
            let options = keys
                .iter()
                .enumerate()
                .map(|(i, &k)| (i.to_string(), Marker::Key(k).label()))
                .collect();
            controls = controls.child(view().flex_1().child(pick(
                "Key signature",
                keys.iter().position(|v| *v == k).unwrap_or(7).to_string(),
                options,
                move |v| {
                    if let Some(&k) = v.parse::<usize>().ok().and_then(|i| keys.get(i)) {
                        update(&s, lane, Some(k.tick), Some(Marker::Key(k)))
                    }
                },
            )));
        }
    }
    body.child(controls)
}
