//! Studio and Live share one plug-in menu. Browsing and search both dispatch
//! a concrete processor layout, never the descriptor's default layout.
use crate::{
    app::catalog,
    i18n::message,
    plugin_instance::{self, Choice},
    plugin_routing::{self, badge, label},
};
use heron_dsp_runtime::protocol::PluginAudioMode as Mode;
use heron_native_ui::{
    feedback::tip,
    icons::{Icon, glyph},
    motion, palette,
    search::folded,
    strip,
};
use heron_project_document::plugin_audio::PluginAudio;
use nsh_base::{CommandApi, CommandEntry, CommandItem, button, command, menu_item, submenu};
use nsh_core::prelude::*;
use std::rc::Rc;

type Select = Rc<dyn Fn(Choice)>;

#[cfg(test)]
mod tests;

// Probe the small, fixed set of bundled processors once per window. Opening a
// submenu never launches a helper and closing it cannot interrupt discovery.
#[derive(Default, Clone)]
struct Builtins(Option<Result<Vec<Choice>, String>>);

// Live persists a locator, not a display name. In particular a built-in
// locator contains a portable ID, not the name printed on its faceplate.
pub(crate) fn display_name(locator: &heron_dsp_runtime::protocol::PluginLocator) -> Option<String> {
    if let Some(key) = locator.artifact_path.strip_prefix("builtin:") {
        global::<Builtins>().with(|data| {
            data.0
                .as_ref()?
                .as_ref()
                .ok()?
                .iter()
                .find(|c| c.builtin.as_deref() == Some(key))
                .map(|c| c.name.clone())
        })
    } else {
        global::<catalog::Installed>().with(|data| {
            data.0
                .as_ref()?
                .as_ref()
                .ok()?
                .iter()
                .find(|c| &c.locator == locator)
                .map(|c| c.name.clone())
        })
    }
}

pub(crate) fn prepare() {
    catalog::prepare();
    let data = global::<Builtins>();
    spawn(async move {
        let result = blocking(builtins)
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
        data.set(Builtins(Some(result)));
    });
}

fn builtins() -> Result<Vec<Choice>, String> {
    let mut list = plugin_instance::builtins()?;
    let mut errors = Vec::new();
    std::thread::scope(|scope| {
        let probes = list
            .iter_mut()
            .map(|item| {
                scope.spawn(move || {
                    let slot = plugin_routing::Slot {
                        locator: item.locator.clone(),
                        builtin: item.builtin.clone(),
                        instrument: item.instrument,
                        audio: item.audio.clone(),
                    };
                    let class = slot.inspect()?;
                    item.modes = class.supported_audio_modes;
                    item.categories = class.categories;
                    item.vendor = class.vendor;
                    Ok::<_, String>(())
                })
            })
            .collect::<Vec<_>>();
        for probe in probes {
            if let Err(e) = probe
                .join()
                .map_err(|_| "Plug-in probe stopped".to_owned())
                .and_then(|v| v)
            {
                errors.push(e);
            }
        }
    });
    if !errors.is_empty() {
        let error = errors.join("\n");
        if errors.len() == list.len() {
            return Err(error);
        }
        eprintln!("{error}");
    }
    Ok(list)
}

fn vendor(item: &Choice) -> String {
    if item.builtin.is_some() {
        message("Built-in")
    } else if item.vendor.trim().is_empty() {
        message("Unknown vendor")
    } else {
        item.vendor.trim().to_owned()
    }
}

fn detail(mode: Mode, instrument: bool) -> &'static str {
    match (mode, instrument) {
        (Mode::Mono, true) => "1 channel output",
        (Mode::Stereo, true) => "2 channel output",
        (Mode::Mono, _) => "1 → 1",
        (Mode::Stereo, _) => "2 → 2",
        (Mode::MonoToStereo, _) => "1 → 2",
        (Mode::DualMono, _) => "2 × (1 → 1)",
    }
}

