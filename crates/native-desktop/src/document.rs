//! A document and its Turso connection stay on one worker for their lifetime.
use std::{path::PathBuf, sync::mpsc, thread};

use heron_dsp_runtime::protocol::{TempoEvent, TimeSignatureEvent};
use heron_project_document::midi::{MidiImport, MusicalArrangement};
use heron_project_document::{Asset, AudioClip, Channel, DocumentError, OpenMode, StudioDocument};
use tokio::sync::oneshot;

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub inputs: std::collections::BTreeMap<String, heron_project_document::TrackInput>,
    /// Set only on the graph built for a recording take.
    pub armed_audio: Vec<(String, u16)>,
    pub armed_midi: Vec<String>,
    pub midi_inputs: std::collections::BTreeMap<String, heron_project_document::MidiTrackInput>,
    pub freezes: Vec<heron_project_document::freeze::FrozenTrack>,
    pub plugins: Vec<heron_project_document::studio_plugins::StudioPlugin>,
    pub path: PathBuf,
    pub revision: i64,
    pub channels: Vec<Channel>,
    pub sends: Vec<heron_project_document::StudioSend>,
    pub assets: Vec<Asset>,
    pub clips: Vec<AudioClip>,
    pub musical: MusicalArrangement,
    pub takes: Vec<heron_project_document::takes::PendingTake>,
    pub midi_takes: Vec<heron_project_document::midi::takes::PendingMidiTake>,
    pub midi_take_issues: Vec<heron_project_document::takes::TakeIssue>,
    pub take_issues: Vec<heron_project_document::takes::TakeIssue>,
    pub dirty: bool,
}

impl Snapshot {
    pub fn read(document: &StudioDocument) -> Result<Self, DocumentError> {
        let (takes, take_issues) = document.take_inventory()?;
        let (midi_takes, midi_take_issues) = document.midi_take_inventory()?;
        Ok(Self {
            inputs: document.track_inputs()?,
            armed_audio: Vec::new(),
            armed_midi: Vec::new(),
            midi_inputs: document.midi_track_inputs()?,
            freezes: document.frozen_tracks()?,
            plugins: document.plugins()?,
            path: document.path().to_owned(),
            revision: document.revision()?,
            channels: document.channels()?,
            sends: document.sends()?,
            assets: document.assets()?,
            clips: document.clips()?,
            musical: document.musical_arrangement()?,
            takes,
            midi_takes,
            midi_take_issues,
            take_issues,
            dirty: document.is_dirty(),
        })
    }
}

pub enum Edit {
    HardwareControl(heron_dsp_runtime::protocol::MixerParameterPreview),
    SplitRegion(String, i64),
    Input(String, heron_project_document::TrackInput),
    Freeze {
        source: heron_project_document::freeze::FreezeSource,
        path: PathBuf,
        control: std::sync::Arc<heron_project_document::audio_import::ImportControl>,
    },
    Unfreeze(String),
    Region(String, Option<heron_project_document::AudioPlacement>),
    AddSend(heron_project_document::StudioSend),
    SetSend(String, Option<heron_project_document::SendSettings>),
    Plugin(heron_project_document::studio_plugins::PluginEdit),
    ReserveAudioGroup {
        tracks: Vec<(String, u16)>,
        start: i64,
        rate: u32,
    },
    FinishAudioGroup(Vec<String>),
    FinishTake {
        id: String,
        repair: bool,
    },
    DiscardTake(String),
    DiscardMidiTake(String),
    MidiInput(String, heron_project_document::MidiTrackInput),
    ReserveMidiGroup {
        tracks: Vec<String>,
        start_tick: u64,
    },
    FinishMidiGroup(Vec<String>),
    NewMidiClip {
        channel: String,
        start: u64,
        length: u64,
    },
    MidiNote {
        clip: String,
        change: heron_project_document::midi::MidiNoteChange,
    },
    MidiPlacement {
        clip: String,
        placement: heron_project_document::midi::MidiPlacement,
    },
    Gain {
        id: String,
        gain_db: f64,
    },
    Pan {
        id: String,
        pan: f64,
    },
    Muted {
        id: String,
        enabled: bool,
    },
    Soloed {
        id: String,
        enabled: bool,
    },
    Output {
        id: String,
        target: String,
    },
    AddChannel {
        id: String,
        name: String,
        kind: String,
    },
    Undo,
    Redo,
    Save,
    SaveCopy(PathBuf),
    Import(
        PathBuf,
        std::sync::Arc<heron_project_document::audio_import::ImportControl>,
    ),
    ImportMidi(PathBuf, MidiImport),
    Tempo(Vec<TempoEvent>, Vec<TimeSignatureEvent>),
    Keys(Vec<heron_project_document::midi::KeySignature>),
    Place {
        asset_id: String,
        channel_id: String,
        start_frame: i64,
    },
}

