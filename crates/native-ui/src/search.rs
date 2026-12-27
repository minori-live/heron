//! Text filters stay mounted as their results change. In a menu, NSH's
//! Command owns the active row, scrolling, IME and keyboard interaction.
use crate::{palette, strip};
use nsh_base::{CommandElement, CommandEntry, CommandItem, command};
use nsh_core::{element::input, keymap::When, prelude::*};

pub(crate) fn field_class() -> String {
    let p = palette();
    format!(
        "h-[28px] shrink-0 px-2 rounded border border-[#{:06x}] focus:border-[#{:06x}] bg-[#{:06x}] text-[12px] text-[#{:06x}] {}",
        p.strong,
        p.action,
        p.sunken,
        p.text,
        crate::menu::transition()
    )
}

pub(crate) fn row_class() -> String {
    let p = palette();
    format!(
        "h-[28px] justify-center px-2 rounded focus:bg-[#{:06x}] hover:bg-[#{:06x}] {}",
        p.hover,
        p.hover,
        crate::menu::transition()
    )
}

/// Persistent filters (e.g. the media sidebar) should not take focus on mount.
pub fn field(label: String, query: Signal<String>) -> impl IntoElement {
    let focused = signal(false);
    effect(move || {
        if focused.get() && query.with(|text| !text.is_empty()) {
            on_key_with(
                "escape",
                KeyOptions {
                    when: When::Always,
                    ..Default::default()
                },
                move |_| query.set(String::new()),
            );
        }
    });
    input()
        .app_class(field_class())
        .w_full()
        .placeholder_color(|| rgb(palette().muted))
        .caret_color(|| rgb(palette().action))
        .label(label.clone())
        .placeholder(label)
        .value(query)
        .on_focus(move || focused.set(true))
        .on_blur(move || focused.set(false))
        .on_change(move |value: &str| query.set(value.to_owned()))
}

/// A picker supplies stable item IDs. Its optional first keyword is also
/// the visible qualifier (a format like VST3 or Stereo).
pub fn menu(
    label: String,
    query: Signal<String>,
    source: impl Fn() -> Vec<CommandItem> + 'static,
) -> CommandElement {
    let room_below = strip::search_query(query);
    let p = palette();
    let items = computed(source);
    let checks = computed(move || items.with(|list| list.iter().any(|item| item.checked)));
    let matches = computed(move || {
        let query = query.get();
        items.with(|items| results(items, &query))
    });
    let visible_rows = move || {
        // A short format menu can open below its trigger. Grow results
        // into that space without moving the search field across the strip.
        let room = room_below
            .and_then(|room| room.get())
            .map_or(window().height.0 - 142., |height| height - 48.);
        (room / 28.).clamp(1., 10.).floor()
    };
    command()
        // Reserve the original list height when filtering. A bottom-edge
        // picker must not flip across its trigger as the results shrink.
        .min_h(move || {
            let rows = items.with(|items| items.len()) as f32;
            px(32. + 28. * rows.min(visible_rows()))
        })
        .accessibility_label(label.clone())
        .placeholder(label)
        .query(move || Some(SharedString::from(query.get())))
        .on_query_change(move |q: &SharedString| query.set(q.to_string()))
        .auto_focus(true)
        .filterable(false)
        .items(move || matches.get())
        .on_cancel(strip::close_popup)
        .search_bar_class("flex-row items-center gap-2 mb-1")
        .search_class(format!("flex-1 min-w-0 {}", field_class()))
        .search_suffix(when(
            move || query.with(|q| !q.trim().is_empty()),
            move || {
                text(move || matches.with(|items| items.len().to_string()))
                    .text_size(px(11.))
                    .text_color(rgb(p.muted))
                    .accessibility_live_region(|| nsh_core::LiveRegion::Polite)
            },
        ))
        .list_class(move || {
            // Leave room for the field and footer and avoid cutting through
            // the last visible label when the list opens.
            let rows = visible_rows() as u32;
            let limit = rows * 28;
            Some(SharedString::from(format!("max-h-[{limit}px]")))
        })
        .item_class(row_class())
        .render_item(move |item: &CommandEntry| {
            view()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(checks.get().then(|| {
                    text(if item.checked { "✓" } else { "" })
                        .w(px(12.))
                        .text_size(px(12.))
                        .text_color(rgb(p.action))
                }))
                .child(
                    text(item.label.clone())
                        .flex_1()
                        .truncate()
                        .text_size(px(12.))
                        .text_color(rgb(p.text)),
                )
                .child(item.keywords.first().map(|kind| {
                    text(kind.clone())
                        .text_size(px(10.))
                        .text_color(rgb(p.muted))
                }))
        })
}

pub fn folded(value: &str) -> String {
    value
        .chars()
        .map(|c| match c {
            '！'..='～' => (c as u32 - 0xfee0) as u8 as char,
            '–' | '—' => '-',
            _ => c,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

fn results(items: &[CommandItem], query: &str) -> Vec<CommandItem> {
    let query = folded(query.trim());
    if query.is_empty() {
        return items.to_vec();
    }
    let words = query.split_whitespace().collect::<Vec<_>>();
    let mut ranked = Vec::new();
    for item in items {
        let label = folded(&item.label);
        let keywords = item
            .keywords
            .iter()
            .map(|key| folded(key))
            .collect::<Vec<_>>();
        let rank = if label == query {
            0
        } else if label.starts_with(&query) {
            1
        } else if words.iter().all(|&word| {
            label.split_whitespace().any(|part| part.starts_with(word))
                || keywords.iter().any(|key| key.starts_with(word))
        }) {
            2
        } else if words
            .iter()
            .all(|&word| label.contains(word) || keywords.iter().any(|key| key.contains(word)))
        {
            3
        } else {
            continue;
        };
        ranked.push((rank, item));
    }
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().map(|(_, item)| item.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_prioritizes_the_start_of_a_stereo_pair_and_keeps_its_route_id() {
        let routes = [
            CommandItem::new("mono", "BUS 23").keywords(["Mono"]),
            CommandItem::new("previous", "BUS 22–23").keywords(["Stereo"]),
            CommandItem::new("next", "BUS 23–24").keywords(["Stereo"]),
        ];
        let names = |q| {
            results(&routes, q)
                .iter()
                .map(|item| item.id.to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(names("Stereo BUS ２３"), ["next", "previous"]);
        assert_eq!(names("bus 23-24"), ["next"]);
        assert_eq!(names("bus 23")[0], "mono");
    }
}
