use super::{Edit, Session, action};
use crate::arrangement::PROJECT_SAMPLE_RATE;
use heron_project_document::{Asset, AudioClip, AudioPlacement};
use nsh_base::{SliderValue, button, slider};
use nsh_core::prelude::*;
use std::rc::Rc;

const WIDTH: f32 = 560.;

fn playhead(s: &Session) -> Option<i64> {
    let clock = s.audio.host.telemetry();
    let rate = u128::from(clock.sample_rate);
    let frames =
        (u128::from(clock.position_frames) * u128::from(PROJECT_SAMPLE_RATE)).checked_div(rate)?;
    i64::try_from(frames).ok()
}

pub fn panel(session: Rc<Session>) -> impl IntoElement {
    let selected = signal(String::new());
    let origin = signal(0_i64);
    let span = signal(i64::from(PROJECT_SAMPLE_RATE) * 8);
    dynamic(move || {
        let state = session.state.get()?;
        if state.clips.is_empty() {
            return None;
        }
        let start = origin.get();
        let length = span.get();
        let scale = WIDTH as f64 / length as f64;
        let follow = session.clone();
        let seek = session.clone();
        let position = signal(
            playhead(&session)
                .unwrap_or(start)
                .clamp(start, start.saturating_add(length)) as f64,
        );
        let mut lanes = view()
            .gap_2()
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .child(crate::i18n::caption("Audio timeline").text_lg())
                    .child(action("◀", move || {
                        origin.set(start.saturating_sub(length).max(0))
                    }))
                    .child(text(format!(
                        "{:.2}–{:.2} s",
                        start as f64 / PROJECT_SAMPLE_RATE as f64,
                        start.saturating_add(length) as f64 / PROJECT_SAMPLE_RATE as f64
                    )))
                    .child(action("▶", move || {
                        origin.set(start.saturating_add(length))
                    }))
                    .child(action("Zoom in", move || span.set((length / 2).max(480))))
                    .child(action("Zoom out", move || {
                        span.set((length * 2).min(1 << 40))
                    }))
                    .child(action("Show playhead", move || {
                        if let Some(frame) = playhead(&follow) {
                            origin.set(frame / length * length)
                        }
                    })),
            )
            .child(
                slider()
                    .w(px(WIDTH))
                    .min(start as f64)
                    .max(start.saturating_add(length) as f64)
                    .step(1.)
                    .value(move || Some(SliderValue::Single(position.get())))
                    .track_class("h-2 rounded bg-slate-700")
                    .thumb_class("size-4 rounded bg-white")
                    .on_change(move |v: &SliderValue| {
                        if let SliderValue::Single(frame) = v {
                            position.set(*frame)
                        }
                    })
                    .on_change_end(move |v: &SliderValue| {
                        let SliderValue::Single(frame) = v else {
                            return;
                        };
                        let clock = seek.audio.host.telemetry();
                        if clock.sample_rate == 0 {
                            seek.status.set(crate::i18n::message(
                                "Start the output device before seeking",
                            ));
                            return;
                        }
                        let device_frame = (*frame * f64::from(clock.sample_rate)
                            / f64::from(PROJECT_SAMPLE_RATE))
                        .round() as i64;
                        let seek = seek.clone();
                        seek.tasks.spawn(async move {
                            if let Err(e) = seek
                                .audio
                                .position_transport("seek", Some(device_frame))
                                .await
                            {
                                seek.status.set(e)
                            }
                        });
                    }),
            );
        for channel in state.channels.iter().filter(|c| c.kind == "audio") {
            let mut track = view()
                .w(px(WIDTH))
                .bg(rgb(0x26313a))
                .child(text(channel.name.clone()));
            for clip in state
                .clips
                .iter()
                .filter(|c| c.placement.channel_id == channel.id)
            {
                let Some(asset) = state.assets.iter().find(|asset| asset.id == clip.asset_id)
                else {
                    continue;
                };
                let p = &clip.placement;
                let x = (p.start_frame - start) as f64 * scale;
                let end = x + p.length as f64 * PROJECT_SAMPLE_RATE as f64
                    / asset.sample_rate as f64
                    * scale;
                if end <= 0. || x >= f64::from(WIDTH) {
                    continue;
                }
                let left = x.max(0.) as f32;
                let width = ((end.min(WIDTH as f64) as f32) - left).clamp(3., WIDTH);
                let source_frame = |position: f64| {
                    p.source_offset
                        .saturating_add(
                            (((position - x) / (end - x)).clamp(0., 1.) * p.length as f64).round()
                                as u64,
                        )
                        .min(p.source_offset + p.length)
                };
                let visible = source_frame(x.max(0.))..source_frame(end.min(f64::from(WIDTH)));
                let wave = crate::wave::region(
                    state.path.clone(),
                    crate::arrangement::media_range(asset),
                    visible,
                    width,
                );
                let session = session.clone();
                let id = clip.id.clone();
                let select_id = id.clone();
                let placement = p.clone();
                let active = selected.get() == id;
                track = track.child(
                    view()
                        .ml(px(left))
                        .w(px(width))
                        .overflow_hidden()
                        .on_pan_end(move |event: &PanEvent| {
                            if event.cancelled {
                                return;
                            }
                            let delta = (f64::from(event.translation.x.0) / scale).round() as i64;
                            if delta != 0 {
                                let mut next = placement.clone();
                                next.start_frame = next.start_frame.saturating_add(delta).max(0);
                                selected.set(id.clone());
                                session.edit(Edit::Region(id.clone(), Some(next)));
                            }
                        })
                        .child(
                            button()
                                .w(px(width))
                                .h(px(43.))
                                .overflow_hidden()
                                .bg(rgb(if active { 0x417f76 } else { 0x365a6a }))
                                .accessibility_label(asset.name.clone())
                                .on_press(move || selected.set(select_id.clone()))
                                .child(view().child(text(asset.name.clone())).child(wave)),
                        ),
                );
            }
            lanes = lanes.child(track);
        }
        if let Some(clip) = state.clips.iter().find(|c| c.id == selected.get())
            && let Some(asset) = state.assets.iter().find(|a| a.id == clip.asset_id)
        {
            lanes = lanes.child(inspector(session.clone(), clip, asset));
        }
        Some(lanes)
    })
}

