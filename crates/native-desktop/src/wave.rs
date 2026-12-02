use heron_audio_host::engine::media::MediaFile;
use heron_dsp_runtime::protocol::MediaFileRange;
use nsh_core::prelude::*;
use std::{
    io,
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

const WIDTH: usize = 480;
const HEIGHT: f32 = 64.0;

pub fn peaks(
    path: &Path,
    range: &MediaFileRange,
    cancel: &AtomicBool,
) -> io::Result<Vec<(f32, f32)>> {
    let source = MediaFile::open(path, Some(range))?;
    let wave = source.open_wave()?;
    let frames = wave.frames;
    sample_window(wave, 0..frames, WIDTH, cancel)
}

fn sample_window(
    wave: heron_audio_host::engine::media::MediaWave,
    frames: Range<u64>,
    pixels: usize,
    cancel: &AtomicBool,
) -> io::Result<Vec<(f32, f32)>> {
    let end = frames.end.min(wave.frames);
    let length = end.saturating_sub(frames.start);
    let pixels = (pixels as u64).min(length);
    if pixels == 0 {
        return Ok(Vec::new());
    }
    let channels = usize::from(wave.format.channel_count);
    let mut reader = wave.reader.audio_frame_reader().map_err(io::Error::other)?;
    reader.locate(frames.start).map_err(io::Error::other)?;
    let mut scratch = vec![0_f32; 4096 * channels];
    let mut peaks = Vec::with_capacity(pixels as usize);
    let mut read = 0;
    for pixel in 1..=pixels {
        let boundary = (u128::from(length) * u128::from(pixel) / u128::from(pixels)) as u64;
        let (mut low, mut high) = (1_f32, -1_f32);
        while read < boundary {
            if cancel.load(Ordering::Relaxed) {
                return Ok(Vec::new());
            }
            let count = (boundary - read).min(4096);
            let block = &mut scratch[..count as usize * channels];
            if reader.read_frames(block).map_err(io::Error::other)? != count {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            for sample in block {
                let level = if sample.is_finite() {
                    sample.clamp(-1., 1.)
                } else {
                    0.
                };
                low = low.min(level);
                high = high.max(level);
            }
            read += count;
        }
        peaks.push((low, high));
    }
    Ok(peaks)
}

pub fn region(
    path: PathBuf,
    media: MediaFileRange,
    frames: Range<u64>,
    width: f32,
) -> impl IntoElement {
    // A zoom/pan disposes the old element. Limit simultaneous disk scans and
    // have already-running workers stop at the next 4096-frame boundary.
    static SCANS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let cancelled = Arc::new(AtomicBool::new(false));
    let retired = Arc::clone(&cancelled);
    cleanup(move || retired.store(true, Ordering::Relaxed));
    let values = signal(Vec::new());
    spawn(async move {
        let Ok(permit) = SCANS.acquire().await else {
            return;
        };
        let result = blocking(move || {
            let _permit = permit;
            let source = MediaFile::open(path, Some(&media))?;
            sample_window(
                source.open_wave()?,
                frames,
                width.ceil() as usize,
                &cancelled,
            )
        })
        .await;
        if let Ok(Ok(peaks)) = result {
            values.set(peaks);
        }
    });
    dynamic(move || paint_peaks(values.get(), width, 22.))
}

pub fn draw(peaks: Vec<(f32, f32)>) -> impl IntoElement {
    paint_peaks(peaks, WIDTH as f32, HEIGHT)
}

fn paint_peaks(peaks: Vec<(f32, f32)>, width: f32, height: f32) -> impl IntoElement {
    let mut paint = Painter::new()
        .stroke_color(rgb(0x85dccc))
        .line_width(1.0)
        .begin_path();
    let count = peaks.len() as f32;
    for (i, (min, max)) in peaks.into_iter().enumerate() {
        let x = (i as f32 + 0.5) * width / count;
        paint = paint.move_to(x, (1.0 - max) * height * 0.5).line_to(
            x,
            ((1.0 - min) * height * 0.5).max((1.0 - max) * height * 0.5 + 1.0),
        );
    }
    canvas(paint.stroke())
        .w(px(width))
        .h(px(height))
        .bg(rgb(0x253644))
}
