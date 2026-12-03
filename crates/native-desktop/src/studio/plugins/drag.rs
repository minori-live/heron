use super::*;
use nsh_core::element::{ElementRef, element_ref};
use std::cell::RefCell;

#[derive(Clone)]
struct Target {
    channel: String,
    before: Option<String>,
    after: Option<String>,
    element: ElementRef,
}

struct MeasuredTarget {
    index: usize,
    frame: Bounds<Points>,
}

#[derive(Clone)]
pub(crate) struct InsertDrag {
    targets: Rc<RefCell<Vec<Target>>>,
    bounds: Rc<RefCell<Vec<MeasuredTarget>>>,
    hover: Signal<Option<(usize, bool)>>,
}

impl InsertDrag {
    pub(crate) fn new() -> Self {
        Self {
            targets: Default::default(),
            bounds: Default::default(),
            hover: signal(None),
        }
    }

    pub(super) fn row(
        &self,
        channel: &str,
        before: Option<&str>,
        after: Option<&str>,
        body: AnyElement,
    ) -> AnyElement {
        let element = element_ref();
        let mut targets = self.targets.borrow_mut();
        let index = targets.len();
        targets.push(Target {
            channel: channel.into(),
            before: before.map(str::to_owned),
            after: after.map(str::to_owned),
            element,
        });
        let hover = self.hover;
        let line = move |lower| {
            move || {
                if hover.get() == Some((index, lower)) {
                    rgb(heron_native_ui::palette().action).into()
                } else {
                    AdaptiveColor::TRANSPARENT
                }
            }
        };
        view()
            .element_ref(&element)
            .border_t_1()
            .border_t_color(line(false))
            .border_b_1()
            .border_b_color(line(true))
            .child(body)
            .into_element()
    }

    async fn measure(&self) {
        let measurements = self
            .targets
            .borrow()
            .iter()
            .map(|t| t.element.measure())
            .collect::<Vec<_>>();
        let mut bounds = Vec::new();
        for (index, measurement) in measurements.into_iter().enumerate() {
            if let Some(m) = measurement.await {
                bounds.push(MeasuredTarget {
                    index,
                    frame: Bounds::new(m.page, m.frame.size),
                });
            }
        }
        self.bounds.replace(bounds);
    }

    fn hit(&self, x: f32, y: f32) -> Option<(usize, bool)> {
        let pointer = Point::new(px(x), px(y));
        self.bounds.borrow().iter().find_map(|target| {
            target
                .frame
                .contains(&pointer)
                .then_some((target.index, pointer.y >= target.frame.center().y))
        })
    }

    pub(super) fn grip(&self, session: Rc<Session>, id: String, name: &str) -> AnyElement {
        let start = self.clone();
        let moving = self.clone();
        let finish = self.clone();
        let hover = self.hover;
        let tasks = session.tasks;
        view()
            .w(px(9.))
            .h(px(22.))
            .items_center()
            .justify_center()
            .accessible(true)
            .label(format!("{} {name}", crate::i18n::message("Move")))
            .claim_touches(TouchClaim::on_start())
            .keep_touches(true)
            .on_responder_grant(move |_: &ResponderEvent| {
                let start = start.clone();
                tasks.spawn(async move { start.measure().await });
            })
            .on_responder_move(move |event: &ResponderEvent| {
                hover.set(moving.hit(event.page.x.0, event.page.y.0));
            })
            .on_responder_release(move |event: &ResponderEvent| {
                hover.set(None);
                let Some((index, lower)) = finish.hit(event.page.x.0, event.page.y.0) else {
                    return;
                };
                let targets = finish.targets.borrow();
                let t = &targets[index];
                if t.before.as_ref() == Some(&id) {
                    return;
                }
                let before = if lower {
                    t.after.clone()
                } else {
                    t.before.clone()
                };
                if before.as_ref() != Some(&id) {
                    session.edit(Edit::MoveInsert {
                        id: id.clone(),
                        target: t.channel.clone(),
                        before,
                    });
                }
            })
            .on_responder_terminate(move |_: &ResponderEvent| hover.set(None))
            .child(
                text("⠿")
                    .text_size(px(10.))
                    .text_color(rgb(heron_native_ui::palette().muted)),
            )
            .into_element()
    }
}
