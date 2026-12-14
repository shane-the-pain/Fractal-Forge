// SPDX-License-Identifier: GPL-3.0-or-later

//! The Notes panel ("What's happening"): a panel beside a Showcase's stage
//! that explains what is on screen right now, for a curious viewer who
//! does not want to stop the show. Each step's notes fade in as the step
//! starts, scrolled to the top, and the live values in them (`{mag}`,
//! `{precision}`, ...) follow the show. A saved movie can include the
//! panel; it is drawn by the same code there.

use eframe::egui::{self, Color32, RichText};

use super::rich::{self, LiveValues, Style};
use super::Player;

/// The panel's width in points.
pub const NOTES_WIDTH: f32 = 320.0;

/// The panel's background (the stage is dark whatever the theme).
const FILL: Color32 = Color32::from_rgb(18, 20, 28);

/// Text size of the notes.
const TEXT_SIZE: f32 = 14.0;

/// Windows narrower than this, in points, get the panel over the stage
/// rather than beside it, so the picture keeps its size.
pub const NARROW_WINDOW: f32 = 1100.0;

/// The panel's frame.
pub fn frame() -> egui::Frame {
    egui::Frame::new()
        .fill(FILL)
        .inner_margin(egui::Margin::symmetric(18, 16))
}

/// The panel's frame over the stage (narrow windows): see-through.
pub fn overlay_frame() -> egui::Frame {
    frame().fill(Color32::from_rgba_unmultiplied(
        FILL.r(),
        FILL.g(),
        FILL.b(),
        215,
    ))
}

/// The panel's contents for the step playing: the heading, the scene's
/// name and its notes, faded in as the step starts.
pub fn contents(ui: &mut egui::Ui, player: &Player, values: &LiveValues) {
    ui.set_width(ui.available_width());
    ui.visuals_mut().override_text_color = Some(Color32::from_gray(225));
    ui.label(
        RichText::new("WHAT'S HAPPENING")
            .size(11.0)
            .strong()
            .color(Color32::from_gray(150)),
    );
    ui.add_space(6.0);
    let (step, _) = player.position();
    let current = player.current();
    ui.multiply_opacity(player.notes_fade());
    // A scroll area per step starts at the top.
    egui::ScrollArea::vertical()
        .id_salt(("ff-demo-notes", step))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.label(
                RichText::new(&current.name)
                    .size(19.0)
                    .strong()
                    .color(Color32::WHITE),
            );
            ui.add_space(10.0);
            match &current.notes {
                Some(text) => {
                    rich::show(ui, text, values, &style(ui));
                }
                None => {
                    ui.label(RichText::new("No notes for this scene.").italics().weak());
                }
            }
        });
}

/// How notes text looks on the panel.
fn style(ui: &egui::Ui) -> Style {
    let mut s = Style::panel(ui, TEXT_SIZE);
    s.color = Color32::from_gray(215);
    s.strong = Color32::WHITE;
    s.chip_fill = Color32::from_gray(60);
    s.chip_color = Color32::WHITE;
    s.code_fill = Color32::from_gray(40);
    s.term = Color32::from_rgb(150, 200, 255);
    // The Showcase owns the window: terms explain themselves on hover.
    s.term_click = false;
    s
}
