//! Host controls for plug-ins without a view and the editor's Parameters mode.
use std::{cell::RefCell, rc::Rc};

use heron_dsp_runtime::protocol::{
    ControlCommand, ControlResult, ParameterGesture, PluginParameter,
};
use heron_native_ui::{feedback, motion, palette, search};
use nsh_base::{SliderValue, slider};
use nsh_core::{
    element::{ListLayout, virtual_list},
    prelude::*,
};
use tokio::sync::watch;

use super::Editor;
use crate::i18n::message;

#[derive(Clone, PartialEq)]
struct Reading {
    value: f64,
    label: String,
}

impl Reading {
    fn new(value: f64, formatted: &str, units: &str) -> Self {
        let mut label = if formatted.trim().is_empty() {
            let number = format!("{value:.4}");
            number
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned()
        } else {
            formatted.trim().to_owned()
        };
        let units = units.trim();
        if !units.is_empty() && !label.contains(units) {
            label.push(' ');
            label.push_str(units);
        }
        Self { value, label }
    }
}

struct Field {
    parameter: PluginParameter,
    keywords: String,
    reading: Signal<Reading>,
}

impl Field {
    fn new(parameter: PluginParameter) -> Self {
        let keywords = search::folded(&format!(
            "{} {} {}",
            parameter.title, parameter.module_path, parameter.units
        ));
        let reading = signal(Reading::new(
            parameter.value,
            &parameter.formatted,
            &parameter.units,
        ));
        Self {
            parameter,
            keywords,
            reading,
        }
    }
}

#[derive(Clone, Copy)]
struct Change {
    value: f64,
    released: bool,
}

struct Binding {
    editor: Rc<Editor>,
    id: Rc<str>,
    field: Rc<Field>,
    sender: RefCell<Option<watch::Sender<Change>>>,
}

impl Binding {
    fn change(self: &Rc<Self>, value: f64, released: bool) {
        let p = &self.field.parameter;
        let editor = &self.editor;
        if p.read_only
            || !value.is_finite()
            || !editor
                .active
                .with_untracked(|id| id.as_deref() == Some(&self.id))
        {
            return;
        }
        let value = value.clamp(p.min_value, p.max_value);
        let change = Change { value, released };
        let before = self.field.reading.with_untracked(|r| r.value);
        if let Some(tx) = self.sender.borrow().as_ref() {
            tx.send_replace(change);
        } else if editor.busy.get_untracked() || before == value {
            return;
        } else {
            self.start(before, change);
        }
        self.field.reading.set(Reading::new(value, "", &p.units));
    }

    fn start(self: &Rc<Self>, before: f64, first: Change) {
        let (tx, rx) = watch::channel(first);
        self.sender.replace(Some(tx));
        let binding = Rc::downgrade(self);
        let editor = self.editor.clone();
        let id = self.id.clone();
        let field = self.field.clone();
        editor.busy.set(true);
        editor.error.set(String::new());
        // Only the mounted row owns the sender. Recycling a row closes its
        // stream, but the editor still sends End for the last accepted value.
        editor.tasks.spawn(async move {
            let result = edit(&editor, &id, &field.parameter.parameter_key, before, rx).await;
            if let Some(binding) = binding.upgrade() {
                binding.sender.take();
            }
            editor.busy.set(false);
            if !editor
                .active
                .with_untracked(|active| active.as_deref() == Some(&id))
            {
                return;
            }
            match result {
                Ok(reading) => {
                    field.reading.try_set(reading);
                }
                Err(error) => {
                    editor.error.set(error);
                    editor.refresh.update(|version| *version += 1);
                }
            }
        });
    }
}

