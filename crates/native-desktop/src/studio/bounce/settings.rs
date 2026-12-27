use crate::i18n::{caption, message};
use heron_dsp_runtime::{
    MUSICAL_TICKS_PER_QUARTER,
    protocol::{BounceChannelMode, BounceDither, BounceEncoding, BounceNormalization},
    tempo::TempoMap,
};
use heron_native_ui::palette;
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

    pub fn form(
        self,
        outputs: Vec<(String, String)>,
        dismiss: impl Fn() + Copy + 'static,
    ) -> impl IntoElement {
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
        let output = field(
            "Output",
            dynamic(move || {
                heron_native_ui::choice(
                    message("Output"),
                    outputs.clone(),
                    self.output.get(),
                    move |id| self.output.set(id),
                )
            }),
        );
        let range = view()
            .flex_row()
            .gap(px(10.))
            .child(view().flex_1().min_w(px(0.)).child(number_field(
                "Start bar",
                self.first,
                "1",
                dismiss,
            )))
            .child(view().flex_1().min_w(px(0.)).child(number_field(
                "End bar",
                self.last,
                "Project end",
                dismiss,
            )));
        let mode = segments(
            "Channel mode",
            self.mode,
            &[
                (BounceChannelMode::Stereo, "Stereo"),
                (BounceChannelMode::Mono, "Mono"),
            ],
        );
        let tail = segments("Effect tail", self.tail, &[(true, "On"), (false, "Off")]);
        let format = segments(
            "File format",
            self.format,
            &[
                (Format::Wav, "WAV"),
                (Format::Flac, "FLAC"),
                (Format::Mp3, "MP3"),
            ],
        );
        let rate = field(
            "Sample rate",
            dynamic(move || {
                let options = heron_project_document::PROJECT_SAMPLE_RATES
                    .into_iter()
                    .filter(|&r| self.format.get() != Format::Mp3 || r <= 48_000)
                    .map(|r| (r.to_string(), format!("{} kHz", f64::from(r) / 1000.)))
                    .collect();
                heron_native_ui::choice(
                    message("Sample rate"),
                    options,
                    self.rate.get().to_string(),
                    move |key| {
                        if let Ok(rate) = key.parse() {
                            self.rate.set(rate);
                        }
                    },
                )
            }),
        );
        view()
            .gap(px(14.))
            .child(pair(output, mode))
            .child(pair(range, tail))
            .child(view().h(px(1.)).bg(|| rgb(palette().border)))
            .child(pair(format, rate))
            .child(dynamic(move || self.encoding(dismiss)))
            .child(dynamic(move || {
                let normal = select(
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
                );
                if matches!(
                    self.normalization.get(),
                    BounceNormalization::TruePeak { .. }
                ) {
                    pair(
                        normal,
                        number_field("Target (dBTP)", self.target, "−12 … 0", dismiss),
                    )
                    .into_element()
                } else {
                    normal.into_element()
                }
            }))
    }

    fn encoding(self, dismiss: impl Fn() + Copy + 'static) -> AnyElement {
        match self.format.get() {
            Format::Mp3 => {
                let mode = segments(
                    "Bitrate mode",
                    self.variable,
                    &[(false, "CBR"), (true, "VBR")],
                );
                let quality = if self.variable.get() {
                    number_field("VBR quality (0–9)", self.quality, "2", dismiss).into_element()
                } else {
                    select(
                        "Bitrate",
                        self.kbps,
                        &[
                            (128, "128 kbps"),
                            (192, "192 kbps"),
                            (256, "256 kbps"),
                            (320, "320 kbps"),
                        ],
                    )
                    .into_element()
                };
                pair(mode, quality).into_element()
            }
            format => {
                let depths: &'static [(u16, &str)] = if format == Format::Wav {
                    &[(16, "16-bit PCM"), (24, "24-bit PCM"), (32, "32-bit Float")]
                } else {
                    &[(16, "16-bit PCM"), (24, "24-bit PCM")]
                };
                let depth = select("Bit depth", self.depth, depths);
                if self.depth.get() == 32 && format == Format::Wav {
                    return depth.into_element();
                }
                let dither = segments(
                    "Dither",
                    self.dither,
                    &[(BounceDither::Off, "Off"), (BounceDither::Tpdf, "TPDF")],
                );
                if format == Format::Flac {
                    let compression = number_field("Compression", self.compression, "0–8", dismiss);
                    pair(pair(depth, compression), dither).into_element()
                } else {
                    pair(depth, dither).into_element()
                }
            }
        }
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