#[derive(Clone, Copy)]
enum RegionAction {
    Move,
    Track,
    TrimStart,
    TrimEnd,
    Restore,
    FadeIn,
    FadeOut,
    ClearFades,
}

fn change(
    action: RegionAction,
    session: &Session,
    original: &AudioPlacement,
    asset: &Asset,
) -> Option<AudioPlacement> {
    let mut p = original.clone();
    match action {
        RegionAction::Move => p.start_frame = playhead(session)?,
        RegionAction::Track => p.channel_id = session.selected.get_untracked(),
        RegionAction::TrimStart | RegionAction::TrimEnd => {
            let head = playhead(session)?;
            let distance = u64::try_from(head.checked_sub(p.start_frame)?).ok()?;
            let source = u64::try_from(
                u128::from(distance) * u128::from(asset.sample_rate)
                    / u128::from(PROJECT_SAMPLE_RATE),
            )
            .ok()?;
            if source == 0 || source >= p.length {
                return None;
            }
            if matches!(action, RegionAction::TrimStart) {
                p.start_frame = head;
                p.source_offset += source;
                p.length -= source;
            } else {
                p.length = source
            }
            p.fade_in = p.fade_in.min(p.length);
            p.fade_out = p.fade_out.min(p.length);
        }
        RegionAction::Restore => {
            p.source_offset = 0;
            p.length = asset.frame_count;
        }
        RegionAction::FadeIn => {
            p.fade_in = p
                .fade_in
                .saturating_add(u64::from(asset.sample_rate).div_ceil(100))
                .min(p.length)
        }
        RegionAction::FadeOut => {
            p.fade_out = p
                .fade_out
                .saturating_add(u64::from(asset.sample_rate).div_ceil(100))
                .min(p.length)
        }
        RegionAction::ClearFades => {
            p.fade_in = 0;
            p.fade_out = 0
        }
    }
    Some(p)
}

fn inspector(session: Rc<Session>, clip: &AudioClip, asset: &Asset) -> impl IntoElement {
    let p = &clip.placement;
    let rate = f64::from(asset.sample_rate);
    let button = |label, cmd| {
        let editor = session.clone();
        let id = clip.id.clone();
        let p = p.clone();
        let asset = asset.clone();
        action(label, move || match change(cmd, &editor, &p, &asset) {
            Some(next) if next != p => editor.edit(Edit::Region(id.clone(), Some(next))),
            None => editor.status.set(crate::i18n::message(
                "Place the playhead inside the region to trim",
            )),
            _ => {}
        })
    };
    let id = clip.id.clone();
    let remove = session.clone();
    view()
        .gap_2()
        .child(text(crate::i18n::formatted(
            "{name} · start {start} s · source {from}–{to} s · fades {in}/{out} ms",
            &[
                ("name", asset.name.clone()),
                (
                    "start",
                    format!(
                        "{:.3}",
                        p.start_frame as f64 / f64::from(PROJECT_SAMPLE_RATE)
                    ),
                ),
                ("from", format!("{:.3}", p.source_offset as f64 / rate)),
                (
                    "to",
                    format!("{:.3}", (p.source_offset + p.length) as f64 / rate),
                ),
                ("in", format!("{:.0}", p.fade_in as f64 * 1000. / rate)),
                ("out", format!("{:.0}", p.fade_out as f64 * 1000. / rate)),
            ],
        )))
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(button("Move to playhead", RegionAction::Move))
                .child(button("Move to selected track", RegionAction::Track))
                .child(button("Trim start", RegionAction::TrimStart))
                .child(button("Trim end", RegionAction::TrimEnd))
                .child(button("Full source", RegionAction::Restore)),
        )
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(button("Fade in +10 ms", RegionAction::FadeIn))
                .child(button("Fade out +10 ms", RegionAction::FadeOut))
                .child(button("Clear fades", RegionAction::ClearFades))
                .child(action("Remove region", move || {
                    remove.edit(Edit::Region(id.clone(), None))
                })),
        )
}
