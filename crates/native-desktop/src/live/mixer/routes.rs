use super::*;
use crate::i18n::caption;
use crate::{
    app::dialog,
    live::controls::{entry, field},
};
use heron_native_ui::{choice, search};

fn destinations(rig: &LiveActivation, source: &str, send: bool) -> Vec<(String, String)> {
    let graph = crate::plugin_routing::Sources::live(rig);
    rig.channels
        .iter()
        .filter(|c| {
            matches!(c.kind, ChannelKind::Aux | ChannelKind::Output)
                && graph.can_connect(source, &c.id)
                && !(send
                    && rig
                        .sends
                        .iter()
                        .any(|s| s.source == source && s.destination == c.id))
        })
        .map(|c| (c.id.clone(), c.name.clone()))
        .collect()
}

fn add_send(s: &Rc<Session>, source: &str, destination: &str) {
    s.edit(vec![LiveEdit::Rig(RigEdit::AddSend(LiveSend {
        id: s.operation(),
        source: source.to_owned(),
        destination: destination.to_owned(),
        tap: SendTap::PostPan,
    }))])
}

/// The Live rig routes stereo channels to existing Aux and Output strips.
/// Keep the compact menu and the full routing sheet on the same graph.
pub(super) fn destination_menu(
    session: Rc<Session>,
    w: Workspace,
    source: String,
    send: bool,
) -> impl Fn() -> AnyElement {
    move || {
        let Ok(state) = session.current() else {
            return view().into_element();
        };
        let choices = destinations(&state.rig, &source, send);
        let select = {
            let session = session.clone();
            let source = source.clone();
            move |target: &str| {
                strip::close_popup();
                if send {
                    add_send(&session, &source, target);
                } else {
                    session.edit(vec![LiveEdit::Rig(RigEdit::RouteOutput {
                        channel: source.clone(),
                        output: Some(target.to_owned()),
                    })])
                }
            }
        };
        let query = signal(String::new());
        let browsing = computed(move || query.with(|q| q.trim().is_empty()));
        let results = choices
            .iter()
            .map(|(id, title)| {
                nsh_base::CommandItem::new(id.clone(), title.clone()).keywords([message("Stereo")])
            })
            .collect::<Vec<_>>();
        let choose = select.clone();
        let picker = search::menu(message("Search destinations"), query, move || {
            if browsing.get() {
                Vec::new()
            } else {
                results.clone()
            }
        })
        .empty(when(
            move || !browsing.get(),
            || caption("No results").p(px(8.)).text_size(px(12.)),
        ))
        .on_select(move |key: &SharedString| choose(key.as_ref()));
        let channel = source.clone();
        view()
            .child(picker)
            .child(when(
                move || browsing.get(),
                move || {
                    let select = select.clone();
                    let choices = choices.clone();
                    view()
                        .child((!choices.is_empty()).then(|| {
                            strip::menu_slot(message("Stereo"), move || {
                                view()
                                    .child(
                                        choices
                                            .iter()
                                            .map(|(id, title)| {
                                                let id = id.clone();
                                                let select = select.clone();
                                                strip::menu_action(title.clone(), move || {
                                                    select(&id)
                                                })
                                            })
                                            .collect::<Vec<_>>(),
                                    )
                                    .into_element()
                            })
                        }))
                        .child(strip::menu_action(
                            message("Routing"),
                            open(w, channel.clone(), Sheet::Routing),
                        ))
                },
            ))
            .into_element()
    }
}

const TAPS: [(&str, SendTap); 3] = [
    ("Pre-fader", SendTap::Pre),
    ("Post-fader", SendTap::Post),
    ("Post-pan", SendTap::PostPan),
];

fn change_tap(s: Rc<Session>, id: String, tap: SendTap) -> impl Fn() {
    move || {
        s.edit(vec![LiveEdit::Rig(RigEdit::SetSendTap {
            id: id.clone(),
            tap: tap.clone(),
        })])
    }
}

