//! Direct manipulation of mixer parameters uses the same scale for Studio and Live.
use crate::palette;
use nsh_core::{AccessibilityActionDef, AccessibilityValue, prelude::*};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Gain,
    Pan,
    Send,
}

impl Kind {
    fn limits(self) -> (f64, f64) {
        if self == Self::Pan {
            (-1., 1.)
        } else {
            (-90., 12.)
        }
    }
    fn step(self) -> f64 {
        if self == Self::Pan { 1. / 63. } else { 0.1 }
    }
    fn label(self, value: f64) -> String {
        if self != Self::Pan {
            return if value <= -90. {
                "−∞".into()
            } else {
                if value > 0. {
                    format!("+{value:.1}")
                } else {
                    format!("{value:.1}")
                }
            };
        }
        let units = pan_units(value);
        match units.cmp(&0) {
            std::cmp::Ordering::Less => format!("L{}", -units),
            std::cmp::Ordering::Greater => format!("R{units}"),
            std::cmp::Ordering::Equal => "C".into(),
        }
    }
}
fn pan_units(value: f64) -> i32 {
    (value.clamp(-1., 1.) * if value < 0. { 64. } else { 63. }).round() as i32
}
struct Parameter {
    kind: Kind,
    value: Signal<f64>,
    active: Signal<Option<(f64, f32)>>,
    pending_numeric: Signal<bool>,
    last_click: Signal<f64>,
    preview: Box<dyn Fn(f64)>,
    commit: Box<dyn Fn(f64)>,
}
impl Parameter {
    fn new(
        kind: Kind,
        value: f64,
        preview: impl Fn(f64) + 'static,
        commit: impl Fn(f64) + 'static,
    ) -> Rc<Self> {
        Rc::new(Self {
            kind,
            value: signal(value),
            active: signal(None),
            pending_numeric: signal(false),
            last_click: signal(f64::NEG_INFINITY),
            preview: Box::new(preview),
            commit: Box::new(commit),
        })
    }
    fn show(&self, raw: f64) {
        if !raw.is_finite() {
            return;
        }
        let (lo, hi) = self.kind.limits();
        let bounded = raw.clamp(lo, hi);
        let value = if self.kind == Kind::Pan {
            let units = pan_units(bounded);
            f64::from(units) / if units < 0 { 64. } else { 63. }
        } else {
            (bounded * 10.).round() / 10.
        };
        if value != self.value.get_untracked() {
            self.value.set(value);
            (self.preview)(value);
        }
    }
    fn apply(&self, value: f64) {
        if value.is_finite() {
            let old = self.value.get_untracked();
            self.show(value);
            let value = self.value.get_untracked();
            if old != value {
                (self.commit)(value)
            }
        }
    }
    fn start(&self, e: &ResponderEvent) {
        self.active
            .set(Some((self.value.get_untracked(), e.page.y.0)));
    }
    fn drag(&self, e: &ResponderEvent) {
        if let Some((initial, y)) = self.active.get_untracked() {
            let (lo, hi) = self.kind.limits();
            let distance = match self.kind {
                Kind::Gain => 164.,
                Kind::Send => 180.,
                Kind::Pan => 240.,
            };
            let sensitivity = if e.modifiers.shift { 0.2 } else { 1. };
            let delta = f64::from(y - e.page.y.0) * (hi - lo) / distance * sensitivity;
            self.show(initial + delta);
        }
    }
    fn end(&self, e: &ResponderEvent, numeric: bool) {
        if let Some((initial, y)) = self.active.get_untracked() {
            self.active.set(None);
            let value = self.value.get_untracked();
            if (e.page.y.0 - y).abs() < 2. && initial == value {
                let last = self.last_click.get_untracked();
                if (0. ..=400.).contains(&(e.timestamp - last)) {
                    self.last_click.set(f64::NEG_INFINITY);
                    if self.kind == Kind::Pan && numeric {
                        self.pending_numeric.set(true)
                    } else {
                        self.apply(if self.kind == Kind::Send { -90. } else { 0. })
                    }
                } else {
                    self.last_click.set(e.timestamp)
                }
            } else if initial != value {
                (self.commit)(value)
            }
        }
    }
    fn cancel(&self) {
        if let Some((initial, _)) = self.active.get_untracked() {
            self.active.set(None);
            self.show(initial)
        }
    }
    fn control<T: IntoElement>(
        self: &Rc<Self>,
        name: String,
        width: f32,
        height: f32,
        body: T,
        numeric: bool,
    ) -> impl IntoElement + use<T> {
        let p = self.clone();
        let grab = self.clone();
        let drag = self.clone();
        let release = self.clone();
        let cancel = self.clone();
        let keyboard = self.clone();
        let access = self.clone();
        let claim = self.clone();
        let (min, max) = self.kind.limits();
        view()
            .w(px(width))
            .h(px(height))
            .rounded(px(if self.kind == Kind::Gain {
                5.
            } else {
                width / 2.
            }))
            .cursor(Cursor::RowResize)
            .focusable(true)
            .style_with(crate::motion::fast)
            .hover(|s| s.bg(rgba(0xffffff0c)))
            .focus_visible(|s| s.bg(rgba((palette().focus << 8) | 48)))
            .accessible(true)
            .role(AccessibilityRole::Adjustable)
            .label(name)
            .accessibility_value(move || {
                Some(AccessibilityValue {
                    min: Some(min as f32),
                    max: Some(max as f32),
                    now: Some(p.value.get() as f32),
                    text: Some(p.kind.label(p.value.get()).into()),
                })
            })
            .accessibility_actions(
                ["increment", "decrement"]
                    .map(|n| AccessibilityActionDef {
                        name: n.into(),
                        label: None,
                    })
                    .to_vec(),
            )
            .on_accessibility_action(move |n: &str| match n {
                "increment" => access.apply(access.value.get_untracked() + access.kind.step()),
                "decrement" => access.apply(access.value.get_untracked() - access.kind.step()),
                _ => (),
            })
            .on_press(|| {})
            .claim_touches(TouchClaim::on_start().ask(move |request: &ClaimRequest| {
                let y = 6. + (12. - claim.value.get_untracked()) as f32 / 102. * RAIL;
                if claim.kind != Kind::Gain
                    || ((request.event.location.y.0 - y).abs() <= 13.
                        && (17. ..=52.).contains(&request.event.location.x.0))
                {
                    request.claim()
                }
            }))
            .keep_touches(true)
            .on_responder_grant(move |e: &ResponderEvent| grab.start(e))
            .on_responder_move(move |e: &ResponderEvent| drag.drag(e))
            .on_responder_release(move |e: &ResponderEvent| release.end(e, numeric))
            .on_responder_terminate(move |_: &ResponderEvent| cancel.cancel())
            .on_key_down(move |e: &KeyEvent| {
                let value = keyboard.value.get_untracked();
                let step = keyboard.kind.step() * if e.modifiers.shift { 10. } else { 1. };
                match e.key.as_ref() {
                    "ArrowUp" | "ArrowRight" => keyboard.apply(value + step),
                    "ArrowDown" | "ArrowLeft" => keyboard.apply(value - step),
                    "Home" => keyboard.apply(min),
                    "End" => keyboard.apply(max),
                    "Escape" => keyboard.cancel(),
                    "Enter" if numeric => keyboard.pending_numeric.set(true),
                    _ => (),
                }
            })
            .child(body)
    }
    fn readout(self: &Rc<Self>) -> impl IntoElement + use<> {
        let edit = self.clone();
        dynamic(move || {
            if edit.pending_numeric.get() {
                let initial = edit.value.get_untracked();
                let formatted = if edit.kind == Kind::Pan {
                    pan_units(initial).to_string()
                } else {
                    format!("{initial:.1}")
                };
                let s = edit.clone();
                super::inline_editor(formatted, edit.pending_numeric, move |raw| {
                    if let Ok(mut v) = raw.parse::<f64>() {
                        if s.kind == Kind::Pan {
                            v /= if v < 0. { 64. } else { 63. }
                        }
                        s.apply(v);
                    }
                })
                .w(px(50.))
                .h(px(21.))
                .into_element()
            } else {
                let editing = edit.pending_numeric;
                let p = edit.clone();
                readout_button()
                    .label(super::local("Edit volume", "编辑音量"))
                    .cursor(Cursor::Text)
                    .on_press(move |event: &PressEvent| {
                        if event.clicks >= 2 {
                            editing.set(true)
                        }
                    })
                    .on_key_down(move |e: &KeyEvent| {
                        if matches!(e.key.as_ref(), "Enter" | "F2") {
                            editing.set(true)
                        }
                    })
                    .child(
                        text(move || p.kind.label(p.value.get()))
                            .font_family("Cascadia Mono")
                            .text_size(px(9.))
                            .text_color(rgb(palette().text)),
                    )
                    .into_element()
            }
        })
    }
}

