use super::*;
use crate::i18n::caption;
use nsh_core::element::input;
pub(in crate::live) fn routes(
    s: Rc<Session>,
    state: &State,
    w: Workspace,
) -> impl IntoElement + use<> {
    let channel = w.channel.get_untracked();
    let Some(c) = state.rig.channels.iter().find(|c| c.id == channel) else {
        return view();
    };
    let mut rows = view().gap_2().child(text(c.name.clone()));
    let can_edit = !state.running && state.layer == "project";
    if can_edit && !matches!(c.kind, ChannelKind::Master | ChannelKind::Output) {
        rows = rows.child(caption("Output"));
        let mut options = view().gap_1();
        for dst in
            state.rig.channels.iter().filter(|v| {
                matches!(v.kind, ChannelKind::Aux | ChannelKind::Output) && v.id != c.id
            })
        {
            let id = c.id.clone();
            let dest = dst.id.clone();
            let edit = s.clone();
            let active = c.output.as_ref() == Some(&dst.id);
            options = options.child(action(
                format!("{}{}", if active { "✓ " } else { "" }, dst.name),
                move || {
                    edit.edit(vec![LiveEdit::Rig(RigEdit::RouteOutput {
                        channel: id.clone(),
                        output: Some(dest.clone()),
                    })])
                },
            ));
        }
        rows = rows.child(options);
    }
    if c.kind == ChannelKind::Output && can_edit {
        let current = state.rig.outputs.get(&c.id).cloned().unwrap_or_default();
        let mut ports = view().flex_row().app_class("flex-wrap").gap_1();
        for n in (1..32).step_by(2) {
            let occupied = state
                .rig
                .outputs
                .iter()
                .any(|(id, ports)| id != &c.id && ports.iter().any(|p| *p == n || *p == n + 1));
            if occupied {
                continue;
            }
            let id = c.id.clone();
            let edit = s.clone();
            ports = ports.child(action(
                format!(
                    "{}HW {n}–{}",
                    if current == [n, n + 1] { "✓ " } else { "" },
                    n + 1
                ),
                move || {
                    edit.edit(vec![LiveEdit::Rig(RigEdit::AssignOutput {
                        channel: id.clone(),
                        ports: vec![n, n + 1],
                    })])
                },
            ));
        }
        rows = rows.child(caption("Hardware output")).child(ports);
    }
    if c.kind == ChannelKind::Audio && can_edit {
        rows = rows.child(caption("Input"));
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
                input()
                    .label(message("Input channels"))
                    .w(px(100.))
                    .h(px(28.))
                    .bg(rgb(palette().sunken))
                    .value(chosen)
                    .on_change(move |v: &str| chosen.set(v.into())),
            )
            .child(action("Apply input", move || {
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
        rows = rows.child(options);
    }
    if c.kind == ChannelKind::Instrument && can_edit {
        rows = rows.child(action("MIDI inputs", move || {
            w.sheet.set(Some(Sheet::Midi))
        }));
    }
    for send in state.rig.sends.iter().filter(|se| se.source == c.id) {
        let title = labels::channel(&state.rig, &send.destination).to_string();
        rows = rows.child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(text(title.clone()).flex_1())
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
            let mut tools = view().flex_row().gap_1();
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
    if can_edit && !matches!(c.kind, ChannelKind::Master | ChannelKind::Output) {
        rows = rows.child(caption("Sends"));
        for dst in state.rig.channels.iter().filter(|d| {
            matches!(d.kind, ChannelKind::Aux | ChannelKind::Output)
                && d.id != channel
                && !state
                    .rig
                    .sends
                    .iter()
                    .any(|se| se.source == channel && se.destination == d.id)
        }) {
            let destination = dst.id.clone();
            let source = channel.clone();
            let edit = s.clone();
            rows = rows.child(action(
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
        .gap_2()
        .child(text(name))
        .child(action("Delete channel", move || {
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
        }))
        .child(action("Cancel", move || w.sheet.set(None)))
}
