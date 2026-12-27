use super::{Edit, Session, action};
use crate::i18n::message;
use heron_dsp_runtime::{midi::MidiFilePreview, tempo::TempoMap};
use heron_project_document::midi::{MidiImport, MidiTrackTarget};
use nsh_core::{
    file_dialog::{FileFilter, OpenDialog},
    prelude::*,
};
use std::{collections::BTreeMap, rc::Rc};

mod instruments;
pub(super) mod markers;

pub(super) use heron_project_document::midi::MidiImportSource as Source;
#[derive(Clone, PartialEq)]
pub(super) struct ImportDialog {
    pub source: Source,
    preview: MidiFilePreview,
    track: Option<String>,
    tick: u64,
}
pub(super) type Pending = Signal<Option<ImportDialog>>;

pub(super) fn next(s: &Rc<Session>) {
    let item = s.midi_queue.borrow_mut().pop_front();
    if let Some((src, ch, tick)) = item {
        preview(s.clone(), s.pending_midi, src, Some((ch, tick)));
    }
}

pub(super) fn choose(s: Rc<Session>, dialog: Pending) {
    if s.busy.get_untracked() {
        return;
    }
    s.tasks.spawn(async move {
        match pick_paths(
            OpenDialog::files()
                .title(message("Import Standard MIDI File"))
                .filter(FileFilter::new("MIDI", ["mid", "midi"])),
        )
        .await
        {
            Ok(Some(paths)) => {
                if let Some(file) = paths.into_iter().next() {
                    preview(s, dialog, Source::File(file), None);
                }
            }
            Ok(None) => {}
            Err(e) => s.status.set(e.to_string()),
        }
    });
}
pub(super) fn preview(
    s: Rc<Session>,
    dialog: Pending,
    source: Source,
    position: Option<(Option<String>, u64)>,
) {
    if s.busy.get_untracked() {
        return;
    }
    let Some(state) = s.state.get_untracked() else {
        return;
    };
    let Some(doc) = s.document.borrow().clone() else {
        return;
    };
    let (track, tick) = position.unwrap_or_else(|| {
        let map = TempoMap::new(
            state.musical.tempo_events,
            state.musical.time_signature_events,
        );
        (
            Some(s.selected.get_untracked()),
            map.ok()
                .and_then(|m| super::timeline::musical_playhead(&s, &m))
                .unwrap_or(0),
        )
    });
    s.busy.set(true);
    s.tasks.spawn(async move {
        let result = match &source {
            Source::File(path) => {
                let file = path.clone();
                blocking(move || {
                    let b = std::fs::read(file).map_err(|e| e.to_string())?;
                    heron_dsp_runtime::midi::preview_smf(&b).map_err(|e| e.to_string())
                })
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r)
            }
            Source::Embedded(asset) => doc.midi_preview(asset.id.clone()).await,
        };
        match result {
            Ok(preview) => {
                s.panels.right.set(Some(super::RightPanel::Media));
                dialog.set(Some(ImportDialog {
                    source,
                    preview,
                    track,
                    tick,
                }));
            }
            Err(e) => s.status.set(e),
        }
        s.busy.set(false);
    });
}

