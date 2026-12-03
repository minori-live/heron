use crate::palette;
use nsh_base::{SelectItem, select};
use nsh_core::prelude::*;

/// A keyboard and screen-reader accessible selector. The caller owns the value.
pub fn choice(
    label: String,
    options: Vec<(String, String)>,
    selected: String,
    change: impl Fn(String) + 'static,
) -> impl IntoElement {
    let title = options
        .iter()
        .find(|(value, _)| value == &selected)
        .map(|(_, name)| name.clone())
        .unwrap_or_else(|| "—".into());
    let items = options
        .into_iter()
        .map(|(value, name)| SelectItem::new(value, name))
        .collect::<Vec<_>>();
    select()
        .items(items)
        .value(Some(SharedString::from(selected)))
        .accessibility_label(label)
        .trigger(
            view()
                .h(px(32.))
                .w_full()
                .px(px(10.))
                .rounded(px(5.))
                .border_1()
                .border_color(|| rgb(palette().strong))
                .bg(|| rgb(palette().surface))
                .flex_row()
                .items_center()
                .justify_between()
                .child(text(title).text_size(px(13.)).truncate().flex_1())
                .child(text("⌄").text_size(px(12.))),
        )
        .item_class("px-3 py-2 focus:bg-neutral-500/20")
        .popup_class("rounded-lg border bg-neutral-100 dark:bg-neutral-800")
        .on_change(move |v: &Option<SharedString>| {
            if let Some(value) = v {
                change(value.to_string())
            }
        })
}
