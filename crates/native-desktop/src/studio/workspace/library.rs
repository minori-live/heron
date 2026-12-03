use super::super::{
    musical,
    timeline::drop::{Media, place},
};
use super::{Session, notes::title};
use crate::i18n::{caption, message};

use heron_native_ui::{
    icons::{Icon, glyph},
    palette,
};
use nsh_core::{element::input, prelude::*};
use std::rc::Rc;

pub(super) fn panel(s: Rc<Session>) -> impl IntoElement {
    let pal = palette();
    let class = signal(0);
    let selected = s.selected_asset;
    let focused = s.media_focus;
    let piano = s.piano_focus;
    let cleanup_session = s.clone();
    cleanup(move || {
        focused.set(false);
        cleanup_session.stop_audition();
    });
    let search = signal(String::new());
    let add = s.clone();
    let midi = s.clone();
    let pending = s.pending_midi;
    let list = s.clone();
    let preview = s.clone();
    let stop = s.clone();
    let cancel = s.clone();
    view()
        .flex_1()
        .min_h(px(0.))
        .overflow_hidden()
        .focusable(true)
        .on_focus(move || {
            focused.set(true);
            piano.set(false);
        })
        .on_press(move || {
            focused.set(true);
            piano.set(false);
        })
        .child(title("Media Browser", s.panels.right))
        .child(
            view()
                .p(px(10.))
                .gap(px(6.))
                .border_b_1()
                .border_color(rgb(pal.border))
                .child(
                    view()
                        .flex_row()
                        .gap(px(6.))
                        .child(import_button(
                            "Audio",
                            "Import audio",
                            Icon::Download,
                            move || add.file_edit(false),
                        ))
                        .child(import_button(
                            "MIDI",
                            "Import MIDI",
                            Icon::ListMusic,
                            move || musical::choose(midi.clone(), pending),
                        )),
                )
                .child(
                    input()
                        .h(px(27.))
                        .px(px(8.))
                        .rounded(px(5.))
                        .border_1()
                        .border_color(rgb(pal.border))
                        .bg(rgb(pal.raised))
                        .text_size(px(9.))
                        .value(search)
                        .placeholder(message("Search project assets"))
                        .label(message("Search project assets"))
                        .on_change(move |v: &str| search.set(v.to_owned())),
                )
                .child(
                    view().flex_row().gap(px(3.)).child(
                        ["All", "Audio", "MIDI"]
                            .into_iter()
                            .enumerate()
                            .map(|(i, k)| {
                                nsh_base::button()
                                    .h(px(24.))
                                    .px(px(9.))
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(5.))
                                    .bg(move || {
                                        if class.get() == i {
                                            rgba(pal.action << 8 | 48)
                                        } else {
                                            rgb(pal.raised)
                                        }
                                    })
                                    .accessibility_label(message(k))
                                    .on_press(move || class.set(i))
                                    .child(
                                        caption(k).text_size(px(8.)).font_weight(FontWeight::BOLD),
                                    )
                            })
                            .collect::<Vec<_>>(),
                    ),
                ),
        )
        .child(when(move || cancel.importing.get(), {
            let s = s.clone();
            move || {
                let s = s.clone();
                super::super::action("Cancel import", move || {
                    if let Some(c) = s.import_control.borrow().as_ref() {
                        c.cancel();
                    }
                })
            }
        }))
        .child(musical::form(s.clone(), pending))
        .child(scroll().flex_1().min_h(px(0.)).child(dynamic(move || {
            let state = list.state.get()?;
            let class = class.get();
            let q = search.get().trim().to_lowercase();
            let mut rows = view().gap(px(1.));
            let mut n = 0;
            if class != 2 {
                for a in state
                    .assets
                    .iter()
                    .filter(|a| a.name.to_lowercase().contains(&q))
                {
                    let id = a.id.clone();
                    let active = id.clone();
                    let asset = a.clone();
                    let s = list.clone();
                    let file = state.path.clone();
                    let drag = list.clone();
                    let payload = a.clone();
                    let info = format!(
                        "{:.1} kHz   ·   {} ch   ·   {:.2} s",
                        a.sample_rate as f64 / 1000.,
                        a.channels,
                        a.frame_count as f64 / a.sample_rate as f64
                    );
                    rows = rows.child(
                        view()
                            .h(px(43.))
                            .flex_row()
                            .gap(px(7.))
                            .px(px(8.))
                            .items_center()
                            .bg(move || {
                                rgb(if selected.get() == active {
                                    pal.hover
                                } else {
                                    pal.surface
                                })
                            })
                            .on_press(move |e: &PressEvent| {
                                focused.set(true);
                                piano.set(false);
                                selected.set(id.clone());
                                s.waveform(file.clone(), asset.clone());
                                if e.clicks >= 2 {
                                    place(s.clone(), vec![Media::Audio(asset.clone())], None);
                                }
                            })
                            .on_pan_end(move |e: &PanEvent| {
                                if !e.cancelled {
                                    place(
                                        drag.clone(),
                                        vec![Media::Audio(payload.clone())],
                                        Some(e.origin + e.translation),
                                    );
                                }
                            })
                            .child(glyph(Icon::AudioLines, 16., pal.accent))
                            .child(
                                view()
                                    .flex_1()
                                    .child(text(a.name.clone()).text_size(px(12.)))
                                    .child(
                                        text(info).text_size(px(10.)).text_color(rgb(pal.muted)),
                                    ),
                            ),
                    );
                    n += 1;
                }
            }
            if class != 1 {
                for src in state
                    .midi_sources
                    .iter()
                    .filter(|a| a.name.to_lowercase().contains(&q))
                {
                    let source = src.clone();
                    let s = list.clone();
                    let drag = list.clone();
                    let payload = src.clone();
                    let active = src.id.clone();
                    rows = rows.child(
                        view()
                            .h(px(37.))
                            .flex_row()
                            .gap(px(7.))
                            .px(px(8.))
                            .items_center()
                            .bg(move || {
                                rgb(if selected.get() == active {
                                    pal.hover
                                } else {
                                    pal.surface
                                })
                            })
                            .on_press(move |e: &PressEvent| {
                                focused.set(true);
                                piano.set(false);
                                selected.set(source.id.clone());
                                if e.clicks >= 2 {
                                    place(s.clone(), vec![Media::Midi(source.clone())], None);
                                }
                            })
                            .on_pan_end(move |e: &PanEvent| {
                                if !e.cancelled {
                                    place(
                                        drag.clone(),
                                        vec![Media::Midi(payload.clone())],
                                        Some(e.origin + e.translation),
                                    );
                                }
                            })
                            .child(glyph(Icon::EighthNote, 16., pal.midi))
                            .child(text(src.name.clone()).text_size(px(12.))),
                    );
                    n += 1;
                }
            }
            if n == 0 {
                rows = rows.child(
                    view()
                        .pt(px(42.))
                        .items_center()
                        .gap(px(6.))
                        .child(
                            caption("No matching assets")
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(10.))
                                .text_color(rgb(pal.subtle)),
                        )
                        .child(
                            caption("Import WAV/BWF, MP3, FLAC, or MIDI files into this project.")
                                .text_size(px(8.))
                                .text_color(rgb(pal.muted)),
                        ),
                );
            }
            Some(rows)
        })))
        .child(dynamic(move || {
            let state = preview.state.get()?;
            let id = selected.get();
            let p = preview.clone();
            let a = preview.clone();
            let stop = stop.clone();
            let mut footer = view()
                .p(px(7.))
                .gap(px(4.))
                .border_t_1()
                .border_color(rgb(pal.border));
            if let Some(asset) = state.assets.iter().find(|a| a.id == id).cloned() {
                let placing = asset.clone();
                let audition = asset.clone();
                let path = state.path.to_string_lossy().into_owned();
                footer = footer
                    .child(view().h(px(64.)).overflow_hidden().child(dynamic(move || {
                        p.waveform
                            .get()
                            .filter(|(key, _)| *key == id)
                            .map(|(_, peaks)| crate::wave::draw(peaks))
                    })))
                    .child(
                        view()
                            .flex_row()
                            .gap(px(3.))
                            .child(super::super::action("Audition", move || {
                                a.start_audition(&path, &audition);
                            }))
                            .child(super::super::action("Stop", move || stop.stop_audition()))
                            .child({
                                let s = preview.clone();
                                super::super::action("Place", move || {
                                    place(s.clone(), vec![Media::Audio(placing.clone())], None)
                                })
                            }),
                    );
            } else {
                let src = state.midi_sources.iter().find(|a| a.id == id).cloned()?;
                let s = preview.clone();
                footer = footer.child(super::super::action("Place at playhead", move || {
                    place(s.clone(), vec![Media::Midi(src.clone())], None)
                }));
            }
            Some(footer)
        }))
}

