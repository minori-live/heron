use crate::{
    arrangement::{PROJECT_SAMPLE_RATE, rescale},
    document::Snapshot,
    i18n::{caption, formatted, message},
};
use heron_dsp_runtime::{
    MUSICAL_TICKS_PER_QUARTER,
    protocol::{BounceChannelMode, BounceDither, BounceEncoding, BounceNormalization},
    tempo::TempoMap,
};
use heron_native_ui::{form_choice, palette};
use nsh_core::{
    element::{View, input},
    prelude::*,
};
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
    project_rate: u32,
    rate: Signal<Option<u32>>,
    maximum: u64,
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
    pub fn new(sample_rate: u32, output: String, maximum: u64) -> Self {
        Self {
            format: signal(Format::Wav),
            rate: signal(None),
            project_rate: sample_rate,
            maximum,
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
            last: signal(maximum.to_string()),
            output: signal(output),
        }
    }

    pub fn output_name(self, outputs: &[(String, String)]) -> String {
        self.output.with(|id| {
            outputs
                .iter()
                .find(|(key, _)| key == id)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| message("Output"))
        })
    }

    fn bars(self) -> Option<(u64, u64)> {
        let first = self.first.with(|s| s.trim().parse::<u64>().ok())?;
        let last = self.last.with(|s| {
            if s.trim().is_empty() {
                Some(self.maximum)
            } else {
                s.trim().parse::<u64>().ok()
            }
        })?;
        (first >= 1 && first <= last && last <= self.maximum).then_some((first, last))
    }

    pub fn valid_range(self) -> bool {
        !self.output.with(String::is_empty) && self.bars().is_some()
    }

    pub fn read(self) -> Result<Export, String> {
        let rate = self.rate.get_untracked().unwrap_or(self.project_rate);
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
        let (first, last) = self
            .bars()
            .ok_or_else(|| message("The bar range is outside the arrangement"))?;
        Ok(Export {
            encoding,
            rate,
            normalization,
            mode: self.mode.get_untracked(),
            tail: self.tail.get_untracked(),
            bars: (first, Some(last)),
            output: self.output.get_untracked(),
        })
    }

    pub fn form(
        self,
        outputs: Vec<(String, String)>,
        dismiss: impl Fn() + Copy + 'static,
    ) -> impl IntoElement {
        let selected = self.output.get_untracked();
        if !outputs.iter().any(|(key, _)| key == &selected) {
            self.output.set(
                outputs
                    .first()
                    .map(|(id, _)| id.clone())
                    .unwrap_or_default(),
            );
        }
        effect(move || {
            if self.format.get() == Format::Mp3
                && self.rate.get_untracked().unwrap_or(self.project_rate) > 48_000
            {
                self.rate.set(Some(48_000));
            }
        });
        effect(move || {
            if self.depth.get() == 32 {
                self.dither.set(BounceDither::Off);
            }
        });
        let format = field(
            "File format",
            dynamic(move || {
                let entries = ["WAV", "FLAC", "MP3"].map(|name| (name.to_owned(), name.to_owned()));
                let selected = match self.format.get() {
                    Format::Wav => "WAV",
                    Format::Flac => "FLAC",
                    Format::Mp3 => "MP3",
                };
                form_choice(
                    message("File format"),
                    entries.to_vec(),
                    selected.to_owned(),
                    move |format| {
                        self.format.set(match format.as_str() {
                            "FLAC" => Format::Flac,
                            "MP3" => Format::Mp3,
                            _ => Format::Wav,
                        });
                        self.depth.set(24);
                        self.dither.set(BounceDither::Tpdf);
                        self.compression.set("5".into());
                        self.variable.set(false);
                        self.kbps.set(320);
                        self.quality.set("2".into());
                    },
                )
            }),
        );
        let rate = field(
            "Sample rate",
            dynamic(move || {
                let available = |rate| self.format.get() != Format::Mp3 || rate <= 48_000;
                let mut options = Vec::new();
                if available(self.project_rate) {
                    options.push((
                        "project".to_owned(),
                        formatted(
                            "Project ({rate} kHz)",
                            &[("rate", (f64::from(self.project_rate) / 1000.).to_string())],
                        ),
                    ));
                }
                options.extend(
                    heron_project_document::PROJECT_SAMPLE_RATES
                        .into_iter()
                        .filter(|&r| available(r))
                        .map(|r| (r.to_string(), format!("{} kHz", f64::from(r) / 1000.))),
                );
                form_choice(
                    message("Sample rate"),
                    options,
                    self.rate
                        .get()
                        .map_or_else(|| "project".to_owned(), |r| r.to_string()),
                    move |key| self.rate.set(key.parse().ok()),
                )
            }),
        );
        let format = section("Format")
            .child(format)
            .child(rate)
            .child(dynamic(move || self.encoding(dismiss)));
        let multiple_outputs = outputs.len() > 1;
        let channels = section("Channels")
            .child(when(move || multiple_outputs, {
                move || {
                    let outputs = outputs.clone();
                    field(
                        "Output",
                        dynamic(move || {
                            form_choice(
                                message("Output"),
                                outputs.clone(),
                                self.output.get(),
                                move |id| self.output.set(id),
                            )
                        }),
                    )
                }
            }))
            .child(select(
                "Channel mode",
                self.mode,
                &[
                    (BounceChannelMode::Stereo, "Stereo"),
                    (BounceChannelMode::Mono, "Mono"),
                ],
            ))
            .child(when(
                move || self.mode.get() == BounceChannelMode::Mono,
                || {
                    help(message(
                        "Mono safely combines left and right at −6 dB each.",
                    ))
                },
            ));
        let level = section("Level")
            .child(select(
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
                        "True peak target",
                    ),
                ],
            ))
            .child(when(
                move || {
                    matches!(
                        self.normalization.get(),
                        BounceNormalization::TruePeak { .. }
                    )
                },
                move || {
                    number_field("Target (dBTP)", self.target, "−12 … 0", dismiss, || {
                        false
                    })
                },
            ));
        let range = section("Range")
            .child(number_field("Start bar", self.first, "1", dismiss, move || self.bars().is_none()))
            .child(number_field("End bar", self.last, "Project end", dismiss, move || self.bars().is_none()))
            .child(help(formatted("Bars are 1-based and inclusive; the end is the bar line after bar {maximum} at most.",
                &[("maximum", self.maximum.to_string())])))
            .child(tail_option(self.tail));
        view()
            .gap(px(14.))
            .child(pair(format, channels))
            .child(pair(level, range))
    }

    fn encoding(self, dismiss: impl Fn() + Copy + 'static) -> AnyElement {
        let group = view().gap(px(9.));
        let format = self.format.get();
        if format == Format::Mp3 {
            return group
                .child(select(
                    "Bitrate mode",
                    self.variable,
                    &[(false, "CBR"), (true, "VBR")],
                ))
                .child(
                    when(
                        move || self.variable.get(),
                        move || {
                            number_field("VBR quality", self.quality, "0–9", dismiss, || false)
                        },
                    )
                    .otherwise(move || {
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
                    }),
                )
                .into_element();
        }
        let depths: &'static [(u16, &str)] = if format == Format::Wav {
            &[(16, "16-bit PCM"), (24, "24-bit PCM"), (32, "32-bit Float")]
        } else {
            &[(16, "16-bit"), (24, "24-bit")]
        };
        group
            .child(select("Encoding", self.depth, depths))
            .child(
                view()
                    .disabled(move || self.depth.get() == 32)
                    .style_when(move || self.depth.get() == 32, |s| s.opacity(0.55))
                    .child(select(
                        "Dither",
                        self.dither,
                        &[(BounceDither::Off, "Off"), (BounceDither::Tpdf, "TPDF")],
                    )),
            )
            .child(when(
                move || format == Format::Flac,
                move || number_field("Compression", self.compression, "0–8", dismiss, || false),
            ))
            .into_element()
    }
}

