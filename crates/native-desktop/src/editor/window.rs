use super::{Editor, PluginEditorMode, parameters, parent::Frame, toolbar};
use crate::i18n::message;
use heron_dsp_runtime::protocol::{ControlCommand, ControlResult};
use heron_native_ui::palette;
use nsh_core::{
    desktop::{WindowAttributes, WindowFrame, WindowState},
    element::desktop,
    prelude::*,
};
use std::{rc::Rc, sync::Arc, time::Duration};

pub(crate) fn editor_window(
    editor: Rc<Editor>,
    studio: std::rc::Weak<crate::studio::Session>,
) -> impl IntoElement {
    let active = editor.active;
    let busy = editor.busy;
    let deferred = editor.clone();
    effect(move || {
        if !busy.get() && deferred.close_requested.replace(false) {
            deferred.close();
        }
    });
    dynamic(move || {
        let id = active.get()?;
        let generation = editor.generation.get();
        let mut attrs = crate::app::window_attributes();
        if let Some(bar) = &mut attrs.title_bar {
            bar.height = Some(px(30.));
        }
        attrs.close_on_press = Some(false);
        attrs.min_size = Some(Some(size(px(300.), px(180.))));
        let close = editor.clone();
        let content = editor.clone();
        let routing = studio.clone();
        Some(
            desktop::window()
                .id(format!("plugin-editor-{generation}"))
                .title(editor.name.get_untracked())
                .default_size(size(px(640.), px(458.)))
                .attributes(attrs)
                .on_close_press(move |_| {
                    if close.generation.get() == generation {
                        close.close()
                    }
                })
                .content(move || body(content.clone(), id.clone(), generation, routing.clone())),
        )
    })
}

fn body(
    editor: Rc<Editor>,
    id: String,
    generation: u64,
    studio: std::rc::Weak<crate::studio::Session>,
) -> impl IntoElement {
    let window = desktop::current_window();
    let anchor = element_ref();
    let target = anchor;
    editor.window.replace(Some(window.clone()));
    let driver = editor.clone();
    let parameter_window = window.clone();
    let key = id.clone();
    // Bind the task to the window, never to an insert or to a toolbar
    // button that can disappear while a host command is in flight.
    spawn(async move {
        loop {
            if driver.generation.get() != generation || driver.active.get_untracked().is_none() {
                return;
            }
            if let (Some(node), Some(frame)) = (target.node(), window.state())
                && frame.content_bounds.size.width.0 > 0.
                && !driver.busy.get_untracked()
            {
                driver.busy.set(true);
                let result = driver.attach(&key, node, Frame::from_window(&frame)).await;
                driver.busy.set(false);
                if let Err(error) = result {
                    driver.status.set(error);
                    driver.close();
                    return;
                }
                break;
            }
            timer(Duration::from_millis(16)).await;
        }
        let mut last = None;
        let mut pending = None;
        while driver.generation.get() == generation && driver.active.get_untracked().is_some() {
            if !driver.busy.get_untracked()
                && driver.opened.get()
                && let Some(frame) = window.state()
                && !frame.minimized
            {
                let dims = Frame::from_window(&frame);
                let resize = last != Some(dims);
                let audio = Arc::clone(&driver.audio);
                let instance = key.clone();
                let requested = pending.take();
                let update = run_on_main_thread(move || {
                    let host = &audio.host;
                    let event = host
                        .drain_editor_host_events()
                        .into_iter()
                        .rev()
                        .find(|event| event.instance_id == instance)
                        .or(requested);
                    let state = host.editor_toolbar_state(&instance);
                    if resize && event.is_none() {
                        host.resize_editor_host(
                            &instance,
                            dims.width,
                            dims.height,
                            dims.inset,
                            dims.scale,
                        )?;
                    }
                    Ok::<_, heron_audio_host::runtime::embedded::EmbeddedRuntimeError>((
                        state, event,
                    ))
                })
                .await;
                if driver.generation.get() != generation {
                    return;
                }
                match update {
                    Ok(Ok((_, event))) if driver.busy.get_untracked() => pending = event,
                    Ok(Ok((Some(state), event))) => {
                        let current = state.active_mode;
                        if driver.toolbar.get_untracked().as_ref() != Some(&state) {
                            driver.toolbar.set(Some(state));
                        }
                        last = Some(dims);
                        if current == PluginEditorMode::Native
                            && let Some(event) = event
                        {
                            set_size(
                                &window,
                                &frame,
                                event.width as f32,
                                event.height as f32,
                                event.resizable,
                            );
                            last = None;
                        }
                    }
                    Ok(Ok((None, _))) => break,
                    Ok(Err(error)) => driver.error.set(error.to_string()),
                    Err(error) => driver.error.set(error.to_string()),
                }
            }
            timer(Duration::from_millis(64)).await;
        }
    });
    let host = editor.clone();
    let parameter_mode = computed(move || {
        host.toolbar.with(|s| {
            s.as_ref()
                .is_some_and(|s| s.active_mode == PluginEditorMode::Parameters)
        })
    });
    let content = editor.clone();
    let sized = Rc::new(std::cell::Cell::new(false));
    let query = signal(String::new());
    view()
        .flex_1()
        .min_h(px(0.))
        .element_ref(&anchor)
        .bg(|| rgb(palette().surface))
        .text_color(|| rgb(palette().text))
        .child(toolbar::bar(editor, studio, id.clone()))
        .child(dynamic(move || {
            if !parameter_mode.get() {
                sized.set(false);
                return None;
            }
            content.refresh.get();
            let result = signal(None);
            let audio = Arc::clone(&content.audio);
            let instance_id = id.clone();
            let window = parameter_window.clone();
            let sized = sized.clone();
            spawn(async move {
                let list = match audio
                    .request(ControlCommand::PluginParameters { instance_id })
                    .await
                {
                    Ok(ControlResult::PluginParameters { parameters }) => Ok(parameters),
                    Ok(_) => Err(message("Could not read the plug-in parameters")),
                    Err(error) => Err(error),
                };
                if let Some(frame) = window.state()
                    && !sized.replace(true)
                {
                    let count = list
                        .as_ref()
                        .map_or(0, |items| items.iter().filter(|p| !p.hidden).count());
                    let (w, h) = if count <= 8 {
                        (540., (count as f32 * 42. + 24.).max(120.))
                    } else {
                        (720., 480.)
                    };
                    set_size(&window, &frame, w, h, true);
                }
                result.set(Some(list));
            });
            let panel = content.clone();
            let key = id.clone();
            Some(dynamic(move || match result.get() {
                Some(Ok(items)) => {
                    parameters::panel(panel.clone(), key.clone(), items, query).into_element()
                }
                Some(Err(error)) => text(error)
                    .p_3()
                    .text_color(rgb(palette().danger))
                    .into_element(),
                None => text(message("Loading…")).p_3().into_element(),
            }))
        }))
}

