// SPDX-License-Identifier: GPL-3.0-or-later

//! Where the things a coach mark can point at are on screen, this frame.
//!
//! The widgets record their rectangles as they are drawn: toolbar buttons
//! and menus by command (`action:Undo`), menu titles (`menu:Color`),
//! Inspector tabs (`tab:Palette`), panels (`panel:Library`), status-bar
//! fields (`status:precision`), Inspector fields (`field:max_iter`) and the
//! canvas (`canvas`). The names are those of `ff_formats::demo`'s anchor
//! lists, so a demo file is checked against what the app records.

use eframe::egui::{Context, Id, Rect};

use crate::actions;

/// The rectangles recorded this frame.
#[derive(Clone, Debug, Default)]
pub struct Anchors(pub Vec<(String, Rect)>);

fn key() -> Id {
    Id::unique("ff-demo-anchors")
}

/// Forgets the last frame's rectangles; call once at the start of a frame.
pub fn begin_frame(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(key(), Anchors::default()));
}

/// Records where `name` is.
pub fn record(ctx: &Context, name: impl Into<String>, rect: Rect) {
    let name = name.into();
    ctx.data_mut(|d| {
        let a = d.get_temp_mut_or_default::<Anchors>(key());
        match a.0.iter_mut().find(|(n, _)| *n == name) {
            Some((_, r)) => *r = rect,
            None => a.0.push((name, rect)),
        }
    });
}

/// Records where command `action` is (`action:<Name>`).
pub fn record_action(ctx: &Context, action: actions::Action, rect: Rect) {
    record(ctx, format!("action:{action:?}"), rect);
}

/// Every rectangle recorded so far this frame.
pub fn all(ctx: &Context) -> Anchors {
    ctx.data(|d| d.get_temp::<Anchors>(key()))
        .unwrap_or_default()
}

/// Where `name` is this frame, exactly.
pub fn get(ctx: &Context, name: &str) -> Option<Rect> {
    all(ctx)
        .0
        .into_iter()
        .find(|(n, _)| n == name)
        .map(|(_, r)| r)
}

/// Where a coach mark for `name` points: the thing itself or, for a
/// command without a toolbar button, the menu it is in.
pub fn find(ctx: &Context, name: &str) -> Option<Rect> {
    if let Some(r) = get(ctx, name) {
        return Some(r);
    }
    let action = name.strip_prefix("action:").and_then(actions::by_name)?;
    get(ctx, &format!("menu:{}", actions::info(action).menu.title()))
}