pub(super) fn send_row(s: Rc<Session>, state: &State, w: Workspace, send: &LiveSend) -> AnyElement {
    let title = labels::channel(&state.rig, &send.destination).to_owned();
    let level = Field::SendLevelDb {
        id: send.id.clone(),
    };
    let power = Field::SendEnabled {
        id: send.id.clone(),
    };
    let enabled = value(state, &power) != 0.;
    let db = value(state, &level);
    let db = if db <= -90. {
        "−∞".to_owned()
    } else {
        format!("{db:+.1}")
    };
    let knob = continuous(
        s.clone(),
        state,
        level,
        format!("{title} · {}", message("Send level")),
    );
    let editable = !state.running && state.layer == "project";
    let pre = send.tap == SendTap::Pre;
    let send = send.clone();
    let tap = message(match send.tap {
        SendTap::Pre => "Pre-fader",
        SendTap::Post => "Post-fader",
        SendTap::PostPan => "Post-pan",
    });
    let target = strip::send_target(title.clone()).tooltip(heron_native_ui::feedback::tip(text(
        format!("{title} · {tap} · {db} dB"),
    )));
    let config = strip::popup(target, move || {
        let toggle = s.clone();
        let field = power.clone();
        let mut menu = view()
            .gap_1()
            .child(text(format!("{title} · {db} dB")).text_xs().truncate())
            .child(strip::menu_action(
                message(if enabled { "Bypass" } else { "Enable" }),
                move || {
                    toggle.set(
                        field.clone(),
                        Some(FieldValue::Scalar(if enabled { 0. } else { 1. })),
                    )
                },
            ));
        for (key, tap) in TAPS {
            if editable {
                let label = if send.tap == tap {
                    format!("✓ {}", message(key))
                } else {
                    message(key)
                };
                menu = menu.child(strip::menu_action(
                    label,
                    change_tap(s.clone(), send.id.clone(), tap),
                ));
            } else if send.tap == tap {
                menu = menu.child(caption(key));
            }
        }
        menu = menu.child(strip::menu_action(
            message("Routing"),
            open(w, send.source.clone(), Sheet::Routing),
        ));
        if editable {
            let remove = s.clone();
            let id = send.id.clone();
            menu = menu.child(strip::menu_action(message("Remove send"), move || {
                remove.edit(vec![LiveEdit::RemoveSend { id: id.clone() }])
            }));
        }
        menu.into_element()
    });
    strip::send_row(pre, enabled, knob, config).into_element()
}

