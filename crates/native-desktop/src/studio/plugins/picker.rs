use super::*;
use crate::{i18n::message, plugin_instance::Choice};
use heron_native_ui::strip as surface;

#[derive(Clone)]
pub(super) struct Target {
    pub channel: String,
    pub instrument: bool,
    pub index: u32,
    pub replacing: Option<String>,
}
impl Target {
    fn add(&self, session: &Rc<Session>, choice: Choice) {
        let slot = PluginSlot {
            id: session.next_operation(),
            channel: self.channel.clone(),
            slot: self.index,
            instrument: self.instrument,
            name: choice.name,
            locator: choice.locator,
            builtin: choice.builtin,
            ara_factory_class_id: choice.ara_factory_class_id,
            audio: choice.audio,
        };
        let edit = if let Some(old) = &self.replacing {
            PluginEdit::Replace {
                previous: old.clone(),
                slot,
            }
        } else {
            PluginEdit::Add(slot)
        };
        session.edit(Edit::Plugin(edit))
    }
}

pub(super) fn panel(s: Rc<Session>, target: Target) -> impl IntoElement {
    let tasks = crate::tasks::WindowTasks::here();
    let options = signal(Vec::<Choice>::new());
    let pending = signal(false);
    let query = signal(String::new());
    let alert = signal(String::new());
    let instrument = target.instrument;
    let scan = move |bundled| {
        if pending.get_untracked() {
            return;
        }
        pending.set(true);
        tasks.spawn(async move {
            let result = if bundled {
                plugin_instance::bundled().await.map(Some)
            } else {
                plugin_instance::choices().await
            };
            match result {
                Ok(Some(list)) => {
                    let list: Vec<_> = list
                        .into_iter()
                        .filter(|o| o.instrument == instrument)
                        .collect();
                    alert.set(if list.is_empty() {
                        message("No matching plug-ins")
                    } else {
                        String::new()
                    });
                    options.set(list)
                }
                Ok(None) => {}
                Err(e) => alert.set(e),
            }
            pending.set(false);
        })
    };
    scan(true);
    view()
        .gap_1()
        .child(
            text(message(if target.instrument {
                "Instrument"
            } else {
                "Audio FX"
            }))
            .text_xs(),
        )
        .child(
            nsh_core::element::input()
                .placeholder(message("Search plug-ins"))
                .h(px(27.))
                .on_change(move |v: &str| query.set(v.into())),
        )
        .child(dynamic(move || {
            let search = query.get().to_lowercase();
            view().gap_1().child(
                options
                    .get()
                    .into_iter()
                    .filter(|p| p.name.to_lowercase().contains(&search))
                    .map(|choice| {
                        let s = s.clone();
                        let t = target.clone();
                        surface::slot(choice.name.clone(), move || t.add(&s, choice.clone()))
                            .into_element()
                    })
                    .collect::<Vec<_>>(),
            )
        }))
        .child(text(move || alert.get()).text_xs())
        .child(surface::slot(message("Browse plug-in"), move || {
            scan(false)
        }))
}
