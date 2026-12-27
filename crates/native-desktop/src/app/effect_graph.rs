use super::dialog;
use crate::{
    audio::AudioSession,
    i18n::{caption, formatted, message},
};
use heron_dsp_runtime::protocol::{
    CompiledAudioGraphSnapshot as Snapshot, CompiledGraphEdgeKind, CompiledGraphNode,
    CompiledGraphNodeKind as Kind, CompiledGraphPluginState, CompiledGraphSignalWidth,
    ControlCommand, ControlResult,
};
use heron_native_ui::{
    icons::{Icon, glyph},
    palette,
};
use nsh_core::prelude::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

#[derive(Clone, PartialEq)]
enum State {
    Loading,
    Empty,
    Ready(Rc<Snapshot>),
    Error(String),
}

pub(super) fn overlay(
    audio: Arc<AudioSession>,
    dismiss: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let state = signal(State::Loading);
    let camera = signal((0f32, 0f32, 1f32));
    let refresh = Rc::new(tokio::sync::Notify::new());
    let request = refresh.clone();
    // NSH ties the polling task to the dialog's reactive owner.
    spawn(async move {
        loop {
            let next = match audio.request(ControlCommand::CompiledGraphSnapshot).await {
                Ok(ControlResult::CompiledGraphSnapshot { snapshot: Some(s) }) => {
                    State::Ready(Rc::new(s))
                }
                Ok(ControlResult::CompiledGraphSnapshot { snapshot: None }) => State::Empty,
                Ok(_) => State::Error(message("Unexpected audio engine response")),
                Err(e) => State::Error(e),
            };
            if !state.with_untracked(|current| current == &next) {
                state.set(next);
            }
            tokio::select! {
                _ = timer(Duration::from_secs(1)) => {},
                _ = request.notified() => {}
            }
        }
    });
    let ready = computed(move || state.with(|s| matches!(s, State::Ready(_))));
    dynamic(move || {
        let width = if ready.get() { 980. } else { 484. };
        let request = refresh.clone();
        let content = dynamic(move || match state.get() {
            State::Ready(g) => published(g, camera).into_element(),
            State::Loading => {
                notice("Reading the published audio graph…", String::new()).into_element()
            }
            State::Empty => {
                let detail = message(
                    "Open a project and start the audio engine to publish its compiled effect chain.",
                );
                notice("No published graph", detail).into_element()
            }
            State::Error(detail) => notice("Audio engine unavailable", detail).into_element(),
        });
        let refresh = dialog::secondary("Refresh", move || request.notify_one());
        let panel = view()
            .gap(px(12.))
            .child(content)
            .child(dialog::actions().child(refresh));
        dialog::panel("Effect chain graph", width, dismiss, panel)
    })
}

fn published(g: Rc<Snapshot>, camera: Signal<(f32, f32, f32)>) -> impl IntoElement {
    let info = formatted(
        "revision {revision} · build {build} · {sampleRate} Hz",
        &[
            ("revision", g.graph_revision.to_string()),
            ("build", g.build_generation.to_string()),
            ("sampleRate", format_rate(g.sample_rate)),
        ],
    );
    view()
        .gap(px(10.))
        .child(
            view()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap(px(8.))
                .child(
                    text(info)
                        .text_size(px(12.))
                        .text_color(|| rgb(palette().muted))
                        .flex_1(),
                )
                .child(dialog::secondary("Reset view", move || {
                    camera.set((0., 0., 1.))
                })),
        )
        .child(
            view()
                .h(move || px((window().height.0 - 236.).clamp(100., 490.)))
                .overflow_hidden()
                .rounded(px(6.))
                .border_1()
                .border_color(|| rgb(palette().border))
                .child(chart(g, camera)),
        )
}

fn notice(title: &'static str, description: String) -> impl IntoElement {
    view()
        .flex_row()
        .gap(px(14.))
        .pt(px(4.))
        .child(glyph(Icon::Cable, 24., palette().action))
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(6.))
                .child(
                    caption(title)
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    text(description)
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .text_color(|| rgb(palette().muted)),
                ),
        )
}

fn format_rate(rate: u32) -> String {
    if rate >= 1000 {
        format!("{},{:03}", rate / 1000, rate % 1000)
    } else {
        rate.to_string()
    }
}

