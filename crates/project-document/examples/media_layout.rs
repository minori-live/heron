//! Local comparison of two MVCC layouts under the same source and read trace.
use std::error::Error;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::num::NonZeroUsize;
use std::path::Path;
use std::time::{Duration, Instant};

use heron_project_document::StudioDocument;
use heron_project_storage::{ProjectStorage, Value};
use sha2::{Digest, Sha256};

const WINDOW: usize = 64 * 1024;
const CHUNK: usize = 1024 * 1024;
struct Measurements {
    digest: [u8; 32],
    total: Duration,
    p95: Duration,
    p99: Duration,
}

fn measure(
    offsets: &[u64],
    mut read: impl FnMut(u64, &mut [u8]) -> Result<(), Box<dyn Error>>,
) -> Result<Measurements, Box<dyn Error>> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0; WINDOW];
    let mut latencies = Vec::with_capacity(offsets.len());
    for &offset in offsets {
        let start = Instant::now();
        read(offset, &mut buffer)?;
        latencies.push(start.elapsed());
        hash.update(&buffer);
    }
    let sum = latencies.iter().sum();
    latencies.sort_unstable();
    Ok(Measurements {
        digest: hash.finalize().into(),
        total: sum,
        p95: latencies[offsets.len() * 95 / 100],
        p99: latencies[offsets.len() * 99 / 100],
    })
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let path = Path::new(
        args.first()
            .ok_or("usage: media_layout <canonical WAV or RF64> [reads]")?,
    );
    let count = args
        .get(1)
        .map(|s| {
            s.to_str()
                .ok_or("invalid count")?
                .parse::<usize>()
                .map_err(|_| "invalid count")
        })
        .transpose()?
        .unwrap_or(4096);
    let len = fs::metadata(path)?.len();
    if len < WINDOW as u64 || count == 0 {
        return Err("supply at least 64 KiB of media and a positive read count".into());
    }
    let mut input = File::open(path)?;
    let mut sha = Sha256::new();
    let mut buffer = vec![0; CHUNK];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        sha.update(&buffer[..n]);
    }
    let source_hash = sha.finalize().into();
    input.rewind()?;
    // Keep both stores on the same volume as the input fixture.
    let parent = path.canonicalize()?;
    let scratch = tempfile::tempdir_in(parent.parent().ok_or("input has no parent")?)?;
    let studio_path = scratch.path().join("extent.hrs");
    let mut doc = StudioDocument::create(&studio_path, &scratch.path().join("recovery"))?;
    let start = Instant::now();
    let asset = doc.import_canonical(source_hash, "audio", &mut input, 0, "asset")?;
    doc.save()?;
    println!(
        "extent import+save {:?}, file {} bytes",
        start.elapsed(),
        fs::metadata(&studio_path)?.len()
    );
    let before = fs::metadata(&studio_path)?.len();
    doc.set_gain("master", -3.0, doc.revision()?, "gain")?;
    let start = Instant::now();
    doc.save()?;
    println!(
        "extent metadata save {:?}, file growth {} bytes",
        start.elapsed(),
        fs::metadata(&studio_path)?.len() - before
    );

    let chunk_path = scratch.path().join("chunks.db");
    let mut db = ProjectStorage::open_working(&chunk_path)?;
    input.rewind()?;
    let start = Instant::now();
    let tx = db.transaction()?;
    tx.connection().execute("SELECT lo_create(1)")?;
    let mut write = tx.connection().prepare("SELECT lo_put(1,?1,?2)")?;
    let mut offset = 0;
    while offset < len {
        let n = (len - offset).min(CHUNK as u64) as usize;
        input.read_exact(&mut buffer[..n])?;
        write.reset()?;
        write.bind_at(NonZeroUsize::MIN, Value::from_i64(offset.try_into()?))?;
        write.bind_at(
            NonZeroUsize::new(2).unwrap(),
            Value::from_slice(&buffer[..n])?,
        )?;
        write.run_ignore_rows()?;
        offset += n as u64;
    }
    drop(write);
    tx.commit()?;
    let saved_chunks = scratch.path().join("chunks.hrs");
    let snapshot = File::create(&saved_chunks)?;
    db.snapshot_to(&snapshot)?;
    snapshot.sync_all()?;
    println!(
        "chunk import+save {:?}, file {} bytes",
        start.elapsed(),
        snapshot.metadata()?.len()
    );
    drop(snapshot);
    drop(db);

    let db = ProjectStorage::open_working(&saved_chunks)?;
    let tx = db.transaction()?;
    let mut stmt = tx.connection().prepare("SELECT lo_get(1,?1,65536)")?;
    let mut state = 57u64;
    let offsets: Vec<_> = (0..count)
        .map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            state % (len - WINDOW as u64 + 1)
        })
        .collect();
    let mut file = File::open(studio_path)?;
    let extent = measure(&offsets, |start, buffer| {
        file.seek(SeekFrom::Start(asset.extent.offset + start))?;
        Ok(file.read_exact(buffer)?)
    })?;
    let chunk = measure(&offsets, |start, buffer| {
        stmt.reset()?;
        stmt.bind_at(NonZeroUsize::MIN, Value::from_i64(start.try_into()?))?;
        let rows = stmt.run_collect_rows()?;
        let bytes = rows
            .first()
            .and_then(|r| r.first())
            .and_then(Value::to_blob)
            .ok_or("missing range")?;
        if bytes.len() != buffer.len() {
            return Err("short range".into());
        }
        buffer.copy_from_slice(bytes);
        Ok(())
    })?;
    if extent.digest != chunk.digest {
        return Err("range checksums differ".into());
    }
    println!(
        "{count} x 64 KiB total/p95/p99: extent {:?}/{:?}/{:?}, chunk {:?}/{:?}/{:?}",
        extent.total, extent.p95, extent.p99, chunk.total, chunk.p95, chunk.p99
    );
    Ok(())
}
