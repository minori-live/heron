use super::{
    Controller,
    model::Input,
    transforms::{BUILTINS, Curve, LINEAR, NORMAL, Point, Profile, Segment, Shape},
};
use crate::{
    app::action,
    i18n::{caption, formatted, message},
};
use nsh_core::{element::input, prelude::*};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
struct SegmentRow {
    x0: Signal<String>,
    x1: Signal<String>,
    y0: Signal<String>,
    y1: Signal<String>,
    amount: Signal<String>,
    kind: Signal<Curve>,
}
impl SegmentRow {
    fn new(s: Segment) -> Self {
        Self {
            x0: signal(s.input_start.to_string()),
            x1: signal(s.input_end.to_string()),
            y0: signal(s.output_start.to_string()),
            y1: signal(s.output_end.to_string()),
            amount: signal(s.amount.map(|v| v.to_string()).unwrap_or_default()),
            kind: signal(s.kind),
        }
    }
    fn read(self) -> Option<Segment> {
        let a = self.amount.get();
        Some(Segment {
            input_start: self.x0.get().parse().ok()?,
            input_end: self.x1.get().parse().ok()?,
            output_start: self.y0.get().parse().ok()?,
            output_end: self.y1.get().parse().ok()?,
            kind: self.kind.get(),
            amount: if a.trim().is_empty() {
                None
            } else {
                Some(a.parse().ok()?)
            },
        })
    }
}
#[derive(Clone, Copy, PartialEq)]
struct RateRow {
    rate: Signal<String>,
    multiplier: Signal<String>,
}
impl RateRow {
    fn new(p: Point) -> Self {
        Self {
            rate: signal(p.events_per_second.to_string()),
            multiplier: signal(p.multiplier.to_string()),
        }
    }
    fn read(self) -> Option<Point> {
        Some(Point {
            events_per_second: self.rate.get().parse().ok()?,
            multiplier: self.multiplier.get().parse().ok()?,
        })
    }
}
#[derive(Clone, Copy)]
enum Draft {
    Absolute(Signal<Vec<SegmentRow>>),
    Relative {
        step: Signal<String>,
        rate: Signal<Vec<RateRow>>,
    },
}
impl Draft {
    fn new(shape: Shape) -> Self {
        match shape {
            Shape::Absolute { segments } => {
                Self::Absolute(signal(segments.into_iter().map(SegmentRow::new).collect()))
            }
            Shape::Relative {
                base_step,
                acceleration,
            } => Self::Relative {
                step: signal(base_step.to_string()),
                rate: signal(acceleration.into_iter().map(RateRow::new).collect()),
            },
        }
    }
    fn read(self) -> Option<Shape> {
        let mut shape = match self {
            Self::Absolute(rows) => Shape::Absolute {
                segments: rows
                    .get()
                    .into_iter()
                    .map(SegmentRow::read)
                    .collect::<Option<_>>()?,
            },
            Self::Relative { step, rate } => Shape::Relative {
                base_step: step.get().parse().ok()?,
                acceleration: rate
                    .get()
                    .into_iter()
                    .map(RateRow::read)
                    .collect::<Option<_>>()?,
            },
        };
        shape.validate().then_some(shape)
    }
}
fn field(label: &'static str, value: Signal<String>, width: f32) -> impl IntoElement {
    view().items_center().gap_1().child(caption(label)).child(
        input()
            .label(message(label))
            .w(px(width))
            .bg(rgb(0x344354))
            .value(value)
            .on_change(move |v: &str| value.set(v.to_owned())),
    )
}
fn absolute(rows: Signal<Vec<SegmentRow>>) -> impl IntoElement {
    let owner = Owner::current();
    dynamic(move || {
        let source = rows.get();
        let mut layout = view().gap_1();
        let count = source.len();
        for (i, r) in source.into_iter().enumerate() {
            let mut kinds = view().flex_row().gap_1();
            for (kind, title) in [
                (Curve::Linear, "Linear"),
                (Curve::Smooth, "S-curve"),
                (Curve::Step, "Step"),
                (Curve::Exponential, "Exponential"),
                (Curve::Logarithmic, "Logarithmic"),
            ] {
                kinds = kinds.child(dynamic(move || {
                    action(
                        if r.kind.get() == kind {
                            format!("✓ {}", message(title))
                        } else {
                            message(title)
                        },
                        move || r.kind.set(kind),
                    )
                }));
            }
            let remove = (count > 1).then(|| {
                action("Remove segment", move || {
                    rows.update(|v| {
                        let old = v.remove(i);
                        if i > 0 {
                            v[i - 1].x1.set(old.x1.get_untracked());
                        } else {
                            v[0].x0.set(old.x0.get_untracked());
                        }
                    })
                })
            });
            layout = layout
                .child(
                    view()
                        .flex_row()
                        .gap_1()
                        .items_center()
                        .child(field("Input start", r.x0, 66.))
                        .child(field("Input end", r.x1, 66.))
                        .child(field("Output start", r.y0, 66.))
                        .child(field("Output end", r.y1, 66.))
                        .child(field("Curvature", r.amount, 66.))
                        .child(remove),
                )
                .child(kinds);
        }
        layout.child(action("Add segment", move || {
            let Some(last) = rows.get_untracked().last().copied() else {
                return;
            };
            let Some(mut s) = last.read() else {
                return;
            };
            let mid = (s.input_start + s.input_end) / 2.;
            let y = (s.output_start + s.output_end) / 2.;
            last.x1.set(mid.to_string());
            last.y1.set(y.to_string());
            s.input_start = mid;
            s.output_start = y;
            let row = owner.run(|| SegmentRow::new(s));
            rows.update(|v| v.push(row));
        }))
    })
}
fn relative(step: Signal<String>, rate: Signal<Vec<RateRow>>) -> impl IntoElement {
    let owner = Owner::current();
    view()
        .gap_1()
        .child(field("Base step", step, 120.))
        .child(dynamic(move || {
            let mut layout = view().gap_1();
            for (i, r) in rate.get().into_iter().enumerate() {
                layout = layout.child(
                    view()
                        .flex_row()
                        .gap_1()
                        .items_center()
                        .child(field("Events per second", r.rate, 95.))
                        .child(field("Multiplier", r.multiplier, 85.))
                        .child(action("Remove point", move || {
                            rate.update(|v| {
                                v.remove(i);
                            })
                        })),
                );
            }
            layout.child(action("Add acceleration point", move || {
                let next = rate
                    .get_untracked()
                    .iter()
                    .filter_map(|r| r.rate.get_untracked().parse::<f64>().ok())
                    .reduce(f64::max)
                    .map_or(0., |v| v + 10.);
                let row = owner.run(|| {
                    RateRow::new(Point {
                        events_per_second: next,
                        multiplier: 1.,
                    })
                });
                rate.update(|v| v.push(row));
            }))
        }))
}
fn preview(shape: &Shape) -> impl IntoElement {
    const W: f32 = 350.;
    const H: f32 = 76.;
    let mut line = Painter::new()
        .stroke_color(rgb(0x85dccc))
        .line_width(2.)
        .begin_path();
    for cc in 0..=127 {
        let x = W * f32::from(cc) / 127.;
        let y = H * (1. - shape.absolute(cc).unwrap_or_default() as f32);
        line = if cc == 0 {
            line.move_to(x, y)
        } else {
            line.line_to(x, y)
        };
    }
    canvas(line.stroke()).w(px(W)).h(px(H)).bg(rgb(0x253644))
}
fn form(
    c: Rc<Controller>,
    open: Signal<Option<Profile>>,
    selected: Signal<String>,
    profile: Profile,
) -> impl IntoElement {
    let name = signal(profile.name);
    let draft = Draft::new(profile.shape);
    let fields = match draft {
        Draft::Absolute(rows) => absolute(rows).into_element(),
        Draft::Relative { step, rate } => relative(step, rate).into_element(),
    };
    view()
        .gap_1()
        .child(field("Profile name", name, 200.))
        .child(fields)
        .child(dynamic(move || match draft.read() {
            Some(s @ Shape::Absolute { .. }) => Some(preview(&s).into_element()),
            Some(Shape::Relative { .. }) => None,
            None => Some(caption("Check the profile values").into_element()),
        }))
        .child(
            view()
                .flex_row()
                .gap_1()
                .child(action("Save profile", move || {
                    let Some(shape) = draft.read() else {
                        c.studio.status.set(message("Check the profile values"));
                        return;
                    };
                    let mut prefs = (*c.prefs.get_untracked()).clone();
                    prefs.transform_profiles.retain(|p| p.id != profile.id);
                    prefs.transform_profiles.push(Profile {
                        id: profile.id.clone(),
                        name: name.get_untracked().trim().to_owned(),
                        shape,
                    });
                    match c.save(prefs) {
                        Ok(()) => {
                            selected.set(profile.id.clone());
                            open.set(None);
                        }
                        Err(e) => c.studio.status.set(e),
                    }
                }))
                .child(action("Cancel", move || open.set(None))),
        )
}
pub(super) fn panel(
    c: Rc<Controller>,
    selected: Signal<String>,
    mode: Signal<Input>,
) -> impl IntoElement {
    let open = signal(None::<Profile>);
    let prefs = c.prefs.get();
    let choice = selected.get();
    let id = if choice.is_empty() {
        if mode.get() == Input::Absolute {
            LINEAR
        } else {
            NORMAL
        }
    } else {
        &choice
    };
    let Some(p) = prefs.profiles().find(|p| p.id == id).cloned() else {
        return view();
    };
    let mut buttons = view().flex_row().gap_1();
    let duplicate = p.clone();
    let new = c.clone();
    buttons = buttons.child(action("Duplicate profile", move || {
        let mut d = duplicate.clone();
        d.id = loop {
            let id = new.studio.next_operation();
            if !new.prefs.get_untracked().profiles().any(|p| p.id == id) {
                break id;
            }
        };
        d.name = formatted("{name} copy", &[("name", d.name)]);
        open.set(Some(d));
    }));
    if !BUILTINS.iter().any(|builtin| builtin.id == p.id) {
        let edit = p.clone();
        let remove = c.clone();
        buttons = buttons
            .child(action("Edit profile", move || open.set(Some(edit.clone()))))
            .child(action("Delete profile", move || {
                let mut prefs = (*remove.prefs.get_untracked()).clone();
                if prefs
                    .bindings
                    .iter()
                    .any(|b| b.transform_profile_id.as_ref() == Some(&p.id))
                {
                    remove.studio.status.set(message("This profile is in use"));
                    return;
                }
                prefs.transform_profiles.retain(|item| item.id != p.id);
                match remove.save(prefs) {
                    Ok(()) => selected.set(String::new()),
                    Err(e) => remove.studio.status.set(e),
                }
            }));
    }
    view().gap_1().child(buttons).child(dynamic(move || {
        open.get().map(|p| form(c.clone(), open, selected, p))
    }))
}