// Each route starts in the column following all its upstream sources.
fn positions(graph: &Snapshot) -> BTreeMap<&str, (f32, f32)> {
    let mut degree: BTreeMap<&str, usize> =
        graph.nodes.iter().map(|n| (n.id.as_str(), 0)).collect();
    let mut outgoing: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for e in &graph.edges {
        if degree.contains_key(e.source.as_str())
            && let Some(count) = degree.get_mut(e.target.as_str())
        {
            *count += 1;
            outgoing
                .entry(e.source.as_str())
                .or_default()
                .push(&e.target);
        }
    }
    let mut queue: BTreeSet<&str> = degree
        .iter()
        .filter_map(|(&id, &d)| (d == 0).then_some(id))
        .collect();
    let mut level: BTreeMap<&str, usize> = queue.iter().map(|&id| (id, 0)).collect();
    while let Some(id) = queue.pop_first() {
        let next = level[id] + 1;
        for &dst in outgoing.get(id).into_iter().flatten() {
            level
                .entry(dst)
                .and_modify(|v| *v = (*v).max(next))
                .or_insert(next);
            let d = degree.get_mut(dst).unwrap();
            *d -= 1;
            if *d == 0 {
                queue.insert(dst);
            }
        }
    }
    let fallback = level.values().max().copied().unwrap_or_default() + 1;
    let mut rows = BTreeMap::<usize, usize>::new();
    degree
        .keys()
        .map(|&id| {
            let col = level.get(id).copied().unwrap_or(fallback);
            let row = rows.entry(col).or_default();
            let pos = (90. + col as f32 * 230., 70. + *row as f32 * 92.);
            *row += 1;
            (id, pos)
        })
        .collect()
}

fn node_label(n: &CompiledGraphNode) -> String {
    if matches!(n.kind, Kind::Channel | Kind::Master | Kind::HardwareOutput) {
        return n.label.clone();
    }
    if n.kind == Kind::PdcDelay
        && let Some(port) = n.label.strip_prefix("Side-chain PDC · ")
    {
        return formatted("Side-chain PDC · {port}", &[("port", port.into())]);
    }
    match n.label.as_str() {
        "Hardware input"
        | "Application input"
        | "BUS input"
        | "Timeline input"
        | "Instrument input"
        | "Main-input PDC"
        | "Channel PDC"
        | "Send PDC"
        | "Bypass compensation"
        | "Plug-in latency"
        | "Stereo → Mono"
        | "Mono → Stereo"
        | "Instrument"
        | "Insert effect"
        | "Send (Pre)"
        | "Send (Post)"
        | "Send (PostPan)" => message(&n.label),
        _ => n.label.clone(),
    }
}

fn description(n: &CompiledGraphNode) -> String {
    let kind = match n.kind {
        Kind::HardwareInput => "Hardware input",
        Kind::ApplicationInput => "Application input",
        Kind::BusInput => "BUS input",
        Kind::TimelineInput => "Timeline input",
        Kind::InstrumentInput => "Instrument input",
        Kind::Channel => "Channel",
        Kind::Effect => "Effect",
        Kind::Send => "Send",
        Kind::Master => "Master",
        Kind::HardwareOutput => "Hardware output",
        Kind::WidthAdapter => "Channel adapter",
        Kind::PdcDelay => "PDC delay",
    };
    let mut terms = vec![
        node_label(n),
        message(kind),
        message(if n.signal_width == CompiledGraphSignalWidth::Mono {
            "Mono"
        } else {
            "Stereo"
        }),
    ];
    if let Some(state) = n.plugin_state {
        terms.push(message(match state {
            CompiledGraphPluginState::Active => "active",
            CompiledGraphPluginState::Bypassed => "bypassed",
            CompiledGraphPluginState::Unavailable => "unavailable",
        }));
    }
    if n.latency_sensitive {
        terms.push(message("Low-latency monitoring path"));
    }
    if n.low_latency_bypassed {
        terms.push(message("Temporarily bypassed by Low Latency Mode"));
    }
    if n.latency_samples > 0 {
        terms.push(formatted(
            "Latency: {samples} samples",
            &[("samples", n.latency_samples.to_string())],
        ));
    }
    terms.join(" · ")
}