fn section(title: &'static str) -> View {
    view()
        .min_w(px(0.))
        .gap(px(9.))
        .p(px(13.))
        .pt(px(18.))
        .mt(px(6.))
        .rounded(px(16.))
        .border_1()
        .border_color(|| rgba(if dark() { 0xffffff17 } else { 0x181c281a }))
        .bg(|| rgba(if dark() { 0xffffff0f } else { 0x1b1d230d }))
        .style_with(|s| {
            if window().width.0 > 660. {
                s.flex_1()
            } else {
                s.w_full()
            }
        })
        .child(
            view()
                .absolute()
                .top(px(-5.))
                .left(px(13.))
                .px(px(5.))
                .bg(|| rgb(palette().surface))
                .rounded(px(4.))
                .child(
                    text(move || message(title).to_uppercase())
                        .text_size(px(7.))
                        .line_height(px(9.))
                        .letter_spacing(px(0.8))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(|| rgb(palette().accent)),
                ),
        )
}

fn help(value: String) -> impl IntoElement {
    text(value)
        .text_size(px(12.))
        .line_height(px(17.))
        .text_color(|| rgb(palette().subtle))
}

fn tail_option(include: Signal<bool>) -> impl IntoElement {
    nsh_base::checkbox().checked(include)
        .on_change(move |checked: &bool| include.set(*checked))
        .accessibility_label(message("Include plug-in tails"))
        .flex_row().items_start().gap(px(8.))
        .indicator_style(move |s| s.bg(if include.get(){rgb(palette().action)}else{rgb(palette().sunken)}).size(px(14.)).mt(px(2.)).rounded(px(4.)).border_1()
            .border_color(rgb(palette().strong)).items_center().justify_center())
        .indicator(text(move || if include.get() { "✓" } else { "" })
            .text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(|| rgb(palette().action_text)))
        .child(view().flex_1().min_w(px(0.)).gap(px(4.))
            .child(caption("Include plug-in tails").text_size(px(9.)).line_height(px(14.)).font_weight(FontWeight::SEMIBOLD))
            .child(caption("Continue rendering after the end bar for reverb, delay, and other effect decay.").text_size(px(7.)).line_height(px(10.5)).text_color(||rgb(palette().subtle))))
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
    view()
        .gap(px(14.))
        .style_with(|s| {
            if window().width.0 > 660. {
                s.flex_row()
            } else {
                s
            }
        })
        .child(left)
        .child(right)
}