pub(in crate::live) fn routes(
    s: Rc<Session>,
    state: &State,
    w: Workspace,
) -> impl IntoElement + use<> {
    let channel = w.channel.get_untracked();
    let Some(c) = state.rig.channels.iter().find(|c| c.id == channel) else {
        return view();
    };
    let mut rows = view().gap(px(12.)).child(
        text(c.name.clone())
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(14.)),
    );
    let can_edit = !state.running && state.layer == "project";
    if !matches!(c.kind, ChannelKind::Master | ChannelKind::Output) {
        if can_edit {
            let id = c.id.clone();
            let edit = s.clone();
            let outputs = destinations(&state.rig, &id, false);
            rows = rows.child(field(
                "Output",
                choice(
                    message("Output"),
                    outputs,
                    c.output.clone().unwrap_or_default(),
                    move |dest| {
                        edit.edit(vec![LiveEdit::Rig(RigEdit::RouteOutput {
                            channel: id.clone(),
                            output: Some(dest),
                        })])
                    },
                ),
            ));
        } else if let Some(output) = &c.output {
            rows = rows.child(field(
                "Output",
                text(labels::channel(&state.rig, output).to_owned()).text_size(px(13.)),
            ));
        }
    }
    if c.kind == ChannelKind::Output {
        let current = state.rig.outputs.get(&c.id).cloned().unwrap_or_default();
        if can_edit {
            let mut ports = Vec::new();
            for n in (1..32).step_by(2) {
                let occupied =
                    state.rig.outputs.iter().any(|(id, ports)| {
                        id != &c.id && ports.iter().any(|p| *p == n || *p == n + 1)
                    });
                if !occupied {
                    ports.push((
                        n.to_string(),
                        message("HW {channels}").replace("{channels}", &format!("{n}–{}", n + 1)),
                    ));
                }
            }
            let id = c.id.clone();
            let edit = s.clone();
            let selected = current.first().map(u32::to_string).unwrap_or_default();
            rows = rows.child(field(
                "Hardware output",
                choice(message("Hardware output"), ports, selected, move |port| {
                    if let Ok(n) = port.parse::<u32>() {
                        edit.edit(vec![LiveEdit::Rig(RigEdit::AssignOutput {
                            channel: id.clone(),
                            ports: vec![n, n + 1],
                        })])
                    }
                }),
            ));
        } else {
            let ports = current
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join("–");
            rows = rows.child(field("Hardware output", text(ports).text_size(px(13.))));
        }
    }
    if c.kind == ChannelKind::Audio && can_edit {
        let route = state.rig.inputs.get(&c.id).cloned().unwrap_or_default();
        let chosen = signal(
            route
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", "),
        );
        let id = c.id.clone();
        let edit = s.clone();
        let options = view()
            .flex_row()
            .gap_2()
            .items_center()
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.))
                    .child(entry("Input channels", chosen, w)),
            )
            .child(dialog::secondary("Apply input", move || {
                let v = chosen.get_untracked();
                let mut inputs = Vec::new();
                for part in v.split([',', '–', '-', ' ']).filter(|x| !x.is_empty()) {
                    match part.trim().parse::<u32>() {
                        Ok(n) if n > 0 => inputs.push(n),
                        _ => {
                            edit.status
                                .set(message("Enter one or two input channel numbers"));
                            return;
                        }
                    }
                }
                edit.edit(vec![LiveEdit::Rig(RigEdit::SetHardwareInput {
                    channel: id.clone(),
                    inputs,
                })]);
            }));
        rows = rows.child(field("Input", options));
    }
    if c.kind == ChannelKind::Instrument && can_edit {
        rows = rows.child(field(
            "Input",
            dialog::secondary("MIDI inputs", move || w.sheet.set(Some(Sheet::Midi))),
        ));
    }
    let mut sends = state
        .rig
        .sends
        .iter()
        .filter(|se| se.source == c.id)
        .peekable();
    let destinations = if can_edit && !matches!(c.kind, ChannelKind::Master | ChannelKind::Output) {
        destinations(&state.rig, &channel, true)
    } else {
        Vec::new()
    };
    if sends.peek().is_some() || !destinations.is_empty() {
        rows = rows.child(
            view()
                .pt(px(12.))
                .border_t_1()
                .border_color(rgb(palette().border))
                .child(
                    caption("Sends")
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD),
                ),
        );
    }
    for send in sends {
        let title = labels::channel(&state.rig, &send.destination).to_string();
        rows = rows.child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(text(title.clone()).flex_1().truncate().text_size(px(13.)))
                .child(switch(
                    s.clone(),
                    state,
                    Field::SendEnabled {
                        id: send.id.clone(),
                    },
                    format!("{title} · {}", message("Enabled")),
                    "⏻",
                    palette().meter,
                ))
                .child(continuous(
                    s.clone(),
                    state,
                    Field::SendLevelDb {
                        id: send.id.clone(),
                    },
                    title,
                )),
        );
        if can_edit {
            let mut tools = view().flex_row().flex_wrap().gap(px(6.));
            for (name, tap) in TAPS {
                tools = tools.child(action(
                    format!(
                        "{}{}",
                        if send.tap == tap { "✓ " } else { "" },
                        message(name)
                    ),
                    change_tap(s.clone(), send.id.clone(), tap),
                ));
            }
            let id = send.id.clone();
            let edit = s.clone();
            rows = rows.child(tools.child(action("Remove send", move || {
                edit.edit(vec![LiveEdit::RemoveSend { id: id.clone() }])
            })));
        }
    }
    if !destinations.is_empty() {
        let mut buttons = view().flex_row().flex_wrap().gap_2();
        for (destination, title) in destinations {
            let source = channel.clone();
            let edit = s.clone();
            buttons = buttons.child(action(
                message("Send to {channel}").replace("{channel}", &title),
                move || add_send(&edit, &source, &destination),
            ));
        }
        rows = rows.child(buttons);
    }
    rows
}

pub(in crate::live) fn remove(
    s: Rc<Session>,
    state: &State,
    w: Workspace,
) -> impl IntoElement + use<> {
    let id = w.channel.get_untracked();
    let name = labels::channel(&state.rig, &id).to_string();
    view()
        .gap(px(12.))
        .child(
            text(name)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(14.)),
        )
        .child(
            dialog::actions()
                .child(dialog::secondary("Cancel", move || w.sheet.set(None)))
                .child(dialog::danger("Delete channel", move || {
                    let id = id.clone();
                    s.run(move |s| async move {
                        s.finish_editor().await?;
                        let rev = s.current()?.rig.revision;
                        let op = s.operation();
                        s.worker()?
                            .with(move |d| d.edit(rev, &op, &[LiveEdit::RemoveChannel { id }]))
                            .await?;
                        w.channel.set(
                            s.current()?
                                .rig
                                .channels
                                .iter()
                                .find(|c| c.kind == ChannelKind::Master)
                                .map(|c| c.id.clone())
                                .unwrap_or_default(),
                        );
                        w.sheet.set(None);
                        Ok(())
                    })
                })),
        )
}
