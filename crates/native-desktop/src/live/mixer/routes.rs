use super::*;
use crate::i18n::caption;
use crate::{
    app::dialog,
    live::controls::{entry, field},
};
use heron_native_ui::choice;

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
            let outputs = state
                .rig
                .channels
                .iter()
                .filter(|v| {
                    matches!(v.kind, ChannelKind::Aux | ChannelKind::Output) && v.id != c.id
                })
                .map(|dst| (dst.id.clone(), dst.name.clone()))
                .collect();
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
    let destinations = state
        .rig
        .channels
        .iter()
        .filter(|d| {
            can_edit
                && !matches!(c.kind, ChannelKind::Master | ChannelKind::Output)
                && matches!(d.kind, ChannelKind::Aux | ChannelKind::Output)
                && d.id != channel
                && !state
                    .rig
                    .sends
                    .iter()
                    .any(|se| se.source == channel && se.destination == d.id)
        })
        .collect::<Vec<_>>();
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
            for (name, tap) in [
                ("Pre-fader", SendTap::Pre),
                ("Post-fader", SendTap::Post),
                ("Post-pan", SendTap::PostPan),
            ] {
                let id = send.id.clone();
                let edit = s.clone();
                tools = tools.child(action(
                    format!(
                        "{}{}",
                        if send.tap == tap { "✓ " } else { "" },
                        message(name)
                    ),
                    move || {
                        edit.edit(vec![LiveEdit::Rig(RigEdit::SetSendTap {
                            id: id.clone(),
                            tap: tap.clone(),
                        })])
                    },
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
        for dst in destinations {
            let destination = dst.id.clone();
            let source = channel.clone();
            let edit = s.clone();
            buttons = buttons.child(action(
                message("Send to {channel}").replace("{channel}", &dst.name),
                move || {
                    edit.edit(vec![LiveEdit::Rig(RigEdit::AddSend(LiveSend {
                        id: edit.operation(),
                        source: source.clone(),
                        destination: destination.clone(),
                        tap: SendTap::PostPan,
                    }))])
                },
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
