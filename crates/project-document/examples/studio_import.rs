//! Local end-user import and multitrack playback fixture. The output directory
//! must be new. It retains the source and the saved portable Studio document.
use heron_project_document::{OpenMode, StudioDocument};
use std::{
    error::Error,
    fs::{self, File},
    io::{BufWriter, Write},
    path::PathBuf,
    time::Instant,
};

const RATE: u32 = 48_000;
const TRACKS: usize = 16;

fn source(file: File, frames: u32) -> std::io::Result<()> {
    let bytes = frames * 4;
    let mut out = BufWriter::new(file);
    out.write_all(b"RIFF")?;
    out.write_all(&(bytes + 36).to_le_bytes())?;
    out.write_all(b"WAVEfmt ")?;
    out.write_all(&16_u32.to_le_bytes())?;
    out.write_all(&1_u16.to_le_bytes())?;
    out.write_all(&2_u16.to_le_bytes())?;
    out.write_all(&RATE.to_le_bytes())?;
    out.write_all(&(RATE * 4).to_le_bytes())?;
    out.write_all(&4_u16.to_le_bytes())?;
    out.write_all(&16_u16.to_le_bytes())?;
    out.write_all(b"data")?;
    out.write_all(&bytes.to_le_bytes())?;
    // −40 dBFS on each track. Sixteen coherent tracks remain below full scale.
    let mut block = Vec::with_capacity(64 * 1024);
    for frame in 0..16_384 {
        let phase = std::f64::consts::TAU * f64::from(frame % 128) / 128.;
        let sample = (phase.sin() * 327.).round() as i16;
        block.extend(sample.to_le_bytes());
        block.extend(sample.to_le_bytes());
    }
    let mut remaining = bytes as usize;
    while remaining > 0 {
        let take = remaining.min(block.len());
        out.write_all(&block[..take])?;
        remaining -= take;
    }
    out.flush()?;
    out.get_ref().sync_all()
}

fn main() -> Result<(), Box<dyn Error>> {
    let folder = std::env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: studio_import <new-directory>")?;
    fs::create_dir(&folder)?;
    let input = folder.join("source.wav");
    let project = folder.join("multitrack.hrs");
    let recovery = folder.join("recovery");
    let frames = (1_u32 << 30) / 4 - 11;
    source(File::create_new(&input)?, frames)?;
    let mut doc = StudioDocument::create(&project, &recovery)?;
    let start = Instant::now();
    let asset = doc.import_audio(&input, doc.revision()?, "import-source")?;
    let imported = start.elapsed();
    let publish = Instant::now();
    doc.save()?;
    println!(
        "import_s={:.3} import_save_s={:.3} source_bytes={} canonical_bytes={} frames={}",
        imported.as_secs_f64(),
        publish.elapsed().as_secs_f64(),
        fs::metadata(&input)?.len(),
        asset.extent.length,
        asset.frame_count
    );

    let per_track = asset.frame_count / (TRACKS as u64);
    for index in 0..TRACKS {
        let id = format!("audio-{}", index + 1);
        if index > 0 {
            doc.add_channel(
                &id,
                &format!("Track {}", index + 1),
                "audio",
                doc.revision()?,
                &format!("add-{index}"),
            )?;
        }
        doc.place_audio(
            &asset.id,
            &id,
            0,
            doc.revision()?,
            &format!("place-{index}"),
        )?;
        let clip = doc
            .clips()?
            .into_iter()
            .find(|c| c.placement.channel_id == id)
            .ok_or("missing clip after placement")?;
        let mut placement = clip.placement;
        placement.source_offset = per_track * (index as u64);
        placement.length = per_track;
        doc.edit_audio_region(
            &clip.id,
            &placement,
            doc.revision()?,
            &format!("trim-{index}"),
        )?;
    }
    doc.save()?;
    drop(doc);
    let open = Instant::now();
    let doc = StudioDocument::open(&project, &recovery, OpenMode::Saved)?;
    let clips = doc.clips()?;
    let assets = doc.assets()?;
    if clips.len() != TRACKS || assets != [asset] {
        return Err("saved project did not preserve the imported media and track count".into());
    }
    println!(
        "tracks={} seconds_per_track={:.3} reopen_s={:.3} project_bytes={} project={}",
        clips.len(),
        per_track as f64 / f64::from(RATE),
        open.elapsed().as_secs_f64(),
        fs::metadata(&project)?.len(),
        project.display()
    );
    Ok(())
}