#[derive(Clone, PartialEq)]
struct Plugin {
    choice: Choice,
    vendor: String,
    modes: [Mode; 2],
    keywords: String,
}
impl Plugin {
    fn new(choice: Choice, mono: bool) -> Option<Self> {
        let modes = if choice.instrument {
            [Mode::Mono, Mode::Stereo]
        } else if mono {
            [Mode::Mono, Mode::MonoToStereo]
        } else {
            [Mode::Stereo, Mode::DualMono]
        };
        let vendor = vendor(&choice);
        let keywords = folded(&format!(
            "{} {} {} {:?} {}",
            choice.name,
            vendor,
            choice.vendor,
            choice.locator.format,
            choice.categories.join(" ")
        ));
        let item = Self {
            choice,
            vendor,
            modes,
            keywords,
        };
        modes
            .into_iter()
            .any(|mode| item.audio(mode).is_some())
            .then_some(item)
    }
    fn audio(&self, mode: Mode) -> Option<PluginAudio> {
        let c = &self.choice;
        plugin_routing::layout(
            &c.modes,
            mode,
            c.instrument,
            c.locator.format,
            c.ara_factory_class_id.is_some(),
        )
    }
    fn selection(&self, mode: Mode) -> Option<Choice> {
        Some(Choice {
            audio: self.audio(mode)?,
            ..self.choice.clone()
        })
    }
}

fn plugins(list: Vec<Choice>, mono: bool) -> Vec<Plugin> {
    let mut list = list
        .into_iter()
        .filter_map(|item| Plugin::new(item, mono))
        .collect::<Vec<_>>();
    list.sort_by_cached_key(|item| (folded(&item.vendor), folded(&item.choice.name)));
    list
}

fn row_class() -> String {
    let hover = if dark() { 0x33363f } else { palette().hover };
    format!(
        "flex-row items-center w-full px-[8px] rounded-[6px] hover:bg-[#{hover:06x}] focus-visible:bg-[#{hover:06x}] aria-expanded:bg-[#{hover:06x}] disabled:opacity-50"
    )
}

fn branch(
    name: String,
    title: Option<String>,
    body: impl Fn() -> AnyElement + 'static,
) -> impl IntoElement {
    let p = palette();
    submenu()
        .trigger(
            view()
                .focusable(true)
                .role(AccessibilityRole::Button)
                .when_some(title, |v, t| v.tooltip(tip(text(t))))
                .label(name.clone())
                .app_class(row_class())
                .h(px(28.))
                .style_with(motion::fast)
                .child(
                    text(name)
                        .flex_1()
                        .truncate()
                        .text_size(px(9.))
                        .text_color(rgb(p.text)),
                )
                .child(
                    view()
                        .w(px(35.))
                        .child(glyph(Icon::ChevronRight, 11., p.text)),
                ),
        )
        .child(dynamic(move || view().w(px(248.)).child(body())))
}

fn mode_row(item: &Plugin, mode: Mode, result: bool) -> impl IntoElement {
    let p = palette();
    let mut info = message(detail(mode, item.choice.instrument));
    let mut title = format!("{} · {} · {}", item.choice.name, message(label(mode)), info);
    if result {
        info.push_str(&format!(" · {} / {}", item.vendor, item.choice.name));
    }
    if item.audio(mode).is_none() {
        title.push_str(&format!(" · {}", message("Unsupported channel mode")));
    }
    view()
        .w_full()
        .flex_row()
        .items_center()
        .when(item.audio(mode).is_none() || result, |v| {
            v.tooltip(tip(text(title)))
        })
        .child(
            text(badge(mode))
                .w(px(if result { 28. } else { 40. }))
                .text_center()
                .font_family("Cascadia Mono")
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(8.))
                .text_color(rgb(p.action)),
        )
        .child(
            text(message(label(mode)))
                .text_size(px(9.))
                .text_color(rgb(p.text)),
        )
        .child(
            view().flex_1().min_w(px(0.)).items_end().pl(px(4.)).child(
                text(info)
                    .truncate()
                    .text_size(px(if result { 6.5 } else { 7. }))
                    .font_family("Cascadia Mono")
                    .text_color(rgb(p.text)),
            ),
        )
}

fn option(item: &Plugin, mode: Mode, select: Select) -> AnyElement {
    let choice = item.selection(mode);
    menu_item()
        .app_class(row_class())
        .style_with(motion::fast)
        .h(px(34.))
        .disabled(choice.is_none())
        .accessibility_label(format!("{} · {}", item.choice.name, message(label(mode))))
        .on_select(move || {
            if let Some(item) = &choice {
                strip::close_popup();
                select(item.clone());
            }
        })
        .child(mode_row(item, mode, false))
        .into_element()
}