impl Session {
    pub(in crate::studio) fn toggle_audition(self: &Rc<Self>) {
        if self
            .audition_end
            .get()
            .is_some_and(|t| t > std::time::Instant::now())
        {
            self.stop_audition();
            return;
        }
        let Some(st) = self.state.get_untracked() else {
            return;
        };
        let id = self.selected_asset.get_untracked();
        if let Some(a) = st.assets.iter().find(|a| a.id == id) {
            self.start_audition(&st.path.to_string_lossy(), a);
        }
    }
    fn start_audition(self: &Rc<Self>, path: &str, a: &heron_project_document::Asset) {
        use heron_dsp_runtime::protocol::{ControlCommand, ControlResult};
        let path = path.to_owned();
        let range = crate::arrangement::media_range(a);
        let duration =
            std::time::Duration::from_secs_f64(a.frame_count as f64 / a.sample_rate as f64);
        let s = self.clone();
        self.tasks.spawn(async move {
            match s
                .audio
                .request(ControlCommand::StartAssetAudition {
                    path,
                    media_range: Some(range),
                    hardware_outputs: [1, 2],
                })
                .await
            {
                Ok(ControlResult::Accepted) => {
                    s.audition_end
                        .set(std::time::Instant::now().checked_add(duration));
                    s.status.set(String::new());
                }
                Ok(_) => s.status.set(message("Unexpected audition response")),
                Err(e) => s.status.set(e),
            }
        });
    }
    fn stop_audition(self: &Rc<Self>) {
        if self.audition_end.take().is_some() {
            let s = self.clone();
            self.tasks.spawn(async move {
                if let Err(e) = s
                    .audio
                    .request(heron_dsp_runtime::protocol::ControlCommand::StopAssetAudition)
                    .await
                {
                    s.status.set(e);
                }
            });
        }
    }
}
fn import_button(
    label: &'static str,
    access: &'static str,
    icon: Icon,
    press: impl Fn() + 'static,
) -> impl IntoElement {
    let p = palette();
    nsh_base::button()
        .flex_1()
        .h(px(29.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(p.border))
        .bg(rgb(p.raised))
        .items_center()
        .justify_center()
        .accessibility_label(message(access))
        .on_press(press)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(5.))
                .child(glyph(icon, 14., p.subtle))
                .child(
                    caption(label)
                        .text_size(px(8.))
                        .font_weight(FontWeight::BOLD),
                ),
        )
}
