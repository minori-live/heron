use crate::i18n::{caption, message};
use heron_dsp_runtime::{
    MUSICAL_TICKS_PER_QUARTER,
    protocol::{BounceChannelMode, BounceDither, BounceEncoding, BounceNormalization},
    tempo::TempoMap,
};
use nsh_base::button;
use nsh_core::{element::input, prelude::*};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Wav,
    Flac,
    Mp3,
}

#[derive(Clone, Copy)]
pub(super) struct Settings {
    format: Signal<Format>,
    rate: Signal<u32>,
    depth: Signal<u16>,
    dither: Signal<BounceDither>,
    compression: Signal<String>,
    variable: Signal<bool>,
    kbps: Signal<u16>,
    quality: Signal<String>,
    normalization: Signal<BounceNormalization>,
    target: Signal<String>,
    mode: Signal<BounceChannelMode>,
    tail: Signal<bool>,
    first: Signal<String>,
    last: Signal<String>,
    output: Signal<String>,
}

pub(super) struct Export {
    pub encoding: BounceEncoding,
    pub rate: u32,
    pub normalization: BounceNormalization,
    pub mode: BounceChannelMode,
    pub tail: bool,
    pub bars: (u64, Option<u64>),
    pub output: String,
}

impl Export {
    pub fn extension(&self) -> &'static str {
        match self.encoding {
            BounceEncoding::WavPcm { .. } | BounceEncoding::WavFloat => "wav",
            BounceEncoding::Flac { .. } => "flac",
            _ => "mp3",
        }
    }
}

impl Settings {
    pub fn new(sample_rate: u32, output: String) -> Self {
        Self {
            format: signal(Format::Wav),
            rate: signal(sample_rate),
            depth: signal(24),
            dither: signal(BounceDither::Tpdf),
            compression: signal("5".into()),
            variable: signal(false),
            kbps: signal(320),
            quality: signal("2".into()),
            normalization: signal(BounceNormalization::OverloadProtection),
            target: signal("-1".into()),
            mode: signal(BounceChannelMode::Stereo),
            tail: signal(true),
            first: signal("1".into()),
            last: signal(String::new()),
            output: signal(output),
        }
    }
    pub fn read(self) -> Result<Export, String> {
        let rate = self.rate.get_untracked();
        let bits = self.depth.get_untracked();
        let dither = self.dither.get_untracked();
        let encoding = match self.format.get_untracked() {
            Format::Wav if bits == 32 => BounceEncoding::WavFloat,
            Format::Wav => BounceEncoding::WavPcm { bits, dither },
            Format::Flac => BounceEncoding::Flac {
                bits: bits.min(24),
                dither,
                compression: number(self.compression, 0..=8, "FLAC compression must be 0–8")?,
            },
            Format::Mp3 if rate > 48_000 => return Err(message("Select 44.1 or 48 kHz for MP3")),
            Format::Mp3 if self.variable.get_untracked() => BounceEncoding::Mp3Vbr {
                quality: number(self.quality, 0..=9, "MP3 quality must be 0–9")?,
            },
            Format::Mp3 => BounceEncoding::Mp3Cbr {
                kbps: self.kbps.get_untracked(),
            },
        };
        let mut normalization = self.normalization.get_untracked();
        if matches!(normalization, BounceNormalization::TruePeak { .. }) {
            normalization = BounceNormalization::TruePeak {
                target_dbtp: number(
                    self.target,
                    -12.0..=0.0,
                    "True peak must be between −12 and 0 dBTP",
                )?,
            };
        }
        let first = number(self.first, 1..=100_000, "Choose a valid start bar")?;
        let last = (!self.last.get_untracked().trim().is_empty())
            .then(|| number(self.last, first..=100_000, "Choose a valid end bar"))
            .transpose()?;
        Ok(Export {
            encoding,
            rate,
            normalization,
            mode: self.mode.get_untracked(),
            tail: self.tail.get_untracked(),
            bars: (first, last),
            output: self.output.get_untracked(),
        })
    }