fn field(label: &'static str, control: impl IntoElement) -> impl IntoElement {
    view()
        .gap(px(9.))
        .style_with(|s| {
            if window().width.0 > 390. {
                s.flex_row().items_center()
            } else {
                s
            }
        })
        .child(
            caption(label)
                .text_size(px(12.))
                .text_color(|| rgb(palette().muted))
                .style_with(|s| {
                    if window().width.0 > 390. {
                        s.w(px(95.)).flex_shrink_0()
                    } else {
                        s
                    }
                }),
        )
        .child(
            view()
                .min_w(px(0.))
                .style_with(|s| {
                    if window().width.0 > 390. {
                        s.flex_1()
                    } else {
                        s.w_full()
                    }
                })
                .child(control),
        )
}

fn number_field(
    label: &'static str,
    value: Signal<String>,
    placeholder: &'static str,
    dismiss: impl Fn() + 'static,
    invalid: impl Fn() -> bool + 'static,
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
            .h(px(40.))
            .px(px(10.))
            .rounded(px(10.))
            .border_1()
            .border_color(move || {
                rgb(if invalid() {
                    palette().danger
                } else {
                    palette().border
                })
            })
            .bg(|| rgb(palette().daw_raised))
            .text_size(px(9.))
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
            form_choice(message(label), items, selected.to_string(), move |key| {
                if let Some(&(item, _)) = key.parse::<usize>().ok().and_then(|i| variants.get(i)) {
                    value.set(item);
                }
            })
        }),
    )
}

/// Include the project end marker even when the arrangement ends in silence.
pub(super) fn maximum_bar(state: &Snapshot) -> u64 {
    let music = &state.musical;
    let Ok(map) = TempoMap::new(
        music.tempo_events.clone(),
        music.time_signature_events.clone(),
    ) else {
        return 1;
    };
    let end_frame = state
        .clips
        .iter()
        .filter_map(|clip| {
            let asset = state
                .assets
                .iter()
                .find(|asset| asset.id == clip.asset_id)?;
            let placement = &clip.placement;
            let convert = |n| rescale(n, asset.sample_rate, PROJECT_SAMPLE_RATE).ok();
            let offset = convert(placement.source_offset)?;
            let end = convert(placement.source_offset.checked_add(placement.length)?)?;
            u64::try_from(placement.start_frame.checked_add(end - offset)?).ok()
        })
        .max()
        .unwrap_or_default();
    let mut end = map
        .frame_to_tick(end_frame, PROJECT_SAMPLE_RATE)
        .unwrap_or_default();
    if map
        .tick_to_frame(end, PROJECT_SAMPLE_RATE)
        .is_ok_and(|frame| frame < end_frame)
    {
        end = end.saturating_add(1);
    }
    for clip in &music.midi_clips {
        end = end.max(clip.start_tick.saturating_add(clip.length_ticks));
    }
    let end = end.max(music.project_end_tick);
    let signatures = map.time_signature_events();
    let mut count = 0_u64;
    for (i, sig) in signatures.iter().enumerate() {
        if sig.tick >= end {
            break;
        }
        let limit = signatures.get(i + 1).map_or(end, |next| next.tick.min(end));
        let length = u64::from(MUSICAL_TICKS_PER_QUARTER) * 4 * u64::from(sig.numerator)
            / u64::from(sig.denominator);
        count += (limit - sig.tick).div_ceil(length);
    }
    count.clamp(1, 100_000)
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
