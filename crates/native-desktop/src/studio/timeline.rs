use super::{Edit, Session, Snapshot};
use crate::arrangement::PROJECT_SAMPLE_RATE;
pub(super) fn playhead(s: &Session) -> Option<i64> {
    if let Some(frame) = s.pending_seek.get() {
        return Some(frame);
    }
    let clock = s.audio.host.telemetry();
    if clock.sample_rate == 0 {
        return Some(0);
    }
    let rate = u128::from(clock.sample_rate);
    let frames =
        (u128::from(clock.position_frames) * u128::from(PROJECT_SAMPLE_RATE)).checked_div(rate)?;
    i64::try_from(frames).ok()
}

pub(super) fn musical_playhead(
    s: &Session,
    tempo: &heron_dsp_runtime::tempo::TempoMap,
) -> Option<u64> {
    tempo
        .frame_to_tick(u64::try_from(playhead(s)?).ok()?, PROJECT_SAMPLE_RATE)
        .ok()
}

mod clips;
pub(in crate::studio) mod commands;
mod context;
pub(in crate::studio) mod drop;
mod globals;
pub(in crate::studio) mod grid;
mod inspector;
mod toolbar;
mod track;
use crate::i18n::{caption, message};
pub(super) use grid::Viewport;
use grid::{Beat, Grid, QUARTER, RULER, beats, rail};
use heron_dsp_runtime::tempo::TempoMap;
use heron_native_ui::palette;
pub(super) use inspector::region_inspector;

use nsh_core::prelude::*;
use std::rc::Rc;

impl Session {
    fn focus_arrangement(&self) {
        self.piano_focus.set(false);
        self.media_focus.set(false);
    }

    pub(super) fn deselect_removed_clip(&self, id: &str) {
        if self.selected_region.with_untracked(|active| active == id) {
            self.selected_region.set(String::new());
        }
        if self.roll.open.with_untracked(|open| open.contains(id)) {
            self.roll.open.update(|open| {
                open.remove(id);
            });
            if self.selected_midi.with_untracked(|active| active == id) {
                self.selected_midi.set(
                    self.roll
                        .open
                        .with_untracked(|open| open.first().cloned().unwrap_or_default()),
                );
            }
        }
    }

    // Keep the arrangement selection current even when the piano roll is unmounted.
    pub(super) fn select_midi_clip(&self, id: &str, additive: bool) {
        self.selected_region.set(String::new());
        self.selected_midi.set(self.roll.choose_clip(id, additive));
    }

    pub(super) fn select_audio_clip(&self, id: Option<String>) {
        self.roll.open.set(Default::default());
        self.roll.select_notes(Default::default());
        self.selected_midi.set(String::new());
        self.selected_region.set(id.unwrap_or_default());
    }

    fn open_selected_midi(&self) {
        if let Some(start) = self.state.with_untracked(|state| {
            state
                .as_ref()?
                .musical
                .midi_clips
                .iter()
                .filter(|c| self.roll.open.with_untracked(|open| open.contains(&c.id)))
                .map(|c| c.start_tick)
                .min()
        }) {
            self.roll.offset.set(start);
        }
        self.panels.dock.set(Some(super::Dock::PianoRoll));
    }
}

