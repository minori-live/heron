use super::{Edit, Session, action};
use crate::{
    app::dialog,
    i18n::{caption, formatted, message},
};
use heron_dsp_runtime::{
    midi::{MidiFileFormat, MidiFilePreview, MidiTrackPreview},
    tempo::TempoMap,
};
use heron_native_ui::{
    icons::{Icon, glyph},
    palette,
};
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
        let mut options = vec![
            (Destination::Ignore, message("Ignore")),
            (Destination::New, message("New Instrument track")),
        ];
        options.extend(
            tracks
                .iter()
                .map(|(id, name)| (Destination::Track(id.clone()), name.clone())),
        );
        let options = Rc::new(options);
        let sequential = ui.preview.format == MidiFileFormat::Format2;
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
                        } else if sequential {
                            Destination::Ignore
                        } else {
                            Destination::New
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>(),
        );
        let error = signal(String::new());
        let instruments = instruments::Selector::load(error);
        let include = signal(false);
        let title = match &ui.source {
            Source::File(f) => f
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            Source::Embedded(src) => src.name.clone(),
        };
        let description = formatted(
            "{fileName} · {timing} · Format {format}",
            &[
                ("fileName", title),
                ("timing", ui.preview.timing.clone()),
                (
                    "format",
                    match ui.preview.format {
                        MidiFileFormat::Format0 => "0",
                        MidiFileFormat::Format1 => "1",
                        MidiFileFormat::Format2 => "2",
                    }
                    .into(),
                ),
            ],
        );
        let rows = ui
            .preview
            .tracks
            .iter()
            .map(|track| {
                track_row(
                    track,
                    sequential,
                    mapping,
                    options.clone(),
                    instruments,
                    s.state,
                )
            })
            .collect::<Vec<_>>();
        let busy = s.busy;
        let cancel = s.clone();
        let dismiss = move || {
            if !busy.get_untracked() && pending.with_untracked(Option::is_some) {
                pending.set(None);
                next(&cancel);
            }
        };
        let apply = s.clone();
        let submit = move || {
            error.set(String::new());
            import(
                apply.clone(),
                ui.clone(),
                mapping.get_untracked(),
                instruments.selected.get_untracked(),
                include.get_untracked(),
                pending,
                error,
            );
        };
        let content = view()
            .gap(px(14.))
            .child(
                view().disabled(move || busy.get()).child(
                    scroll()
                        .max_h(|| px((window().height.0 * 0.44).clamp(180., 360.)))
                        .child(view().gap(px(6.)).child(rows)),
                ),
            )
            .child(tempo_option(include, busy))
            .child(when(
                move || !error.with(String::is_empty),
                move || {
                    text(move || error.get())
                        .text_size(px(12.))
                        .text_color(|| rgb(palette().danger))
                        .accessibility_live_region(|| nsh_core::LiveRegion::Assertive)
                },
            ));
        let footer = dialog::actions()
            .child(dialog::secondary("Cancel", dismiss.clone()).disabled(move || busy.get()))
            .child(
                when(
                    move || busy.get(),
                    || dialog::primary("Importing MIDI", || {}).disabled(true),
                )
                .otherwise(move || {
                    dialog::primary("Import MIDI", submit.clone()).disabled(move || {
                        mapping.with(|m| m.values().all(|v| *v == Destination::Ignore))
                    })
                }),
            );
        Some(dialog::form(
            dialog::Header {
                title: || message("Import MIDI"),
                category: "MIDI import",
                description,
            },
            896.,
            move || busy.get(),
            dismiss,
            content,
            Some(footer.into_element()),
        ))
    })
}

fn compact_trigger(title: impl Fn() -> String + 'static) -> impl IntoElement {
    view()
        .h(px(24.))
        .w_full()
        .px(px(7.))
        .flex_row()
        .items_center()
        .gap(px(5.))
        .rounded(px(5.))
        .border_1()
        .border_color(|| rgb(palette().strong))
        .bg(|| rgb(palette().surface))
        .child(
            text(title)
                .text_size(px(11.))
                .flex_1()
                .min_w(px(0.))
                .truncate(),
        )
        .child(dynamic(|| glyph(Icon::ChevronDown, 11., palette().muted)))
}

fn compact_choice(
    label: String,
    items: Vec<(String, String)>,
    selected: impl Fn() -> String + 'static,
    change: impl Fn(&str) + 'static,
) -> impl IntoElement {
    heron_native_ui::choice_with_trigger(
        label,
        items,
        selected,
        |title| compact_trigger(move || title.get().to_string()),
        change,
    )
}

