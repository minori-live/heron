use super::super::{Edit, Session, freeze, midi_record, record, timeline};
use crate::i18n::{caption, message};
use heron_native_ui::{
    icons::{Icon, glyph},
    palette,
};
use heron_project_document::StripSetting;
use nsh_core::{element::input, prelude::*};
use std::rc::Rc;

fn eyebrow(label: &'static str) -> nsh_core::element::Text {
    text(message(label).to_uppercase())
        .text_size(px(7.))
        .font_weight(FontWeight::BOLD)
}
pub(super) fn panel(session: Rc<Session>) -> impl IntoElement {
    let p = palette();
    let advanced = signal(false);
    view()
        .w(px(214.))
        .flex_shrink_0()
        .min_h(px(0.))
        .bg(rgb(p.sunken))
        .border_r_1()
        .border_color(rgb(p.border))
        .child(
            view()
                .px(px(17.))
                .h(px(61.))
                .flex_row()
                .items_center()
                .child(
                    view()
                        .flex_1()
                        .gap(px(5.))
                        .child(eyebrow("Inspector").text_color(rgb(p.accent)))
                        .child(
                            caption("Track")
                                .text_size(px(13.))
                                .font_weight(FontWeight::BOLD),
                        ),
                )
                .child(
                    nsh_base::button()
                        .w(px(24.))
                        .h(px(24.))
                        .rounded(px(4.))
                        .bg(move || rgb(if advanced.get() { p.hover } else { p.sunken }))
                        .items_center()
                        .justify_center()
                        .accessibility_label(message("Track settings"))
                        .on_press(move || advanced.set(!advanced.get_untracked()))
                        .child(glyph(Icon::SlidersHorizontal, 16., p.subtle)),
                ),
        )
        .child(scroll().flex_1().child(dynamic(move || {
            let state = session.state.get()?;
            let selected = session.selected.get();
            let Some(ch) = state.channels.iter().find(|c| {
                c.id == selected
                    && c.id != "metronome"
                    && matches!(c.kind.as_str(), "audio" | "instrument")
            }) else {
                return Some(view().p(px(14.)).child(caption("Select a track")));
            };
            let id = ch.id.clone();
            let rename = session.clone();
            let tint = state.mixer_settings.colors.get(&ch.id).copied().unwrap_or(
                if ch.kind == "instrument" {
                    0x73d6a2
                } else {
                    0x4f8cff
                },
            );
            let colors = session.clone();
            let color_id = id.clone();
            let draft = signal(ch.name.clone());
            let midi = ch.kind == "instrument";
            let mut form = view()
                .px(px(12.))
                .gap(px(12.))
                .child(
                    view()
                        .w_full()
                        .p(px(9.))
                        .h(px(51.))
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(9.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.raised))
                        .shadow_sm()
                        .child(view().w(px(4.)).h(px(31.)).rounded(px(2.)).bg(rgb(tint)))
                        .child(
                            view()
                                .gap(px(4.))
                                .child(eyebrow("Selected track").text_color(rgb(p.subtle)))
                                .child(
                                    text(ch.name.clone())
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::BOLD),
                                ),
                        ),
                )
                .child(
                    view()
                        .pt(px(4.))
                        .gap(px(8.))
                        .child(eyebrow("Identity").text_color(rgb(p.subtle)))
                        .child(
                            caption("Name")
                                .text_size(px(13.))
                                .font_weight(FontWeight::BOLD),
                        )
                        .child(
                            input()
                                .label(message("Track name"))
                                .value(draft)
                                .on_change(move |v: &str| draft.set(v.to_owned()))
                                .on_submit(move |name: &str| {
                                    if !name.trim().is_empty() {
                                        rename.edit(Edit::RenameChannel(
                                            id.clone(),
                                            name.trim().into(),
                                        ))
                                    }
                                })
                                .h(px(26.))
                                .bg(rgb(p.sunken))
                                .text_size(px(15.)),
                        ),
                )
                .child(
                    view()
                        .h(px(54.))
                        .flex_row()
                        .items_center()
                        .gap(px(5.))
                        .child(
                            caption("Color")
                                .flex_1()
                                .text_size(px(8.))
                                .text_color(rgb(p.subtle)),
                        )
                        .child(
                            text(format!("#{tint:06X}"))
                                .font_family("Cascadia Mono")
                                .text_size(px(8.))
                                .text_color(rgb(p.subtle)),
                        )
                        .child(
                            nsh_base::popover()
                                .trigger(
                                    nsh_base::button()
                                        .w(px(40.))
                                        .h(px(40.))
                                        .rounded(px(7.))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(rgb(p.raised))
                                        .items_center()
                                        .justify_center()
                                        .accessibility_label(message("Track color"))
                                        .child(view().w(px(30.)).h(px(26.)).bg(rgb(tint))),
                                )
                                .child(
                                    view()
                                        .p(px(8.))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .rounded(px(5.))
                                        .bg(rgb(p.surface))
                                        .child(
                                            input()
                                                .w(px(104.))
                                                .h(px(27.))
                                                .value(format!("#{tint:06X}"))
                                                .label(message("Track color"))
                                                .on_submit(move |raw: &str| {
                                                    let raw = raw.trim().trim_start_matches('#');
                                                    if raw.len() == 6
                                                        && let Ok(rgb) =
                                                            u32::from_str_radix(raw, 16)
                                                    {
                                                        colors.edit(Edit::StripSetting(
                                                            color_id.clone(),
                                                            StripSetting::Color(rgb),
                                                        ))
                                                    }
                                                }),
                                        ),
                                ),
                        ),
                )
                .child(
                    view()
                        .h(px(29.))
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            caption("Type")
                                .flex_1()
                                .text_size(px(8.))
                                .text_color(rgb(p.subtle)),
                        )
                        .child(glyph(
                            if midi {
                                Icon::EighthNote
                            } else {
                                Icon::AudioLines
                            },
                            14.,
                            if midi { p.midi } else { p.action },
                        ))
                        .child(
                            caption(if midi { "Instrument" } else { "Audio" })
                                .text_size(px(8.))
                                .text_color(rgb(p.subtle)),
                        ),
                );
            if midi {
                form = form.child(midi_record::panel(session.clone(), &state));
            }
            if advanced.get() {
                if !midi {
                    form = form.child(record::panel(session.clone(), &state));
                }
                form = form.child(freeze::panel(session.clone()));
            }
            if let Some(clip) = state
                .clips
                .iter()
                .find(|c| c.id == session.selected_region.get())
                && let Some(asset) = state.assets.iter().find(|a| a.id == clip.asset_id)
            {
                form = form.child(timeline::region_inspector(session.clone(), clip, asset));
            }
            Some(form)
        })))
}
