use heron_audio_host::engine::media::MediaFile;
use heron_dsp_runtime::protocol::MediaFileRange;
use nsh_core::prelude::*;
use std::{
    cell::RefCell,
    collections::VecDeque,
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

#[derive(Clone, PartialEq, Eq)]
struct PeakWindow {
    source: String,
    frames: Range<u64>,
    pixels: usize,
    aggregate: bool,
}
type Channels = Arc<Vec<Vec<(f32, f32)>>>;
thread_local! {
    // Immutable media is content-addressed across project copies. Track
    // selection and amplitude changes can reuse the same decoded peaks.
    static WINDOWS:RefCell<VecDeque<(PeakWindow,Channels)>>=const{RefCell::new(VecDeque::new())};
}

pub fn peaks(
    path: &Path,
    range: &MediaFileRange,
    cancel: &AtomicBool,
) -> io::Result<Vec<(f32, f32)>> {
    let source = MediaFile::open(path, Some(range))?;
    let wave = source.open_wave()?;
    let frames = wave.frames;
    Ok(sample_window(wave, 0..frames, WIDTH, true, cancel)?
        .pop()
        .unwrap_or_default())
}

fn sample_window(
    wave: heron_audio_host::engine::media::MediaWave,
    frames: Range<u64>,
    pixels: usize,
    aggregate: bool,
    cancel: &AtomicBool,
) -> io::Result<Vec<Vec<(f32, f32)>>> {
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
    let lanes = if aggregate { 1 } else { channels };
    let mut peaks = vec![Vec::with_capacity(pixels as usize); lanes];
    let mut extrema = vec![(1_f32, -1_f32); lanes];
    let mut read = 0;
    for pixel in 1..=pixels {
        let boundary = (u128::from(length) * u128::from(pixel) / u128::from(pixels)) as u64;
        extrema.fill((1., -1.));
        while read < boundary {
            if cancel.load(Ordering::Relaxed) {
                return Ok(Vec::new());
            }
            let count = (boundary - read).min(4096);
            let block = &mut scratch[..count as usize * channels];
            if reader.read_frames(block).map_err(io::Error::other)? != count {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            for (i, sample) in block.iter().enumerate() {
                let level = if sample.is_finite() {
                    sample.clamp(-1., 1.)
                } else {
                    0.
                };
                let (low, high) = &mut extrema[if aggregate { 0 } else { i % channels }];
                *low = low.min(level);
                *high = high.max(level);
            }
            read += count;
        }
        for (p, &pair) in peaks.iter_mut().zip(&extrema) {
            p.push(pair);
        }
    }
    Ok(peaks)
}

pub fn region(
    path: PathBuf,
    media: MediaFileRange,
    frames: Range<u64>,
    width: f32,
    height: f32,
    amplitude: f32,
    aggregate: bool,
) -> impl IntoElement {
    // A zoom/pan disposes the old element. Limit simultaneous disk scans and
    // have already-running workers stop at the next 4096-frame boundary.
    static SCANS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let cancelled = Arc::new(AtomicBool::new(false));
    let retired = Arc::clone(&cancelled);
    cleanup(move || retired.store(true, Ordering::Relaxed));
    let key = PeakWindow {
        source: media.asset_id.clone(),
        frames: frames.clone(),
        pixels: width.ceil() as usize,
        aggregate,
    };
    let cached = WINDOWS.with_borrow_mut(|entries| {
        let i = entries.iter().position(|(k, _)| k == &key)?;
        let item = entries.remove(i)?;
        let channels = item.1.clone();
        entries.push_back(item);
        Some(channels)
    });
    let scan = cached.is_none();
    let values = signal(cached.unwrap_or_default());
    spawn(async move {
        if !scan {
            return;
        }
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
                aggregate,
                &cancelled,
            )
        })
        .await;
        if let Ok(Ok(peaks)) = result
            && !peaks.is_empty()
        {
            let channels = Arc::new(peaks);
            WINDOWS.with_borrow_mut(|entries| {
                entries.push_back((key, channels.clone()));
                // Keep roughly four MiB of display samples, independent of the media size.
                let mut used = entries
                    .iter()
                    .map(|(_, v)| v.iter().map(Vec::len).sum::<usize>())
                    .sum::<usize>();
                while used > 524_288 {
                    let Some((_, removed)) = entries.pop_front() else {
                        break;
                    };
                    used -= removed.iter().map(Vec::len).sum::<usize>();
                }
            });
            values.set(channels);
        }
    });
    dynamic(move || {
        let channels = values.get();
        let h = height / channels.len().max(1) as f32;
        view().child(
            channels
                .iter()
                .map(|peaks| paint_peaks(peaks, width, h, amplitude))
                .collect::<Vec<_>>(),
        )
    })
}

pub fn draw(peaks: Vec<(f32, f32)>) -> impl IntoElement {
    paint_peaks(&peaks, WIDTH as f32, HEIGHT, 1.)
}

fn paint_peaks(
    peaks: &[(f32, f32)],
    width: f32,
    height: f32,
    amplitude: f32,
) -> impl IntoElement + use<> {
    let mut paint = Painter::new()
        .stroke_color(rgb(heron_native_ui::palette().wave_peak))
        .line_width(1.0)
        .begin_path();
    let count = peaks.len() as f32;
    for (i, &(min, max)) in peaks.iter().enumerate() {
        let min = (min * amplitude).max(-1.);
        let max = (max * amplitude).min(1.);
        let x = (i as f32 + 0.5) * width / count;
        paint = paint.move_to(x, (1.0 - max) * height * 0.5).line_to(
            x,
            ((1.0 - min) * height * 0.5).max((1.0 - max) * height * 0.5 + 1.0),
        );
    }
    canvas(paint.stroke())
        .w(px(width))
        .h(px(height))
        .bg(rgb(heron_native_ui::palette().clip_body))
}
