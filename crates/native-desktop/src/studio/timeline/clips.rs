use super::Targets;
use super::{Edit, Grid, PROJECT_SAMPLE_RATE, Session, Snapshot};
use heron_dsp_runtime::{protocol::LiveMidiClip, tempo::TempoMap};
use heron_native_ui::{motion, palette};
use heron_project_document::{Asset, AudioClip, AudioPlacement, Channel, midi::MidiPlacement};
use nsh_core::{element::View, prelude::*};
use std::rc::Rc;

#[derive(Clone, Copy)]
enum Handle {
    Move,
    Left,
    Right,
}

// Let the compositor follow the pointer across the time axis. The owning
// lane clips vertically, and the final drop still resolves against all tracks.
fn clip_surface(drop: impl Fn(&PanEvent) + 'static) -> View {
    let offset = animated_value(0.);
    let dragging = signal(false);
    let p = palette();
    view()
        .relative()
        .group_named("clip")
        .focusable(true)
        .w_full()
        .h_full()
        .overflow_hidden()
        .rounded(px(4.))
        .border_1()
        .cursor(Cursor::Grab)
        .hover(|s| s.brightness(1.08))
        .focus_visible(move |s| {
            s.outline(px(2.))
                .outline_color(rgb(p.focus))
                .outline_offset(px(-2.))
        })
        .active(|s| s.cursor(Cursor::Grabbing))
        .opacity(move || if dragging.get() { 0.75_f32 } else { 1_f32 })
        .pan_values(Some(&offset), None)
        .bind_translate_x(&offset)
        .on_pan_start(move |_: &PanEvent| dragging.set(true))
        .on_pan_end(move |e: &PanEvent| {
            offset.set(0.);
            dragging.set(false);
            drop(e)
        })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn regions(
    mut lane: View,
    s: &Rc<Session>,
    state: &Snapshot,
    ch: &Channel,
    index: usize,
    targets: Targets,
    map: Rc<TempoMap>,
    g: Grid,
    h: f32,
    amp: f32,
) -> View {
    if ch.kind == "audio" {
        let color = state
            .mixer_settings
            .colors
            .get(&ch.id)
            .copied()
            .unwrap_or(0x4f8cff);
        let mut visible = Vec::new();
        for clip in state
            .clips
            .iter()
            .filter(|c| c.placement.channel_id == ch.id)
        {
            let Some(a) = state.assets.iter().find(|a| a.id == clip.asset_id) else {
                continue;
            };
            let p = &clip.placement;
            let Ok(duration) =
                crate::arrangement::rescale(p.length, a.sample_rate, PROJECT_SAMPLE_RATE)
            else {
                continue;
            };
            let duration = duration as u64;
            let first = map
                .frame_to_tick(p.start_frame as u64, PROJECT_SAMPLE_RATE)
                .unwrap_or_default();
            let end = map
                .frame_to_tick(
                    (p.start_frame as u64).saturating_add(duration),
                    PROJECT_SAMPLE_RATE,
                )
                .unwrap_or_default()
                .max(first + 1);
            if let Some((x, w)) = g.clip(first, end) {
                visible.push((clip, a, x, w));
            }
        }
        visible.sort_by(|a, b| a.2.total_cmp(&b.2));
        let mut ends = Vec::<f32>::new();
        let mut positions = Vec::new();
        for (_, _, x, w) in &visible {
            let row = ends.iter().position(|e| *e <= *x).unwrap_or(ends.len());
            if row == ends.len() {
                ends.push(*x + *w);
            } else {
                ends[row] = *x + *w;
            }
            positions.push(row);
        }
        let row_height = (h / ends.len().max(1) as f32).max(1.);
        for ((clip, a, x, w), row) in visible.into_iter().zip(positions) {
            let p = &clip.placement;
            let source = |pos: f32| {
                let frames = (g.frame(&map, pos) - p.start_frame).max(0) as u64;
                p.source_offset
                    + (u128::from(frames) * u128::from(a.sample_rate)
                        / u128::from(PROJECT_SAMPLE_RATE))
                    .min(u128::from(p.length)) as u64
            };
            let wave = crate::wave::region(
                state.path.clone(),
                crate::arrangement::media_range(a),
                source(x)..source(x + w),
                w,
                (row_height - 20.).max(1.),
                amp,
                state.configuration.aggregate_waveform,
            );
            let sel = s.clone();
            let id = clip.id.clone();
            let channel = ch.id.clone();
            let active = s.selected_region;
            let activeid = id.clone();
            let pal = palette();
            let mut body = clip_surface(audio_drag(
                s,
                clip,
                a,
                index,
                &targets,
                &map,
                g,
                h,
                Handle::Move,
            ))
            .label(a.name.clone())
            .border_color(move || {
                rgba((color << 8) | if active.get() == activeid { 255 } else { 148 })
            })
            .hover(move |s| s.border_color(rgba((color << 8) | 209)))
            .bg_linear_to_b()
            .gradient_from(rgb(super::tint(pal.clip_body, color, 34)))
            .gradient_to(rgb(super::tint(pal.clip_bottom, color, 26)))
            .on_press(move |e: &PressEvent| {
                sel.focus_arrangement();
                sel.selected.set(channel.clone());
                sel.select_audio_clip(Some(id.clone()));
                if e.clicks >= 2 {
                    sel.panels.inspector.set(true);
                }
            })
            .child(
                view().h(px(17.)).px(px(6.)).justify_center().child(
                    text(a.name.clone())
                        .truncate()
                        .font_family("Cascadia Mono")
                        .text_size(px(9.))
                        .text_color(rgb(super::tint(pal.clip_ink, color, 42)))
                        .font_weight(FontWeight::BOLD),
                ),
            )
            .child(wave);
            if w > 12. {
                body = body
                    .child(edge(
                        false,
                        audio_drag(s, clip, a, index, &targets, &map, g, h, Handle::Left),
                    ))
                    .child(edge(
                        true,
                        audio_drag(s, clip, a, index, &targets, &map, g, h, Handle::Right),
                    ))
                    .child(fades(
                        s,
                        clip,
                        a.sample_rate,
                        map.clone(),
                        g,
                        x,
                        w,
                        row_height,
                    ));
            }
            lane = lane.child(
                super::context::clip(body, s, &clip.id, &ch.id, false, map.clone())
                    .absolute()
                    .left(px(x))
                    .top(px(row as f32 * row_height + 1.))
                    .w(px(w))
                    .h(px((row_height - 2.).max(1.))),
            );
        }
    } else {
        for clip in state
            .musical
            .midi_clips
            .iter()
            .filter(|c| c.channel_id == ch.id)
        {
            let Some((x, w)) = g.clip(
                clip.start_tick,
                clip.start_tick.saturating_add(clip.length_ticks),
            ) else {
                continue;
            };
            let pal = palette();
            let id = clip.id.clone();
            let ch = ch.clone();
            let sel = s.clone();
            let active = s.roll.open;
            let aid = id.clone();
            let name = state.musical.clip_names[&id].clone();
            let color = state
                .mixer_settings
                .colors
                .get(&ch.id)
                .copied()
                .unwrap_or(0x73d6a2);
            let selected = move || active.with(|open| open.contains(&aid));
            let halo = selected.clone();
            lane = lane.child(
                view()
                    .absolute()
                    .left(px(x - 2.))
                    .top(px(2.))
                    .w(px(w + 4.))
                    .h(px(h - 4.))
                    .rounded(px(7.))
                    .bg(move || rgba(pal.midi << 8 | if halo() { 77 } else { 0 }))
                    .pointer_events(nsh_core::PointerEvents::None),
            );
            let outline = selected.clone();
            let mut body = clip_surface(midi_drag(s, clip, index, &targets, g, h, Handle::Move))
                .label(name.clone())
                .border_color(move || {
                    rgb(if outline() {
                        pal.midi
                    } else {
                        super::tint(pal.surface, color, 58)
                    })
                })
                .bg(rgb(super::tint(pal.surface, color, 30)))
                .on_press(move |e: &PressEvent| {
                    sel.focus_arrangement();
                    sel.selected.set(ch.id.clone());
                    let additive = e.modifiers.shift || e.modifiers.ctrl || e.modifiers.cmd;
                    sel.select_midi_clip(&id, additive);
                    if e.clicks >= 2 {
                        sel.open_selected_midi();
                    }
                })
                .child(miniature(clip, g, x, w, (h - 10.).max(1.), color))
                .child(
                    view()
                        .absolute()
                        .top(px(3.))
                        .left(px(6.))
                        .right(px(6.))
                        .overflow_hidden()
                        .child(
                            text(name)
                                .truncate()
                                .font_family("Cascadia Mono")
                                .text_size(px(9.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(pal.text)),
                        ),
                )
                .child({
                    let visible = selected.clone();
                    let mut border = view()
                        .absolute()
                        .inset_0()
                        .rounded(px(3.))
                        .border_1()
                        .border_color(move || {
                            rgba((pal.focus << 8) | if selected() { 255 } else { 0 })
                        })
                        .pointer_events(PointerEvents::None)
                        .style_with(motion::fast)
                        .opacity(move || if visible() { 1_f32 } else { 0_f32 })
                        .group_hover_named("clip", |s| s.opacity(1.))
                        .group_focus_visible_named("clip", |s| s.opacity(1.));
                    for right in [false, true] {
                        let handle = view()
                            .absolute()
                            .top(px(3.))
                            .bottom(px(3.))
                            .w(px(2.))
                            .rounded(px(1.))
                            .bg(rgba(pal.text << 8 | 191));
                        border = border.child(if right {
                            handle.right(px(1.))
                        } else {
                            handle.left(px(1.))
                        });
                    }
                    border
                });
            if w > 12. {
                body = body
                    .child(edge(
                        false,
                        midi_drag(s, clip, index, &targets, g, h, Handle::Left),
                    ))
                    .child(edge(
                        true,
                        midi_drag(s, clip, index, &targets, g, h, Handle::Right),
                    ));
            }
            lane = lane.child(
                super::context::clip(body, s, &clip.id, &clip.channel_id, true, map.clone())
                    .absolute()
                    .left(px(x))
                    .top(px(5.))
                    .w(px(w))
                    .h(px(h - 10.)),
            );
        }
    }
    lane
}

fn edge(right: bool, drag: impl Fn(&PanEvent) + 'static) -> impl IntoElement {
    let e = view()
        .absolute()
        .top(px(0.))
        .bottom(px(0.))
        .w(px(7.))
        .cursor(Cursor::ColResize)
        .style_with(motion::fast)
        .hover(|s| s.bg(rgba(0xffffff18)))
        .label(crate::i18n::message(if right {
            "Resize region end"
        } else {
            "Resize region start"
        }))
        .on_pan_end(drag);
    if right {
        e.right(px(0.))
    } else {
        e.left(px(0.))
    }
}
fn target(targets: &Targets, index: usize, dy: f32, _h: f32, kind: &str) -> Option<String> {
    let i = super::row_after_drag(targets, index, dy)?;
    targets
        .get(i)
        .filter(|(_, k, _)| k == kind)
        .map(|(id, _, _)| id.clone())
}
fn miniature(clip: &LiveMidiClip, g: Grid, x: f32, w: f32, h: f32, color: u32) -> impl IntoElement {
    let mut art = Painter::new()
        .stroke_color(rgba(color << 8 | 230))
        .line_width(2.)
        .begin_path();
    for n in &clip.notes {
        let start =
            clip.start_tick as i128 + n.start_tick as i128 - clip.source_offset_ticks as i128;
        let end = start + n.duration_ticks as i128;
        if end <= 0 {
            continue;
        }
        let l = (g.x(start.max(0) as u64) - x).max(0.);
        let r = (g.x(end as u64) - x).min(w);
        if l < r {
            let y = h * (0.92 - f32::from(n.key) / 127. * 0.72) - 1.;
            art = art.move_to(l, y).line_to(r, y);
        }
    }
    canvas(art.stroke())
        .w(px(w))
        .h(px(h))
        .pointer_events(nsh_core::PointerEvents::None)
}
#[allow(clippy::too_many_arguments)]
fn audio_drag(
    s: &Rc<Session>,
    clip: &AudioClip,
    a: &Asset,
    index: usize,
    targets: &Targets,
    map: &Rc<TempoMap>,
    g: Grid,
    h: f32,
    handle: Handle,
) -> impl Fn(&PanEvent) + use<> {
    let original = clip.placement.clone();
    let id = clip.id.clone();
    let s = s.clone();
    let map = map.clone();
    let targets = targets.clone();
    let rate = a.sample_rate;
    let max = a.frame_count;
    move |e| {
        if e.cancelled {
            return;
        }
        let mut p = original.clone();
        let anchor = if matches!(handle, Handle::Right) {
            p.start_frame
                + (u128::from(p.length) * u128::from(PROJECT_SAMPLE_RATE) / u128::from(rate)) as i64
        } else {
            p.start_frame
        };
        let tick = map
            .frame_to_tick(anchor as u64, PROJECT_SAMPLE_RATE)
            .unwrap_or_default();
        let dx = e.translation.x.0;
        let start = g.frame(&map, g.x(tick) + dx);
        let movement = start - anchor;
        match handle {
            Handle::Move => {
                let Some(ch) = target(&targets, index, e.translation.y.0, h, "audio") else {
                    return;
                };
                p.channel_id = ch;
                p.start_frame = start;
            }
            Handle::Left | Handle::Right => {
                let source_delta = (i128::from(movement) * i128::from(rate)
                    / i128::from(PROJECT_SAMPLE_RATE)) as i64;
                if matches!(handle, Handle::Left) {
                    let min_by_time = (original.start_frame as i128 * i128::from(rate)
                        / i128::from(PROJECT_SAMPLE_RATE))
                        as u64;
                    let trim = source_delta.clamp(
                        -(p.source_offset.min(min_by_time) as i64),
                        p.length.saturating_sub(1) as i64,
                    );
                    p.source_offset = p.source_offset.saturating_add_signed(trim);
                    p.length = p.length.saturating_add_signed(-trim);
                    p.start_frame = (original.start_frame
                        + (i128::from(trim) * i128::from(PROJECT_SAMPLE_RATE) / i128::from(rate))
                            as i64)
                        .max(0);
                } else {
                    p.length = p
                        .length
                        .saturating_add_signed(source_delta)
                        .clamp(1, max - p.source_offset);
                }
                constrain_fades(&mut p);
            }
        }
        if p != original {
            s.selected.set(p.channel_id.clone());
            s.select_audio_clip(Some(id.clone()));
            s.edit(Edit::Region(id.clone(), Some(p)));
        }
    }
}
fn constrain_fades(p: &mut AudioPlacement) {
    p.fade_in = p.fade_in.min(p.length);
    p.fade_out = p.fade_out.min(p.length - p.fade_in);
}
fn midi_drag(
    s: &Rc<Session>,
    clip: &LiveMidiClip,
    index: usize,
    targets: &Targets,
    g: Grid,
    h: f32,
    handle: Handle,
) -> impl Fn(&PanEvent) + use<> {
    let s = s.clone();
    let id = clip.id.clone();
    let targets = targets.clone();
    let original = MidiPlacement {
        channel_id: clip.channel_id.clone(),
        start_tick: clip.start_tick,
        source_offset_ticks: clip.source_offset_ticks,
        length_ticks: clip.length_ticks,
    };
    move |e| {
        if e.cancelled {
            return;
        }
        let d = g.delta(e.translation.x.0);
        let mut p = original.clone();
        match handle {
            Handle::Move => {
                let Some(ch) = target(&targets, index, e.translation.y.0, h, "instrument") else {
                    return;
                };
                p.channel_id = ch;
                p.start_tick = p.start_tick.saturating_add_signed(d);
            }
            Handle::Left => {
                let d = d.clamp(
                    -(p.source_offset_ticks.min(p.start_tick) as i64),
                    p.length_ticks as i64 - 1,
                );
                p.start_tick = p.start_tick.saturating_add_signed(d);
                p.source_offset_ticks = p.source_offset_ticks.saturating_add_signed(d);
                p.length_ticks = p.length_ticks.saturating_add_signed(-d);
            }
            Handle::Right => p.length_ticks = p.length_ticks.saturating_add_signed(d).max(1),
        }
        if p != original {
            s.selected.set(p.channel_id.clone());
            s.select_midi_clip(&id, false);
            s.edit(Edit::MidiPlacement {
                clip: id.clone(),
                placement: p,
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fades(
    s: &Rc<Session>,
    c: &AudioClip,
    rate: u32,
    map: Rc<TempoMap>,
    g: Grid,
    x: f32,
    w: f32,
    h: f32,
) -> impl IntoElement + use<> {
    let p = &c.placement;
    let pal = palette();
    let source_x = |source: u64| {
        let frame = (p.start_frame as u64).saturating_add(
            (u128::from(source) * u128::from(PROJECT_SAMPLE_RATE) / u128::from(rate)) as u64,
        );
        g.x(map.frame_to_tick(frame, PROJECT_SAMPLE_RATE).unwrap_or(0)) - x
    };
    let left = source_x(0);
    let right = source_x(p.length);
    let fi = source_x(p.fade_in);
    let fo = source_x(p.length - p.fade_out);
    let mut art = Painter::new()
        .stroke_color(rgb(pal.accent))
        .line_width(1.)
        .begin_path();
    if p.fade_in > 0 {
        art = art.move_to(left, h - 1.).line_to(fi, 18.);
    }
    if p.fade_out > 0 {
        art = art.move_to(fo, 18.).line_to(right, h - 1.);
    }
    let mut overlay = view()
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .w(px(w))
        .h(px(h))
        .pointer_events(nsh_core::PointerEvents::BoxNone)
        .child(
            canvas(art.stroke())
                .absolute()
                .w(px(w))
                .h(px(h))
                .pointer_events(nsh_core::PointerEvents::None),
        );
    for (out, handle) in [(false, fi), (true, fo)] {
        if handle < -1. || handle > w + 1. {
            continue;
        }
        let session = s.clone();
        let reset = s.clone();
        let id = c.id.clone();
        let reset_id = id.clone();
        let pos = p.clone();
        let mut cleared = p.clone();
        cleared.fade_in = 0;
        cleared.fade_out = 0;
        let coord = x + handle;
        let map = map.clone();
        overlay = overlay.child(
            view()
                .absolute()
                .left(px((handle - 3.).clamp(0., (w - 6.).max(0.))))
                .top(px(1.))
                .w(px(6.))
                .h(px(10.))
                .cursor(Cursor::ColResize)
                .style_with(motion::fast)
                .hover(move |s| s.bg(rgb(pal.text)))
                .bg(rgba(pal.text << 8 | 140))
                .rounded(px(2.))
                .label(crate::i18n::message(if out {
                    "Fade out"
                } else {
                    "Fade in"
                }))
                .on_press(move |e: &PressEvent| {
                    if e.clicks >= 2 {
                        reset.edit(Edit::Region(reset_id.clone(), Some(cleared.clone())));
                    }
                })
                .on_pan_end(move |e: &PanEvent| {
                    if e.cancelled {
                        return;
                    }
                    let frames = g.frame(&map, coord + e.translation.x.0) - g.frame(&map, coord);
                    let delta = (i128::from(frames) * i128::from(rate)
                        / i128::from(PROJECT_SAMPLE_RATE)) as i64;
                    let mut p = pos.clone();
                    if out {
                        p.fade_out = p.fade_out.saturating_add_signed(-delta).min(p.length);
                    } else {
                        p.fade_in = p.fade_in.saturating_add_signed(delta).min(p.length);
                    }
                    if p != pos {
                        session.edit(Edit::Region(id.clone(), Some(p)));
                    }
                }),
        );
    }
    overlay
}