    pub fn form(self, outputs: Vec<(String, String)>) -> impl IntoElement {
        if let Some((id, _)) = outputs.first()
            && !outputs
                .iter()
                .any(|(k, _)| k == &self.output.get_untracked())
        {
            self.output.set(id.clone());
        }
        effect(move || {
            if self.format.get() == Format::Flac && self.depth.get_untracked() == 32 {
                self.depth.set(24);
            }
            if self.format.get() == Format::Mp3 && self.rate.get_untracked() > 48000 {
                self.rate.set(48000);
            }
        });
        let names = outputs
            .into_iter()
            .map(|(id, name)| {
                let destination = id.clone();
                button()
                    .px(px(8.))
                    .py(px(4.))
                    .style_with(move |s| {
                        s.bg(rgb(if self.output.get() == id {
                            0x45646c
                        } else {
                            0x26313a
                        }))
                    })
                    .on_press(move || self.output.set(destination.clone()))
                    .child(text(name))
            })
            .collect::<Vec<_>>();
        view()
            .gap_2()
            .child(
                view()
                    .flex_row()
                    .gap_2()
                    .items_center()
                    .child(caption("Output"))
                    .child(names),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .child(field("Start bar", self.first))
                    .child(field("End bar (blank for project end)", self.last))
                    .child(choice(
                        "Effect tail",
                        self.tail,
                        &[(true, "On"), (false, "Off")],
                    )),
            )
            .child(choice(
                "Encoding",
                self.format,
                &[
                    (Format::Wav, "WAV"),
                    (Format::Flac, "FLAC"),
                    (Format::Mp3, "MP3"),
                ],
            ))
            .child(dynamic(move || {
                let format = self.format.get();
                let mut row = view().flex_row().flex_wrap().gap_2().items_center();
                if format == Format::Mp3 {
                    row = row.child(choice(
                        "Bitrate mode",
                        self.variable,
                        &[(false, "CBR"), (true, "VBR")],
                    ));
                    if self.variable.get() {
                        row = row.child(field("VBR quality (0–9)", self.quality));
                    } else {
                        row = row.child(choice(
                            "kbps",
                            self.kbps,
                            &[(128, "128"), (192, "192"), (256, "256"), (320, "320")],
                        ));
                    }
                } else {
                    let depths: &[(u16, &str)] = if format == Format::Wav {
                        &[(16, "PCM 16"), (24, "PCM 24"), (32, "Float 32")]
                    } else {
                        &[(16, "PCM 16"), (24, "PCM 24")]
                    };
                    row = row.child(choice("Bit depth", self.depth, depths));
                    if format == Format::Flac {
                        row = row.child(field("FLAC compression (0–8)", self.compression));
                    }
                    if self.depth.get() != 32 || format == Format::Flac {
                        row = row.child(choice(
                            "Dither",
                            self.dither,
                            &[(BounceDither::Off, "Off"), (BounceDither::Tpdf, "TPDF")],
                        ));
                    }
                }
                row
            }))
            .child(choice(
                "Sample rate",
                self.rate,
                &[
                    (44100, "44.1 kHz"),
                    (48000, "48 kHz"),
                    (88200, "88.2 kHz"),
                    (96000, "96 kHz"),
                ],
            ))
            .child(choice(
                "Channels",
                self.mode,
                &[
                    (BounceChannelMode::Stereo, "Stereo"),
                    (BounceChannelMode::Mono, "Mono"),
                ],
            ))
            .child(choice(
                "Normalization",
                self.normalization,
                &[
                    (BounceNormalization::Off, "Off"),
                    (
                        BounceNormalization::OverloadProtection,
                        "Overload protection",
                    ),
                    (
                        BounceNormalization::TruePeak { target_dbtp: -1. },
                        "True peak",
                    ),
                ],
            ))
            .child(dynamic(move || {
                matches!(
                    self.normalization.get(),
                    BounceNormalization::TruePeak { .. }
                )
                .then(|| field("Target (dBTP)", self.target))
            }))
    }
}

