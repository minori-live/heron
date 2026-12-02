use super::{Edit, Session, Snapshot, action};
use heron_dsp_runtime::{midi::MidiFilePreview, tempo::TempoMap};
use heron_project_document::midi::{MidiImport, MidiTrackTarget};
use nsh_base::{SliderValue, slider};
use nsh_core::{
    file_dialog::{FileFilter, OpenDialog},
    prelude::*,
};
use std::{io, path::PathBuf, rc::Rc};

fn select_file(session: Rc<Session>, preview: Signal<Option<(PathBuf, MidiFilePreview)>>) {
    if session.busy.get_untracked() {
        return;
    }
    session.busy.set(true);
    session.tasks.spawn(async move {
        let result = async {
            let Some(file) = pick_paths(
                OpenDialog::files()
                    .title(crate::i18n::message("Import Standard MIDI File"))
                    .filter(FileFilter::new("MIDI", ["mid", "midi"])),
            )
            .await?
            .and_then(|v| v.into_iter().next()) else {
                return Ok::<_, String>(());
            };
            let path = file.clone();
            let tracks = blocking(move || {
                let bytes = std::fs::read(path)?;
                heron_dsp_runtime::midi::preview_smf(&bytes).map_err(io::Error::other)
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
            preview.set(Some((file, tracks)));
            Ok(())
        }
        .await;
        if let Err(error) = result {
            session.status.set(error);
        }
        session.busy.set(false);
    });
}

pub fn panel(session: Rc<Session>, state: &Snapshot) -> impl IntoElement {
    let music = &state.musical;
    let preview = signal(None::<(PathBuf, MidiFilePreview)>);
    let include_tempo = signal(false);
    let import = session.clone();
    let edit = session.clone();
    let bpm = signal(music.tempo_events[0].beats_per_minute);
    let edits = music.clone();
    let map = TempoMap::new(
        music.tempo_events.clone(),
        music.time_signature_events.clone(),
    );
    let meter = music.time_signature_events[0];
    view()
        .gap_2()
        .child(
            view()
                .flex_row()
                .gap_2()
                .items_center()
                .child(crate::i18n::caption("Musical time").text_lg())
                .child(text(move || format!("{:.1} BPM", bpm.get())))
                .child(
                    slider()
                        .w(px(140.))
                        .min(20.)
                        .max(300.)
                        .step(0.5)
                        .value(move || Some(SliderValue::Single(bpm.get())))
                        .track_class("h-2 rounded bg-slate-700")
                        .thumb_class("size-4 rounded bg-white")
                        .on_change(move |v: &SliderValue| {
                            if let SliderValue::Single(n) = v {
                                bpm.set(*n);
                            }
                        })
                        .on_change_end(move |v: &SliderValue| {
                            if let SliderValue::Single(n) = v {
                                let mut tempos = edits.tempo_events.clone();
                                tempos[0].beats_per_minute = *n;
                                edit.edit(Edit::Tempo(tempos, edits.time_signature_events.clone()));
                            }
                        }),
                )
                .child(text(format!("{}/{}", meter.numerator, meter.denominator)))
                .child(
                    [(3, 4), (4, 4), (6, 8)]
                        .into_iter()
                        .map(|(n, d)| {
                            let session = session.clone();
                            let edit = music.clone();
                            action(format!("{n}/{d}"), move || {
                                let mut sig = edit.time_signature_events.clone();
                                sig[0].numerator = n;
                                sig[0].denominator = d;
                                session.edit(Edit::Tempo(edit.tempo_events.clone(), sig));
                            })
                        })
                        .collect::<Vec<_>>(),
                )
                .child(action("Import MIDI", move || {
                    select_file(import.clone(), preview)
                })),
        )
        .child(dynamic(move || {
            preview.get().map(|(file, tracks)| {
                let session = session.clone();
                let map = map.clone();
                view()
                    .gap_2()
                    .child(action(
                        if include_tempo.get() {
                            "✓ Import tempo and meter"
                        } else {
                            "Import tempo and meter"
                        },
                        move || include_tempo.set(!include_tempo.get_untracked()),
                    ))
                    .child(
                        tracks
                            .tracks
                            .into_iter()
                            .map(|track| {
                                let session = session.clone();
                                let file = file.clone();
                                let map = map.clone();
                                action(
                                    crate::i18n::formatted(
                                        "Import track {index} · {name}",
                                        &[
                                            ("index", (track.source_track + 1).to_string()),
                                            ("name", track.name.clone()),
                                        ],
                                    ),
                                    move || {
                                        let id = session.selected.get_untracked();
                                        if !session.state.get_untracked().is_some_and(|s| {
                                            s.channels
                                                .iter()
                                                .any(|c| c.id == id && c.kind == "instrument")
                                        }) {
                                            session.status.set(
                                                "Select an instrument channel for this MIDI track"
                                                    .into(),
                                            );
                                            return;
                                        }
                                        let frame = session.audio.host.telemetry();
                                        let tempo = include_tempo.get_untracked();
                                        let start_tick = if tempo {
                                            0
                                        } else {
                                            map.as_ref()
                                                .ok()
                                                .and_then(|m| {
                                                    m.frame_to_tick(
                                                        frame.position_frames,
                                                        frame.sample_rate,
                                                    )
                                                    .ok()
                                                })
                                                .unwrap_or(0)
                                        };
                                        session.edit(Edit::ImportMidi(
                                            file.clone(),
                                            MidiImport {
                                                tracks: vec![MidiTrackTarget {
                                                    source_track: track.source_track,
                                                    channel_id: id,
                                                }],
                                                start_tick,
                                                import_tempo: tempo,
                                            },
                                        ));
                                    },
                                )
                            })
                            .collect::<Vec<_>>(),
                    )
            })
        }))
        .child(
            music
                .midi_clips
                .iter()
                .map(|clip| {
                    text(crate::i18n::formatted(
                        "MIDI · {channel} · {start}–{end} ticks",
                        &[
                            ("channel", clip.channel_id.clone()),
                            ("start", clip.start_tick.to_string()),
                            (
                                "end",
                                clip.start_tick
                                    .saturating_add(clip.length_ticks)
                                    .to_string(),
                            ),
                        ],
                    ))
                })
                .collect::<Vec<_>>(),
        )
}