pub(super) fn panel(session: Rc<Session>) -> impl IntoElement {
    let v = session.viewport;
    let marker_session = session.clone();
    let export = session.clone();
    let focus = session.piano_focus;
    let media = session.media_focus;
    let p = palette();
    view()
        .flex_1()
        .min_h(px(0.))
        .bg(rgb(p.canvas))
        .overflow_hidden()
        .focusable(true)
        .on_focus(move || {
            focus.set(false);
            media.set(false);
        })
        .on_press(move || {
            focus.set(false);
            media.set(false);
        })
        .on_layout(move |b: &Bounds<Points>| {
            let w = (b.size.width.0 - rail()).max(1.);
            if w != v.width.get_untracked() {
                v.width.set(w);
            }
        })
        .child(toolbar::toolbar(v))
        .child(when(
            move || v.globals.get() && marker_session.panels.markers.get(),
            {
                let s = session.clone();
                move || {
                    let state = s.state.get()?;
                    Some(super::musical::markers::panel(s.clone(), &state.musical))
                }
            },
        ))
        .child(when(
            {
                let show = session.panels.export;
                move || show.get()
            },
            move || super::bounce::panel(export.clone()),
        ))
        .child(dynamic(move || {
            let state = session.state.get()?;
            let map = Rc::new(
                TempoMap::new(
                    state.musical.tempo_events.clone(),
                    state.musical.time_signature_events.clone(),
                )
                .ok()?,
            );
            let g = v.grid();

            let amp = v.amplitude.get();
            let marks = beats(g, &state.musical.time_signature_events);
            let stack = view().flex_1().min_h(px(0.));

            let mut rows = view().flex_grow(1.).bg(rgb(p.sunken));
            rows = rows.child(ruler(session.clone(), map.clone(), g, &marks));
            if v.globals.get() {
                rows = rows.child(globals::lanes(
                    session.clone(),
                    &state,
                    g,
                    &marks,
                    map.clone(),
                ));
            }
            let tracks: Vec<_> = state.timeline_tracks().collect();
            let targets: Rc<Vec<_>> = Rc::new(
                tracks
                    .iter()
                    .map(|c| (c.id.clone(), c.kind.clone(), v.track_height(&c.id)))
                    .collect(),
            );
            for (index, ch) in tracks.iter().enumerate() {
                let h = targets[index].2;
                let s = session.clone();
                let track = ch.id.clone();
                let midi = ch.kind == "instrument";
                let playable = map.clone();
                let mut lane = view()
                    .relative()
                    .flex_1()
                    .focusable(true)
                    .label(format!("{} · {}", message("Arrangement"), ch.name))
                    .h(px(h))
                    .overflow_hidden()
                    .bg(rgb(if index % 2 == 0 {
                        p.lane
                    } else {
                        p.lane_stripe
                    }))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .on_press(move |e: &PressEvent| {
                        s.focus_arrangement();
                        s.selected.set(track.clone());
                        s.select_audio_clip(None);
                        if midi && e.clicks >= 2 {
                            let tick = g.tick(e.position.x.0);
                            let start = tick / QUARTER * QUARTER;
                            s.edit(Edit::NewMidiClip {
                                channel: track.clone(),
                                start,
                                length: bar_length(&playable, start),
                            });
                            s.panels.dock.set(Some(super::Dock::PianoRoll));
                        } else {
                            seek(&s, g.frame(&playable, e.position.x.0));
                        }
                    })
                    .child(lines(g, &marks, h));
                lane = clips::regions(
                    lane,
                    &session,
                    &state,
                    ch,
                    index,
                    targets.clone(),
                    map.clone(),
                    g,
                    h,
                    amp,
                );
                lane = lane.child(cursor(&session, map.clone(), g, h));
                rows = rows.child(
                    view()
                        .flex_row()
                        .flex_shrink_0()
                        .h(px(h))
                        .child(track::header(
                            session.clone(),
                            &state,
                            ch,
                            index + 1,
                            targets.clone(),
                        ))
                        .child(context::lane(lane, &session, ch, map.clone())),
                );
            }
            let extra = 300.;
            let background = view()
                .flex_row()
                .flex_grow(1.)
                .min_h(px(extra))
                // Restoring focus to this entire spacer scrolls real tracks
                // out of view after "Add track". The panel owns keyboard focus.
                .accessible(true)
                .label(message("Arrangement"))
                .child(
                    view()
                        .w(px(rail()))
                        .bg(rgb(p.surface))
                        .border_r_1()
                        .border_color(rgb(p.border)),
                )
                .child(
                    view()
                        .flex_1()
                        .relative()
                        .overflow_hidden()
                        .child(lines(g, &marks, extra))
                        .child(cursor(&session, map.clone(), g, extra)),
                );
            rows = rows.child(context::background(background, &session));
            let importer = session.clone();
            Some(
                stack
                    .child(
                        scroll()
                            .element_ref(&v.canvas)
                            .scrollbar(heron_native_ui::vertical_scrollbar())
                            .content_offset(point(px(0.), px(v.offset.get_untracked())))
                            .flex_1()
                            .min_h(px(0.))
                            .on_scroll(move |e: &ScrollEvent| v.offset.set(e.offset.y.0))
                            .on_file_drop(move |e: &FileDropEvent| {
                                drop::place(
                                    importer.clone(),
                                    e.uris
                                        .iter()
                                        .filter_map(|u| nsh_core::access::file_url_path(u))
                                        .map(drop::Media::File)
                                        .collect(),
                                    e.page_position,
                                )
                            })
                            .on_wheel(move |e: &WheelEvent| {
                                let d = e.delta.points(px(32.));
                                if e.modifiers.ctrl || e.modifiers.cmd {
                                    v.zoom(
                                        if d.y.0 > 0. { 0.8 } else { 1.25 },
                                        (e.position.x.0 - rail()).max(0.),
                                    );
                                } else if e.modifiers.shift || d.x.0.abs() > d.y.0.abs() {
                                    v.shift(if e.modifiers.shift { d.y.0 } else { d.x.0 });
                                }
                            })
                            .child(rows),
                    )
                    .child(horizontal_scroll(v, g, &map, &state)),
            )
        }))
}