async fn edit(
    editor: &Editor,
    id: &str,
    key: &str,
    mut accepted: f64,
    mut input: watch::Receiver<Change>,
) -> Result<Reading, String> {
    // SetPluginParameter takes plain values. VST3 converts through its own
    // controller, including non-linear scales. CLAP receives the plain range.
    let send = async |gesture, value| match editor
        .audio
        .request(ControlCommand::SetPluginParameter {
            instance_id: id.to_owned(),
            parameter_key: key.to_owned(),
            value,
            gesture,
        })
        .await?
    {
        ControlResult::Accepted => Ok(()),
        _ => Err(message("Could not update the plug-in parameter")),
    };
    loop {
        accepted = gesture(&mut input, accepted, &send).await?;
        if input.borrow().has_changed() {
            continue;
        }
        // Restore the plug-in's formatted value (including named steps) without
        // rebuilding the list, moving focus or discarding the search query.
        let result = editor
            .audio
            .request(ControlCommand::PluginParameters {
                instance_id: id.to_owned(),
            })
            .await?;
        if input.borrow().has_changed() {
            continue;
        }
        if let ControlResult::PluginParameters { parameters } = result
            && let Some(p) = parameters.iter().find(|p| p.parameter_key == key)
        {
            return Ok(Reading::new(p.value, &p.formatted, &p.units));
        }
        return Err(message("Could not read the plug-in parameters"));
    }
}

async fn gesture(
    input: &mut watch::Receiver<Change>,
    mut accepted: f64,
    mut send: impl AsyncFnMut(ParameterGesture, f64) -> Result<(), String>,
) -> Result<f64, String> {
    send(ParameterGesture::Begin, accepted).await?;
    // Coalesce intermediate pointer moves while a request is in flight.
    // The release includes its own final value and cannot overtake it.
    let result = loop {
        let next = *input.borrow_and_update();
        if next.value != accepted {
            if let Err(error) = send(ParameterGesture::Perform, next.value).await {
                break Err(error);
            }
            accepted = next.value;
        }
        if next.released || input.changed().await.is_err() {
            break Ok(());
        }
    };
    let end = send(ParameterGesture::End, accepted).await;
    result.and(end)?;
    Ok(accepted)
}

fn row(editor: Rc<Editor>, id: Rc<str>, field: Rc<Field>) -> impl IntoElement {
    let colors = palette();
    let p = &field.parameter;
    let reading = field.reading;
    let range = p.max_value - p.min_value;
    let disabled = p.read_only || !range.is_finite() || range <= 0. || !p.value.is_finite();
    let step = if p.step_count > 0 {
        range / f64::from(p.step_count)
    } else if p.stepped {
        // CLAP declares integer steps without reporting a step count.
        1.
    } else {
        range / 1000.
    };
    let reset = Rc::new(Binding {
        editor,
        id,
        field: field.clone(),
        sender: RefCell::default(),
    });
    let preview = reset.clone();
    let commit = reset.clone();
    let default = p.default_value;
    let label = if p.module_path.is_empty() {
        p.title.clone()
    } else {
        format!("{} · {}", p.module_path, p.title)
    };
    view()
        .h(px(34.))
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(8.))
        .px(px(8.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(colors.border))
        .bg(rgb(colors.surface))
        .style_with(motion::fast)
        .hover(move |s| s.bg(rgb(colors.hover)))
        .focus_within(move |s| s.border_color(rgb(colors.focus)))
        .child(
            view()
                .w(px(100.))
                .tooltip(feedback::tip(text(label.clone())))
                .child(
                    text(p.title.clone())
                        .text_size(px(12.))
                        .truncate()
                        .text_color(rgb(colors.text)),
                ),
        )
        .child(
            slider()
                .flex_1()
                .min_w(px(0.))
                .disabled(disabled)
                .min(if disabled { 0. } else { p.min_value })
                .max(if disabled { 1. } else { p.max_value })
                .step(if disabled { 0. } else { step })
                .value({
                    let normalized = p.normalized;
                    move || {
                        let value = if disabled {
                            normalized
                        } else {
                            reading.with(|r| r.value)
                        };
                        Some(SliderValue::Single(value))
                    }
                })
                .accessibility_label(label)
                .track_class("h-[26px] px-[6px] justify-center disabled:opacity-50")
                .indicator_class(format!("h-[4px] rounded-full bg-[#{:06x}]", colors.strong))
                .range_class(format!("rounded-full bg-[#{:06x}]", colors.action))
                .thumb_class(format!(
                    "size-[12px] rounded-full bg-[#{:06x}] focus-visible:outline-2 hover:bg-[#{:06x}]",
                    colors.text, colors.action
                ))
                .on_change(move |v: &SliderValue| {
                    if let SliderValue::Single(value) = v {
                        preview.change(*value, false);
                    }
                })
                .on_change_end(move |v: &SliderValue| {
                    if let SliderValue::Single(value) = v {
                        commit.change(*value, true);
                    }
                }),
        )
        .child(
            view()
                .w(px(76.))
                .h_full()
                .justify_center()
                .tooltip(feedback::tip(text(move || {
                    let hint = if disabled { "Read only" } else { "Double-click to reset" };
                    format!("{} · {}", reading.get().label, message(hint))
                })))
                .on_press(move |e: &PressEvent| {
                    if !disabled && e.clicks >= 2 {
                        reset.change(default, true);
                    }
                })
                .child(
                    text(move || reading.get().label)
                        .text_size(px(11.))
                        .text_right()
                        .truncate()
                        .text_color(rgb(colors.subtle)),
                ),
        )
}

