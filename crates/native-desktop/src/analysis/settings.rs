use super::PluginAnalysisSettings;
use nsh_core::{element::input, prelude::*};
use std::rc::Rc;

type Apply = fn(&mut PluginAnalysisSettings, &str) -> Result<(), ()>;
#[derive(Clone, Copy)]
struct Field {
    label: &'static str,
    value: Signal<String>,
    apply: Apply,
}

pub struct Settings {
    fields: Vec<Field>,
    pub(super) mid_side: Signal<bool>,
    pub(super) expanded: Signal<bool>,
}

impl Settings {
    pub fn new() -> Rc<Self> {
        let defaults = PluginAnalysisSettings::default();
        macro_rules! number {
            ($field:ident,$name:literal) => {
                Field {
                    label: $name,
                    value: signal(defaults.$field.to_string()),
                    apply: |s, v| {
                        s.$field = v.trim().parse().map_err(|_| ())?;
                        Ok(())
                    },
                }
            };
        }
        macro_rules! string {
            ($field:ident,$name:literal) => {
                Field {
                    label: $name,
                    value: signal(defaults.$field.clone()),
                    apply: |s, v| {
                        s.$field = v.trim().to_owned();
                        Ok(())
                    },
                }
            };
        }
        macro_rules! triple {
            ($field:ident,$name:literal) => {
                Field {
                    label: $name,
                    value: signal(defaults.$field.map(|v| v.to_string()).join(", ")),
                    apply: |s, v| {
                        s.$field = v
                            .split(',')
                            .map(|v| v.trim().parse::<f64>())
                            .collect::<Result<Vec<_>, _>>()
                            .map_err(|_| ())?
                            .try_into()
                            .map_err(|_| ())?;
                        Ok(())
                    },
                }
            };
        }
        Rc::new(Self {
            fields: vec![
                number!(sample_rate, "Sample rate (44100, 48000, 88200, 96000 Hz)"),
                number!(block_size, "Block size (64, 128, 256, 512, 1024 frames)"),
                number!(level_dbfs, "Excitation level (−60 to +12 dBFS)"),
                number!(start_hz, "Start frequency (Hz)"),
                number!(end_hz, "End frequency (Hz)"),
                number!(sweep_seconds, "Sweep duration (1–8 s)"),
                number!(tail_seconds, "Tail duration (0.25–5 s)"),
                number!(tone_hz, "Distortion tone (Hz)"),
                number!(model_order, "Model order (3–7)"),
                string!(linear_excitation, "Excitation (sweep, delta, random)"),
                number!(fft_size, "FFT size (16384, 32768, 65536)"),
                string!(
                    processing_speed,
                    "Processing speed (realtime, x2, x4, ultra)"
                ),
                number!(ramp_start_dbfs, "Ramp start (dBFS)"),
                number!(ramp_end_dbfs, "Ramp end (dBFS)"),
                number!(ramp_step_db, "Ramp step (0.5–12 dB)"),
                number!(ramp_seconds, "Ramp step duration (0.4–1.5 s)"),
                triple!(dynamics_levels_dbfs, "Dynamics levels (three dBFS values)"),
                triple!(
                    dynamics_seconds,
                    "Dynamics durations (three seconds values)"
                ),
            ],
            mid_side: signal(defaults.mid_side),
            expanded: signal(false),
        })
    }

    pub fn read(&self) -> Result<PluginAnalysisSettings, String> {
        let mut settings = PluginAnalysisSettings {
            mid_side: self.mid_side.get_untracked(),
            ..Default::default()
        };
        for f in &self.fields {
            (f.apply)(&mut settings, &f.value.get_untracked())
                .map_err(|()| format!("Invalid {}", f.label))?;
        }
        if !settings.valid() {
            return Err(
                "Check measurement ranges, frequency limits and processing settings".into(),
            );
        }
        Ok(settings)
    }

    pub fn track(&self) {
        self.mid_side.get();
        for field in &self.fields {
            field.value.with(|_| ());
        }
    }
    pub fn level_control(&self) -> impl IntoElement + use<> {
        use nsh_base::{SliderValue, slider};
        let level = self.fields[2].value;
        let p = heron_native_ui::palette();
        view()
            .flex_row()
            .items_center()
            .gap_1()
            .child(
                text(crate::i18n::message("Level"))
                    .text_size(px(10.))
                    .text_color(rgb(p.muted)),
            )
            .child(
                slider()
                    .w(px(140.))
                    .min(-60.)
                    .max(12.)
                    .step(0.5)
                    .value(move || Some(SliderValue::Single(level.get().parse().unwrap_or(-12.))))
                    .track_class("h-6 justify-center")
                    .accessibility_label(crate::i18n::message("Input level"))
                    .indicator_class(format!(
                        "h-2 rounded-full border border-[#{:06x}] bg-[#{:06x}]",
                        p.strong, p.hover
                    ))
                    .range_class(format!("rounded-full bg-[#{:06x}]", p.action))
                    .thumb_class(format!("size-4 rounded-full bg-[#{:06x}]", p.action))
                    .on_change_end(move |v: &SliderValue| {
                        if let SliderValue::Single(v) = v {
                            level.set(v.to_string());
                        }
                    }),
            )
            .child(
                text(move || format!("{:.1} dBFS", level.get().parse::<f32>().unwrap_or(-18.)))
                    .text_size(px(10.))
                    .font_family("Cascadia Mono")
                    .min_w(px(72.)),
            )
    }
    pub fn view(&self) -> impl IntoElement + use<> {
        let p = heron_native_ui::palette();
        let mut form = view().p(px(12.)).gap_2();
        for field in &self.fields {
            let value = field.value;
            form = form.child(
                view()
                    .gap_1()
                    .child(
                        text(crate::i18n::message(field.label))
                            .text_xs()
                            .text_color(rgb(p.muted)),
                    )
                    .child(
                        input()
                            .h(px(28.))
                            .px(px(6.))
                            .bg(rgb(p.sunken))
                            .border_1()
                            .border_color(rgb(p.border))
                            .value(value)
                            .on_change(move |v: &str| value.set(v.into())),
                    ),
            );
        }
        form
    }
}
