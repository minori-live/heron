use super::*;
use crate::{
    i18n::{formatted, message},
    plugin_instance::Choice,
};
use heron_dsp_runtime::protocol::PluginFormat;
use heron_native_ui::{palette, search, strip as surface};
use nsh_base::CommandItem;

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
                    alert.set(String::new());
                    if !bundled {
                        query.set(String::new());
                    }
                    options.set(list);
                }
                Ok(None) => {}
                Err(e) => alert.set(e),
            }
            pending.set(false);
        })
    };
    scan(true);
    let p = palette();
    view()
        .gap_1()
        .child(
            text(message(if target.instrument {
                "Instrument"
            } else {
                "Audio FX"
            }))
            .text_xs()
            .text_color(rgb(p.subtle)),
        )
        .child(
            search::menu(message("Search plug-ins"), query, move || {
                options.with(|options| {
                    options
                        .iter()
                        .enumerate()
                        .map(|(index, choice)| {
                            let format = match choice.locator.format {
                                PluginFormat::Vst3 => "VST3",
                                PluginFormat::Clap => "CLAP",
                            };
                            CommandItem::new(index.to_string(), choice.name.clone())
                                .keywords([format])
                        })
                        .collect()
                })
            })
            .loading(move || pending.get())
            .empty(when(
                move || alert.with(String::is_empty),
                move || {
                    text(move || {
                        let filter = query.get();
                        if filter.trim().is_empty() {
                            message("No matching plug-ins")
                        } else {
                            formatted("No results for “{query}”", &[("query", filter)])
                        }
                    })
                    .p(px(8.))
                    .text_size(px(12.))
                    .text_color(rgb(p.muted))
                },
            ))
            .on_select(move |id: &SharedString| {
                if let Ok(index) = id.parse::<usize>()
                    && let Some(choice) = options.with_untracked(|items| items.get(index).cloned())
                {
                    surface::close_popup();
                    target.add(&s, choice);
                }
            }),
        )
        .child(when(
            move || pending.get() || alert.with(|msg| !msg.is_empty()),
            move || {
                text(move || {
                    if pending.get() {
                        message("Loading…")
                    } else {
                        alert.get()
                    }
                })
                .text_xs()
                .text_color(move || rgb(if pending.get() { p.muted } else { p.warning }))
            },
        ))
        .child(surface::slot(message("Browse plug-in"), move || {
            scan(false)
        }))
}