fn pair(left: impl IntoElement, right: impl IntoElement) -> impl IntoElement {
    let column = || {
        view().min_w(px(0.)).style_with(|s| {
            if window().width.0 >= 560. {
                s.flex_1()
            } else {
                s.w_full()
            }
        })
    };
    view()
        .style_with(|s| {
            if window().width.0 >= 560. {
                s.flex_row()
            } else {
                s
            }
        })
        .gap(px(14.))
        .child(column().child(left))
        .child(column().child(right))
}

fn field(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    view()
        .gap(px(6.))
        .child(
            caption(label)
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(|| rgb(palette().muted)),
        )
        .child(control)
}

fn number_field(
    label: &'static str,
    value: Signal<String>,
    placeholder: &'static str,
    dismiss: impl Fn() + 'static,
) -> impl IntoElement {
    field(
        label,
        input()
            .label(message(label))
            .placeholder(message(placeholder))
            .placeholder_color(|| rgb(palette().subtle))
            .caret_color(|| rgb(palette().action))
            .select_text_on_focus(true)
            .w_full()
            .h(px(32.))
            .px(px(10.))
            .rounded(px(5.))
            .border_1()
            .border_color(|| rgb(palette().strong))
            .bg(|| rgb(palette().sunken))
            .text_size(px(13.))
            .text_color(|| rgb(palette().text))
            .app_class("focus-visible:outline-2")
            .value(value)
            .on_key_press(move |key: &str| {
                if key == "Escape" {
                    dismiss();
                }
            })
            .on_change(move |v: &str| value.set(v.to_owned())),
    )
}

fn select<T: Copy + PartialEq + 'static>(
    label: &'static str,
    value: Signal<T>,
    variants: &'static [(T, &'static str)],
) -> impl IntoElement {
    field(
        label,
        dynamic(move || {
            let items = variants
                .iter()
                .enumerate()
                .map(|(i, (_, title))| (i.to_string(), message(title)))
                .collect();
            let current = value.get();
            let selected = variants
                .iter()
                .position(|(item, _)| *item == current)
                .unwrap_or_default();
            heron_native_ui::choice(message(label), items, selected.to_string(), move |key| {
                if let Some(&(item, _)) = key.parse::<usize>().ok().and_then(|i| variants.get(i)) {
                    value.set(item);
                }
            })
        }),
    )
}

fn segments<T: Copy + PartialEq + 'static>(
    label: &'static str,
    value: Signal<T>,
    variants: &[(T, &'static str)],
) -> impl IntoElement + use<T> {
    let buttons = variants
        .iter()
        .copied()
        .map(|(item, title)| {
            let selected = move || value.get() == item;
            button()
                .flex_1()
                .min_w(px(0.))
                .h_full()
                .rounded(px(4.))
                .items_center()
                .justify_center()
                .selected(selected)
                .accessibility_label(format!("{} · {}", message(label), message(title)))
                .bg(move || {
                    rgb(if selected() {
                        palette().raised
                    } else {
                        palette().sunken
                    })
                })
                .app_class("hover:opacity-80 active:opacity-70 focus-visible:outline-2")
                .on_press(move || value.set(item))
                .child(
                    caption(title)
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || {
                            rgb(if selected() {
                                palette().action
                            } else {
                                palette().muted
                            })
                        }),
                )
        })
        .collect::<Vec<_>>();
    field(
        label,
        view()
            .h(px(32.))
            .flex_row()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(6.))
            .border_1()
            .border_color(|| rgb(palette().strong))
            .bg(|| rgb(palette().sunken))
            .child(buttons),
    )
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
