use crate::palette;
use nsh_core::{AccessibilityActionDef, AccessibilityValue, prelude::*};
use std::rc::Rc;

fn width(viewport: f32) -> f32 {
    let w = viewport.round();
    if w < 1279. {
        112.
    } else {
        (w * 0.1).clamp(112., 148.)
    }
}
fn snapped(v: f64) -> f64 {
    (v.clamp(-90., 12.) * 10.).round() / 10.
}
fn gain_at(x: f32, w: f32) -> f64 {
    snapped(-90. + 102. * f64::from(((x - 3.5) / (w - 7.)).clamp(0., 1.)))
}
fn label(db: f64) -> String {
    if db <= -90. {
        "−∞ dB".into()
    } else {
        format!("{db:.1} dB")
    }
}
fn color(a: u32, b: u32, t: f32) -> u32 {
    let component = |shift: u32| {
        let l = ((a >> shift) & 255) as f32;
        let r = ((b >> shift) & 255) as f32;
        (l + (r - l) * t).round() as u32
    };
    component(16) << 16 | component(8) << 8 | component(0)
}

fn rail(db: f64, linear: f32, w: f32) -> Painter {
    let p = palette();
    let level = (1. + 20. * linear.max(1e-6).log10() / 60.).clamp(0., 1.);
    let mut paint = Painter::new()
        .fill_color(rgb(p.strong))
        .fill_rect(0., 2., w, 11.);
    for x in 1..(w as u32) - 1 {
        let f = x as f32 / w;
        let live = if f < 0.74 {
            p.daw_meter_safe
        } else if f < 0.86 {
            color(p.daw_meter_safe, p.daw_meter_warning, (f - 0.74) / 0.12)
        } else {
            color(p.daw_meter_warning, p.daw_meter_clip, (f - 0.86) / 0.14)
        };
        let ink = if f <= level {
            live
        } else {
            color(live, p.daw_meter_well, 0.90)
        };
        paint = paint.fill_color(rgb(ink)).fill_rect(x as f32, 3., 1., 9.);
    }
    let x = (((db + 90.) / 102.).clamp(0., 1.) as f32 * (w - 7.)).round();
    paint
        .fill_color(rgb(p.strong))
        .fill_rect(x, 0., 7., 15.)
        .fill_color(rgb(p.daw_hover))
        .fill_rect(x + 1., 1., 5., 13.)
        .fill_color(rgb(p.daw_text))
        .fill_rect(x + 3., 1., 1., 13.)
}
/// Project master strip shown in both workspace top bars. A cancelled drag
/// restores the audio preview to the committed value without a document edit.
pub fn gain(
    viewport: Signal<f32>,
    name: String,
    value: impl Fn() -> f64 + 'static,
    meter: impl Fn() -> f32 + 'static,
    preview: impl Fn(f64) + 'static,
    commit: impl Fn(f64) + 'static,
) -> impl IntoElement {
    let draft = signal(None::<f64>);
    let original = signal(0.);
    let last_click = signal(f64::NEG_INFINITY);
    let value = Rc::new(value);
    let displayed = {
        let value = value.clone();
        Rc::new(move || draft.get().unwrap_or_else(|| value()))
    };
    let preview = Rc::new(preview);
    let commit = Rc::new(commit);
    let show = {
        let preview = preview.clone();
        Rc::new(move |x: f32| {
            let next = gain_at(x, width(viewport.get_untracked()));
            if draft.get_untracked() != Some(next) {
                draft.set(Some(next));
                preview(next);
            }
        })
    };
    let start = value.clone();
    let press = show.clone();
    let drag = show;
    let active = displayed.clone();
    let description = displayed.clone();
    let end = commit.clone();
    let cancel = {
        let preview = preview.clone();
        move || {
            if draft.get_untracked().is_some() {
                draft.set(None);
                preview(original.get_untracked());
            }
        }
    };
    let cancel_key = cancel.clone();
    let reading = crate::strip::master_meter(meter);
    let apply = Rc::new(move |db: f64| {
        let db = snapped(db);
        if db != value() {
            preview(db);
            commit(db);
        }
    });
    let key = apply.clone();
    let button = apply;
    let keyboard = displayed.clone();
    let access = displayed.clone();
    view()
        .w(move || px(width(viewport.get())))
        .h(px(15.))
        .flex_shrink_0()
        .cursor(Cursor::ColResize)
        .style_with(crate::motion::fast)
        .hover(|s| s.bg(rgba(0xffffff1a)))
        .focus_visible(|s| s.bg(rgb(palette().focus)))
        .accessible(true)
        .role(AccessibilityRole::Adjustable)
        .label(name)
        .accessibility_value(move || {
            Some(AccessibilityValue {
                min: Some(-90.),
                max: Some(12.),
                now: Some(active() as f32),
                text: Some(label(active()).into()),
            })
        })
        .accessibility_actions(
            ["increment", "decrement"]
                .map(|name| AccessibilityActionDef {
                    name: name.into(),
                    label: None,
                })
                .to_vec(),
        )
        .on_accessibility_action(move |s: &str| match s {
            "increment" => button(access() + 0.1),
            "decrement" => button(access() - 0.1),
            _ => (),
        })
        .tooltip(crate::feedback::tip(text(move || label(description()))))
        .focusable(true)
        .on_press(|| {})
        .claim_touches(TouchClaim::on_start().ask(|r: &ClaimRequest| r.claim()))
        .keep_touches(true)
        .on_responder_grant(move |e: &ResponderEvent| {
            original.set(start());
            press(e.location.x.0);
        })
        .on_responder_move(move |e: &ResponderEvent| {
            if draft.get_untracked().is_some() {
                drag(e.location.x.0);
            }
        })
        .on_responder_release(move |e: &ResponderEvent| {
            if let Some(db) = draft.get_untracked() {
                let is_click = e.gesture.delta.x.0.abs() < 2.;
                let reset =
                    is_click && (0. ..=400.).contains(&(e.timestamp - last_click.get_untracked()));
                last_click.set(if is_click && !reset {
                    e.timestamp
                } else {
                    f64::NEG_INFINITY
                });
                let db = if reset { 0. } else { db };
                if reset || original.get_untracked() != db {
                    end(db);
                }
                draft.set(None);
            }
        })
        .on_responder_terminate(move |_: &ResponderEvent| cancel())
        .on_key_down(move |e: &KeyEvent| match e.key.as_ref() {
            "ArrowLeft" | "ArrowDown" => key(keyboard() - 0.1),
            "ArrowRight" | "ArrowUp" => key(keyboard() + 0.1),
            "Home" => key(-90.),
            "End" => key(12.),
            "Escape" => cancel_key(),
            _ => (),
        })
        .child(dynamic(move || {
            canvas(rail(displayed(), reading(), width(viewport.get())))
                .w(px(width(viewport.get())))
                .h(px(15.))
        }))
}
