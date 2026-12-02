use super::PluginAnalysisSettings;
use crate::app::action;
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
    mid_side: Signal<bool>,
    expanded: Signal<bool>,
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
        self.expanded.set(false);
        Ok(settings)
    }

    pub fn view(self: &Rc<Self>) -> impl IntoElement + use<> {
        let settings = Rc::clone(self);
        let opened = self.expanded;
        view()
            .gap_2()
            .child(action("Measurement settings", move || {
                opened.set(!opened.get_untracked())
            }))
            .child(when(
                move || opened.get(),
                move || {
                    let mode = settings.mid_side;
                    let mut form = view().gap_1().child(dynamic(move || {
                        action(
                            if mode.get() { "Mid/side" } else { "Left/right" },
                            move || mode.set(!mode.get_untracked()),
                        )
                    }));
                    for f in &settings.fields {
                        let value = f.value;
                        form = form.child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap_2()
                                .child(text(f.label).w(px(360.)))
                                .child(
                                    input()
                                        .w(px(150.))
                                        .bg(rgb(0x344354))
                                        .text_color(rgb(0xebeff3))
                                        .value(value)
                                        .on_change(move |v: &str| value.set(v.to_owned())),
                                ),
                        );
                    }
                    form
                },
            ))
    }
}
