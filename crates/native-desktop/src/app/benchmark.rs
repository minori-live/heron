use super::dialog;
use crate::{
    audio::AudioSession,
    builtin,
    i18n::{caption, message},
    plugin_instance,
    tasks::WindowTasks,
};
use heron_dsp_runtime::protocol::{
    AudioBenchmarkReport, BinaryPayload, ControlCommand, ControlResult, PluginStateEnvelope,
};
use heron_native_ui::{feedback, palette};
use nsh_core::{
    element::{AccessibilityRole, ImageSrc, svg},
    prelude::*,
};
use std::{hint::black_box, rc::Rc, sync::Arc, time::Instant};

#[derive(Clone, PartialEq)]
struct Report {
    dsp: AudioBenchmarkReport,
    requests: Metric,
    concurrent: Metric,
    telemetry: Metric,
}
#[derive(Clone, PartialEq)]
struct Metric {
    p50: f64,
    p99: f64,
    rate: f64,
}
impl Metric {
    fn measured(mut samples: Vec<f64>, operations: usize, start: Instant) -> Self {
        let rate = operations as f64 / start.elapsed().as_secs_f64();
        samples.sort_by(f64::total_cmp);
        let percentile = |q: usize| samples[(samples.len() * q).div_ceil(100) - 1];
        Self {
            p50: percentile(50),
            p99: percentile(99),
            rate,
        }
    }
}
async fn echo(audio: &AudioSession, payload: &BinaryPayload) -> Result<(), String> {
    match audio
        .request(ControlCommand::BenchmarkEcho {
            payload: payload.clone(),
        })
        .await?
    {
        ControlResult::BenchmarkEcho { payload: returned } if returned == *payload => Ok(()),
        _ => Err(message("Unexpected audio engine response")),
    }
}
async fn suite(audio: &Arc<AudioSession>) -> Result<Report, String> {
    let locator = blocking(|| {
        let gain = builtin::inventory()?
            .into_iter()
            .find(|p| p.builtin_id == "live.minori.heron.gain")
            .ok_or("Heron Gain is unavailable")?;
        builtin::resolve(&gain.builtin_id, &gain.portable_locator(), false)
    })
    .await
    .map_err(|e| e.to_string())??;
    let prefix = uuid::Uuid::new_v4();
    let mut instances = Vec::new();
    let routing = Default::default();
    let result = async {
        for index in 0..64 {
            let id = format!("benchmark-{prefix}-{index}");
            plugin_instance::load(
                audio,
                &id,
                plugin_instance::Load {
                    locator: locator.clone(),
                    instrument: false,
                    state: PluginStateEnvelope {
                        version: 1,
                        chunks: Vec::new(),
                    },
                    rate: 48_000,
                    ara_factory_class_id: None,
                    routing: &routing,
                },
            )
            .await?;
            instances.push(id);
        }
        let ControlResult::AudioBenchmark { report } = audio
            .request(ControlCommand::RunAudioBenchmark {
                plugin_instance_ids: instances.clone(),
            })
            .await?
        else {
            return Err(message("Unexpected audio engine response"));
        };
        Ok(report)
    }
    .await;
    let mut cleanup = Ok(());
    for id in instances.iter().rev() {
        if let Err(error) = plugin_instance::unload(audio, id).await {
            cleanup = Err(error);
        }
    }
    let dsp = result?;
    cleanup?;
    // The host matches concurrent requests by ID.
    let native = Arc::clone(audio);
    let (requests, concurrent, telemetry) = blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .map_err(|e| e.to_string())?;
        runtime.block_on(boundary(native))
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(Report {
        dsp,
        requests,
        concurrent,
        telemetry,
    })
}
async fn boundary(audio: Arc<AudioSession>) -> Result<(Metric, Metric, Metric), String> {
    let payload = BinaryPayload::inline(vec![0xa5; 256]);
    for _ in 0..4 {
        echo(&audio, &payload).await?;
    }
    let start = Instant::now();
    let mut samples = Vec::with_capacity(50);
    for _ in 0..50 {
        let t = Instant::now();
        echo(&audio, &payload).await?;
        samples.push(t.elapsed().as_secs_f64() * 1e6);
    }
    let inline = Metric::measured(samples, 50, start);
    let start = Instant::now();
    let mut pending = tokio::task::JoinSet::new();
    for _ in 0..32 {
        let audio = Arc::clone(&audio);
        let payload = payload.clone();
        pending.spawn(async move {
            let t = Instant::now();
            echo(&audio, &payload).await?;
            Ok::<_, String>(t.elapsed().as_secs_f64() * 1e6)
        });
    }
    let mut samples = Vec::with_capacity(32);
    while let Some(response) = pending.join_next().await {
        samples.push(response.map_err(|e| e.to_string())??);
    }
    let concurrent = Metric::measured(samples, 32, start);
    let start = Instant::now();
    let mut samples = Vec::with_capacity(1000);
    for _ in 0..1000 {
        let t = Instant::now();
        black_box(audio.host.telemetry());
        samples.push(t.elapsed().as_secs_f64() * 1e6);
    }
    Ok((inline, concurrent, Metric::measured(samples, 1000, start)))
}