fn readout_button() -> nsh_core::element::View {
    let p = palette();
    view()
        .h(px(22.))
        .w(px(33.))
        .px(px(3.))
        .rounded(px(4.))
        .bg(rgb(p.data_control))
        .border_1()
        .border_color(rgb(p.mix_divider))
        .items_center()
        .justify_center()
        .accessible(true)
        .focusable(true)
        .role(AccessibilityRole::Button)
        .style_with(crate::motion::fast)
        .hover(move |s| s.bg(rgb(p.hover)))
        .focus_visible(move |s| s.border_color(rgb(p.focus)))
}
const RAIL: f32 = 164.;
fn rail(value: f64, reading: super::meter::Reading) -> Painter {
    let p = palette();
    let mut draw = Painter::new()
        .fill_color(rgb(p.border))
        .fill_rect(33., 6., 4., RAIL);
    let thumb = 6. + ((12. - value.clamp(-90., 12.)) / 102.) as f32 * RAIL;
    draw = draw
        .fill_color(rgb(p.action))
        .fill_rect(33., thumb, 4., 170. - thumb);
    for db in [12., 0., -12., -30., -60., -90.] {
        let y = 6. + (12. - db) / 102. * RAIL;
        let label = if db == 12. {
            "+12".into()
        } else if db == -90. {
            "−∞".into()
        } else {
            format!("{db:.0}")
        };
        draw = draw
            .fill_color(rgb(p.muted))
            .font("6.5px Cascadia Mono")
            .fill_text(&label, 1., y + 2.)
            .fill_rect(18., y, 5., 1.);
    }
    draw = draw
        .begin_path()
        .round_rect(
            bounds(point(px(20.), px(thumb - 5.)), size(px(30.), px(14.))),
            px(3.),
        )
        .fill_color(rgba(0x17192429))
        .fill()
        .begin_path()
        .round_rect(
            bounds(point(px(21.), px(thumb - 6.)), size(px(28.), px(13.))),
            px(2.),
        )
        .fill_color(rgb(p.mix_edge))
        .fill()
        .begin_path()
        .round_rect(
            bounds(point(px(22.), px(thumb - 5.)), size(px(26.), px(11.))),
            px(2.),
        )
        .fill_color(rgb(p.raised))
        .fill()
        .fill_color(rgb(p.text))
        .fill_rect(22., thumb - 1., 27., 2.);
    draw = draw
        .begin_path()
        .round_rect(
            bounds(point(px(77.), px(5.)), size(px(16.), px(RAIL + 2.))),
            px(5.),
        )
        .fill_color(rgb(p.meter_well))
        .fill()
        .stroke_color(rgb(p.mix_edge))
        .line_width(1.)
        .stroke();
    for (i, db) in reading.bars.into_iter().enumerate() {
        let x = 79. + i as f32 * 6.;
        let fraction = (1. + db / 90.).clamp(0., 1.);
        draw = draw
            .fill_color(rgb(p.meter_well))
            .fill_rect(x, 7., 5., RAIL - 2.);
        for segment in 0..41 {
            let level = (segment + 1) as f32 / 41.;
            if level > fraction {
                break;
            }
            let color = if level >= 0.99 {
                p.record
            } else if level >= 0.90 {
                p.warning
            } else {
                p.meter
            };
            draw = draw
                .fill_color(rgb(color))
                .fill_rect(x, 170. - level * RAIL, 5., 3.5);
        }
        if reading.peaks[i] > -90. {
            let y = 6. + (-reading.peaks[i] / 90.).clamp(0., 1.) * RAIL;
            draw = draw.fill_color(rgb(p.warning)).fill_rect(x, y, 5., 1.6)
        }
    }
    for db in [0., -6., -12., -24., -48., -90.] {
        let y = 8. + (-db / 90.) * RAIL;
        let label = if db == -90. {
            "−∞".into()
        } else {
            format!("{db:.0}")
        };
        draw = draw
            .fill_color(rgb(p.muted))
            .font("6.5px Cascadia Mono")
            .fill_text(&label, 60., y + 1.)
            .fill_rect(71., y, 4., 0.8)
    }
    if reading.clipped {
        draw = draw.fill_color(rgb(p.record)).fill_rect(79., 1., 11., 2.)
    }
    draw
}
pub fn fader(
    name: String,
    value: f64,
    preview: impl Fn(f64) + 'static,
    commit: impl Fn(f64) + 'static,
    meters: impl Fn() -> (f32, f32, bool) + 'static,
) -> impl IntoElement {
    let param = Parameter::new(Kind::Gain, value, preview, commit);
    let v = param.value;
    let (reading, reset) = super::meter::display(meters);
    let draw = dynamic(move || canvas(rail(v.get(), reading.get())).w(px(94.)).h(px(177.)));
    let peak = readout_button()
        .cursor_pointer()
        .label(super::local("Reset peak", "重置峰值"))
        .on_press(reset)
        .child(
            text(move || {
                let r = reading.get();
                let peak = r.peaks[0].max(r.peaks[1]);
                if peak <= -90. {
                    "−∞".into()
                } else {
                    format!("{peak:.1}")
                }
            })
            .font_family("Cascadia Mono")
            .text_size(px(9.))
            .text_color(move || {
                rgb(if reading.get().clipped {
                    palette().record
                } else {
                    palette().muted
                })
            }),
        );
    view()
        .items_center()
        .gap_1()
        .child(
            view()
                .w_full()
                .flex_row()
                .justify_between()
                .child(view().ml(px(12.)).child(param.readout()))
                .child(peak),
        )
        .child(param.control(name, 94., 177., draw, true))
}

