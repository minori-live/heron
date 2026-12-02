use std::{fs, io::Write};

use bwavfile::{CommonFormat, WaveReader};
use heron_project_document::{
    DocumentError, StudioDocument,
    audio_import::{ImportControl, prepare_audio},
};
use sha2::{Digest, Sha256};

/// A mono PCM RF64 input with ds64 lengths and a 32-bit sentinel on the
/// data chunk. The last sample crosses the importer's canonical write block.
#[test]
fn imports_rf64_in_blocks_and_keeps_the_encoded_source_identity() {
    let staging = tempfile::tempdir().unwrap();
    let input = staging.path().join("source.wav");
    let frames = 262_151_u64;
    let samples_len = frames * 2;
    let mut source = Vec::new();
    source.extend_from_slice(b"RF64\xff\xff\xff\xffWAVEds64");
    source.extend_from_slice(&28_u32.to_le_bytes());
    source.extend_from_slice(&(72 + samples_len).to_le_bytes());
    source.extend_from_slice(&samples_len.to_le_bytes());
    source.extend_from_slice(&frames.to_le_bytes());
    source.extend_from_slice(&0_u32.to_le_bytes());
    source.extend_from_slice(b"fmt ");
    source.extend_from_slice(&16_u32.to_le_bytes());
    source.extend_from_slice(&1_u16.to_le_bytes());
    source.extend_from_slice(&1_u16.to_le_bytes());
    source.extend_from_slice(&48_000_u32.to_le_bytes());
    source.extend_from_slice(&96_000_u32.to_le_bytes());
    source.extend_from_slice(&2_u16.to_le_bytes());
    source.extend_from_slice(&16_u16.to_le_bytes());
    source.extend_from_slice(b"data\xff\xff\xff\xff");
    for frame in 0..frames {
        source
            .write_all(
                &(if frame % 2 == 0 {
                    16_384_i16
                } else {
                    -8_192_i16
                })
                .to_le_bytes(),
            )
            .unwrap();
    }
    fs::write(&input, &source).unwrap();
    let mut doc = StudioDocument::create(
        &staging.path().join("import.hrs"),
        &staging.path().join("work"),
    )
    .unwrap();
    let abort = ImportControl::default();
    assert!(abort.cancel());
    assert!(matches!(
        doc.import_audio_with_control(&input, 0, "import", &abort),
        Err(DocumentError::ImportCancelled)
    ));
    assert!(!doc.is_dirty());
    assert_eq!(doc.operation_revision("import").unwrap(), None);
    let keep = ImportControl::default();
    doc.import_audio_with_control(&input, 0, "import", &keep)
        .unwrap();
    assert!(!keep.cancel());
    assert_eq!(doc.assets().unwrap().len(), 1);
    let encoded_hash: [u8; 32] = Sha256::digest(&source).into();
    let result = prepare_audio(&input, staging.path(), None).unwrap();
    assert_eq!(result.source_hash, encoded_hash);
    let mut wave = WaveReader::new(result.file.as_file()).unwrap();
    let fmt = wave.format().unwrap();
    assert_eq!(fmt.common_format(), CommonFormat::IeeeFloatPCM);
    assert_eq!(
        (fmt.sample_rate, fmt.channel_count, fmt.bits_per_sample),
        (48_000, 1, 32)
    );
    assert_eq!(wave.frame_length().unwrap(), frames);
    let bext = wave.broadcast_extension().unwrap().unwrap();
    assert_eq!(bext.originator_reference, &result.hash_hex()[..32]);
    let mut audio = wave.audio_frame_reader().unwrap();
    audio.locate(frames - 2).unwrap();
    let mut last = [0.0_f32; 2];
    assert_eq!(audio.read_frames(&mut last).unwrap(), 2);
    assert_eq!(last, [-0.25, 0.5]);
}
