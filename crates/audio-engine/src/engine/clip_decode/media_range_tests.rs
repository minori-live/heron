use std::{
    fs,
    io::{Cursor, Read, Seek, SeekFrom},
    time::{SystemTime, UNIX_EPOCH},
};

use bwavfile::{WaveFmt, WaveWriter};
use heron_dsp_runtime::protocol::MediaFileRange;

use super::{ClipSamples, MediaFile, prepare_clip_samples, spawn_streaming_clip};

fn wave(samples: &[i16]) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    let wave = WaveWriter::new(&mut bytes, WaveFmt::new_pcm_mono(48_000, 16)).unwrap();
    let mut writer = wave.audio_frame_writer().unwrap();
    writer.write_frames(samples).unwrap();
    writer.end().unwrap();
    bytes.into_inner()
}

#[test]
fn two_assets_in_one_project_decode_and_prefetch_from_their_own_pinned_ranges() {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path =
        std::env::temp_dir().join(format!("heron-ranges-{}-{nonce}.hrs", std::process::id()));
    let previous = path.with_extension("previous.hrs");
    let first = wave(&[8192, -8192]);
    let second = wave(&[16384, -16384, 0]);
    let prefix = b"project";
    fs::write(&path, [prefix.as_slice(), &first, &second].concat()).unwrap();
    let a = MediaFileRange {
        asset_id: "kick".into(),
        offset: prefix.len() as u64,
        length: first.len() as u64,
    };
    let b = MediaFileRange {
        asset_id: "snare".into(),
        offset: a.offset + a.length,
        length: second.len() as u64,
    };
    let (memory, length) =
        prepare_clip_samples(path.to_str().unwrap(), Some(&a), 48_000, 0).unwrap();
    let ClipSamples::Memory(frames) = memory else {
        panic!("small asset should be resident")
    };
    assert_eq!(length, 2);
    assert_eq!(frames, [[0.25, 0.25], [-0.25, -0.25]]);

    let pinned = MediaFile::open(&path, Some(&b)).unwrap();
    let waveform = crate::waveform::analyze(&pinned).unwrap();
    assert_eq!(waveform.frames, 3);
    assert_eq!(waveform.levels[0].peaks, [-0.5, 0.5]);
    assert!(
        MediaFile::open(
            &path,
            Some(&MediaFileRange {
                offset: u64::MAX,
                ..b.clone()
            })
        )
        .is_err()
    );
    assert!(
        MediaFile::open(
            &path,
            Some(&MediaFileRange {
                length: b.length + 1,
                ..b
            })
        )
        .is_err()
    );
    let mut reader = pinned.reader();
    reader.seek(SeekFrom::End(-2)).unwrap();
    let mut tail = Vec::new();
    reader.read_to_end(&mut tail).unwrap();
    assert_eq!(tail.as_slice(), &second[second.len() - 2..]);
    assert!(reader.seek(SeekFrom::Current(1)).is_err());

    fs::rename(&path, &previous).unwrap();
    fs::write(&path, first).unwrap();
    let (mut stream, length) = spawn_streaming_clip(&pinned, 48_000, 1).unwrap();
    assert_eq!(length, 3);
    assert_eq!(stream.sample_at(1), Some([-0.5, -0.5]));
    drop(stream);
    drop(reader);
    drop(pinned);
    fs::remove_file(path).unwrap();
    fs::remove_file(previous).unwrap();
}
