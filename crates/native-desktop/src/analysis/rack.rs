use super::Panel;
use crate::{
    app::action,
    audio::AudioSession,
    i18n::message,
    plugin_instance::{self, Choice},
};
use heron_dsp_runtime::protocol::PluginStateEnvelope;
use heron_native_ui::strip::menu_action;
use nsh_core::prelude::*;
use std::{
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

static NEXT_SLOT: AtomicU64 = AtomicU64::new(1);
pub(super) type EffectChain = Vec<Slot>;

#[derive(Clone, PartialEq)]
pub(crate) struct Slot {
    id: u64,
    plugin: Choice,
    state: Arc<PluginStateEnvelope>,
    pub(super) enabled: bool,
}
impl Slot {
    pub(super) fn new(plugin: Choice) -> Self {
        Self {
            id: NEXT_SLOT.fetch_add(1, Ordering::Relaxed),
            plugin,
            state: Arc::new(PluginStateEnvelope {
                version: 1,
                chunks: vec![],
            }),
            enabled: true,
        }
    }
    pub(super) async fn load(
        &self,
        audio: &AudioSession,
        id: &str,
        rate: u32,
    ) -> Result<u32, String> {
        let locator = match &self.plugin.builtin {
            Some(key) => crate::builtin::resolve(key, &self.plugin.locator, false)?,
            None => self.plugin.locator.clone(),
        };
        plugin_instance::load(
            audio,
            id,
            plugin_instance::Load {
                locator,
                instrument: false,
                state: self.state.as_ref().clone(),
                rate,
                ara_factory_class_id: None,
                routing: &self.plugin.audio,
            },
        )
        .await
        .map(|(latency, _)| latency)
    }
}

impl Panel {
    fn rescan(self: &Rc<Self>) {
        if self.selecting.get_untracked() || self.running.get_untracked() {
            return;
        }
        self.selecting.set(true);
        let panel = self.clone();
        self.tasks.spawn(async move {
            let result = crate::app::catalog::rescan(|_| {}).await;
            panel.selecting.set(false);
            match result {
                Err(error) => panel.status.set(error),
                Ok((_, errors)) if !errors.is_empty() => panel.status.set(errors.join(" · ")),
                Ok(_) => {}
            }
        });
    }

    fn choose(self: &Rc<Self>, lane: usize, browse: bool) {
        if self.running.get_untracked() || self.selecting.get_untracked() {
            return;
        }
        self.selecting.set(true);
        self.destination.set(lane);
        let panel = self.clone();
        self.tasks.spawn(async move {
            let choices = if browse {
                plugin_instance::choices().await
            } else {
                plugin_instance::bundled().await.map(Some)
            };
            match choices {
                Ok(Some(choices)) => panel.choices.set(Some(
                    choices.into_iter().filter(|p| !p.instrument).collect(),
                )),
                Ok(None) => {}
                Err(e) => {
                    panel.status.set(e);
                    panel.choices.set(Some(
                        crate::app::catalog::cached()
                            .into_iter()
                            .filter(|p| !p.instrument)
                            .collect(),
                    ));
                }
            }
            panel.selecting.set(false);
        });
    }
    fn edit_slot(self: &Rc<Self>, slot: Slot) {
        if self.running.get_untracked() || self.editing.replace(true) {
            return;
        }
        self.selecting.set(true);
        let panel = self.clone();
        // The plug-in editor is owned by the application. Its isolated instance
        // must survive closing the measurement window long enough to detach.
        self.editor_tasks.spawn(async move {
            let id = format!("analysis-rack-{}", slot.id);
            let result = async {
                let rate = panel.settings.read()?.sample_rate;
                slot.load(&panel.audio, &id, rate).await?;
                let result = async {
                    if !panel.alive.get() {
                        return Ok(None);
                    }
                    panel
                        .editor
                        .open_existing(id.clone(), slot.plugin.name.clone())
                        .await?;
                    while panel.editor.project_instance().as_ref() == Some(&id) {
                        timer(Duration::from_millis(80)).await;
                        if !panel.alive.get()
                            && panel.editor.project_instance().as_ref() == Some(&id)
                        {
                            let _ = panel.editor.release().await;
                        }
                    }
                    if panel.alive.get() {
                        plugin_instance::state(&panel.audio, &id).await.map(Some)
                    } else {
                        Ok(None)
                    }
                }
                .await;
                plugin_instance::unload(&panel.audio, &id).await?;
                result
            }
            .await;
            if !panel.alive.get() {
                return;
            }
            panel.editing.set(false);
            panel.selecting.set(false);
            match result {
                Ok(Some(state)) if state != *slot.state => {
                    panel.chains.update(|both| {
                        if let Some(current) = both.iter_mut().flatten().find(|c| c.id == slot.id) {
                            current.state = Arc::new(state);
                        }
                    });
                    panel.reports.set(Vec::new());
                }
                Err(e) => panel.status.set(e),
                _ => {}
            }
        });
    }
}

pub(super) fn picker(panel: Rc<Panel>) -> impl IntoElement {
    dynamic(move || {
        panel.choices.get().map(|options| {
            let mut choices = view().gap_1();
            for option in options {
                let p = panel.clone();
                choices = choices.child(action(option.name.clone(), move || {
                    if p.running.get_untracked() || p.selecting.get_untracked() {
                        return;
                    }
                    let lane = p.destination.get();
                    if p.chains.with_untracked(|c| c[lane].len()) >= 16 {
                        p.status
                            .set(message("Each chain supports up to 16 effects"));
                        return;
                    }
                    p.chains.update(|c| c[lane].push(Slot::new(option.clone())));
                    p.reports.set(Vec::new());
                    p.choices.set(None);
                }));
            }
            let p = panel.clone();
            let choices_signal = p.choices;
            choices
                .child(action("Browse plug-in", move || {
                    p.choose(p.destination.get(), true)
                }))
                .child(action("Cancel", move || choices_signal.set(None)))
        })
    })
}

pub(super) fn chain(panel: Rc<Panel>, lane: usize) -> impl IntoElement {
    let chain = panel.chains;
    let add = panel.clone();
    let reload = panel.clone();
    let p = heron_native_ui::palette();
    view()
        .p(px(7.))
        .gap(px(3.))
        .border_1()
        .border_color(rgb(p.mix_edge))
        .bg(rgb(p.mix_section))
        .rounded(px(9.))
        .child(
            view()
                .flex_row()
                .items_center()
                .h(px(20.))
                .justify_between()
                .child(
                    text(message("Audio FX").to_uppercase())
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(10.))
                        .text_color(rgb(p.muted)),
                )
                .child(
                    nsh_base::button()
                        .accessibility_label(message("Rescan plug-ins"))
                        .on_press(move || reload.rescan())
                        .child(text("⟳").text_size(px(14.)).text_color(rgb(p.muted))),
                ),
        )
        .child(dynamic(move || {
            let current = chain.get();
            let entries = &current[lane];
            let mut rack = view().gap_1();
            for (index, slot) in entries.iter().enumerate() {
                let slot = slot.clone();
                let menu = panel.clone();
                let count = entries.len();
                let label = format!(
                    "{}  {}",
                    if slot.enabled { "●" } else { "○" },
                    slot.plugin.name
                );
                rack = rack.child(heron_native_ui::strip::menu_slot(label, move || {
                    let mut items = view().gap_1();
                    let p = menu.clone();
                    let editing = slot.clone();
                    items = items.child(menu_action(message("Open plug-in editor"), move || {
                        p.edit_slot(editing.clone())
                    }));
                    let p = menu.clone();
                    items = items.child(menu_action(
                        message(if slot.enabled { "Bypass" } else { "Enable" }),
                        move || {
                            if p.selecting.get_untracked() || p.running.get_untracked() {
                                return;
                            }
                            p.chains
                                .update(|c| c[lane][index].enabled = !c[lane][index].enabled);
                            p.reports.set(Vec::new());
                        },
                    ));
                    for (name, dst) in [
                        ("Move up", index.checked_sub(1)),
                        ("Move down", index.checked_add(1)),
                    ] {
                        if let Some(dst) = dst.filter(|&i| i < count) {
                            let p = menu.clone();
                            items = items.child(menu_action(message(name), move || {
                                if p.selecting.get_untracked() || p.running.get_untracked() {
                                    return;
                                }
                                p.chains.update(|c| c[lane].swap(index, dst));
                                p.reports.set(Vec::new());
                            }));
                        }
                    }
                    let p = menu.clone();
                    items
                        .child(menu_action(message("Remove"), move || {
                            if p.selecting.get_untracked() || p.running.get_untracked() {
                                return;
                            }
                            p.chains.update(|c| {
                                c[lane].remove(index);
                            });
                            p.reports.set(Vec::new());
                        }))
                        .into_element()
                }));
            }
            rack
        }))
        .child(when(
            move || chain.with(|c| c[lane].len() < 16),
            move || {
                let open = add.clone();
                nsh_base::button()
                    .w_full()
                    .h(px(24.))
                    .rounded(px(6.))
                    .bg(rgb(p.face_empty))
                    .border_1()
                    .border_color(rgb(p.face_empty_edge))
                    .accessibility_label(message("Add VST3 audio effect"))
                    .on_press(move || open.choose(lane, false))
            },
        ))
}