#[derive(Clone, PartialEq)]
enum Destination {
    New,
    Track(String),
    Ignore,
}
pub(super) fn form(s: Rc<Session>, pending: Pending) -> impl IntoElement {
    dynamic(move || {
        let ui = pending.get()?;
        let tracks = s
            .state
            .with_untracked(|state| {
                state.as_ref().map(|snap| {
                    snap.channels
                        .iter()
                        .filter(|ch| ch.id != "metronome" && ch.kind == "instrument")
                        .map(|ch| (ch.id.clone(), ch.name.clone()))
                        .collect::<Vec<_>>()
                })
            })
            .unwrap_or_default();
        let mut options = vec![(Destination::New, message("New instrument track"))];
        options.extend(
            tracks
                .iter()
                .map(|(id, name)| (Destination::Track(id.clone()), name.clone())),
        );
        options.push((Destination::Ignore, message("Ignore")));
        let options = Rc::new(options);
        let formats = ui.preview.format;
        let mapping = signal(
            ui.preview
                .tracks
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    (
                        t.source_track,
                        if i == 0 {
                            ui.track
                                .as_ref()
                                .filter(|id| tracks.iter().any(|(t, _)| t == *id))
                                .map_or(Destination::New, |id| Destination::Track(id.clone()))
                        } else if formats == heron_dsp_runtime::midi::MidiFileFormat::Format2 {
                            Destination::Ignore
                        } else {
                            Destination::New
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>(),
        );
        let instruments = instruments::Selector::load(s.status);
        let include = signal(false);
        let open = signal(None::<usize>);
        let title = match &ui.source {
            Source::File(f) => f
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            Source::Embedded(src) => src.name.clone(),
        };
        let submit = ui.clone();
        let apply = s.clone();
        let cancel = s.clone();
        let pal = heron_native_ui::palette();
        Some(view().max_h(px(300.)).p(px(7.)).gap(px(4.)).bg(rgb(pal.raised)).child(text(title).font_weight(FontWeight::SEMIBOLD))
            .child(scroll().max_h(px(200.)).child(view().gap(px(3.)).child(ui.preview.tracks.into_iter().map(|t|{
                let n=t.source_track;let choices=options.clone();let labels=options.clone();
                view().gap(px(2.)).child(text(format!("{}  {}  ·  {} {}",n+1,t.name,t.event_count,message("events"))).text_size(px(10.)))
                    .child(nsh_base::button().h(px(22.)).bg(rgb(pal.sunken)).on_press(move||open.set(if open.get_untracked()==Some(n){None}else{Some(n)}))
                        .child(text(move||mapping.with(|m|labels.iter().find(|(d,_)|Some(d)==m.get(&n)).map_or(String::new(),|(_,s)|format!("{s}  ▾")))).text_size(px(10.))))
                    .child(when(move||open.get()==Some(n),move||{
                        view().gap(px(1.)).child(choices.iter().map(|(choice,label)|{
                            let choice=choice.clone();super::action(label.clone(),move||{
                                mapping.update(|m|{if formats==heron_dsp_runtime::midi::MidiFileFormat::Format2&&choice!=Destination::Ignore{for value in m.values_mut(){*value=Destination::Ignore;}}
                                    m.insert(n,choice.clone());});open.set(None);
                            })
                        }).collect::<Vec<_>>())
                    }))
                    .child(when(move||mapping.with(|m|m.get(&n)==Some(&Destination::New)),move||instruments.field(n)))
            }).collect::<Vec<_>>())))
            .child(nsh_base::button().on_press(move||include.set(!include.get_untracked())).child(text(move||format!("{}  {}",if include.get(){"☑"}else{"☐"},message("Import tempo and meter"))).text_size(px(10.))))
            .child(view().flex_row().gap(px(4.)).child(action("Cancel",move||{pending.set(None);next(&cancel);})).child(action("Place tracks",move||{
                import(apply.clone(),submit.clone(),mapping.get_untracked(),instruments.selected.get_untracked(),include.get_untracked(),pending);
            }))))
    })
}
fn import(
    s: Rc<Session>,
    ui: ImportDialog,
    mapping: BTreeMap<usize, Destination>,
    instruments: BTreeMap<usize, crate::plugin_instance::Choice>,
    tempo: bool,
    pending: Pending,
) {
    if s.busy.get_untracked() {
        return;
    }
    let Some(state) = s.state.get_untracked() else {
        return;
    };
    let Some(doc) = s.document.borrow().clone() else {
        return;
    };
    let mut tracks = Vec::new();
    let mut new = Vec::new();
    let op = s.next_operation();
    let existing = state
        .channels
        .iter()
        .filter(|c| c.kind == "instrument" && c.id != "metronome")
        .count();
    for t in &ui.preview.tracks {
        let channel_id = match mapping.get(&t.source_track) {
            Some(Destination::Track(id)) => id.clone(),
            Some(Destination::New) => {
                let id = format!("instrument-{op}-{}", t.source_track);
                let name = if t.name.trim().is_empty() {
                    format!("{} {}", message("Instrument"), existing + new.len() + 1)
                } else {
                    t.name.clone()
                };
                let instrument = instruments.get(&t.source_track).map(|choice| {
                    choice
                        .clone()
                        .into_slot(format!("{id}-instrument"), id.clone(), 0)
                });
                new.push(heron_project_document::midi::NewMidiChannel {
                    id: id.clone(),
                    name,
                    instrument,
                });
                id
            }
            _ => continue,
        };
        tracks.push(MidiTrackTarget {
            channel_id,
            source_track: t.source_track,
        });
    }
    let Some(first) = tracks.first() else { return };
    let clip = format!("{op}/{}", first.source_track);
    let selected = first.channel_id.clone();
    let plan = MidiImport {
        tracks,
        start_tick: if tempo { 0 } else { ui.tick },
        import_tempo: tempo,
    };
    s.busy.set(true);
    s.tasks.spawn(async move {
        let result = async {
            let next = doc
                .edit(Edit::ImportMidi(ui.source, plan, new), &state, op)
                .await?;
            s.state.set(Some(next.clone()));
            s.selected.set(selected);
            s.select_midi_clip(&clip, false);
            pending.set(None);
            if s.needs_playback_graph(&next) {
                s.deploy(&doc, &next).await?;
            }
            Ok::<(), String>(())
        }
        .await;
        s.status.set(result.err().unwrap_or_default());
        s.busy.set(false);
        if pending.get_untracked().is_none() {
            next(&s);
        }
    });
}
pub(super) mod display;
