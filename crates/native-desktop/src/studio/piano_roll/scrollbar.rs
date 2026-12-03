use super::*;

pub(super) const WIDTH: f32 = 15.;
const ARROW: f32 = 15.;

/// Pitch space runs from MIDI 127 at the top to MIDI 0 at the bottom.
pub(super) fn pitch_scrollbar(r: Roll, height: f32, row_height: f32) -> impl IntoElement {
    let p = palette();
    let rows = (height / row_height).floor().clamp(1., 128.);
    let max_scroll = 128. - rows;
    let track = (height + 28. - 2. * ARROW).max(0.);
    let thumb = (track * rows / 128.).max(17.).min(track);
    let travel = track - thumb;
    let top = f32::from(r.top.get());
    let pos = if max_scroll > 0. {
        (127. - top).min(max_scroll) / max_scroll * travel
    } else {
        0.
    };
    let move_to = move |offset: f32| {
        if travel > 0. {
            r.top
                .set((127. - (offset / travel).clamp(0., 1.) * max_scroll).round() as u8);
        }
    };
    let step = move |delta: i16| {
        r.top
            .set((i16::from(r.top.get_untracked()) + delta).clamp(rows as i16 - 1, 127) as u8);
    };
    let arrow = move |up| {
        let mut shape = Painter::new().fill_color(rgb(p.muted)).begin_path();
        shape = if up {
            shape.move_to(3.5, 9.).line_to(7.5, 5.).line_to(11.5, 9.)
        } else {
            shape.move_to(3.5, 6.).line_to(7.5, 10.).line_to(11.5, 6.)
        };
        row()
            .w(px(WIDTH))
            .h(px(ARROW))
            .on_press(move || step(if up { 1 } else { -1 }))
            .child(canvas(shape.close_path().fill()).w(px(WIDTH)).h(px(ARROW)))
    };
    row()
        .absolute()
        .top(px(0.))
        .right(px(0.))
        .w(px(WIDTH))
        .bg(rgb(p.raised))
        .child(arrow(true))
        .child(
            row()
                .relative()
                .w(px(WIDTH))
                .h(px(track))
                .on_press(move |e: &PressEvent| move_to(e.position.y.0 - thumb / 2.))
                .child(
                    row()
                        .absolute()
                        .top(px(pos))
                        .left(px(2.))
                        .w(px(WIDTH - 4.))
                        .h(px(thumb))
                        .bg(rgb(p.muted))
                        .rounded(px(5.))
                        .label(message("Scroll pitches"))
                        .on_pan_end(move |e: &PanEvent| move_to(pos + e.translation.y.0)),
                ),
        )
        .child(arrow(false))
}