fn dial(value: f64, min: f64, max: f64, size: f32, color: u32) -> Painter {
    let p = palette();
    let mid = size / 2.;
    let r = if min == -1. { mid * 0.74 } else { mid - 2. };
    let angle = -std::f32::consts::PI * 1.25
        + std::f32::consts::PI * 1.5 * ((value - min) / (max - min)).clamp(0., 1.) as f32;
    let start = if min == -1. {
        -std::f32::consts::FRAC_PI_2
    } else {
        -std::f32::consts::PI * 1.25
    };
    let ring = if min == -1. { mid - 3. } else { r };
    Painter::new()
        .begin_path()
        .arc(
            mid,
            mid,
            ring,
            -std::f32::consts::PI * 1.25,
            std::f32::consts::PI / 4.,
        )
        .line_width(1.)
        .stroke_color(rgb(p.subtle))
        .stroke()
        .begin_path()
        .arc(mid, mid + 1.5, r + 0.75, 0., std::f32::consts::TAU)
        .fill_color(rgba(0x15192825))
        .fill()
        .begin_path()
        .arc(mid, mid, r, 0., std::f32::consts::TAU)
        .fill_color(rgb(p.raised))
        .fill()
        .begin_path()
        .arc(mid, mid, r, 0., std::f32::consts::TAU)
        .line_width(1.)
        .stroke_color(rgb(p.border))
        .stroke()
        .begin_path()
        .arc(mid, mid, ring, start.min(angle), start.max(angle))
        .line_width(2.)
        .stroke_color(rgb(color))
        .stroke()
        .begin_path()
        .move_to(mid + r * 0.49 * angle.cos(), mid + r * 0.49 * angle.sin())
        .line_to(mid + (r - 2.) * angle.cos(), mid + (r - 2.) * angle.sin())
        .line_width(2.)
        .stroke_color(rgb(p.text))
        .stroke()
}
pub fn pan(
    name: String,
    value: f64,
    preview: impl Fn(f64) + 'static,
    commit: impl Fn(f64) + 'static,
) -> impl IntoElement {
    let param = Parameter::new(Kind::Pan, value, preview, commit);
    let v = param.value;
    let draw = dynamic(move || {
        canvas(dial(v.get(), -1., 1., 53., palette().pan))
            .w(px(53.))
            .h(px(53.))
    });
    let editing = param.pending_numeric;
    let editor = param.clone();
    view()
        .h(px(60.))
        .justify_center()
        .items_center()
        .child(param.control(name, 53., 53., draw, true))
        .child(when(
            move || editing.get(),
            move || view().absolute().bottom(px(3.)).child(editor.readout()),
        ))
}
pub fn compact_pan(
    name: String,
    value: f64,
    preview: impl Fn(f64) + 'static,
    commit: impl Fn(f64) + 'static,
) -> impl IntoElement {
    let param = Parameter::new(Kind::Pan, value, preview, commit);
    let v = param.value;
    let dial = dynamic(move || {
        canvas(dial(v.get(), -1., 1., 23., palette().pan))
            .w(px(23.))
            .h(px(23.))
    });
    param.control(name, 23., 23., dial, false)
}
pub fn send_level(
    name: String,
    value: f64,
    color: u32,
    preview: impl Fn(f64) + 'static,
    commit: impl Fn(f64) + 'static,
) -> impl IntoElement {
    let param = Parameter::new(Kind::Send, value, preview, commit);
    let v = param.value;
    let draw = dynamic(move || {
        canvas(dial(v.get(), -90., 12., 22., color))
            .w(px(22.))
            .h(px(22.))
    });
    let label = name.clone();
    view()
        .tooltip(crate::feedback::tip(text(move || {
            format!("{label} · {:+.1} dB", v.get())
        })))
        .child(param.control(name, 22., 22., draw, false))
}