fn chart(graph: Rc<Snapshot>, camera: Signal<(f32, f32, f32)>) -> impl IntoElement {
    let size = signal((800f32, 520f32));
    let start = signal((0f32, 0f32, 0f32, 0f32));
    let coords = positions(&graph)
        .into_iter()
        .map(|(id, p)| (id.to_owned(), p))
        .collect::<BTreeMap<_, _>>();
    let (w, h) = coords.values().fold((180f32, 140f32), |(w, h), (x, y)| {
        (w.max(x + 90.), h.max(y + 70.))
    });
    view()
        .flex_1()
        .min_h(px(0.))
        .relative()
        .overflow_hidden()
        .label(message("Compiled audio effect graph"))
        .on_layout(move |b: &Bounds<Points>| {
            let next = (b.size.width.0, b.size.height.0);
            if next != size.get_untracked() {
                size.set(next);
            }
        })
        .claim_touches(TouchClaim::on_start())
        .keep_touches(true)
        .on_responder_grant(move |e: &ResponderEvent| {
            let (x, y, _) = camera.get_untracked();
            start.set((x, y, e.page.x.0, e.page.y.0))
        })
        .on_responder_move(move |e: &ResponderEvent| {
            let (x, y, sx, sy) = start.get_untracked();
            let z = camera.get_untracked().2;
            camera.set((x + e.page.x.0 - sx, y + e.page.y.0 - sy, z));
        })
        .on_wheel(move |e: &WheelEvent| {
            let (dx, dy, z) = camera.get_untracked();
            let (ww, hh) = size.get_untracked();
            let zoom = (z * if e.delta.points(px(22.)).y.0 > 0. {
                0.8
            } else {
                1.25
            })
            .clamp(0.2, 5.);
            let change = zoom / z;
            camera.set((
                dx * change + (e.position.x.0 - ww / 2.) * (1. - change),
                dy * change + (e.position.y.0 - hh / 2.) * (1. - change),
                zoom,
            ));
        })
        .child(dynamic(move || {
            let p = palette();
            let (ww, hh) = size.get();
            let (dx, dy, z) = camera.get();
            let k = (ww / w).min(hh / h).clamp(0.01, 1.) * z;
            let locate = |(x, y): (f32, f32)| {
                (
                    (x - w / 2.) * k + ww / 2. + dx,
                    (y - h / 2.) * k + hh / 2. + dy,
                )
            };
            let mut art = Painter::new()
                .line_width(1.)
                .stroke_color(rgba(p.border << 8 | 76))
                .begin_path();
            for x in (0..ww as usize).step_by(22) {
                art = art.move_to(x as f32 + 0.5, 0.).line_to(x as f32 + 0.5, hh);
            }
            for y in (0..hh as usize).step_by(22) {
                art = art.move_to(0., y as f32 + 0.5).line_to(ww, y as f32 + 0.5);
            }
            art = art.stroke();
            let radius = (23. * k).clamp(4., 48.);
            for edge in &graph.edges {
                let (Some(&a), Some(&b)) = (coords.get(&edge.source), coords.get(&edge.target))
                else {
                    continue;
                };
                let (x, y) = locate(a);
                let (end_x, end_y) = locate(b);
                let len = (end_x - x).hypot(end_y - y);
                if len < 1. {
                    continue;
                }
                let ux = (end_x - x) / len;
                let uy = (end_y - y) / len;
                let end = (end_x - ux * radius, end_y - uy * radius);
                let send = edge.kind == CompiledGraphEdgeKind::SendRoute;
                let color = if send { p.warning } else { p.action };
                art = art.stroke_color(rgb(color)).line_width(1.5).begin_path();
                if send {
                    let mut pos = 0.;
                    while pos < len - radius {
                        let next = (pos + 5.).min(len - radius);
                        art = art
                            .move_to(x + ux * pos, y + uy * pos)
                            .line_to(x + ux * next, y + uy * next);
                        pos += 9.;
                    }
                } else {
                    art = art.move_to(x, y).line_to(end.0, end.1);
                }
                art = art
                    .move_to(end.0 - ux * 7. - uy * 3., end.1 - uy * 7. + ux * 3.)
                    .line_to(end.0, end.1)
                    .line_to(end.0 - ux * 7. + uy * 3., end.1 - uy * 7. - ux * 3.)
                    .stroke();
            }
            let mut layer = view().relative().w(px(ww)).h(px(hh)).child(
                canvas(art)
                    .absolute()
                    .w(px(ww))
                    .h(px(hh))
                    .pointer_events(nsh_core::PointerEvents::None),
            );
            for n in &graph.nodes {
                let Some(&pos) = coords.get(&n.id) else {
                    continue;
                };
                let (x, y) = locate(pos);
                let color = if matches!(
                    n.plugin_state,
                    Some(
                        CompiledGraphPluginState::Bypassed | CompiledGraphPluginState::Unavailable
                    )
                ) {
                    p.strong
                } else if n.low_latency_bypassed || n.kind == Kind::PdcDelay {
                    p.warning
                } else if n.latency_sensitive || n.kind == Kind::Effect {
                    p.action
                } else {
                    p.strong
                };
                let description = description(n);
                layer = layer.child(
                    view()
                        .absolute()
                        .left(px(x - 76.))
                        .top(px(y - radius))
                        .w(px(152.))
                        .items_center()
                        .gap(px(3.))
                        .label(description.clone())
                        .tooltip(text(description).into_element())
                        .child(
                            view()
                                .w(px(radius * 2.))
                                .h(px(radius * 2.))
                                .rounded(px(radius / 4.))
                                .bg(rgba(
                                    color << 8
                                        | if n.plugin_state
                                            == Some(CompiledGraphPluginState::Unavailable)
                                        {
                                            115
                                        } else {
                                            255
                                        },
                                )),
                        )
                        .child(
                            text(node_label(n))
                                .truncate()
                                .text_size(px((11. * z).clamp(8., 17.)))
                                .text_color(rgb(p.text)),
                        ),
                );
            }
            layer
        }))
}