struct Command {
    edit: Edit,
    expected: i64,

    operation: String,
    reply: oneshot::Sender<Result<Snapshot, String>>,
}

enum Request {
    Snapshot(oneshot::Sender<Result<Snapshot, String>>),
    PluginState {
        id: String,
        expected: i64,
        reply: oneshot::Sender<Result<heron_dsp_runtime::protocol::PluginStateEnvelope, String>>,
    },
    Edit(Box<Command>),
    Close {
        discard: bool,
        reply: oneshot::Sender<Result<(), String>>,
    },
}

#[derive(Debug)]
pub enum OpenError {
    Recovery,
    Failed(String),
}

impl From<DocumentError> for OpenError {
    fn from(error: DocumentError) -> Self {
        match error {
            DocumentError::RecoveryAvailable => Self::Recovery,
            other => Self::Failed(other.to_string()),
        }
    }
}

#[derive(Clone)]
pub struct Document {
    sender: mpsc::SyncSender<Request>,
}

impl Document {
    pub async fn open(
        path: PathBuf,
        directory: PathBuf,
        mode: Option<OpenMode>,
    ) -> Result<(Self, Snapshot), OpenError> {
        let (sender, mailbox) = mpsc::sync_channel::<Request>(1);
        let (ready, opened) = oneshot::channel::<Result<Snapshot, OpenError>>();
        thread::Builder::new()
            .name("heron-studio-document".into())
            .spawn(move || {
                let opened = match mode {
                    None => StudioDocument::create(&path, &directory),
                    Some(mode) => StudioDocument::open(&path, &directory, mode),
                };
                let mut document = match opened {
                    Ok(document) => document,
                    Err(error) => {
                        let _ = ready.send(Err(error.into()));
                        return;
                    }
                };
                let snapshot = match Snapshot::read(&document) {
                    Ok(snapshot) => snapshot,
                    Err(error) => {
                        let _ = ready.send(Err(error.into()));
                        return;
                    }
                };
                if ready.send(Ok(snapshot)).is_err() {
                    return;
                }
                for request in mailbox {
                    let command = match request {
                        Request::PluginState {
                            id,
                            expected,
                            reply,
                        } => {
                            let _ = reply.send(
                                document
                                    .plugin_state(&id, expected)
                                    .map_err(|e| e.to_string()),
                            );
                            continue;
                        }
                        Request::Snapshot(reply) => {
                            let _ =
                                reply.send(Snapshot::read(&document).map_err(|e| e.to_string()));
                            continue;
                        }
                        Request::Edit(command) => command,
                        Request::Close { discard, reply } => {
                            let result = if discard {
                                document.discard()
                            } else {
                                drop(document);
                                Ok(())
                            };
                            let _ = reply.send(result.map_err(|error| error.to_string()));
                            return;
                        }
                    };
                    let result = match command.edit {
                        Edit::HardwareControl(preview) => document
                            .adjust_midi_control(&preview, command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::Input(channel, input) => document
                            .set_track_input(&channel, input, command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::Freeze {
                            source,
                            path,
                            control,
                        } => document.freeze_track(
                            &source,
                            &path,
                            command.expected,
                            &command.operation,
                            &control,
                        ),
                        Edit::Unfreeze(channel) => document
                            .unfreeze_track(&channel, command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::SplitRegion(id, frame) => document
                            .split_audio_region(&id, frame, command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::Region(id, Some(placement)) => document
                            .edit_audio_region(
                                &id,
                                &placement,
                                command.expected,
                                &command.operation,
                            )
                            .map(|_| ()),
                        Edit::Region(id, None) => document
                            .remove_audio_region(&id, command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::AddSend(send) => document
                            .add_send(&send, command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::SetSend(id, settings) => document
                            .set_send(&id, settings.as_ref(), command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::Plugin(edit) => document
                            .edit_plugin(&edit, command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::ReserveAudioGroup {
                            tracks,
                            start,
                            rate,
                        } => document
                            .reserve_audio_group(&tracks, start, rate, &command.operation)
                            .map(|_| ()),
                        Edit::FinishAudioGroup(ids) => document.finish_audio_group(&ids),
                        Edit::FinishTake { id, repair } => document.finish_take(&id, repair),
                        Edit::DiscardTake(id) => document.discard_take(&id),
                        Edit::DiscardMidiTake(id) => document.discard_midi_take(&id),
                        Edit::MidiInput(track, input) => document
                            .set_midi_track_input(
                                &track,
                                &input,
                                command.expected,
                                &command.operation,
                            )
                            .map(|_| ()),
                        Edit::ReserveMidiGroup { tracks, start_tick } => document
                            .reserve_midi_group(&tracks, start_tick, &command.operation)
                            .map(|_| ()),
                        Edit::FinishMidiGroup(ids) => document.finish_midi_group(&ids),
                        Edit::NewMidiClip {
                            channel,
                            start,
                            length,
                        } => document
                            .create_midi_clip(
                                &channel,
                                start,
                                length,
                                command.expected,
                                &command.operation,
                            )
                            .map(|_| ()),
                        Edit::MidiNote { clip, change } => document
                            .edit_midi_note(&clip, &change, command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::MidiPlacement { clip, placement } => document
                            .set_midi_placement(
                                &clip,
                                &placement,
                                command.expected,
                                &command.operation,
                            )
                            .map(|_| ()),
                        Edit::ImportMidi(path, plan) => document
                            .import_midi(&path, &plan, command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::Keys(keys) => document
                            .replace_key_signatures(&keys, command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::Tempo(events, meter) => document
                            .replace_tempo_map(events, meter, command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::Pan { id, pan } => document
                            .set_pan(&id, pan, command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::Muted { id, enabled } => document
                            .set_muted(&id, enabled, command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::Soloed { id, enabled } => document
                            .set_soloed(&id, enabled, command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::Output { id, target } => document
                            .set_output(&id, &target, command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::AddChannel { id, name, kind } => document
                            .add_channel(&id, &name, &kind, command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::Gain { id, gain_db } => document
                            .set_gain(&id, gain_db, command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::Undo => document
                            .undo(command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::Redo => document
                            .redo(command.expected, &command.operation)
                            .map(|_| ()),
                        Edit::Save => document.save().map(|_| ()),
                        Edit::SaveCopy(path) => document.save_copy(&path),
                        Edit::Import(path, control) => document
                            .import_audio_with_control(
                                &path,
                                command.expected,
                                &command.operation,
                                &control,
                            )
                            .map(|_| ()),
                        Edit::Place {
                            asset_id,
                            channel_id,
                            start_frame,
                        } => document
                            .place_audio(
                                &asset_id,
                                &channel_id,
                                start_frame,
                                command.expected,
                                &command.operation,
                            )
                            .map(|_| ()),
                    }
                    .and_then(|()| Snapshot::read(&document));
                    let _ = command
                        .reply
                        .send(result.map_err(|error| error.to_string()));
                }
            })
            .map_err(|error| OpenError::Failed(error.to_string()))?;
        let snapshot = opened
            .await
            .map_err(|_| OpenError::Failed("Studio document worker stopped".into()))??;
        Ok((Self { sender }, snapshot))
    }

    pub async fn edit(
        &self,
        edit: Edit,
        snapshot: &Snapshot,
        operation: String,
    ) -> Result<Snapshot, String> {
        let (reply, receive) = oneshot::channel();
        self.sender
            .try_send(Request::Edit(Box::new(Command {
                edit,
                expected: snapshot.revision,

                operation,
                reply,
            })))
            .map_err(|error| {
                match error {
                    mpsc::TrySendError::Full(_) => "A document edit is still in progress",
                    mpsc::TrySendError::Disconnected(_) => "Studio document worker stopped",
                }
                .to_owned()
            })?;
        receive.await.map_err(|_| {
            "Studio document worker stopped before acknowledging the edit".to_owned()
        })?
    }

    pub async fn close(&self, discard: bool) -> Result<(), String> {
        let (reply, receive) = oneshot::channel();
        self.sender
            .try_send(Request::Close { discard, reply })
            .map_err(|_| "Document is busy or closed")?;
        receive
            .await
            .map_err(|_| "Document stopped before closing")?
    }

    pub async fn snapshot(&self) -> Result<Snapshot, String> {
        let (reply, receive) = oneshot::channel();
        self.sender
            .try_send(Request::Snapshot(reply))
            .map_err(|_| "Document is busy or closed")?;
        receive
            .await
            .map_err(|_| "Document closed before its snapshot was available")?
    }
    pub async fn plugin_state(
        &self,
        id: String,
        expected: i64,
    ) -> Result<heron_dsp_runtime::protocol::PluginStateEnvelope, String> {
        let (reply, receive) = oneshot::channel();
        self.sender
            .try_send(Request::PluginState {
                id,
                expected,
                reply,
            })
            .map_err(|_| "Document is busy or closed")?;
        receive
            .await
            .map_err(|_| "Document stopped before reading plug-in state")?
    }
}
