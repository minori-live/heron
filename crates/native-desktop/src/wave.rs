use heron_audio_host::engine::{media::MediaFile, waveform};
use heron_dsp_runtime::protocol::MediaFileRange;
use nsh_core::prelude::*;
use std::{io, path::Path};

const WIDTH: usize = 480;
const HEIGHT: f32 = 64.0;

pub fn peaks(path: &Path, range: &MediaFileRange) -> io::Result<Vec<(f32, f32)>> {
    let source = MediaFile::open(path, Some(range))?;
    let wave = waveform::analyze(&source)?;
    let stride = 2 * usize::from(wave.channels);
    let level = wave
        .levels
        .iter()
        .rev()
        .find(|level| level.peaks.len() / stride >= WIDTH)
        .or_else(|| wave.levels.first())
        .ok_or_else(|| io::Error::other("Audio contains no samples"))?;
    let buckets = level.peaks.len() / stride;
    let pixels = buckets.min(WIDTH);
    Ok((0..pixels)
        .map(|x| {
            let first = x * buckets / pixels;
            let end = (x + 1) * buckets / pixels;
            level.peaks[first * stride..end * stride]
                .as_chunks::<2>()
                .0
                .iter()
                .fold((1.0_f32, -1.0_f32), |(low, high), pair| {
                    (low.min(pair[0]), high.max(pair[1]))
                })
        })
        .collect())
}

pub fn draw(peaks: Vec<(f32, f32)>) -> impl IntoElement {
    let mut paint = Painter::new()
        .stroke_color(rgb(0x85dccc))
        .line_width(1.0)
        .begin_path();
    let width = peaks.len() as f32;
    for (i, (min, max)) in peaks.into_iter().enumerate() {
        let x = (i as f32 + 0.5) * WIDTH as f32 / width;
        paint = paint.move_to(x, (1.0 - max) * HEIGHT * 0.5).line_to(
            x,
            ((1.0 - min) * HEIGHT * 0.5).max((1.0 - max) * HEIGHT * 0.5 + 1.0),
        );
    }
    canvas(paint.stroke())
        .w(px(WIDTH as f32))
        .h(px(HEIGHT))
        .bg(rgb(0x253644))
}