fn number<T: std::str::FromStr + PartialOrd>(
    value: Signal<String>,
    bounds: std::ops::RangeInclusive<T>,
    error: &'static str,
) -> Result<T, String> {
    value
        .get_untracked()
        .trim()
        .parse::<T>()
        .ok()
        .filter(|n| bounds.contains(n))
        .ok_or_else(|| message(error))
}

fn field(label: &'static str, value: Signal<String>) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap_1()
        .child(caption(label))
        .child(
            input()
                .label(message(label))
                .w(px(75.))
                .bg(rgb(0x344354))
                .value(value)
                .on_change(move |v: &str| value.set(v.to_owned())),
        )
}

fn choice<T: Copy + PartialEq + 'static>(
    label: &'static str,
    value: Signal<T>,
    variants: &[(T, &'static str)],
) -> impl IntoElement + use<T> {
    let buttons = variants
        .iter()
        .copied()
        .map(|(item, label)| {
            button()
                .px(px(8.))
                .py(px(4.))
                .rounded(px(4.))
                .style_with(move |s| {
                    s.bg(rgb(if value.get() == item {
                        0x45646c
                    } else {
                        0x26313a
                    }))
                })
                .on_press(move || value.set(item))
                .child(caption(label))
        })
        .collect::<Vec<_>>();
    view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_1()
        .child(caption(label))
        .child(buttons)
}

/// A time-signature change starts a new bar, including changes within a bar.
pub(super) fn frames(
    tempo: &TempoMap,
    rate: u32,
    content_end: u64,
    bars: (u64, Option<u64>),
) -> Result<Range<u64>, String> {
    let signatures = tempo.time_signature_events();
    let mut signature = 0;
    let mut tick = 0;
    let mut first = None;
    for bar in 1..=100_000 {
        let sig = signatures[signature];
        let length = u64::from(MUSICAL_TICKS_PER_QUARTER) * 4 * u64::from(sig.numerator)
            / u64::from(sig.denominator);
        let mut next = tick + length;
        if let Some(change) = signatures.get(signature + 1)
            && change.tick <= next
        {
            next = change.tick;
            signature += 1;
        }
        if bar == bars.0 {
            first = Some(tempo.tick_to_frame(tick, rate).map_err(|e| e.to_string())?);
        }
        let end = tempo.tick_to_frame(next, rate).map_err(|e| e.to_string())?;
        if bars.1 == Some(bar) || (bars.1.is_none() && end >= content_end) {
            if let Some(start) = first
                && start < content_end
            {
                return Ok(start..end);
            }
            break;
        }
        if end >= content_end {
            break;
        }
        tick = next;
    }
    Err("The bar range is outside the arrangement".into())
}

#[test]
fn inclusive_bar_selection_uses_the_session_meter_and_tempo() {
    use heron_dsp_runtime::tempo::{TempoEvent, TimeSignatureEvent};
    let q = u64::from(MUSICAL_TICKS_PER_QUARTER);
    let map = TempoMap::new(
        vec![
            TempoEvent {
                tick: 0,
                beats_per_minute: 120.,
            },
            TempoEvent {
                tick: q * 2,
                beats_per_minute: 60.,
            },
        ],
        vec![
            TimeSignatureEvent {
                tick: 0,
                numerator: 4,
                denominator: 4,
            },
            TimeSignatureEvent {
                tick: q * 2,
                numerator: 3,
                denominator: 4,
            },
        ],
    )
    .unwrap();
    assert_eq!(
        frames(&map, 48_000, 200_000, (2, Some(2))).unwrap(),
        48_000..192_000
    );
    assert_eq!(
        frames(&map, 48_000, 200_000, (2, None)).unwrap(),
        48_000..336_000
    );
    assert!(frames(&map, 48_000, 200_000, (4, None)).is_err());
    assert!(frames(&map, 48_000, 200_000, (1, Some(4))).is_err());
}