fn seek(session: &Rc<Session>, frame: i64) {
    let s = session.clone();
    session.tasks.spawn(async move {
        if let Err(e) = s.seek_to(frame).await {
            s.status.set(e);
        }
    });
}
fn bar_length(map: &TempoMap, start: u64) -> u64 {
    map.time_signature_events()
        .iter()
        .rev()
        .find(|m| m.tick <= start)
        .map_or(QUARTER * 4, |m| {
            QUARTER * 4 * u64::from(m.numerator) / u64::from(m.denominator)
        })
}
pub(in crate::studio) fn tint(base: u32, ink: u32, percent: u32) -> u32 {
    let channel = |shift: u32| {
        (((base >> shift) & 255) * (100 - percent) + ((ink >> shift) & 255) * percent + 50) / 100
    };
    channel(16) << 16 | channel(8) << 8 | channel(0)
}
fn lines(g: Grid, marks: &[Beat], h: f32) -> impl IntoElement {
    let p = palette();
    let mut art = Painter::new();
    for (bar, color) in [(false, rgba(p.border << 8 | 82)), (true, rgb(p.border))] {
        art = art.stroke_color(color).line_width(1.).begin_path();
        for m in marks.iter().filter(|b| (b.beat == 1) == bar) {
            let x = g.x(m.tick).floor() + 0.5;
            art = art.move_to(x, 0.).line_to(x, h);
        }
        art = art.stroke();
    }
    canvas(art)
        .absolute()
        .top(px(0.))
        .left(px(0.))
        .w(px(g.width))
        .h(px(h))
        .pointer_events(nsh_core::PointerEvents::None)
}
fn cursor(s: &Session, map: Rc<TempoMap>, g: Grid, h: f32) -> impl IntoElement + use<> {
    let frame = s.playhead;
    let p = palette();
    view()
        .absolute()
        .top(px(0.))
        .left(move || {
            px(g.x(map
                .frame_to_tick(frame.get().max(0) as u64, PROJECT_SAMPLE_RATE)
                .unwrap_or_default()))
        })
        .w(px(1.))
        .h(px(h))
        .bg(rgb(p.record))
        .pointer_events(nsh_core::PointerEvents::None)
}
fn ruler(session: Rc<Session>, map: Rc<TempoMap>, g: Grid, marks: &[Beat]) -> impl IntoElement {
    let p = palette();
    let s = session.clone();
    let seekmap = map.clone();
    let ruler = element_ref();
    let loop_edit = session.clone();
    let loop_map = map.clone();
    let cycle = session.cycle;
    let range = session.loop_range;
    let end = session
        .state
        .with_untracked(|st| st.as_ref().map_or(61_440, |v| v.musical.project_end_tick));
    let project = session.clone();
    view()
        .flex_row()
        .h(px(RULER))
        .flex_shrink_0()
        .bg(rgb(p.ruler))
        .border_b_1()
        .border_color(rgb(p.border))
        .child(
            view()
                .w(px(rail()))
                .px(px(12.))
                .justify_center()
                .border_r_1()
                .border_color(rgb(p.border))
                .child(
                    caption("TRACKS")
                        .text_size(px(7.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(p.muted)),
                ),
        )
        .child(
            view()
                .element_ref(&ruler)
                .relative()
                .flex_1()
                .overflow_hidden()
                .bg(rgb(p.sunken))
                .label(message("Timeline ruler"))
                .on_press(move |e: &PressEvent| seek(&s, g.frame(&seekmap, e.position.x.0)))
                .on_pan_end(move |e: &PanEvent| {
                    if e.cancelled {
                        return;
                    }
                    let s = loop_edit.clone();
                    let e = *e;
                    let tempo = loop_map.clone();
                    loop_edit.tasks.spawn(async move {
                        let Some(bounds) = ruler.measure().await else {
                            return;
                        };
                        let x = e.origin.x.0 - bounds.page.x.0;
                        if e.origin.y.0 - bounds.page.y.0 <= 16. {
                            let t = g.tick(x);
                            let beat = tempo
                                .time_signature_events()
                                .iter()
                                .rev()
                                .find(|m| m.tick <= t)
                                .map_or(QUARTER, |m| QUARTER * 4 / u64::from(m.denominator));
                            let old = s
                                .cycle
                                .get_untracked()
                                .then(|| s.loop_range.get_untracked());
                            let (left, right) =
                                grid::cycle_gesture(g, old, x, e.translation.x.0, beat);
                            s.set_loop_range(left, right, true);
                        } else {
                            seek(&s, g.frame(&tempo, x + e.translation.x.0));
                        }
                    });
                })
                .child(
                    view()
                        .absolute()
                        .left(move || px(g.x(range.get().0).max(0.)))
                        .top(px(0.))
                        .h(px(8.))
                        .w(move || {
                            px(if cycle.get() {
                                (g.x(range.get().1).min(g.width) - g.x(range.get().0).max(0.))
                                    .max(0.)
                            } else {
                                0.
                            })
                        })
                        .bg(rgba(p.warning << 8 | 128))
                        .pointer_events(nsh_core::PointerEvents::None),
                )
                .child((g.x(end) <= g.width && end >= g.first).then(|| {
                    view()
                        .absolute()
                        .left(px(g.x(end) - 5.))
                        .top(px(8.))
                        .w(px(10.))
                        .h(px(22.))
                        .bg(rgb(p.muted))
                        .label(message("Project end"))
                        .on_pan_end(move |e: &PanEvent| {
                            if !e.cancelled {
                                project.edit(Edit::ProjectEnd(
                                    end.saturating_add_signed(g.delta(e.translation.x.0)).max(1),
                                ));
                            }
                        })
                }))
                .child(
                    marks
                        .iter()
                        .map(|b| {
                            let bar = b.beat == 1;
                            view()
                                .absolute()
                                .top(px(16.))
                                .bottom(px(0.))
                                .left(px(g.x(b.tick)))
                                .pl(px(7.))
                                .pt(px(8.))
                                .border_l_1()
                                .border_color(if bar {
                                    rgb(p.border)
                                } else {
                                    rgba(p.border << 8 | 130)
                                })
                                .child(
                                    text(if bar {
                                        format!("{:02}", b.measure)
                                    } else {
                                        String::new()
                                    })
                                    .font_family("Cascadia Mono")
                                    .text_size(px(8.))
                                    .text_color(rgb(p.muted)),
                                )
                        })
                        .collect::<Vec<_>>(),
                ),
        )
}

fn horizontal_scroll(v: Viewport, g: Grid, map: &TempoMap, state: &Snapshot) -> impl IntoElement {
    use nsh_core::element::{ImageSrc, svg};

    const BAR_HEIGHT: f32 = 15.;
    const END_GAP: f32 = 2.;
    let p = palette();
    let rate = PROJECT_SAMPLE_RATE;
    let midi_end = state
        .musical
        .midi_clips
        .iter()
        .map(|clip| clip.start_tick.saturating_add(clip.length_ticks))
        .max()
        .unwrap_or_default();
    let audio_end = state
        .clips
        .iter()
        .filter_map(|clip| {
            let asset = state.assets.iter().find(|a| a.id == clip.asset_id)?;
            let length =
                crate::arrangement::rescale(clip.placement.length, asset.sample_rate, rate).ok()?;
            Some(clip.placement.start_frame.max(0).saturating_add(length) as u64)
        })
        .max()
        .unwrap_or_default();
    let project_frame = map
        .tick_to_frame(state.musical.project_end_tick.max(midi_end), rate)
        .unwrap_or_default();
    let end = map
        .frame_to_tick(
            project_frame
                .max(audio_end)
                .saturating_add(u64::from(rate) * 8),
            rate,
        )
        .unwrap_or(state.musical.project_end_tick);
    let visible = g.tick(g.width).saturating_sub(g.first).max(1);
    let bound = end.max(g.first.saturating_add(visible));
    let max = bound.saturating_sub(visible);
    let width = g.width + rail();
    let trough = (width - 2. * (BAR_HEIGHT + END_GAP)).max(16.);
    let content = (bound as f64 / QUARTER as f64 * f64::from(g.quarter)) as f32 + rail();
    let thumb = (trough * width / content.max(width)).clamp(16., trough);
    let travel = (trough - thumb).max(1.);
    let x = if max == 0 {
        0.
    } else {
        g.first as f32 / max as f32 * travel
    };
    let step = move |left: bool| {
        v.origin.set(if left {
            v.origin.get_untracked().saturating_sub(QUARTER)
        } else {
            v.origin.get_untracked().saturating_add(QUARTER).min(max)
        })
    };
    let arrow = |left| {
        // Match the thumb's 3px insets without relying on the font's baseline.
        let path = if left {
            "M4 7.5 11 3V12Z"
        } else {
            "M11 7.5 4 3V12Z"
        };
        let markup = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 15 15"><path fill="#{:06x}" d="{path}"/></svg>"##,
            p.faint
        );
        nsh_base::button()
            .w(px(BAR_HEIGHT))
            .h_full()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .bg(rgb(p.surface))
            .accessibility_label(message(if left { "Scroll left" } else { "Scroll right" }))
            .on_press(move || step(left))
            .child(
                svg(ImageSrc::svg_markup(&markup))
                    .w(px(BAR_HEIGHT))
                    .h(px(BAR_HEIGHT)),
            )
    };
    view()
        .h(px(BAR_HEIGHT))
        .flex_shrink_0()
        .flex_row()
        .items_center()
        .bg(rgb(p.surface))
        .label(message("Scroll timeline"))
        .child(arrow(true))
        .child(
            view()
                .flex_1()
                .relative()
                .h_full()
                .on_press(move |e: &PressEvent| {
                    v.origin.set(
                        (((e.position.x.0 - END_GAP - thumb / 2.) / travel).clamp(0., 1.)
                            * max as f32) as u64,
                    )
                })
                .child(
                    view()
                        .absolute()
                        .top(px(3.))
                        .bottom(px(3.))
                        .left(px(x + END_GAP))
                        .w(px(thumb))
                        .rounded(px(5.))
                        .bg(rgba(p.text << 8 | 130))
                        .on_pan_end(move |e: &PanEvent| {
                            if !e.cancelled {
                                v.origin.set(
                                    (((x + e.translation.x.0) / travel).clamp(0., 1.) * max as f32)
                                        as u64,
                                )
                            }
                        }),
                ),
        )
        .child(arrow(false))
}

type Targets = Rc<Vec<(String, String, f32)>>;
fn row_at_offset(heights: impl IntoIterator<Item = f32>, mut y: f32) -> Option<usize> {
    if y < 0. {
        return None;
    }
    heights.into_iter().enumerate().find_map(|(i, h)| {
        y -= h;
        (y < 0.).then_some(i)
    })
}
fn row_after_drag(targets: &Targets, index: usize, dy: f32) -> Option<usize> {
    let top = targets[..index].iter().map(|t| t.2).sum::<f32>();
    row_at_offset(
        targets.iter().map(|t| t.2),
        top + targets[index].2 / 2. + dy,
    )
}
