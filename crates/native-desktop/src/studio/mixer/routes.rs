use super::{Snapshot, message, surface};
use crate::plugin_routing::Sources;
use heron_project_document::bus_lane;
use nsh_core::prelude::*;
use std::rc::Rc;

fn lane_name(first: u16, stereo: bool) -> String {
    if stereo {
        format!("BUS {first}–{}", first + 1)
    } else {
        format!("BUS {first}")
    }
}
pub(in crate::studio) fn route_label(state: &Snapshot, target: &str, stereo: bool) -> String {
    let ch = state.channels.iter().find(|c| c.id == target);
    if let Some(first) = bus_lane(target).or_else(|| ch.and_then(|c| c.input_bus)) {
        return lane_name(first, stereo);
    }
    ch.map(|c| c.name.clone()).unwrap_or_else(|| target.into())
}
struct Destination {
    key: String,
    name: String,
    lane: Option<u16>,
}
#[derive(Clone, Default)]
pub(in crate::studio) struct Routes {
    outputs: Vec<(String, String)>,
    blocked: std::collections::BTreeSet<u16>,
    used: std::collections::BTreeSet<(String, bool)>,
}
fn destination(state: &Snapshot, id: &str) -> (Option<u16>, bool) {
    let ch = state.channels.iter().find(|c| c.id == id);
    (
        bus_lane(id).or_else(|| ch.and_then(|c| c.input_bus)),
        ch.is_some_and(|c| c.kind == "output"),
    )
}
pub(in crate::studio) fn route_choices(
    state: &Snapshot,
    source: &str,
    send: Option<&str>,
) -> Routes {
    let graph = Sources::studio(state);
    let mut choices = Routes::default();
    for ch in &state.channels {
        let allowed = graph.can_connect(source, &ch.id);
        if ch.kind == "output" && allowed {
            choices.outputs.push((ch.id.clone(), ch.name.clone()));
        }
        if !allowed && let Some(lane) = ch.input_bus {
            choices
                .blocked
                .extend(lane..=lane + u16::from(ch.bus_stereo));
        }
    }
    if let Some(own) = send {
        for send in state
            .sends
            .iter()
            .filter(|s| s.source == source && s.id != own)
        {
            let (lane, output) = destination(state, &send.target);
            choices.used.insert((
                lane.map_or_else(|| send.target.clone(), |n| format!("bus:{n}")),
                state
                    .route_formats
                    .sends
                    .get(&send.id)
                    .copied()
                    .unwrap_or(output),
            ));
        }
    }
    choices
}
pub(super) fn aux_inputs(state: &Snapshot, id: &str) -> Routes {
    let graph = Sources::studio(state);
    let mut result = Routes::default();
    let mut block = |src: &str, target: &str, stereo: bool| {
        if !graph.can_connect(src, id)
            && let Some(first) = destination(state, target).0
        {
            result.blocked.extend(first..=first + u16::from(stereo))
        }
    };
    for ch in &state.channels {
        if let Some(target) = &ch.output_id {
            block(
                &ch.id,
                target,
                state
                    .route_formats
                    .outputs
                    .get(&ch.id)
                    .copied()
                    .unwrap_or(false),
            )
        }
    }
    for s in &state.sends {
        block(
            &s.source,
            &s.target,
            state
                .route_formats
                .sends
                .get(&s.id)
                .copied()
                .unwrap_or(false),
        )
    }
    result
}
const BUS_COUNT: u16 = 256;
const LANES_PER_GROUP: u16 = 16;

impl Routes {
    fn destinations(&self, stereo: bool) -> Vec<Destination> {
        let outputs = self.outputs.iter().map(|(key, name)| Destination {
            key: key.clone(),
            name: name.clone(),
            lane: None,
        });
        let buses = (1..=BUS_COUNT - u16::from(stereo))
            .filter(|first| {
                !self.blocked.contains(first) && (!stereo || !self.blocked.contains(&(first + 1)))
            })
            .map(|first| Destination {
                key: format!("bus:{first}"),
                name: lane_name(first, stereo),
                lane: Some(first),
            });

        outputs
            .chain(buses)
            .filter(|destination| !self.used.contains(&(destination.key.clone(), stereo)))
            .collect()
    }

    pub(in crate::studio) fn menu(&self, select: impl Fn(String, bool) + 'static) -> AnyElement {
        let routes = Rc::new(self.clone());
        let select: Rc<dyn Fn(String, bool)> = Rc::new(select);
        let mut menu = view().gap_1();
        for (stereo, label) in [(false, "Mono"), (true, "Stereo")] {
            let routes = Rc::clone(&routes);
            let select = Rc::clone(&select);
            menu = menu.child(surface::menu_slot(message(label), move || {
                DestinationList {
                    entries: routes.destinations(stereo),
                    stereo,
                    select: Rc::clone(&select),
                }
                .view()
            }));
        }
        menu.into_element()
    }
}

struct DestinationList {
    entries: Vec<Destination>,
    stereo: bool,
    select: Rc<dyn Fn(String, bool)>,
}

impl DestinationList {
    fn view(self) -> AnyElement {
        let list = Rc::new(self);
        let query = signal(String::new());
        view()
            .gap_1()
            .child(
                nsh_core::element::input()
                    .h(px(25.))
                    .placeholder(message("Search destinations"))
                    .on_change(move |text: &str| query.set(text.into())),
            )
            .child(
                scroll()
                    .max_h(px(292.))
                    .child(dynamic(move || list.rows(&query.get().to_lowercase()))),
            )
            .into_element()
    }

    fn rows(self: &Rc<Self>, search: &str) -> AnyElement {
        let mut rows = view().gap_1();
        if !search.is_empty() {
            for entry in self
                .entries
                .iter()
                .filter(|entry| entry.name.to_lowercase().contains(search))
            {
                rows = rows.child(self.item(entry));
            }
            return rows.into_element();
        }

        for output in self.entries.iter().filter(|entry| entry.lane.is_none()) {
            rows = rows.child(self.item(output));
        }
        let last_lane = BUS_COUNT - u16::from(self.stereo);
        for first in (1..=last_lane).step_by(usize::from(LANES_PER_GROUP)) {
            let last = (first + LANES_PER_GROUP - 1).min(last_lane);
            if let Some(group) = self.bus_group(first, last) {
                rows = rows.child(group);
            }
        }
        rows.into_element()
    }

    fn bus_group(self: &Rc<Self>, first: u16, last: u16) -> Option<AnyElement> {
        let in_group = move |entry: &Destination| {
            entry
                .lane
                .is_some_and(|lane| (first..=last).contains(&lane))
        };
        if !self.entries.iter().any(in_group) {
            return None;
        }
        let list = Rc::clone(self);
        Some(
            surface::menu_slot(format!("BUS {first}–{last}"), move || {
                let mut rows = view().gap_1();
                for entry in list.entries.iter().filter(|entry| in_group(entry)) {
                    rows = rows.child(list.item(entry));
                }
                scroll().max_h(px(292.)).child(rows).into_element()
            })
            .into_element(),
        )
    }

    fn item(&self, destination: &Destination) -> AnyElement {
        let select = Rc::clone(&self.select);
        let key = destination.key.clone();
        let stereo = self.stereo;
        surface::slot(destination.name.clone(), move || {
            select(key.clone(), stereo)
        })
        .into_element()
    }
}
