use super::*;
use crate::{
    i18n::{caption, message},
    plugin_routing::{Slot, Sources, route_sidechain, sidechain_inputs},
};
use heron_dsp_runtime::protocol::LivePluginAuxInputBus;

impl Session {
    pub(in crate::studio) fn routed_editor(&self, command: &Edit) -> Option<String> {
        let Edit::Plugin(PluginEdit::Audio { id, .. }) = command else {
            return None;
        };
        (self.editor.project_instance()? == self.rack.active_handle(id)?).then(|| id.clone())
    }

    fn editor_slot<'a>(&self, state: &'a Snapshot, instance: &str) -> Option<&'a PluginSlot> {
        let active = self.rack.active.borrow();
        state.plugins.iter().find_map(|p| {
            let processor = active.get(&p.slot.id)?;
            (processor.handle == instance && processor.matches(p)).then_some(&p.slot)
        })
    }

    pub(crate) fn has_editor_routing(&self, instance: &str) -> bool {
        self.state.with_untracked(|state| {
            state
                .as_ref()
                .is_some_and(|s| self.editor_slot(s, instance).is_some())
        })
    }

    // Only the explicit side-chain window probes the selected class. The
    // document stores patched inputs, so it cannot enumerate unused ports.
    pub(crate) fn editor_routing(self: &Rc<Self>, instance: &str) -> Option<AnyElement> {
        let inspect = self.state.with_untracked(|state| {
            let slot = self.editor_slot(state.as_ref()?, instance)?;
            Some(Slot {
                locator: slot.locator.clone(),
                builtin: slot.builtin.clone(),
                instrument: slot.instrument,
                audio: slot.audio.clone(),
            })
        })?;
        let inputs = signal(None);
        spawn(async move {
            let result = blocking(move || {
                inspect
                    .inspect()
                    .map(|class| sidechain_inputs(class, inspect.locator.format))
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
            inputs.set(Some(result));
        });
        let instance = instance.to_owned();
        let session = Rc::downgrade(self);
        Some(
            dynamic(move || {
                let session = session.upgrade()?;
                let buses = match inputs.get() {
                    None => return Some(caption("Scanning plug-in layouts").into_element()),
                    Some(Err(reason)) => return Some(text(reason).text_xs().into_element()),
                    Some(Ok(buses)) if buses.is_empty() => {
                        return Some(caption("No side-chain inputs").into_element());
                    }
                    Some(Ok(buses)) => buses,
                };
                session.state.with(|state| {
                    let state = state.as_ref()?;
                    let slot = session.editor_slot(state, &instance)?;
                    let mut choices = vec![(String::new(), message("None"))];
                    choices.extend(Sources::studio(state).for_channel(&slot.channel));
                    let mut panel = view().gap_2().pr(px(16.));
                    for bus in buses {
                        let selected = slot
                            .audio
                            .buses
                            .iter()
                            .find(|p| p.input_port_key == bus.input_port_key)
                            .and_then(|p| p.source_channel_id.clone())
                            .unwrap_or_default();
                        let session = Rc::downgrade(&session);
                        let handle = instance.clone();
                        let name = if bus.name.trim().is_empty() {
                            bus.input_port_key.clone()
                        } else {
                            bus.name.clone()
                        };
                        panel = panel.child(text(name.clone()).text_xs()).child(
                            heron_native_ui::form_choice(
                                name,
                                choices.clone(),
                                selected,
                                move |source| {
                                    if let Some(session) = session.upgrade() {
                                        session.route_input(&handle, &bus, source);
                                    }
                                },
                            ),
                        );
                    }
                    Some(
                        scroll()
                            .flex_1()
                            .min_h(px(0.))
                            .scrollbar(heron_native_ui::vertical_scrollbar())
                            .child(panel)
                            .into_element(),
                    )
                })
            })
            .into_element(),
        )
    }

    fn route_input(self: &Rc<Self>, instance: &str, bus: &LivePluginAuxInputBus, source: String) {
        if self.editor.project_instance().as_deref() != Some(instance) {
            return;
        }
        let command = self.state.with_untracked(|state| {
            let state = state.as_ref()?;
            let slot = self.editor_slot(state, instance)?;
            let source = (!source.is_empty()).then_some(source);
            let current = slot
                .audio
                .buses
                .iter()
                .find(|b| b.input_port_key == bus.input_port_key)
                .and_then(|b| b.source_channel_id.as_ref());
            (current != source.as_ref()).then(|| PluginEdit::Audio {
                id: slot.id.clone(),
                audio: route_sidechain(&slot.audio, bus, source),
            })
        });
        if let Some(edit) = command {
            self.edit(Edit::Plugin(edit));
        }
    }
}