impl Report {
    fn rating(&self) -> &'static str {
        let dsp = self.dsp.worst_p99_deadline_utilization_percent;
        let dsp_rank = [20., 40., 70.]
            .into_iter()
            .filter(|threshold| dsp > *threshold)
            .count();
        let bridge = (1000. / self.requests.p99).min(self.concurrent.rate / 5000.);
        let bridge_rank = if cfg!(debug_assertions) {
            0
        } else {
            [1., 0.75, 0.5]
                .into_iter()
                .filter(|threshold| bridge < *threshold)
                .count()
        };
        ["Excellent", "Good", "Basic", "Limited headroom"][dsp_rank.max(bridge_rank)]
    }
}
#[derive(Clone)]
pub(super) struct Benchmark {
    pub(super) running: Signal<bool>,
    report: Signal<Option<Result<Rc<Report>, String>>>,
    tasks: WindowTasks,
    audio: Arc<AudioSession>,
}
impl Benchmark {
    pub(super) fn new(audio: Arc<AudioSession>) -> Self {
        Self {
            audio,
            running: signal(false),
            report: signal(None),
            tasks: WindowTasks::here(),
        }
    }
    fn run(&self) {
        if self.running.get_untracked() {
            return;
        }
        self.running.set(true);
        let this = self.clone();
        self.tasks.spawn(async move {
            let report = suite(&this.audio).await.map(Rc::new);
            this.report.set(Some(report));
            this.running.set(false);
        });
    }
    pub(super) fn panel(&self) -> impl IntoElement + use<> {
        let this = self.clone();
        dynamic(move || {
            if this.running.get() {
                return running_panel().into_element();
            }
            let report = this.report.get();
            let again = this.clone();
            let mut body = view().gap(px(20.));
            let next = match report {
                None => {
                    let description = caption(
                        "Runs a short local test of DSP deadlines with bundled VST3 effects and the embedded native bridge. It does not use your audio devices or change the project.",
                    );
                    let tip = caption(
                        "Pause playback and close CPU-heavy apps for a representative result.",
                    );
                    body = body
                        .child(
                            description
                                .max_w(px(608.))
                                .text_size(px(14.))
                                .line_height(px(21.))
                                .text_color(|| rgb(palette().muted)),
                        )
                        .child(
                            view()
                                .gap(px(4.))
                                .py(px(12.))
                                .px(px(16.))
                                .rounded(px(16.))
                                .bg(|| rgba(palette().warning_fill << 8 | 26))
                                .border_1()
                                .border_color(|| rgba(palette().warning_fill << 8 | 61))
                                .child(
                                    caption("Before you start")
                                        .text_size(px(14.))
                                        .line_height(px(21.))
                                        .text_color(|| rgb(palette().warning_fill))
                                        .font_weight(FontWeight::SEMIBOLD),
                                )
                                .child(
                                    tip.text_size(px(12.))
                                        .line_height(px(18.))
                                        .text_color(|| rgb(palette().muted)),
                                ),
                        );
                    "Run benchmark"
                }
                Some(Err(e)) => {
                    body = body
                        .child(heron_native_ui::heading(|| {
                            message("Performance test did not finish")
                        }))
                        .child(text(e));
                    "Try again"
                }
                Some(Ok(r)) => {
                    let worst = r.dsp.worst_p99_deadline_utilization_percent;
                    let rank = r.rating();
                    body = body
                        .child(heron_native_ui::heading(move || message(rank)))
                        .child(text(format!(
                            "p99  {:.1}%     ·     {:.1}×     ·     {:.0} ms",
                            worst, r.dsp.overall_realtime_factor, r.dsp.duration_ms
                        )))
                        .child(
                            caption("Block deadline stability")
                                .text_size(px(14.))
                                .font_weight(FontWeight::SEMIBOLD),
                        );
                    for s in &r.dsp.scenarios {
                        let detail = format!(
                            "{} Hz  ·  {} frames  ·  {} VST3  ·  {:.2} ms p99 / {:.2} ms  ·  {} / {} late",
                            s.sample_rate,
                            s.block_size,
                            s.plugins,
                            s.p99_block_ms,
                            s.buffer_budget_ms,
                            s.deadline_misses,
                            s.measured_blocks
                        );
                        body = body.child(
                            view()
                                .py(px(6.))
                                .border_b_1()
                                .border_color(|| rgb(palette().border))
                                .gap(px(3.))
                                .child(
                                    text(message(&s.label))
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD),
                                )
                                .child(
                                    text(detail)
                                        .text_size(px(12.))
                                        .text_color(|| rgb(palette().muted)),
                                ),
                        );
                    }
                    body = body.child(
                        caption("Embedded runtime bridge")
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD),
                    );
                    for (title, m) in [
                        ("Embedded control payload", &r.requests),
                        ("Concurrent response routing", &r.concurrent),
                        ("Direct telemetry read", &r.telemetry),
                    ] {
                        body = body.child(
                            view()
                                .flex_row()
                                .flex_wrap()
                                .gap(px(6.))
                                .items_center()
                                .justify_between()
                                .child(caption(title))
                                .child(
                                    text(format!(
                                        "p50 {:.1} µs   p99 {:.1} µs   {:.0}/s",
                                        m.p50, m.p99, m.rate
                                    ))
                                    .font_family("Cascadia Mono")
                                    .text_size(px(11.)),
                                ),
                        );
                    }
                    "Run again"
                }
            };
            body.child(dialog::actions().child(dialog::primary(next, move || again.run())))
                .into_element()
        })
    }
}

