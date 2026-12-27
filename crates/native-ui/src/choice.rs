use crate::{
    icons::{Icon, glyph},
    palette, search,
};
use nsh_base::{SelectEntry, SelectItem, select};
use nsh_core::prelude::*;

/// A keyboard and screen-reader accessible selector. The caller owns the value.
pub fn choice(
    label: String,
    options: Vec<(String, String)>,
    selected: String,
    change: impl Fn(String) + 'static,
) -> impl IntoElement {
    field(label, options, selected, change, false)
}

/// Standard-density fields in settings and dialogs.
pub fn form_choice(
    label: String,
    options: Vec<(String, String)>,
    selected: String,
    change: impl Fn(String) + 'static,
) -> impl IntoElement {
    field(label, options, selected, change, true)
}

fn field(
    label: String,
    options: Vec<(String, String)>,
    selected: String,
    change: impl Fn(String) + 'static,
    standard: bool,
) -> impl IntoElement {
    choice_with_trigger(
        label,
        options,
        move || selected.clone(),
        move |title| {
            view()
                .h(px(if standard { 40. } else { 32. }))
                .w_full()
                .pl(px(10.))
                .pr(px(8.))
                .rounded(px(if standard { 10. } else { 5. }))
                .border_1()
                .border_color(move || {
                    rgb(if standard {
                        palette().border
                    } else {
                        palette().strong
                    })
                })
                .bg(move || {
                    rgb(if standard {
                        palette().daw_raised
                    } else {
                        palette().surface
                    })
                })
                .flex_row()
                .gap(px(4.))
                .items_center()
                .justify_between()
                .child(
                    text(move || title.get())
                        .text_size(px(if standard { 9. } else { 8. }))
                        .text_color(|| rgb(palette().muted))
                        .truncate()
                        .flex_1(),
                )
                .child(dynamic(|| glyph(Icon::ChevronDown, 12., palette().muted)))
        },
        move |key| change(key.to_owned()),
    )
}

/// Compact toolbars and settings fields supply their own trigger. NSH owns
/// the listbox, keyboard navigation, focus restoration and popup placement.
pub fn choice_with_trigger<T: IntoElement>(
    label: String,
    options: Vec<(String, String)>,
    selected: impl Fn() -> String + 'static,
    trigger: impl FnOnce(Memo<SharedString>) -> T,
    change: impl Fn(&str) + 'static,
) -> impl IntoElement {
    let searchable = options.len() > 20;
    let items = options
        .into_iter()
        .map(|(value, name)| SelectItem::new(value, name))
        .collect::<Vec<_>>();
    let entries = items.clone();
    let current = computed(move || {
        let key = selected();
        entries
            .iter()
            .find(|item| item.value.as_ref() == key)
            .cloned()
    });
    let title = computed(move || current.get().map_or_else(|| "—".into(), |item| item.title));
    let chinese = locale().as_str().starts_with("zh");
    let p = palette();
    select()
        .disabled(items.is_empty())
        .items(items)
        .value(move || current.get().map(|item| item.value))
        .trigger(trigger(title))
        .searchable(searchable)
        .search_accessibility_label(if chinese {
            format!("搜索{label}")
        } else {
            format!("Search {label}")
        })
        .accessibility_label(label)
        .search_placeholder(if chinese { "搜索…" } else { "Search…" })
        .search_class(search::field_class())
        .empty(
            text(if chinese {
                "无匹配项"
            } else {
                "No matches"
            })
            .p(px(8.))
            .text_size(px(12.))
            .text_color(rgb(p.muted)),
        )
        .offset(px(4.))
        .margin(px(8.))
        .popup_class(format!(
            "min-w-[{}px] max-w-[440px] p-1 rounded-lg border border-[#{:06x}] bg-[#{:06x}] shadow-lg",
            if searchable { 260 } else { 180 },
            p.strong,
            p.raised
        ))
        .list_class(if searchable {
            "max-h-[336px]"
        } else {
            "max-h-[392px]"
        })
        .item_class(search::row_class())
        .render_item(move |item: &SelectEntry| {
            let key = item.value.clone();
            view()
                .flex_row()
                .items_center()
                .child(
                    text(move || {
                        if current.with(|it| it.as_ref().is_some_and(|i| i.value == key)) {
                            "✓"
                        } else {
                            ""
                        }
                    })
                    .w(px(18.))
                    .text_size(px(13.))
                    .text_color(rgb(p.action)),
                )
                .child(
                    text(item.title.clone())
                        .flex_1()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(rgb(p.text)),
                )
        })
        .on_change(move |v: &Option<SharedString>| {
            if let Some(value) = v {
                change(value.as_ref())
            }
        })
}
