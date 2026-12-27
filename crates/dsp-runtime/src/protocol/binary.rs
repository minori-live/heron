use serde::{Deserialize, Serialize};

/// In-process bytes used by MIDI events, plug-in state and waveform snapshots.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BinaryPayload {
    #[serde(with = "serde_bytes")]
    pub bytes: Vec<u8>,
}

impl BinaryPayload {
    #[must_use]
    pub fn inline(bytes: Vec<u8>) -> Self {
        Self { bytes }
    }
}