pub(super) fn panel(
    editor: Rc<Editor>,
    id: String,
    parameters: Vec<PluginParameter>,
    query: Signal<String>,
) -> impl IntoElement {
    let id: Rc<str> = id.into();
    let fields = Rc::new(
        parameters
            .into_iter()
            .filter(|p| !p.hidden)
            .map(|p| Rc::new(Field::new(p)))
            .collect::<Vec<_>>(),
    );
    let count = fields.len();
    let columns = signal(1_u32);
    let source = fields.clone();
    let filtered = computed(move || {
        let q = search::folded(&query.get());
        source
            .iter()
            .enumerate()
            .filter(|(_, field)| {
                q.split_whitespace()
                    .all(|word| field.keywords.contains(word))
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>()
    });
    view()
        .flex_1()
        .min_h(px(0.))
        .bg(|| rgb(palette().workspace))
        .on_layout(move |bounds: &Bounds<Points>| {
            columns.set(((bounds.size.width.0 - 16.) / 332.).floor().max(1.) as u32);
        })
        .child((count > 8).then(|| {
            view()
                .pt(px(12.))
                .px(px(16.))
                .child(search::field(message("Search parameters"), query))
        }))
        .child(
            virtual_list(
                move || filtered.with(Vec::len),
                move |at| {
                    let editor = editor.clone();
                    let fields = fields.clone();
                    let id = id.clone();
                    dynamic(move || {
                        let index = filtered.with(|indices| indices.get(at.index()).copied())?;
                        Some(row(editor.clone(), id.clone(), fields[index].clone()))
                    })
                },
            )
            .flex_1()
            .min_h(px(0.))
            .keys(move || filtered.get())
            .estimated_item_size(px(34.))
            .content_padding(px(16.))
            .row_gap(px(8.))
            .column_gap(px(16.))
            .columns(columns)
            .empty(
                text(message(if count == 0 {
                    "No parameters available"
                } else {
                    "No matching parameters"
                }))
                .text_size(px(12.))
                .text_color(|| rgb(palette().muted)),
            ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ParameterGesture::{Begin, End, Perform};

    #[tokio::test]
    async fn release_during_preview_keeps_the_final_value_even_if_the_row_disappears() {
        let (tx, mut input) = watch::channel(Change {
            value: -12.,
            released: false,
        });
        let mut row = Some(tx);
        let mut commands = Vec::new();
        gesture(&mut input, -18., async |phase, value| {
            commands.push((phase, value));
            if phase == Perform
                && let Some(tx) = row.take()
            {
                tx.send_replace(Change {
                    value: -9.,
                    released: false,
                });
                tx.send_replace(Change {
                    value: -6.,
                    released: true,
                });
            }
            Ok(())
        })
        .await
        .unwrap();
        assert_eq!(
            commands,
            [(Begin, -18.), (Perform, -12.), (Perform, -6.), (End, -6.)]
        );
    }

    #[tokio::test]
    async fn rejected_preview_ends_at_the_previous_value_and_reports_failure() {
        let (_tx, mut input) = watch::channel(Change {
            value: 42.,
            released: true,
        });
        let mut commands = Vec::new();
        let result = gesture(&mut input, 40., async |phase, value| {
            commands.push((phase, value));
            if phase == Perform {
                return Err("rejected".into());
            }
            Ok(())
        })
        .await;
        assert!(result.is_err());
        assert_eq!(commands, [(Begin, 40.), (Perform, 42.), (End, 40.)]);
    }
}
