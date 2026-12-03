use super::{Edit, PROJECT_SAMPLE_RATE, Session, rail};
use crate::i18n::message;
use heron_dsp_runtime::tempo::TempoMap;
use heron_project_document::{Asset, midi::MidiSource};
use nsh_core::prelude::*;
use std::{path::PathBuf, rc::Rc, sync::Arc};

pub(in crate::studio) enum Media {
    Audio(Asset),
    Midi(MidiSource),
    File(PathBuf),
}

pub(in crate::studio) fn place(s: Rc<Session>, media: Vec<Media>, point: Option<Point<Points>>) {
    if s.busy.get_untracked() || media.is_empty() {
        return;
    }
    let Some(mut state) = s.state.get_untracked() else {
        return;
    };
    let Some(doc) = s.document.borrow().clone() else {
        return;
    };
    let Ok(map) = TempoMap::new(
        state.musical.tempo_events.clone(),
        state.musical.time_signature_events.clone(),
    ) else {
        return;
    };
    let v = s.viewport;
    s.busy.set(true);
    s.tasks.spawn(async move {
        let result = async {
            let mut channel = Some(s.selected.get_untracked());
            let mut frame = super::playhead(&s).unwrap_or_default();
            if let Some(pt) = point {
                let Some(bounds) = v.canvas.measure().await else {
                    return Ok(());
                };
                let x = pt.x.0 - bounds.page.x.0 - rail();
                let y = pt.y.0 - bounds.page.y.0;
                if !(0. ..v.width.get_untracked()).contains(&x)
                    || !(0. ..bounds.frame.size.height.0).contains(&y)
                {
                    return Ok(());
                }
                let lane_y = y + v.offset.get_untracked().abs()
                    - super::RULER
                    - if v.globals.get_untracked() {
                        super::grid::GLOBAL_HEIGHT
                    } else {
                        0.
                    };
                if lane_y < 0. {
                    return Ok(());
                }
                let tracks: Vec<_> = state
                    .channels
                    .iter()
                    .filter(|c| {
                        c.id != "metronome" && matches!(c.kind.as_str(), "audio" | "instrument")
                    })
                    .collect();
                channel =
                    super::row_at_offset(tracks.iter().map(|ch| v.track_height(&ch.id)), lane_y)
                        .map(|i| tracks[i].id.clone());
                frame = v.grid().frame(&map, x);
            }
            let mut midi = Vec::new();
            let target_kind = channel
                .as_ref()
                .and_then(|id| state.channels.iter().find(|c| c.id == *id))
                .map(|c| c.kind.clone());
            for item in media {
                let is_midi = match &item {
                    Media::Midi(_) => true,
                    Media::Audio(_) => false,
                    Media::File(path) => {
                        path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                            e.eq_ignore_ascii_case("mid") || e.eq_ignore_ascii_case("midi")
                        })
                    }
                };
                if point.is_some()
                    && target_kind
                        .as_ref()
                        .is_some_and(|kind| kind != if is_midi { "instrument" } else { "audio" })
                {
                    return Err(message(if is_midi {
                        "Drop MIDI on an instrument track"
                    } else {
                        "Drop audio on an audio track"
                    }));
                }
                let asset = match item {
                    Media::Audio(a) => a,
                    Media::Midi(source) => {
                        midi.push(super::super::musical::Source::Embedded(source));
                        continue;
                    }
                    Media::File(file)
                        if file.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                            e.eq_ignore_ascii_case("mid") || e.eq_ignore_ascii_case("midi")
                        }) =>
                    {
                        midi.push(super::super::musical::Source::File(file));
                        continue;
                    }
                    Media::File(file) => {
                        let control = Arc::new(
                            heron_project_document::audio_import::ImportControl::default(),
                        );
                        s.import_control.replace(Some(control.clone()));
                        s.importing.set(true);
                        let (a, new) = doc
                            .import_audio(file, state.revision, s.next_operation(), control)
                            .await?;
                        state = new;
                        s.state.set(Some(state.clone()));
                        a
                    }
                };
                let track = match channel
                    .as_ref()
                    .and_then(|id| state.channels.iter().find(|c| c.id == *id))
                {
                    Some(c) if c.kind == "audio" => c.id.clone(),
                    _ => {
                        let id = format!("audio-{}", s.next_operation());
                        let n = state.channels.iter().filter(|c| c.kind == "audio").count() + 1;
                        state = doc
                            .edit(
                                Edit::AddChannel {
                                    id: id.clone(),
                                    name: format!("{} {n}", message("Audio")),
                                    kind: "audio".into(),
                                },
                                &state,
                                s.next_operation(),
                            )
                            .await?;
                        s.state.set(Some(state.clone()));
                        channel = Some(id.clone());
                        id
                    }
                };
                let op = s.next_operation();
                state = doc
                    .edit(
                        Edit::Place {
                            asset_id: asset.id.clone(),
                            channel_id: track.clone(),
                            start_frame: frame,
                        },
                        &state,
                        op.clone(),
                    )
                    .await?;
                s.state.set(Some(state.clone()));
                s.selected.set(track);
                s.selected_region.set(op);
                frame = frame.saturating_add(
                    (u128::from(asset.frame_count) * u128::from(PROJECT_SAMPLE_RATE)
                        / u128::from(asset.sample_rate)) as i64,
                );
            }
            if s.deployed.get() {
                s.deploy(&doc, &state).await?;
            }
            let tick = map
                .frame_to_tick(frame as u64, PROJECT_SAMPLE_RATE)
                .unwrap_or_default();
            s.midi_queue
                .borrow_mut()
                .extend(midi.into_iter().map(|src| (src, channel.clone(), tick)));
            Ok::<(), String>(())
        }
        .await;
        s.import_control.replace(None);
        s.importing.set(false);
        s.busy.set(false);
        s.status.set(result.err().unwrap_or_default());
        super::super::musical::next(&s);
    });
}