fn track_row(
    track: &MidiTrackPreview,
    sequential: bool,
    mapping: Signal<BTreeMap<usize, Destination>>,
    options: Rc<Vec<(Destination, String)>>,
    instruments: instruments::Selector,
    state: Signal<Option<crate::document::Snapshot>>,
) -> impl IntoElement + use<> {
    let n = track.source_track;
    let name = if track.name.trim().is_empty() {
        formatted("MIDI Track {index}", &[("index", (n + 1).to_string())])
    } else {
        track.name.clone()
    };
    let target = formatted("{name} target", &[("name", name.clone())]);
    let instrument = formatted("{name} VST3 instrument", &[("name", name.clone())]);
    let mut details = formatted(
        "{count} events",
        &[("count", track.event_count.to_string())],
    );
    if sequential {
        details.push_str(" · ");
        details.push_str(&formatted("sequence {n}", &[("n", (n + 1).to_string())]));
    }
    let selected =
        computed(move || mapping.with(|m| m.get(&n).cloned().unwrap_or(Destination::Ignore)));
    let items = options
        .iter()
        .enumerate()
        .map(|(i, (_, title))| (i.to_string(), title.clone()))
        .collect();
    let choices = options.clone();
    let destination = compact_choice(
        target,
        items,
        move || {
            let current = selected.get();
            choices
                .iter()
                .position(|(dest, _)| *dest == current)
                .unwrap_or_default()
                .to_string()
        },
        move |key| {
            let Some((next, _)) = key.parse::<usize>().ok().and_then(|i| options.get(i)) else {
                return;
            };
            mapping.update(|m| {
                if sequential && *next != Destination::Ignore {
                    for value in m.values_mut() {
                        *value = Destination::Ignore;
                    }
                }
                m.insert(n, next.clone());
            })
        },
    );
    let plugin = dynamic(move || {
        let current = selected.get();
        if current == Destination::New {
            return instruments.field(n, instrument.clone()).into_element();
        }
        // A mapping to an existing track keeps its current instrument.
        let assigned = state.with_untracked(|state| {
            let Destination::Track(id) = &current else {
                return None;
            };
            state
                .as_ref()?
                .plugins
                .iter()
                .find(|p| p.slot.instrument && p.slot.channel == *id)
                .map(|p| p.slot.name.clone())
        });
        let title = assigned.unwrap_or_else(|| message("No instrument assigned"));
        view()
            .disabled(true)
            .opacity(0.55)
            .label(instrument.clone())
            .child(compact_trigger(move || title.clone()))
            .into_element()
    });
    let field = |width: f32| {
        view().min_w(px(0.)).style_with(move |s| {
            if wide() {
                s.w(px(width)).flex_shrink_0()
            } else {
                s.w_full()
            }
        })
    };
    view()
        .gap(px(8.))
        .p(px(8.))
        .rounded(px(10.))
        .bg(|| rgba(if dark() { 0xffffff0f } else { 0x1b1d230d }))
        .style_with(|s| {
            if wide() {
                s.flex_row().items_center()
            } else {
                s
            }
        })
        .child(
            view()
                .gap(px(3.))
                .min_w(px(0.))
                .style_with(|s| if wide() { s.flex_1() } else { s.w_full() })
                .child(
                    text(name)
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate(),
                )
                .child(
                    text(details)
                        .text_size(px(10.))
                        .text_color(|| rgb(palette().faint)),
                ),
        )
        .child(field(165.).child(destination))
        .child(field(190.).child(plugin))
}

fn wide() -> bool {
    window().width.0 >= 620.
}

fn tempo_option(include: Signal<bool>, busy: Signal<bool>) -> impl IntoElement {
    let option = move |value, title: &'static str, help: &'static str| {
        let checked = move || include.get() == value;
        nsh_base::radio()
            .checked(checked)
            .on_change(move |_: &bool| include.set(value))
            .disabled(move || busy.get())
            .accessibility_label(message(title))
            .min_w(px(0.))
            .flex_row()
            .items_start()
            .gap(px(8.))
            .p(px(9.))
            .border_1()
            .rounded(px(5.))
            .style_with(|s| if wide() { s.flex_1() } else { s.w_full() })
            .border_color(move || {
                rgb(if checked() {
                    palette().action
                } else {
                    palette().border
                })
            })
            .bg(move || {
                if checked() {
                    rgba((palette().action << 8) | 0x12)
                } else {
                    rgba(0)
                }
            })
            .app_class("hover:opacity-80 focus-visible:outline-2")
            .child(
                view()
                    .mt(px(2.))
                    .size(px(16.))
                    .flex_shrink_0()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(move || {
                        rgb(if checked() {
                            palette().action
                        } else {
                            palette().strong
                        })
                    })
                    .items_center()
                    .justify_center()
                    .child(when(checked, || {
                        view()
                            .size(px(8.))
                            .rounded(px(4.))
                            .bg(|| rgb(palette().action))
                    })),
            )
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(4.))
                    .child(
                        caption(title)
                            .text_size(px(13.))
                            .line_height(px(19.))
                            .font_weight(FontWeight::MEDIUM),
                    )
                    .child(
                        caption(help)
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(|| rgb(palette().muted)),
                    ),
            )
    };
    view()
        .gap(px(8.))
        .child(
            caption("Tempo for imported MIDI")
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(
            nsh_base::radio_group()
                .accessibility_label(message("Tempo for imported MIDI"))
                .style_with(|s| if wide() { s.flex_row() } else { s })
                .gap(px(7.))
                .child(option(
                    false,
                    "Keep the project Tempo Track",
                    "Place the MIDI at the playhead and follow the current project Tempo Track.",
                ))
                .child(option(
                    true,
                    "Import MIDI tempo into project",
                    "Start at tick 0 and replace the project Tempo Track with the MIDI tempo map.",
                )),
        )
}

fn import(
    s: Rc<Session>,
    ui: ImportDialog,
    mapping: BTreeMap<usize, Destination>,
    instruments: BTreeMap<usize, crate::plugin_instance::Choice>,
    tempo: bool,
    pending: Pending,
    error: Signal<String>,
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
        if let Err(reason) = &result {
            error.try_set(reason.clone());
        }
        s.status.set(result.err().unwrap_or_default());
        s.busy.set(false);
        if pending.get_untracked().is_none() {
            next(&s);
        }
    });
}
pub(super) mod display;
