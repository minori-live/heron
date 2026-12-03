use super::super::Edit;
use super::{RightPanel, Session};
use crate::i18n::{caption, message};
use heron_native_ui::{
    icons::{Icon, glyph},
    palette,
};
use nsh_core::{element::input, prelude::*};
use std::rc::Rc;

pub(super) fn title(label: &'static str, right: Signal<Option<RightPanel>>) -> impl IntoElement {
    let p = palette();
    let media = label == "Media Browser";
    view()
        .h(px(if media { 52. } else { 61. }))
        .flex_shrink_0()
        .px(px(if media { 12. } else { 16. }))
        .flex_row()
        .items_center()
        .border_b(px(if media { 1. } else { 0. }))
        .border_color(rgb(p.border))
        .child(
            view()
                .flex_1()
                .gap(px(4.))
                .child(
                    caption(if media {
                        "Project assets"
                    } else {
                        "SESSION NOTES"
                    })
                    .text_size(px(7.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(p.accent)),
                )
                .child(
                    caption(label)
                        .text_size(px(if media { 10. } else { 13. }))
                        .font_weight(FontWeight::BOLD),
                ),
        )
        .child(
            nsh_base::button()
                .w(px(27.))
                .h(px(27.))
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .bg(rgb(if media { p.raised } else { p.sunken }))
                .accessibility_label(message("Close panel"))
                .on_press(move || right.set(None))
                .child(text("×").text_size(px(16.)).text_color(rgb(p.subtle))),
        )
}
fn note_button(name: &'static str, press: impl Fn() + 'static) -> impl IntoElement {
    let p = palette();
    nsh_base::button()
        .h(px(25.))
        .px(px(9.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(p.border))
        .bg(rgb(p.raised))
        .items_center()
        .justify_center()
        .accessibility_label(message(name))
        .on_press(press)
        .child(
            caption(name)
                .text_size(px(8.))
                .font_weight(FontWeight::SEMIBOLD),
        )
}
pub(super) fn panel(session: Rc<Session>) -> impl IntoElement {
    let p = palette();
    let project = signal(true);
    let edit_scope = signal(None::<String>);
    let draft = signal(String::new());
    view()
        .flex_1()
        .min_h(px(0.))
        .bg(rgb(p.sunken))
        .child(title("Notes", session.panels.right))
        .child(
            view().px(px(14.)).child(
                view()
                    .flex_row()
                    .p(px(3.))
                    .gap(px(3.))
                    .rounded(px(6.))
                    .bg(rgb(p.border))
                    .child([("Project", true), ("Track", false)].map(|(label, mode)| {
                        nsh_base::button()
                            .flex_1()
                            .h(px(20.))
                            .rounded(px(4.))
                            .items_center()
                            .justify_center()
                            .bg(move || {
                                if project.get() == mode {
                                    rgb(p.raised)
                                } else {
                                    rgba(0)
                                }
                            })
                            .disabled(move || edit_scope.get().is_some())
                            .on_press(move || project.set(mode))
                            .child(
                                caption(label)
                                    .text_size(px(8.))
                                    .font_weight(FontWeight::BOLD),
                            )
                    })),
            ),
        )
        .child(dynamic(move || {
            let state = session.state.get()?;
            let scope = edit_scope.get().unwrap_or_else(|| {
                if project.get() {
                    String::new()
                } else {
                    session.selected.get()
                }
            });
            let channel = state.channels.iter().find(|ch| ch.id == scope);
            let mut page = view().flex_1().min_h(px(0.)).p(px(14.)).gap(px(9.));
            if !project.get() {
                let Some(ch) = channel else {
                    return Some(page.child(caption("Select a track")));
                };
                let color = state
                    .mixer_settings
                    .colors
                    .get(&ch.id)
                    .copied()
                    .unwrap_or(0x4f8cff);
                page = page.child(
                    view()
                        .h(px(25.))
                        .flex_row()
                        .items_center()
                        .gap(px(7.))
                        .child(view().w(px(4.)).h(px(16.)).rounded(px(2.)).bg(rgb(color)))
                        .child(
                            text(ch.name.clone())
                                .font_weight(FontWeight::BOLD)
                                .text_size(px(10.)),
                        ),
                );
            }
            let saved = state.notes.get(&scope).cloned().unwrap_or_default();
            if edit_scope.get().is_some() {
                let commit = session.clone();
                page = page
                    .child(
                        caption("Markdown")
                            .text_size(px(8.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(p.subtle)),
                    )
                    .child(
                        input()
                            .multiline(true)
                            .flex_1()
                            .p(px(8.))
                            .rounded(px(5.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .bg(rgb(p.surface))
                            .text_color(rgb(p.text))
                            .font_family("Cascadia Mono")
                            .text_size(px(11.))
                            .label(message("Notes"))
                            .placeholder(message("Write notes in Markdown…"))
                            .value(draft)
                            .on_change(move |v: &str| draft.set(v.into())),
                    )
                    .child(
                        view()
                            .flex_row()
                            .justify_end()
                            .gap(px(4.))
                            .child(note_button("Cancel", move || edit_scope.set(None)))
                            .child(note_button("Save", move || {
                                if commit.busy.get_untracked() {
                                    return;
                                }
                                let note = draft.get_untracked();
                                if note != saved {
                                    commit.edit(Edit::Note(scope.clone(), note))
                                };
                                edit_scope.set(None);
                            })),
                    );
            } else {
                let content = saved.clone();
                let begin = Rc::new(move || {
                    draft.set(saved.clone());
                    edit_scope.set(Some(scope.clone()));
                });
                let edit = begin.clone();
                page = page.child(
                    view()
                        .flex_row()
                        .justify_end()
                        .child(note_button("Edit", move || edit())),
                );
                if content.trim().is_empty() {
                    let detail = channel.map_or_else(
                        || message("Keep session goals, mix decisions, or handoff details here."),
                        |ch| {
                            crate::i18n::formatted(
                                "Add recording, sound-design, or mix notes for {name}.",
                                &[("name", ch.name.clone())],
                            )
                        },
                    );
                    page = page.child(
                        view()
                            .flex_1()
                            .justify_center()
                            .items_center()
                            .gap(px(11.))
                            .child(glyph(Icon::Pencil, 22., p.action))
                            .child(
                                caption(if project.get() {
                                    "No project notes yet"
                                } else {
                                    "No track notes yet"
                                })
                                .text_size(px(13.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(p.subtle)),
                            )
                            .child(text(detail).text_size(px(8.)).text_color(rgb(p.muted)))
                            .child(note_button("Start writing", move || begin())),
                    );
                } else {
                    page = page.child(
                        scroll()
                            .flex_1()
                            .child(nsh_base::text_view().markdown(SharedString::from(content))),
                    );
                }
            }
            Some(page)
        }))
}
