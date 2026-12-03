use super::*;
#[derive(Clone, Copy)]
struct Geometry {
    first: u64,
    quarter: f32,
    row_height: f32,
    top: u8,
    width: f32,
    height: f32,
}
impl Geometry {
    fn x(self, t: u64) -> f32 {
        ((t as f64 - self.first as f64) * f64::from(self.quarter) / Q as f64) as f32
    }
    fn delta(self, dx: f32) -> i64 {
        (f64::from(dx) * Q as f64 / f64::from(self.quarter)).round() as i64
    }
    fn tick(self, x: f32) -> u64 {
        self.first.saturating_add_signed(self.delta(x))
    }
    fn key(self, y: f32) -> u8 {
        i32::from(self.top)
            .saturating_sub((y / self.row_height).floor() as i32)
            .clamp(0, 127) as u8
    }
}
pub(super) fn editor(
    s: Rc<Session>,
    state: &Snapshot,
    c: Option<&LiveMidiClip>,
) -> impl IntoElement + use<> {
    let r = s.roll;
    let p = palette();
    let g = Geometry {
        first: r.offset.get(),
        quarter: r.quarter.get(),
        row_height: r.row_height.get(),
        top: r.top.get(),
        width: r.width.get(),
        height: r.height.get(),
    };
    let active = c.map_or("", |c| c.id.as_str());
    let open = r.open.get();
    let end = state
        .musical
        .midi_clips
        .iter()
        .filter(|clip| clip.id == active || open.contains(&clip.id))
        .map(|clip| clip.start_tick.saturating_add(clip.length_ticks))
        .max()
        .unwrap_or_default()
        .max(Q * 4);
    let content_width = ((end as f32 * g.quarter / Q as f32 + 240.).max(640.)
        - g.first as f32 * g.quarter / Q as f32)
        .clamp(0., g.width);
    let marks = super::super::timeline::grid::beats(
        super::super::timeline::grid::Grid {
            first: g.first,
            quarter: g.quarter,
            width: g.width,
        },
        &state.musical.time_signature_events,
    );
    let mut keys = row()
        .w(px(KEYS_W))
        .h(px(g.height))
        .flex_shrink_0()
        .bg(rgb(p.surface))
        .border_r_1()
        .border_color(rgb(p.border))
        .overflow_hidden();
    let mut paper = Painter::new();
    let mut line = Painter::new()
        .stroke_color(rgb(p.border))
        .line_width(1.)
        .begin_path();
    for i in 0..=(g.height / g.row_height).ceil() as u32 {
        let Some(key) = g.top.checked_sub(i as u8) else {
            break;
        };
        let dark = matches!(key % 12, 1 | 3 | 6 | 8 | 10);
        let y = i as f32 * g.row_height;
        keys = keys.child(
            row()
                .h(px(g.row_height))
                .w(px(if dark { 47. } else { KEYS_W }))
                .flex_shrink_0()
                .items_end()
                .justify_center()
                .on_press(move || r.cursor_key.set(key))
                .bg(rgb(if dark { p.sunken } else { p.surface }))
                .border_b_1()
                .border_color(rgb(p.border))
                .px(px(4.))
                .child(
                    text(if key % 12 == 0 {
                        pitch(key)
                    } else {
                        String::new()
                    })
                    .text_size(px(9.)),
                ),
        );
        if dark {
            paper =
                paper
                    .fill_color(rgba(p.sunken << 8 | 117))
                    .fill_rect(0., y, g.width, g.row_height);
        }
        line = line
            .move_to(0., y.floor() + 0.5)
            .line_to(g.width, y.floor() + 0.5);
    }
    line = line.stroke();
    for bar in [false, true] {
        line = line
            .stroke_color(rgba(p.border << 8 | if bar { 255 } else { 89 }))
            .begin_path();
        for m in marks
            .iter()
            .filter(|m| m.tick <= end && (m.beat == 1) == bar)
        {
            let x = g.x(m.tick).floor() + 0.5;
            line = line.move_to(x, 0.).line_to(x, g.height);
        }
        line = line.stroke();
    }
    for region in state
        .musical
        .midi_clips
        .iter()
        .filter(|c| c.id == active || open.contains(&c.id))
    {
        let x = g.x(region.start_tick).max(0.);
        let end = g
            .x(region.start_tick.saturating_add(region.length_ticks))
            .min(g.width);
        if end > x {
            let color = state
                .mixer_settings
                .colors
                .get(&region.channel_id)
                .copied()
                .unwrap_or(0x73d6a2);
            paper = paper
                .fill_color(rgba(color << 8 | if region.id == active { 20 } else { 10 }))
                .fill_rect(x, 0., end - x, g.height);
        }
    }
    let ar = s.clone();
    let clip = active.to_string();
    let surface = element_ref();
    let select = s.clone();
    let selection_clip = active.to_string();
    let draw_clip = active.to_string();
    let draw = s.clone();
    let mut grid_view = row()
        .element_ref(&surface)
        .relative()
        .w(px(content_width))
        .flex_shrink_0()
        .overflow_hidden()
        .bg(rgb(p.canvas))
        .on_press(move |e: &PressEvent| {
            ar.piano_focus.set(true);
            r.focus.focus();
            let t = (g.tick(e.position.x.0) / r.step()) * r.step();
            r.cursor.set(t);
            r.cursor_key.set(g.key(e.position.y.0));

            if !clip.is_empty() && (r.tool.get_untracked() == Tool::Draw || e.clicks >= 2) {
                let n = LiveMidiNote {
                    key: g.key(e.position.y.0),
                    channel: 0,
                    start_tick: t,
                    duration_ticks: (if r.step() == 1 { Q / 4 } else { r.step() }).max(1),
                    velocity: 100,
                    release_velocity: 0,
                };
                commands::create(&ar, clip.clone(), n);
            } else {
                r.selected.set(BTreeSet::new());
            }
        })
        .on_pan_end(move |e: &PanEvent| {
            if e.cancelled {
                return;
            }
            let event = *e;
            let s = select.clone();
            let clip = selection_clip.clone();
            let sdraw = draw.clone();
            let dc = draw_clip.clone();
            select.tasks.spawn(async move {
                let Some(b) = surface.measure().await else {
                    return;
                };
                let x = event.origin.x.0 - b.page.x.0;
                let y = event.origin.y.0 - b.page.y.0;
                let t0 = g.tick(x);
                let t1 = g.tick(x + event.translation.x.0);
                let bottom = g.key(y + event.translation.y.0);
                let top = g.key(y);
                if r.tool.get_untracked() == Tool::Draw {
                    let left = round(t0.min(t1), r.step());
                    let right = round(t0.max(t1), r.step()).max(left + 1);
                    if right > left && !dc.is_empty() {
                        commands::create(
                            &sdraw,
                            dc,
                            LiveMidiNote {
                                key: top,
                                start_tick: left,
                                duration_ticks: right - left,
                                channel: 0,
                                velocity: 100,
                                release_velocity: 0,
                            },
                        );
                    }
                } else {
                    let selected = s.state.with_untracked(|state| {
                        state
                            .as_ref()
                            .map(|st| {
                                model::visible(st, &r.open.get_untracked(), &clip)
                                    .into_iter()
                                    .filter(|i| {
                                        i.tick() <= t0.max(t1)
                                            && i.tick() + i.note.duration_ticks >= t0.min(t1)
                                            && (top.min(bottom)..=top.max(bottom))
                                                .contains(&i.note.key)
                                    })
                                    .map(|i| i.key())
                                    .collect::<Vec<_>>()
                            })
                            .unwrap_or_default()
                    });
                    r.selected.set(selected.into_iter().collect());
                }
            });
        })
        .child(
            canvas(paper)
                .absolute()
                .w(px(g.width))
                .h(px(g.height))
                .pointer_events(nsh_core::PointerEvents::None),
        )
        .child(
            canvas(line)
                .absolute()
                .w(px(g.width))
                .h(px(g.height))
                .pointer_events(nsh_core::PointerEvents::None),
        );
    let mut velocity = row()
        .relative()
        .h(px(VELOCITY_H))
        .w(px(content_width))
        .flex_shrink_0()
        .overflow_hidden()
        .bg(rgb(p.sunken));
    let mut items = model::visible(state, &open, active);
    items.sort_by_key(|i| i.clip.id == active);
    for item in items {
        let id = item.id;
        let n = item.note;
        let region = item.clip;
        let tick = item.tick();
        let color = state
            .mixer_settings
            .colors
            .get(&region.channel_id)
            .copied()
            .unwrap_or(0x73d6a2);
        let x = g.x(tick.max(region.start_tick)).max(0.);
        let w = g
            .x((tick + n.duration_ticks).min(region.start_tick + region.length_ticks))
            .min(g.width)
            - x;
        if w <= 0. {
            continue;
        }
        let y = (i32::from(g.top) - i32::from(n.key)) as f32 * g.row_height;
        if y + g.row_height > 0. && y < g.height {
            grid_view = grid_view.child(note(
                s.clone(),
                region.id.clone(),
                id.clone(),
                n.clone(),
                region.id != active,
                color,
                g,
                x,
                y,
                w,
            ));
        }
        let s = s.clone();
        let id = id.clone();
        let key = model::key(&region.id, &id);
        let cid = region.id.clone();
        let v = n.velocity;
        let ghost = region.id != active;
        let sel = r.selected;
        velocity = velocity.child(
            row()
                .absolute()
                .bottom(px(0.))
                .left(px(x))
                .w(px(5.))
                .h(px(f32::from(v) * (VELOCITY_H - 2.) / 127.))
                .bg(move || {
                    rgba(
                        color << 8
                            | if ghost && !sel.with(|set| set.contains(&key)) {
                                102
                            } else {
                                255
                            },
                    )
                })
                .on_pan_end(move |e: &PanEvent| {
                    if !e.cancelled {
                        commands::drag(
                            &s,
                            &cid,
                            &id,
                            commands::Change::Velocity(
                                (-e.translation.y.0 * 127. / (VELOCITY_H - 2.)).round() as i16,
                            ),
                        );
                    }
                }),
        );
    }
    let mut section =
        row()
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .relative()
            .bg(rgb(p.workspace))
            .on_wheel(move |e: &WheelEvent| {
                let d = e.delta.points(px(22.));
                if e.modifiers.alt {
                    let next = (g.row_height + if d.y.0 > 0. { -2. } else { 2. }).clamp(10., 32.);
                    let pitch = g.key(e.position.y.0);
                    r.top.set(
                        pitch
                            .saturating_add((e.position.y.0 / next).floor() as u8)
                            .min(127),
                    );
                    r.row_height.set(next);
                } else if e.modifiers.ctrl || e.modifiers.cmd {
                    let next = (g.quarter * if d.y.0 > 0. { 0.8 } else { 1.25 })
                        .round()
                        .clamp(40., 960.);
                    let x = (e.position.x.0 - KEYS_W).max(0.);
                    let tick = g.tick(x);
                    r.offset
                        .set(tick.saturating_sub((x * Q as f32 / next).round() as u64));
                    r.quarter.set(next);
                } else if e.modifiers.shift || d.x.0.abs() > d.y.0.abs() {
                    r.offset.set(r.offset.get_untracked().saturating_add_signed(
                        g.delta(if e.modifiers.shift { d.y.0 } else { d.x.0 }),
                    ));
                } else {
                    r.top.set(
                        (i32::from(g.top) - (d.y.0 / g.row_height).round() as i32).clamp(0, 127)
                            as u8,
                    );
                }
            });
    let mut ruler = row()
        .relative()
        .w(px(content_width))
        .flex_shrink_0()
        .h(px(28.))
        .overflow_hidden()
        .bg(rgb(p.raised));
    let map = heron_dsp_runtime::tempo::TempoMap::new(
        state.musical.tempo_events.clone(),
        state.musical.time_signature_events.clone(),
    )
    .ok()
    .map(Rc::new);
    let follow = s.playhead;
    if let Some(map) = map.as_ref().cloned() {
        grid_view = grid_view.child(
            row()
                .absolute()
                .top(px(0.))
                .bottom(px(0.))
                .left(move || {
                    px(g.x(map
                        .frame_to_tick(
                            follow.get().max(0) as u64,
                            crate::arrangement::PROJECT_SAMPLE_RATE,
                        )
                        .unwrap_or_default()))
                })
                .w(px(1.))
                .bg(rgb(p.record))
                .pointer_events(nsh_core::PointerEvents::None),
        );
    }
    for mark in marks.into_iter().filter(|m| m.beat == 1 && m.tick <= end) {
        let seek = s.clone();
        let map = map.clone();
        ruler = ruler.child(
            row()
                .absolute()
                .left(px(g.x(mark.tick)))
                .h(px(28.))
                .border_l_1()
                .border_color(rgb(p.border))
                .justify_center()
                .pl(px(4.))
                .on_press(move || {
                    if let Some(frame) = map.as_ref().and_then(|m| {
                        m.tick_to_frame(mark.tick, crate::arrangement::PROJECT_SAMPLE_RATE)
                            .ok()
                    }) {
                        let target = seek.clone();
                        seek.tasks.spawn(async move {
                            if let Err(e) = target.seek_to(frame as i64).await {
                                target.status.set(e);
                            }
                        });
                    }
                })
                .child(
                    text(mark.measure.to_string())
                        .font_family("Cascadia Mono")
                        .text_color(rgb(p.subtle))
                        .text_size(px(9.)),
                ),
        );
    }
    section = section
        .child(
            row()
                .h(px(28.))
                .flex_row()
                .border_b_1()
                .border_color(rgb(p.border))
                .child(
                    row()
                        .w(px(KEYS_W))
                        .bg(rgb(p.raised))
                        .border_r_1()
                        .border_color(rgb(p.border)),
                )
                .child(ruler),
        )
        .child(
            row()
                .flex_1()
                .min_h(px(0.))
                .flex_row()
                .overflow_hidden()
                .on_layout(move |b: &Bounds<Points>| {
                    let w = (b.size.width.0 - KEYS_W - super::scrollbar::WIDTH).max(1.);
                    let h = b.size.height.0.max(1.);
                    if w != r.width.get_untracked() {
                        r.width.set(w);
                    }
                    if h != r.height.get_untracked() {
                        r.height.set(h);
                    }
                })
                .child(keys)
                .child(grid_view),
        );
    if r.velocity.get() {
        section = section.child(
            row()
                .h(px(VELOCITY_H))
                .flex_shrink_0()
                .flex_row()
                .bg(rgb(p.surface))
                .border_t_1()
                .border_color(rgb(p.border))
                .child(
                    row()
                        .w(px(KEYS_W))
                        .bg(rgb(p.raised))
                        .items_end()
                        .p(px(6.))
                        .border_r_1()
                        .border_color(rgb(p.border))
                        .child(
                            caption("Velocity")
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(9.)),
                        ),
                )
                .child(velocity),
        );
    }
    section.child(super::scrollbar::pitch_scrollbar(r, g.height, g.row_height))
}
#[allow(clippy::too_many_arguments)]
fn note(
    s: Rc<Session>,
    clip: String,
    id: String,
    n: LiveMidiNote,
    ghost: bool,
    color: u32,
    g: Geometry,
    x: f32,
    y: f32,
    w: f32,
) -> impl IntoElement {
    let p = palette();
    let r = s.roll;
    let key = model::key(&clip, &id);
    let press = s.clone();
    let select = id.clone();
    let selclip = clip.clone();
    let move_session = s.clone();
    let move_id = id.clone();
    let move_clip = clip.clone();
    let selection = key.clone();
    let fill = super::super::timeline::tint(p.sunken, color, 38 + u32::from(n.velocity) * 62 / 127);
    row()
        .absolute()
        .left(px(x))
        .top(px(y + 1.))
        .w(px(w.max(2.)))
        .h(px(g.row_height - 2.))
        .rounded(px(2.))
        .overflow_hidden()
        .justify_center()
        .pl(px(3.))
        .border_1()
        .border_color(move || {
            rgb(if r.selected.with(|set| set.contains(&selection)) {
                p.action
            } else {
                color
            })
        })
        .bg(move || {
            rgba(
                fill << 8
                    | if ghost && !r.selected.with(|set| set.contains(&key)) {
                        148
                    } else {
                        255
                    },
            )
        })
        .child(
            text(pitch(n.key))
                .font_family("Cascadia Mono")
                .text_size(px(8.))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(p.surface))
                .pointer_events(nsh_core::PointerEvents::None),
        )
        .label(format!(
            "{} · {} · {}",
            pitch(n.key),
            n.start_tick,
            n.velocity
        ))
        .on_press(move |e: &PressEvent| {
            press.piano_focus.set(true);
            r.focus.focus();
            if r.tool.get_untracked() == Tool::Erase {
                press.edit(Edit::MidiNote {
                    clip: selclip.clone(),
                    change: MidiNoteChange::Delete { id: select.clone() },
                });
            } else {
                press.selected_midi.set(selclip.clone());
                r.pick(
                    &model::key(&selclip, &select),
                    e.modifiers.shift || e.modifiers.ctrl || e.modifiers.cmd,
                );
            }
        })
        .on_pan_end(move |e: &PanEvent| {
            if !e.cancelled {
                commands::drag(
                    &move_session,
                    &move_clip,
                    &move_id,
                    commands::Change::Move(
                        g.delta(e.translation.x.0),
                        (-e.translation.y.0 / g.row_height).round() as i16,
                    ),
                );
            }
        })
        .child(
            [true, false]
                .into_iter()
                .filter(|_| w > 6.)
                .map(move |left| {
                    let session = s.clone();
                    let clip = clip.clone();
                    let id = id.clone();
                    let handle = row()
                        .absolute()
                        .top(px(0.))
                        .bottom(px(0.))
                        .w(px((w / 3.).min(5.)))
                        .on_pan_end(move |e: &PanEvent| {
                            if !e.cancelled {
                                let dx = g.delta(e.translation.x.0);
                                commands::drag(
                                    &session,
                                    &clip,
                                    &id,
                                    if left {
                                        commands::Change::TrimStart(dx)
                                    } else {
                                        commands::Change::Length(dx)
                                    },
                                );
                            }
                        });
                    if left {
                        handle.left(px(0.))
                    } else {
                        handle.right(px(0.))
                    }
                })
                .collect::<Vec<_>>(),
        )
}
