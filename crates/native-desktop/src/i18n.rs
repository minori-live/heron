use nsh_core::{element::Text, platform::Locale, prelude::*, storage::Storage};
use serde_json::Value;
use std::{collections::HashMap, sync::LazyLock};

const EN: &str = "en-US";
const ZH: &str = "zh-cmn-Hans-CN";
const PREF: &str = "language";

static CHINESE: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let english: Value =
        serde_json::from_str(include_str!("../../../apps/desktop/src/locales/en-US.json"))
            .expect("shared English catalog");
    let chinese: Value = serde_json::from_str(include_str!(
        "../../../apps/desktop/src/locales/zh-cmn-Hans-CN.json"
    ))
    .expect("shared Chinese catalog");
    let mut entries = HashMap::new();
    fn visit(out: &mut HashMap<String, String>, english: &Value, chinese: &Value) {
        if let Some(tree) = english.as_object() {
            for (key, value) in tree {
                visit(out, value, &chinese[key]);
            }
        } else if let (Some(en), Some(zh)) = (english.as_str(), chinese.as_str()) {
            out.entry(en.to_lowercase())
                .or_insert_with(|| zh.to_owned());
        }
    }
    visit(&mut entries, &english, &chinese);
    for catalog in [
        include_str!("../locales/zh.json"),
        include_str!("../locales/workspace-zh.json"),
        include_str!("../locales/live-zh.json"),
        include_str!("../locales/midi-control-zh.json"),
        include_str!("../locales/updates-zh.json"),
        include_str!("../locales/device-recovery-zh.json"),
    ] {
        let additions: HashMap<String, String> =
            serde_json::from_str(catalog).expect("native Chinese catalog");
        entries.extend(
            additions
                .into_iter()
                .map(|(en, zh)| (en.to_lowercase(), zh)),
        );
    }
    entries
});

fn apply(id: &str) {
    // NSH's built-in menus use the language/script tag. The preference keeps
    // the same public identifiers as the existing desktop locale catalogs.
    let tag = if id == ZH { "zh-Hans-CN" } else { EN };
    nsh_core::i18n::set_locale(Locale::parse(tag));
}

pub fn restore() {
    let native = Storage::get_item(PREF);
    apply(
        native
            .as_deref()
            .or_else(|| crate::preferences::get().locale.as_deref())
            .unwrap_or(EN),
    );
}

/// Only translated UI copy can enter as a static literal. User-provided
/// track, plug-in, file, device and patch names take the owned String path.
pub enum Label {
    Copy(&'static str),
    Name(String),
}
impl From<&'static str> for Label {
    fn from(s: &'static str) -> Self {
        Self::Copy(s)
    }
}
impl From<String> for Label {
    fn from(s: String) -> Self {
        Self::Name(s)
    }
}
impl Label {
    pub fn text(&self) -> String {
        match self {
            Self::Copy(s) => message(s),
            Self::Name(s) => s.clone(),
        }
    }
}

pub fn message(source: &'static str) -> String {
    if locale().as_str().starts_with("zh")
        && let Some(text) = CHINESE.get(&source.to_lowercase())
    {
        return text.clone();
    }
    source.to_owned()
}

pub fn formatted(source: &'static str, values: &[(&str, String)]) -> String {
    let pattern = message(source);
    let mut output = String::new();
    let mut tail = pattern.as_str();
    while let Some((before, part)) = tail.split_once('{') {
        let Some((key, after)) = part.split_once('}') else {
            break;
        };
        output.push_str(before);
        if let Some((_, value)) = values.iter().find(|(name, _)| *name == key) {
            output.push_str(value);
        } else {
            output.push('{');
            output.push_str(key);
            output.push('}');
        }
        tail = after;
    }
    output.push_str(tail);
    output
}

pub fn caption(source: &'static str) -> Text {
    text(move || message(source))
}

pub fn preferences(status: Signal<String>) -> impl IntoElement {
    view()
        .flex_row()
        .gap_2()
        .items_center()
        .child(caption("Language"))
        .child(
            [("English", EN), ("简体中文", ZH)]
                .map(|(name, id)| {
                    dynamic(move || {
                        let selected = locale().as_str().starts_with("zh") == (id == ZH);
                        crate::app::action(
                            if selected {
                                format!("✓ {name}")
                            } else {
                                name.to_owned()
                            },
                            move || match Storage::set_item(PREF, id) {
                                Ok(()) => apply(id),
                                Err(error) => status.set(error.to_string()),
                            },
                        )
                    })
                })
                .into_iter()
                .collect::<Vec<_>>(),
        )
}
