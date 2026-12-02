//! Typed MessagePack commands for the Electron project worker. One JS object
//! owns one native document handle. Invoke blocking calls off the UI thread.
use std::fs::File;
use std::path::PathBuf;

use heron_dsp_runtime::protocol::{PluginStateEnvelope, TempoEvent, TimeSignatureEvent};
use heron_project_document::{DocumentError, OpenMode, StudioDocument};
use heron_project_document::{
    TrackInput,
    freeze::FreezeSource,
    midi::{MidiImport, MidiNoteChange, MidiPlacement, MusicalArrangement},
    studio_plugins::{PluginEdit, StudioPlugin},
};
use napi::bindgen_prelude::Buffer;
use napi_derive::napi;
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
enum Command {
    Create {
        path: PathBuf,
        recovery: PathBuf,
    },
    Open {
        path: PathBuf,
        recovery: PathBuf,
        mode: Choice,
    },
    State,
    Input {
        channel: String,
        input: TrackInput,
        expected: i64,
        operation: String,
    },
    MidiInput {
        channel: String,
        input: heron_project_document::MidiTrackInput,
        expected: i64,
        operation: String,
    },
    SplitRegion {
        id: String,
        frame: i64,
        expected: i64,
        operation: String,
    },
    KeySignatures {
        events: Vec<heron_project_document::midi::KeySignature>,
        expected: i64,
        operation: String,
    },
    ImportMidi {
        source: PathBuf,
        plan: MidiImport,
        expected: i64,
        operation: String,
    },
    NewMidiClip {
        channel: String,
        start: u64,
        length: u64,
        expected: i64,
        operation: String,
    },
    MidiNote {
        clip: String,
        change: MidiNoteChange,
        expected: i64,
        operation: String,
    },
    MidiPlacement {
        clip: String,
        placement: MidiPlacement,
        expected: i64,
        operation: String,
    },
    Tempo {
        tempos: Vec<TempoEvent>,
        signatures: Vec<TimeSignatureEvent>,
        expected: i64,
        operation: String,
    },
    Plugin {
        edit: PluginEdit,
        expected: i64,
        operation: String,
    },
    PluginState {
        id: String,
        expected: i64,
    },
    Freeze {
        source: FreezeSource,
        path: PathBuf,
        expected: i64,
        operation: String,
    },
    Unfreeze {
        channel: String,
        expected: i64,
        operation: String,
    },
    Status {
        operation: String,
    },
    Place {
        asset: String,
        channel: String,
        start_frame: i64,
        expected: i64,
        operation: String,
    },
    Gain {
        id: String,
        db: f64,
        expected: i64,
        operation: String,
    },
    AddChannel {
        id: String,
        name: String,
        kind: String,
        expected: i64,
        operation: String,
    },
    Pan {
        id: String,
        value: f64,
        expected: i64,
        operation: String,
    },
    Mute {
        id: String,
        value: bool,
        expected: i64,
        operation: String,
    },
    Solo {
        id: String,
        value: bool,
        expected: i64,
        operation: String,
    },
    Route {
        id: String,
        target: String,
        expected: i64,
        operation: String,
    },
    Region {
        id: String,
        placement: Option<heron_project_document::AudioPlacement>,
        expected: i64,
        operation: String,
    },
    AddSend {
        send: heron_project_document::StudioSend,
        expected: i64,
        operation: String,
    },
    SetSend {
        id: String,
        settings: Option<heron_project_document::SendSettings>,
        expected: i64,
        operation: String,
    },
    ImportAudio {
        source: PathBuf,
        expected: i64,
        operation: String,
    },
    Undo {
        expected: i64,
        operation: String,
    },
    Redo {
        expected: i64,
        operation: String,
    },
    ImportCanonical {
        source: PathBuf,
        source_hash: [u8; 32],
        name: String,
        expected: i64,
        operation: String,
    },
    Save,
    SaveCopy {
        destination: PathBuf,
    },
    Close {
        discard: bool,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Choice {
    Ask,
    Recover,
    Saved,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
enum Reply {
    Opened,
    Closed,
    Copied,
    Committed {
        revision: i64,
    },
    Saved {
        generation: u64,
    },
    State {
        revision: i64,
        dirty: bool,
        channels: Vec<Channel>,
        assets: Vec<Asset>,
        clips: Vec<heron_project_document::AudioClip>,
        sends: Vec<heron_project_document::StudioSend>,
        inputs: std::collections::BTreeMap<String, TrackInput>,
        midi_inputs: std::collections::BTreeMap<String, heron_project_document::MidiTrackInput>,
        plugins: Vec<StudioPlugin>,
        musical: Box<MusicalArrangement>,
        freezes: Vec<(FreezeSource, Asset)>,
    },
    PluginState {
        envelope: PluginStateEnvelope,
    },
    Receipt {
        revision: Option<i64>,
    },
    Imported {
        asset: Asset,
    },
    Failed {
        code: &'static str,
    },
}

#[derive(Serialize)]
struct Channel {
    id: String,
    name: String,
    gain_db: f64,
    kind: String,
    output_id: Option<String>,
    input_bus: Option<u16>,
    pan: f64,
    muted: bool,
    soloed: bool,
}

#[derive(Serialize)]
struct Asset {
    id: String,
    name: String,
    offset: u64,
    length: u64,
    sample_rate: u32,
    channels: u16,
    frame_count: u64,
}

impl From<heron_project_document::Asset> for Asset {
    fn from(asset: heron_project_document::Asset) -> Self {
        Self {
            id: asset.id,
            name: asset.name,
            offset: asset.extent.offset,
            length: asset.extent.length,
            sample_rate: asset.sample_rate,
            channels: asset.channels,
            frame_count: asset.frame_count,
        }
    }
}

#[napi]
#[derive(Default)]
pub struct NativeStudioSession {
    document: Option<StudioDocument>,
}

#[napi]
impl NativeStudioSession {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self::default()
    }

    #[napi]
    pub fn request(&mut self, encoded: Buffer) -> napi::Result<Buffer> {
        let reply = match rmp_serde::from_slice(&encoded) {
            Ok(cmd) => self
                .dispatch(cmd)
                .unwrap_or_else(|error| Reply::Failed { code: error.code() }),
            Err(_) => Reply::Failed {
                code: "invalid-command",
            },
        };
        // Serialization failure is an N-API transport error. All domain outcomes
        // above are values so the worker can distinguish conflicts and recovery.
        rmp_serde::to_vec_named(&reply)
            .map(Buffer::from)
            .map_err(|error| napi::Error::from_reason(error.to_string()))
    }
}

impl NativeStudioSession {
    fn dispatch(&mut self, command: Command) -> Result<Reply, DocumentError> {
        match command {
            Command::Create { path, recovery } => {
                if self.document.is_some() {
                    return Ok(Reply::Failed {
                        code: "already-open",
                    });
                }
                self.document = Some(StudioDocument::create(&path, &recovery)?);
                Ok(Reply::Opened)
            }
            Command::Open {
                path,
                recovery,
                mode,
            } => {
                if self.document.is_some() {
                    return Ok(Reply::Failed {
                        code: "already-open",
                    });
                }
                let mode = match mode {
                    Choice::Ask => OpenMode::Ask,
                    Choice::Recover => OpenMode::Recover,
                    Choice::Saved => OpenMode::Saved,
                };
                self.document = Some(StudioDocument::open(&path, &recovery, mode)?);
                Ok(Reply::Opened)
            }
            Command::Close { discard } => {
                if let Some(doc) = self.document.take()
                    && discard
                {
                    doc.discard()?;
                }
                Ok(Reply::Closed)
            }
            operation => {
                let Some(doc) = self.document.as_mut() else {
                    return Ok(Reply::Failed { code: "closed" });
                };
                apply(doc, operation)
            }
        }
    }
}

fn apply(doc: &mut StudioDocument, cmd: Command) -> Result<Reply, DocumentError> {
    Ok(match cmd {
        Command::State => Reply::State {
            revision: doc.revision()?,
            dirty: doc.is_dirty(),
            channels: doc
                .channels()?
                .into_iter()
                .map(|c| Channel {
                    id: c.id,
                    name: c.name,
                    gain_db: c.gain_db,
                    kind: c.kind,
                    output_id: c.output_id,
                    input_bus: c.input_bus,
                    pan: c.pan,
                    muted: c.muted,
                    soloed: c.soloed,
                })
                .collect(),
            assets: doc.assets()?.into_iter().map(Asset::from).collect(),
            clips: doc.clips()?,
            sends: doc.sends()?,
            inputs: doc.track_inputs()?,
            midi_inputs: doc.midi_track_inputs()?,
            plugins: doc.plugins()?,
            musical: Box::new(doc.musical_arrangement()?),
            freezes: doc
                .frozen_tracks()?
                .into_iter()
                .map(|f| (f.source, f.asset.into()))
                .collect(),
        },
        Command::MidiInput {
            channel,
            input,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.set_midi_track_input(&channel, &input, expected, &operation)?,
        },
        Command::SplitRegion {
            id,
            frame,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.split_audio_region(&id, frame, expected, &operation)?,
        },
        Command::KeySignatures {
            events,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.replace_key_signatures(&events, expected, &operation)?,
        },
        Command::Input {
            channel,
            input,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.set_track_input(&channel, input, expected, &operation)?,
        },
        Command::ImportMidi {
            source,
            plan,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.import_midi(&source, &plan, expected, &operation)?,
        },
        Command::NewMidiClip {
            channel,
            start,
            length,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.create_midi_clip(&channel, start, length, expected, &operation)?,
        },
        Command::MidiNote {
            clip,
            change,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.edit_midi_note(&clip, &change, expected, &operation)?,
        },
        Command::MidiPlacement {
            clip,
            placement,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.set_midi_placement(&clip, &placement, expected, &operation)?,
        },
        Command::Tempo {
            tempos,
            signatures,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.replace_tempo_map(tempos, signatures, expected, &operation)?,
        },
        Command::Plugin {
            edit,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.edit_plugin(&edit, expected, &operation)?,
        },
        Command::PluginState { id, expected } => Reply::PluginState {
            envelope: doc.plugin_state(&id, expected)?,
        },
        Command::Freeze {
            source,
            path,
            expected,
            operation,
        } => {
            doc.freeze_track(&source, &path, expected, &operation, &Default::default())?;
            Reply::Committed {
                revision: doc
                    .operation_revision(&operation)?
                    .ok_or(DocumentError::InvalidDocument)?,
            }
        }
        Command::Unfreeze {
            channel,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.unfreeze_track(&channel, expected, &operation)?,
        },
        Command::Status { operation } => Reply::Receipt {
            revision: doc.operation_revision(&operation)?,
        },
        Command::Place {
            asset,
            channel,
            start_frame,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.place_audio(&asset, &channel, start_frame, expected, &operation)?,
        },
        Command::Region {
            id,
            placement,
            expected,
            operation,
        } => Reply::Committed {
            revision: match placement {
                Some(p) => doc.edit_audio_region(&id, &p, expected, &operation)?,
                None => doc.remove_audio_region(&id, expected, &operation)?,
            },
        },
        Command::AddSend {
            send,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.add_send(&send, expected, &operation)?,
        },
        Command::SetSend {
            id,
            settings,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.set_send(&id, settings.as_ref(), expected, &operation)?,
        },
        Command::Gain {
            id,
            db,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.set_gain(&id, db, expected, &operation)?,
        },
        Command::AddChannel {
            id,
            name,
            kind,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.add_channel(&id, &name, &kind, expected, &operation)?,
        },
        Command::Pan {
            id,
            value,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.set_pan(&id, value, expected, &operation)?,
        },
        Command::Mute {
            id,
            value,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.set_muted(&id, value, expected, &operation)?,
        },
        Command::Solo {
            id,
            value,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.set_soloed(&id, value, expected, &operation)?,
        },
        Command::Route {
            id,
            target,
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.set_output(&id, &target, expected, &operation)?,
        },
        Command::ImportAudio {
            source,
            expected,
            operation,
        } => Reply::Imported {
            asset: doc.import_audio(&source, expected, &operation)?.into(),
        },
        Command::Undo {
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.undo(expected, &operation)?,
        },
        Command::Redo {
            expected,
            operation,
        } => Reply::Committed {
            revision: doc.redo(expected, &operation)?,
        },
        Command::ImportCanonical {
            source,
            source_hash,
            name,
            expected,
            operation,
        } => {
            let input = File::open(source)?;
            Reply::Imported {
                asset: doc
                    .import_canonical(source_hash, &name, input, expected, &operation)?
                    .into(),
            }
        }
        Command::Save => Reply::Saved {
            generation: doc.save()?,
        },
        Command::SaveCopy { destination } => {
            doc.save_copy(&destination)?;
            Reply::Copied
        }
        Command::Create { .. } | Command::Open { .. } | Command::Close { .. } => {
            return Err(DocumentError::InvalidCommand);
        }
    })
}