fn set_size(window: &desktop::WindowRef, frame: &WindowState, w: f32, h: f32, resizable: bool) {
    let mut attrs = WindowAttributes::default();
    attrs.resizable = Some(resizable);
    window.set(attrs);
    let border = frame.bounds.size;
    let client = frame.content_bounds.size;
    let width = w + border.width.0 - client.width.0;
    let height = h + toolbar::height(w) + border.height.0 - client.height.0;
    fit(window, frame, width, height, resizable);
}

// A dialog centered on a small plug-in near the display edge can lose its
// title bar. Constrain its initial placement without fighting later moves.
pub(super) fn fit_dialog() {
    let window = desktop::current_window();
    let placed = std::cell::Cell::new(false);
    effect(move || {
        if !placed.get()
            && let Some(frame) = window.state()
            && frame.visible
            && frame.display.is_some()
        {
            placed.set(true);
            let size = frame.bounds.size;
            fit(&window, &frame, size.width.0, size.height.0, true);
        }
    });
}

fn fit(
    window: &desktop::WindowRef,
    frame: &WindowState,
    mut width: f32,
    mut height: f32,
    resizable: bool,
) {
    let mut bounds = WindowFrame::default();
    if let Some(display) = desktop::displays()
        .into_iter()
        .find(|d| Some(d.id) == frame.display)
    {
        let work = display.visible_bounds;
        if resizable {
            width = width.min(work.size.width.0);
            height = height.min(work.size.height.0);
        }
        let fit = |p: f32, start: f32, span: f32, extent: f32| {
            px(p.min(start + span - extent).max(start))
        };
        bounds.x = Some(fit(
            frame.bounds.origin.x.0,
            work.origin.x.0,
            work.size.width.0,
            width,
        ));
        bounds.y = Some(fit(
            frame.bounds.origin.y.0,
            work.origin.y.0,
            work.size.height.0,
            height,
        ));
    }
    bounds.width = Some(px(width));
    bounds.height = Some(px(height));
    window.set_bounds(bounds);
}