fn vendors(list: &[Plugin], select: Select) -> Vec<AnyElement> {
    list.chunk_by(|a, b| a.vendor == b.vendor)
        .map(|group| {
            let select = select.clone();
            let entries = group.to_vec();
            branch(group[0].vendor.clone(), None, move || {
                view()
                    .child(
                        entries
                            .iter()
                            .cloned()
                            .map(|item| {
                                let select = select.clone();
                                let title = format!(
                                    "{} · {} · {} · {}",
                                    item.choice.name,
                                    format!("{:?}", item.choice.locator.format).to_uppercase(),
                                    item.choice.vendor,
                                    item.choice.categories.join(" / ")
                                );
                                branch(item.choice.name.clone(), Some(title), move || {
                                    view()
                                        .child(
                                            item.modes
                                                .into_iter()
                                                .map(|m| option(&item, m, select.clone()))
                                                .collect::<Vec<_>>(),
                                        )
                                        .into_element()
                                })
                            })
                            .collect::<Vec<_>>(),
                    )
                    .into_element()
            })
            .into_element()
        })
        .collect()
}

#[derive(Clone, PartialEq)]
struct Hit {
    id: SharedString,
    plugin: Plugin,
    mode: Mode,
}

#[derive(Clone, PartialEq, Default)]
struct Results {
    total: usize,
    rows: Vec<Hit>,
}

impl Results {
    fn get(&self, id: &SharedString) -> Option<&Hit> {
        self.rows.iter().find(|hit| &hit.id == id)
    }

    fn items(&self) -> Vec<CommandItem> {
        self.rows
            .iter()
            .map(|hit| {
                let label = format!("{} · {}", hit.plugin.choice.name, message(label(hit.mode)));
                CommandItem::new(hit.id.clone(), label)
                    .disabled(hit.plugin.audio(hit.mode).is_none())
            })
            .collect()
    }
}

fn results(list: &[Plugin], query: &str) -> Results {
    let query = folded(query.trim());
    if query.is_empty() {
        return Results::default();
    }
    let mut hits = Vec::new();
    for item in list {
        let in_path =
            folded(&item.choice.name).contains(&query) || folded(&item.vendor).contains(&query);
        for mode in item.modes {
            let layout = folded(&message(label(mode)));
            let badge = folded(badge(mode));
            let rank = if layout.starts_with(&query) {
                0
            } else if layout
                .split_whitespace()
                .any(|word| word.starts_with(&query))
            {
                1
            } else if layout.contains(&query) {
                2
            } else if in_path {
                3
            } else if query.split_whitespace().all(|word| {
                item.keywords.contains(word) || layout.contains(word) || badge.contains(word)
            }) {
                4
            } else {
                continue;
            };
            hits.push((rank, item, mode));
        }
    }
    hits.sort_by_key(|(rank, _, _)| *rank);
    // The catalog can finish loading during search. Keep the highlight
    // attached to a plug-in and layout even when the sort order changes.
    Results {
        total: hits.len(),
        rows: hits
            .into_iter()
            .take(100)
            .map(|(_, item, mode)| {
                let c = &item.choice;
                Hit {
                    id: format!("{:?}:{:?}:{mode:?}", c.builtin, c.locator).into(),
                    plugin: item.clone(),
                    mode,
                }
            })
            .collect(),
    }
}

fn suffix(
    query: Signal<String>,
    hits: Memo<Results>,
    focus: impl Fn() + Copy + 'static,
) -> impl IntoElement {
    let p = palette();
    when(
        move || query.with(|q| !q.is_empty()),
        move || {
            view()
                .flex_row()
                .items_center()
                .gap(px(4.))
                .child(
                    text(move || hits.with(|h| h.total.to_string()))
                        .text_size(px(8.))
                        .text_color(rgb(p.muted))
                        .accessibility_live_region(|| nsh_core::LiveRegion::Polite),
                )
                .child(
                    button()
                        .accessibility_label(message("Clear search"))
                        .w(px(16.))
                        .h(px(16.))
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .style_with(motion::fast)
                        .hover(move |s| s.bg(rgb(p.hover)))
                        .on_press(move || {
                            query.set(String::new());
                            focus();
                        })
                        .child(glyph(Icon::X, 10., p.text)),
                )
        },
    )
}

