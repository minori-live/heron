use crate::{
    i18n::message,
    plugin_instance::{self, Choice},
};
use nsh_core::prelude::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(super) struct Selector {
    options: Signal<Vec<Choice>>,
    pub selected: Signal<BTreeMap<usize, Choice>>,
}
impl Selector {
    pub fn load(status: Signal<String>) -> Self {
        let options = signal(Vec::new());
        crate::tasks::WindowTasks::here().spawn(async move {
            match plugin_instance::bundled().await {
                Ok(list) => options.set(list.into_iter().filter(|p| p.instrument).collect()),
                Err(error) => status.set(error),
            }
        });
        Self {
            options,
            selected: signal(BTreeMap::new()),
        }
    }
    pub fn field(self, track: usize, label: String) -> impl IntoElement {
        dynamic(move || {
            let options = self.options.get();
            let mut labels = vec![(String::new(), message("No instrument assigned"))];
            labels.extend(
                options
                    .iter()
                    .enumerate()
                    .map(|(i, p)| (i.to_string(), p.name.clone())),
            );
            let available = self.options;
            let current = move || {
                self.selected.with(|s| {
                    s.get(&track)
                        .and_then(|p| available.with(|list| list.iter().position(|v| v == p)))
                        .map(|i| i.to_string())
                        .unwrap_or_default()
                })
            };
            super::compact_choice(label.clone(), labels, current, move |key| {
                self.selected.update(|s| {
                    if let Some(p) = key.parse::<usize>().ok().and_then(|i| options.get(i)) {
                        s.insert(track, p.clone());
                    } else {
                        s.remove(&track);
                    }
                });
            })
        })
    }
}
