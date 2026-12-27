use super::*;
use crate::plugin_instance::Choice;
use heron_dsp_runtime::protocol::PluginAudioMode;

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
    let mono = s.state.with_untracked(|state| {
        state
            .as_ref()
            .is_some_and(|state| input_is_mono(state, &target))
    });
    crate::plugin_picker::panel(target.instrument, mono, move |choice| {
        target.add(&s, choice)
    })
}

// Replacing an insert must not include its own output or a later insert
// in the width calculation. An instrument feeds the first effect.
fn input_is_mono(state: &Snapshot, target: &Target) -> bool {
    let channel = &target.channel;
    if let Some(previous) = state
        .plugins
        .iter()
        .map(|p| &p.slot)
        .filter(|p| &p.channel == channel && (p.instrument || p.slot < target.index))
        .max_by_key(|p| (!p.instrument, p.slot))
    {
        return previous.audio.mode == PluginAudioMode::Mono;
    }
    state
        .channels
        .iter()
        .find(|c| &c.id == channel)
        .is_some_and(|ch| {
            if ch.input_bus.is_some() {
                !ch.bus_stereo
            } else {
                ch.kind == "audio" && state.inputs.get(channel).is_some_and(|input| !input.stereo)
            }
        })
}