fn running_panel() -> impl IntoElement {
    const DESCRIPTION: &str =
        "VST3 processing · Block deadlines · Native requests · Direct telemetry";
    let p = palette();
    let reduced = reduce_motion();
    // Both loops run in the NSH animator. The benchmark should never measure
    // an extra per-frame task, nor depend on how fast its progress can redraw.
    let position = animated_value(if reduced { 0. } else { -224. });
    let progress = animated_value(if reduced { 0.32 } else { -0.396 });
    if !reduced {
        let sweep =
            Animation::timing(&position, 0., Timing::new(1100., Easing::Linear)).looped(None);
        let bar = Animation::timing(
            &progress,
            1.116,
            Timing::new(1200., Easing::Bezier(0.2, 0., 0., 1.)),
        )
        .looped(None);
        sweep.start();
        bar.start();
        cleanup(move || {
            sweep.stop();
            bar.stop();
        });
    }

    // Seven 32px periods per sweep keep the pattern seamless. The lanes
    // share a single cached strip, phase-shifted by 170ms each.
    let strip = ImageSrc::svg_markup(&format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="704" height="2" stroke-width="2"><path d="M16 1h688" stroke="#{:06x}" stroke-dasharray="2 30"/><path d="M29 1h675" stroke="#{:06x}" stroke-dasharray="3 29"/></svg>"##,
        p.action, p.subtle
    ));
    let mut scope = view()
        .w_full()
        .max_w(px(430.))
        .mb(px(32.))
        .gap(px(8.))
        .py(px(20.))
        .rounded(px(16.))
        .overflow_hidden()
        .border_1()
        .border_color(feedback::glass_edge)
        .bg(feedback::fill);
    for lane in 1..=3 {
        let offset = (lane as f32 * 224. * 170. / 1100.) % 32. - 32.;
        scope = scope.child(
            svg(strip.clone())
                .w(px(704.))
                .h(px(2.))
                .bind_translate_x(&position.add(offset)),
        );
    }
    let width = signal(430.);
    let track = view()
        .accessible(true)
        .role(AccessibilityRole::Progressbar)
        .label(message(DESCRIPTION))
        .mt(px(32.))
        .w_full()
        .max_w(px(430.))
        .h(px(8.))
        .rounded(px(4.))
        .overflow_hidden()
        .bg(feedback::fill_hover)
        .on_layout(move |bounds: &Bounds<Points>| width.set(bounds.size.width.0))
        .child(dynamic(move || {
            view()
                .h_full()
                .w(relative(0.36))
                .rounded(px(4.))
                .bg(rgb(p.action))
                .bind_translate_x(&progress.mul(width.get()))
        }));
    view()
        .items_center()
        .justify_center()
        .min_h(px(384.))
        .py(px(40.))
        .px(px(24.))
        .child(scope)
        .child(
            caption("MEASURING")
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .letter_spacing(px(1.2))
                .text_color(rgb(p.accent)),
        )
        .child(
            heron_native_ui::heading(|| message("Measuring engine paths…"))
                .text_center()
                .mt(px(12.))
                .mb(px(8.))
                .text_size(px(22.)),
        )
        .child(
            caption(DESCRIPTION)
                .text_center()
                .max_w(px(510.))
                .text_size(px(14.))
                .line_height(px(21.))
                .text_color(rgb(p.muted)),
        )
        .child(track)
}
