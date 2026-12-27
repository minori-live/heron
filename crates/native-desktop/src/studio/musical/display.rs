use super::{
    Session,
    markers::{self, Lane, Marker},
};
use crate::i18n::message;
use heron_dsp_runtime::{MUSICAL_TICKS_PER_QUARTER, tempo::TempoMap};
use heron_native_ui::{
    icons::{Icon, glyph},
    palette,
};
use heron_project_document::midi::KeySignature;
use nsh_core::{element::input, prelude::*};
use std::rc::Rc;

pub(crate) fn musical_display(session: Rc<Session>, clock: Signal<String>) -> impl IntoElement {
    let state = session.state;
    let frame = session.playhead;
    let map = signal(TempoMap::default_120_bpm());
    effect(move || {
        if let Some(new) = state.with(|s| {
            s.as_ref().and_then(|s| {
                TempoMap::new(
                    s.musical.tempo_events.clone(),
                    s.musical.time_signature_events.clone(),
                )
                .ok()
            })
        }) && map.with_untracked(|old| old != &new)
        {
            map.set(new);
        }
    });
    let readout = move || {
        map.with(|map| {
            let tick = map
                .frame_to_tick(
                    frame.get().max(0) as u64,
                    crate::arrangement::PROJECT_SAMPLE_RATE,
                )
                .unwrap_or(0);
            let mut first_bar = 1;
            let mut sig = map.time_signature_events()[0];
            let beat = |d: u8| u64::from(MUSICAL_TICKS_PER_QUARTER) * 4 / u64::from(d);
            for m in map
                .time_signature_events()
                .iter()
                .skip(1)
                .take_while(|s| s.tick <= tick)
            {
                first_bar +=
                    (m.tick - sig.tick).div_ceil(beat(sig.denominator) * u64::from(sig.numerator));
                sig = *m;
            }
            let num = (tick - sig.tick) / beat(sig.denominator);
            (
                first_bar + num / u64::from(sig.numerator),
                1 + num % u64::from(sig.numerator),
                tick,
            )
        })
    };

    let cell = |label: &'static str, compact: f32, wide: f32, control: AnyElement| {
        view()
            .w(move || {
                px(if window().width.0 < 1280. {
                    compact
                } else {
                    wide
                })
            })
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .h(px(42.))
            .overflow_hidden()
            .border_l(px(if label == "Bar" { 0. } else { 1. }))
            .border_color(|| rgb(palette().border))
            .child(control)
            .child(
                text(move || message(label).to_uppercase())
                    .style_with(move |s| {
                        if label == "Key" && window().width.0 < 1024. {
                            s.hidden()
                        } else {
                            s
                        }
                    })
                    .text_size(px(6.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(|| rgb(palette().subtle)),
            )
    };
    let number = |value: Box<dyn Fn() -> String>| {
        text(value)
            .h(px(22.))
            .text_size(px(18.))
            .text_color(|| rgb(palette().text))
            .font_family("Cascadia Mono")
            .font_weight(FontWeight::SEMIBOLD)
            .into_element()
    };
    let active = move |lane| {
        let tick = readout().2;
        state.with(|st| {
            let m = &st.as_ref()?.musical;
            match lane {
                Lane::Tempo => m
                    .tempo_events
                    .iter()
                    .rev()
                    .find(|e| e.tick <= tick)
                    .copied()
                    .map(Marker::Tempo),
                Lane::Meter => m
                    .time_signature_events
                    .iter()
                    .rev()
                    .find(|e| e.tick <= tick)
                    .copied()
                    .map(Marker::Meter),
                Lane::Key => m
                    .key_signature_events
                    .iter()
                    .rev()
                    .find(|e| e.tick <= tick)
                    .copied()
                    .map(Marker::Key),
            }
        })
    };
    let editable = |lane: Lane, label: &'static str| {
        let session = session.clone();
        let value = move || match active(lane) {
            Some(Marker::Tempo(t)) => format!("{:.2}", t.beats_per_minute),
            Some(m) => m.value(),
            None => String::new(),
        };
        input()
            .label(message(label))
            .value(value)
            .w_full()
            .h(px(22.))
            .text_size(px(13.))
            .text_center()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(|| rgb(palette().text))
            .font_family("Cascadia Mono")
            .bg(|| rgb(palette().surface))
            .on_submit(move |s: &str| {
                let Some(current) = active(lane) else {
                    return;
                };
                let update = match current {
                    Marker::Tempo(mut e) => {
                        let Ok(v) = s.trim().parse::<f64>() else {
                            return;
                        };
                        if !v.is_finite() {
                            return;
                        }
                        let bpm = (v.clamp(20., 300.) * 100.).round() / 100.;
                        if e.beats_per_minute == bpm {
                            return;
                        }
                        e.beats_per_minute = bpm;
                        Marker::Tempo(e)
                    }
                    Marker::Meter(mut e) => {
                        let Some((a, b)) = s.trim().split_once('/') else {
                            return;
                        };
                        let (Ok(n), Ok(d)) = (a.trim().parse::<u8>(), b.trim().parse::<u8>())
                        else {
                            return;
                        };
                        if !(1..=32).contains(&n)
                            || ![1, 2, 4, 8, 16, 32].contains(&d)
                            || (n, d) == (e.numerator, e.denominator)
                        {
                            return;
                        }
                        e.numerator = n;
                        e.denominator = d;
                        Marker::Meter(e)
                    }
                    _ => return,
                };
                commit(&session, lane, Some(current.tick()), update);
            })
            .into_element()
    };
    let keys = session.clone();
    let signatures = [false, true]
        .into_iter()
        .flat_map(|minor| {
            (-7..=7).map(move |fifths| KeySignature {
                tick: 0,
                minor,
                fifths,
            })
        })
        .collect::<Vec<_>>();
    let key_id = |key: KeySignature| format!("{}:{}", key.minor, key.fifths);
    let options = signatures
        .iter()
        .map(|&key| (key_id(key), Marker::Key(key).label()))
        .collect();
    let key = heron_native_ui::choice_with_trigger(
        message("Key signature"),
        options,
        move || match active(Lane::Key) {
            Some(Marker::Key(key)) => key_id(key),
            _ => key_id(KeySignature {
                tick: 0,
                minor: false,
                fifths: 0,
            }),
        },
        |value| {
            view()
                .w_full()
                .h(px(22.))
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(4.))
                .px(px(4.))
                .child(
                    text(move || value.get())
                        .min_w(px(0.))
                        .truncate()
                        .font_family("Cascadia Mono")
                        .text_size(|| px(if window().width.0 < 1280. { 10. } else { 13. }))
                        .text_color(|| rgb(palette().text))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(dynamic(|| glyph(Icon::ChevronDown, 12., palette().text)))
        },
        move |id| {
            let current = active(Lane::Key);
            let Some(key) = signatures.iter().find(|&&key| key_id(key) == id) else {
                return;
            };
            if matches!(current, Some(Marker::Key(v)) if key_id(v) == id) {
                return;
            }
            let tick = current.map(Marker::tick);
            commit(
                &keys,
                Lane::Key,
                tick,
                Marker::Key(KeySignature {
                    tick: tick.unwrap_or(0),
                    ..*key
                }),
            );
        },
    );
    view()
        .h(px(44.))
        .flex_shrink_0()
        .flex_row()
        .items_center()
        .rounded(px(10.))
        .bg(|| rgb(palette().surface))
        .border_1()
        .border_color(|| rgb(palette().border))
        .shadow_md()
        .tooltip(text(move || clock.get()).into_element())
        .child(cell(
            "Bar",
            68.,
            74.,
            number(Box::new(move || format!("{:03}", readout().0))),
        ))
        .child(cell(
            "Beat",
            38.,
            42.,
            number(Box::new(move || readout().1.to_string())),
        ))
        .child(cell("Tempo", 62., 65., editable(Lane::Tempo, "Edit tempo")))
        .child(cell(
            "Meter",
            48.,
            52.,
            editable(Lane::Meter, "Edit time signature"),
        ))
        .child(cell("Key", 76., 88., key.into_element()))
}
fn commit(s: &Rc<Session>, lane: Lane, tick: Option<u64>, new: Marker) {
    let Some(st) = s.state.get_untracked() else {
        return;
    };
    match markers::edit(lane, &st.musical, tick, Some(new)) {
        Ok(edit) => s.edit(edit),
        Err(e) => s.status.set(e),
    }
}
