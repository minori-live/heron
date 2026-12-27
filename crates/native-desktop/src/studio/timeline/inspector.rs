use super::{Edit, Session, playhead};
use crate::{app::action, arrangement::PROJECT_SAMPLE_RATE};
use heron_project_document::{Asset, AudioClip, AudioPlacement};
use nsh_core::prelude::*;
use std::rc::Rc;
#[derive(Clone, Copy)]
pub(super) enum RegionAction {
    Move,
    Track,
    TrimStart,
    TrimEnd,
    Restore,
    FadeIn,
    FadeOut,
    ClearFades,
}

pub(super) fn trim_frames(p: &AudioPlacement, asset: &Asset, head: i64) -> Option<u64> {
    let distance = u64::try_from(head.checked_sub(p.start_frame)?).ok()?;
    let source = u64::try_from(
        u128::from(distance) * u128::from(asset.sample_rate) / u128::from(PROJECT_SAMPLE_RATE),
    )
    .ok()?;
    (source > 0 && source < p.length).then_some(source)
}

pub(super) fn change(
    action: RegionAction,
    session: &Session,
    original: &AudioPlacement,
    asset: &Asset,
) -> Option<AudioPlacement> {
    let mut p = original.clone();
    match action {
        RegionAction::Move => p.start_frame = playhead(session)?,
        RegionAction::Track => p.channel_id = session.selected.get_untracked(),
        RegionAction::TrimStart | RegionAction::TrimEnd => {
            let head = playhead(session)?;
            let source = trim_frames(&p, asset, head)?;
            if matches!(action, RegionAction::TrimStart) {
                p.start_frame = head;
                p.source_offset += source;
                p.length -= source;
            } else {
                p.length = source
            }
            p.fade_in = p.fade_in.min(p.length);
            p.fade_out = p.fade_out.min(p.length);
        }
        RegionAction::Restore => {
            p.source_offset = 0;
            p.length = asset.frame_count;
        }
        RegionAction::FadeIn => {
            p.fade_in = p
                .fade_in
                .saturating_add(u64::from(asset.sample_rate).div_ceil(100))
                .min(p.length)
        }
        RegionAction::FadeOut => {
            p.fade_out = p
                .fade_out
                .saturating_add(u64::from(asset.sample_rate).div_ceil(100))
                .min(p.length)
        }
        RegionAction::ClearFades => {
            p.fade_in = 0;
            p.fade_out = 0
        }
    }
    Some(p)
}

pub(in crate::studio) fn region_inspector(
    session: Rc<Session>,
    clip: &AudioClip,
    asset: &Asset,
) -> impl IntoElement {
    let p = &clip.placement;
    let rate = f64::from(asset.sample_rate);
    let button = |label, cmd| {
        let editor = session.clone();
        let id = clip.id.clone();
        let p = p.clone();
        let asset = asset.clone();
        action(label, move || match change(cmd, &editor, &p, &asset) {
            Some(next) if next != p => editor.edit(Edit::Region(id.clone(), Some(next))),
            None => editor.status.set(crate::i18n::message(
                "Place the playhead inside the region to trim",
            )),
            _ => {}
        })
    };
    let id = clip.id.clone();
    let remove = session.clone();
    view()
        .gap_2()
        .child(text(crate::i18n::formatted(
            "{name} · start {start} s · source {from}–{to} s · fades {in}/{out} ms",
            &[
                ("name", asset.name.clone()),
                (
                    "start",
                    format!(
                        "{:.3}",
                        p.start_frame as f64 / f64::from(PROJECT_SAMPLE_RATE)
                    ),
                ),
                ("from", format!("{:.3}", p.source_offset as f64 / rate)),
                (
                    "to",
                    format!("{:.3}", (p.source_offset + p.length) as f64 / rate),
                ),
                ("in", format!("{:.0}", p.fade_in as f64 * 1000. / rate)),
                ("out", format!("{:.0}", p.fade_out as f64 * 1000. / rate)),
            ],
        )))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(button("Move to playhead", RegionAction::Move))
                .child(button("Move to selected track", RegionAction::Track))
                .child(button("Trim start", RegionAction::TrimStart))
                .child(button("Trim end", RegionAction::TrimEnd))
                .child(button("Full source", RegionAction::Restore)),
        )
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(button("Fade in +10 ms", RegionAction::FadeIn))
                .child(button("Fade out +10 ms", RegionAction::FadeOut))
                .child(button("Clear fades", RegionAction::ClearFades))
                .child(action("Remove region", move || {
                    remove.edit(Edit::Region(id.clone(), None))
                })),
        )
}