// Each search row is a terminal configuration. Command owns the active item
// for keyboard, pointer and IME input.
fn contents(
    options: Signal<Vec<Plugin>>,
    status: Signal<String>,
    select: Select,
) -> impl IntoElement {
    let query = signal(String::new());
    let room = strip::search_query(query);
    let p = palette();
    let field = component_ref::<nsh_base::Command>();
    let focus = move || {
        if let Some(api) = field.api::<CommandApi>() {
            api.focus();
        }
    };
    on_key("/", move |_| focus());
    on_key("mod+f", move |_| focus());
    let hits = computed(move || options.with(|list| results(list, &query.get())));
    let submit = select.clone();
    let bar = format!(
        "flex-row items-center gap-[6px] mb-[4px] px-[7px] h-[28px] rounded-[5px] border border-[#{:06x}] focus-within:border-[#{:06x}] bg-[#{:06x}]",
        p.strong, p.action, p.sunken
    );
    let input = format!(
        "flex-1 min-w-0 text-[9px] text-[#{:06x}] placeholder:text-[#{:06x}] caret-[#{:06x}]",
        p.text, p.muted, p.action
    );
    let search_bar = command()
        .component_ref(&field)
        .accessibility_label(message("Search plug-ins"))
        .placeholder(message("Search plug-ins"))
        .auto_focus(true)
        .filterable(false)
        .query(move || Some(SharedString::from(query.get())))
        .on_query_change(move |q: &SharedString| query.set(q.to_string()))
        .on_cancel(strip::close_popup)
        .search_bar_class(bar)
        .search_bar_style(motion::fast)
        .search_prefix(glyph(Icon::Search, 11., p.muted))
        .search_class(input)
        .search_suffix(suffix(query, hits, focus))
        .items(move || hits.with(Results::items))
        .list_class(move || {
            let available = room
                .and_then(|r| r.get())
                .map_or(window().height.0 - 100., |h| h - 48.);
            let rows = (available / 34.).floor().clamp(1., 10.) as u32;
            Some(format!("max-h-[{}px]", rows * 34).into())
        })
        .item_class(format!(
            "{} h-[34px] {}",
            row_class(),
            heron_native_ui::menu::transition()
        ))
        .render_item(move |entry: &CommandEntry| {
            hits.with(|results| {
                view()
                    .w(move || px((window().width.0 - 44.).clamp(1., 232.)))
                    .child(
                        results
                            .get(&entry.id)
                            .map(|hit| mode_row(&hit.plugin, hit.mode, true)),
                    )
            })
        })
        .on_select(move |id: &SharedString| {
            let choice = hits.with_untracked(|results| {
                let hit = results.get(id)?;
                hit.plugin.selection(hit.mode)
            });
            if let Some(choice) = choice {
                strip::close_popup();
                submit(choice);
            }
        });
    view().child(search_bar).child(dynamic(move || {
        let mut items = if query.with(|q| q.trim().is_empty()) {
            options.with(|list| vendors(list, select.clone()))
        } else if hits.with(|h| h.rows.is_empty()) {
            Vec::new()
        } else {
            return view();
        };
        let status = status.get();
        if items.is_empty() || !status.is_empty() {
            let info = if status.is_empty() {
                message("No matching plug-ins")
            } else {
                status
            };
            items.push(
                text(info)
                    .p(px(8.))
                    .text_size(px(9.))
                    .text_color(rgb(p.muted))
                    .into_element(),
            );
        }
        view().child(items)
    }))
}

pub(crate) fn from_choices(
    list: Vec<Choice>,
    mono: bool,
    choose: impl Fn(Choice) + 'static,
) -> impl IntoElement {
    contents(
        signal(plugins(list, mono)),
        signal(String::new()),
        Rc::new(choose),
    )
}

pub(crate) fn panel(
    instrument: bool,
    mono: bool,
    choose: impl Fn(Choice) + 'static,
) -> impl IntoElement {
    let options = signal(Vec::new());
    let status = signal(message("Loading…"));
    let bundled = global::<Builtins>();
    let installed = global::<catalog::Installed>();
    effect(move || {
        bundled.with(|builtins| {
            installed.with(|external| {
                let mut choices = Vec::new();
                let mut info = String::new();
                for part in [&builtins.0, &external.0] {
                    match part {
                        Some(Ok(list)) => choices
                            .extend(list.iter().filter(|c| c.instrument == instrument).cloned()),
                        Some(Err(e)) => info.clone_from(e),
                        None => info = message("Scanning plug-ins"),
                    }
                }
                status.set(info);
                options.set(plugins(choices, mono));
            })
        });
    });
    contents(options, status, Rc::new(choose))
}
