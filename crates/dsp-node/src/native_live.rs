//! An explicit Live document handle for callers on an Electron worker thread.
use heron_project_document::{
    DocumentError, OpenMode,
    live::{
        Field, LiveChannel, LiveDocument, LiveEdit, LiveLayer, LiveSend, MidiBinding,
        ResolvedField, RigConfiguration,
    },
};
use napi::bindgen_prelude::Buffer;
use napi_derive::napi;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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
    Edit {
        expected: i64,
        operation: String,
        edits: Vec<LiveEdit>,
    },
    Resolve {
        layer: String,
        field: Field,
    },
    Undo {
        expected: i64,
        operation: String,
    },
    Redo {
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
    Saved,
    Copied,
    State {
        revision: i64,
        dirty: bool,
        layers: Vec<LiveLayer>,
        config: RigConfiguration,
        channels: Vec<LiveChannel>,
        sends: Vec<LiveSend>,
        bindings: Vec<MidiBinding>,
    },
    Resolved {
        field: Option<ResolvedField>,
    },
    Committed {
        revision: i64,
    },
    Failed {
        code: &'static str,
    },
}

#[napi]
#[derive(Default)]
pub struct NativeLiveSession {
    document: Option<LiveDocument>,
}

#[napi]
impl NativeLiveSession {
    #[napi(constructor)]
    pub fn new() -> Self {
        Self::default()
    }
    #[napi]
    pub fn request(&mut self, encoded: Buffer) -> napi::Result<Buffer> {
        let reply = match rmp_serde::from_slice(&encoded) {
            Ok(command) => self
                .dispatch(command)
                .unwrap_or_else(|e| Reply::Failed { code: e.code() }),
            Err(_) => Reply::Failed {
                code: "invalid-command",
            },
        };
        rmp_serde::to_vec_named(&reply)
            .map(Buffer::from)
            .map_err(|e| napi::Error::from_reason(e.to_string()))
    }
}

impl NativeLiveSession {
    fn dispatch(&mut self, cmd: Command) -> Result<Reply, DocumentError> {
        match cmd {
            Command::Open { .. } | Command::Create { .. } if self.document.is_some() => {
                Ok(Reply::Failed {
                    code: "already-open",
                })
            }
            Command::Create { path, recovery } => {
                self.document = Some(LiveDocument::create(&path, &recovery)?);
                Ok(Reply::Opened)
            }
            Command::Open {
                path,
                recovery,
                mode,
            } => {
                let mode = match mode {
                    Choice::Ask => OpenMode::Ask,
                    Choice::Recover => OpenMode::Recover,
                    Choice::Saved => OpenMode::Saved,
                };
                self.document = Some(LiveDocument::open(&path, &recovery, mode)?);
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
            _ if self.document.is_none() => Ok(Reply::Failed { code: "closed" }),
            operation => {
                let doc = self
                    .document
                    .as_mut()
                    .ok_or(DocumentError::InvalidCommand)?;
                Ok(match operation {
                    Command::State => Reply::State {
                        revision: doc.revision()?,
                        dirty: doc.has_edits(),
                        layers: doc.layers()?,
                        config: doc.configuration()?,
                        channels: doc.channels()?,
                        sends: doc.sends()?,
                        bindings: doc.bindings()?,
                    },
                    Command::Edit {
                        expected,
                        operation,
                        edits,
                    } => Reply::Committed {
                        revision: doc.edit(expected, &operation, &edits)?,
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
                    Command::Resolve { layer, field } => Reply::Resolved {
                        field: doc.resolve(&layer, &field)?,
                    },
                    Command::Save => {
                        doc.save()?;
                        Reply::Saved
                    }
                    Command::SaveCopy { destination } => {
                        doc.save_copy(&destination)?;
                        Reply::Copied
                    }
                    Command::Open { .. } | Command::Create { .. } | Command::Close { .. } => {
                        return Err(DocumentError::InvalidCommand);
                    }
                })
            }
        }
    }
}
