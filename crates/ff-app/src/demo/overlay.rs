// SPDX-License-Identifier: GPL-3.0-or-later

//! The demo's on-screen pieces: fades, captions, readouts, coach marks, the
//! Showcase's control bar and its end card.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Id, LayerId, Order, Pos2, Rect, RichText, Sense,
    Shape, Stroke, StrokeKind, Vec2,
};
use ff_core::Complex;
use ff_formats::demo::{parse_text, Readout, TransitionKind};

use super::rich::{self, LiveValues, Style};
use super::{anchors, button_label, Command, Exit, Player, State};
use crate::document::Document;
use crate::navigate::{to_pixel, LocalFrame};
use crate::theme;

/// What the overlays need to know about the app this frame.
pub struct Stage<'a> {
    /// Where the canvas is, in points.
    pub canvas: Option<Rect>,
    /// The canvas size in render pixels.
    pub canvas_px: [u32; 2],
    /// The image on screen.
    pub doc: &'a Document,
    /// Live values for the text.
    pub values: LiveValues,
}

/// Width of a coach mark's text.
const CARD_WIDTH: f32 = 320.0;

/// Seconds each anchor of a list is pointed at, in turn.
pub const ANCHOR_TURN: f64 = 3.5;

fn layer(name: &str) -> LayerId {
    LayerId::new(Order::Foreground, Id::unique(("ff-demo", name)))
}

/// Draws everything for this frame and returns what the user clicked.
pub fn draw(
    player: &mut Player,
    ctx: &egui::Context,
    stage: &Stage,
    values: &LiveValues,
) -> Vec<Command> {
    let mut out = Vec::new();
    let screen = ctx.content_rect();
    let canvas = stage.canvas.unwrap_or(screen);
    if player.is_showcase() {
        catch_clicks(ctx, screen, &mut out);
    }
    fade(player, ctx, canvas);
    let finished = player.state == State::Finished;
    if !finished {
        mark(player, ctx, stage);
        if player.is_showcase() {
            readouts(player, ctx, canvas, values);
            captions(player, ctx, canvas, values);
        } else {
            show_me_box(player, ctx, stage);
            show_me_pointer(player, ctx, stage);
        }
        coach_mark(player, ctx, values, &mut out);
    }
    if player.is_showcase() {
        if player.state == State::Finished {
            end_card(player, ctx, canvas, &mut out);
        } else if player.controls_visible() {
            control_bar(player, ctx, canvas, &mut out);
        }
        // Keep the clock running for fades and the bar's timeout.
        ctx.request_repaint();
    } else {
        // Pulsing rings.
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }
    out
}

/// In a Showcase the window is a stage: a click anywhere shows the control
/// bar instead of reaching the panels or the canvas underneath.
fn catch_clicks(ctx: &egui::Context, screen: Rect, out: &mut Vec<Command>) {
    egui::Area::new(Id::unique("ff-demo-stage"))
        .order(Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let r = ui.allocate_rect(screen, Sense::click_and_drag());
            if r.clicked() || r.drag_started() {
                out.push(Command::ShowControls);
            }
        });
}

/// Fade from black (and, until the Showcase lands, crossfades) at a step's
/// start.
fn fade(player: &Player, ctx: &egui::Context, canvas: Rect) {
    let Some(tr) = &player.current().transition else {
        return;
    };
    if tr.kind == TransitionKind::Cut || tr.seconds <= 0.0 {
        return;
    }
    let u = (player.t / tr.seconds).clamp(0.0, 1.0);
    let alpha = 1.0 - ff_formats::demo::smoothstep(u);
    if alpha <= 0.0 {
        return;
    }
    ctx.layer_painter(layer("fade")).rect_filled(
        canvas,
        0.0,
        Color32::from_black_alpha((alpha * 255.0) as u8),
    );
}

/// Where point `z` of the plane is on screen.
fn screen_point(stage: &Stage, z: Complex) -> Option<Pos2> {
    let rect = stage.canvas?;
    let doc = stage.doc;
    let [w, h] = stage.canvas_px;
    if w == 0 || h == 0 {
        return None;
    }
    let map = LocalFrame::new(stage.canvas_px, doc.view.mag, doc.frame_terms).map();
    let (x, y) = to_pixel(&map, z - doc.view.center)?;
    let p = Pos2::new(
        rect.min.x + (x / f64::from(w)) as f32 * rect.width(),
        rect.min.y + (y / f64::from(h)) as f32 * rect.height(),
    );
    rect.contains(p).then_some(p)
}

/// A pulsing ring around a point of the plane (`mark`).
fn mark(player: &Player, ctx: &egui::Context, stage: &Stage) {
    let Some([x, y]) = player.current().mark else {
        return;
    };
    let Some(p) = screen_point(stage, Complex::new(x, y)) else {
        return;
    };
    let pulse = (player.clock * 3.0).sin() as f32 * 0.5 + 0.5;
    let painter = ctx.layer_painter(layer("mark"));
    let accent = theme::colors::ACCENT2;
    painter.circle_stroke(p, 18.0 + 6.0 * pulse, Stroke::new(3.0, accent));
    painter.circle_stroke(
        p,
        26.0 + 10.0 * pulse,
        Stroke::new(2.0, accent.gamma_multiply(0.45 * (1.0 - pulse))),
    );
}

/// The zoom box Show me is drawing.
fn show_me_box(player: &Player, ctx: &egui::Context, stage: &Stage) {
    let (Some([l, t, r, b]), Some(canvas)) = (player.shown_zoom_box(), stage.canvas) else {
        return;
    };
    let at = |u: f64, v: f64| {
        Pos2::new(
            canvas.min.x + u as f32 * canvas.width(),
            canvas.min.y + v as f32 * canvas.height(),
        )
    };
    let rect = Rect::from_two_pos(at(l, t), at(r, b));
    let painter = ctx.layer_painter(layer("show-me"));
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(2.0, Color32::from_black_alpha(160)),
        StrokeKind::Outside,
    );
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0, Color32::WHITE),
        StrokeKind::Middle,
    );
    hand(&painter, rect.max);
}

/// Where Show me points: a hand-drawn pointer at that point of the plane.
fn show_me_pointer(player: &Player, ctx: &egui::Context, stage: &Stage) {
    if player.shown_zoom_box().is_some() {
        return;
    }
    let Some(p) = player.pointer().and_then(|z| screen_point(stage, z)) else {
        return;
    };
    let painter = ctx.layer_painter(layer("show-me"));
    painter.circle_stroke(p, 9.0, Stroke::new(2.0, theme::colors::ACCENT2));
    hand(&painter, p);
}

/// A mouse pointer whose tip is at `tip`.
fn hand(painter: &egui::Painter, tip: Pos2) {
    let shape = [
        Vec2::new(0.0, 0.0),
        Vec2::new(0.0, 17.0),
        Vec2::new(4.5, 13.0),
        Vec2::new(8.0, 20.0),
        Vec2::new(11.0, 18.5),
        Vec2::new(7.5, 12.0),
        Vec2::new(13.0, 12.0),
    ];
    let points: Vec<Pos2> = shape.iter().map(|v| tip + *v).collect();
    painter.add(Shape::Path(egui::epaint::PathShape {
        points,
        closed: true,
        fill: Color32::WHITE,
        stroke: egui::epaint::PathStroke::new(1.2, Color32::BLACK),
    }));
}

/// Live values in the canvas's top-left corner.
fn readouts(player: &Player, ctx: &egui::Context, canvas: Rect, values: &LiveValues) {
    let readouts = &player.current().readout;
    if readouts.is_empty() {
        return;
    }
    let painter = ctx.layer_painter(layer("readouts"));
    let mut y = canvas.top() + 20.0;
    let x = canvas.left() + 24.0;
    for r in readouts {
        let (label, value) = match r {
            Readout::Magnification => ("magnification", None),
            Readout::Precision => ("arithmetic", Some(values.precision.clone())),
            Readout::Iterations => ("iterations", Some(values.iterations.to_string())),
            Readout::Rerenders => ("re-renders", Some(values.rerenders.to_string())),
        };
        let big = FontId::monospace(28.0);
        let value = value.or_else(|| rich::small_mag(values.mag).map(|m| format!("×{m}")));
        let job = match value {
            Some(v) => {
                let mut job = egui::text::LayoutJob::default();
                job.append(
                    &v,
                    0.0,
                    egui::TextFormat::simple(big.clone(), Color32::WHITE),
                );
                job
            }
            None => {
                let mut job = egui::text::LayoutJob::default();
                job.append(
                    "×10",
                    0.0,
                    egui::TextFormat::simple(big.clone(), Color32::WHITE),
                );
                job.append(
                    &rich::mag_exponent(values.mag),
                    0.0,
                    egui::TextFormat {
                        font_id: FontId::monospace(18.0),
                        color: Color32::WHITE,
                        valign: egui::Align::TOP,
                        ..Default::default()
                    },
                );
                job
            }
        };
        let galley = painter.layout_job(job);
        let small = painter.layout_no_wrap(
            label.to_string(),
            FontId::proportional(12.0),
            Color32::from_gray(200),
        );
        let w = galley.size().x.max(small.size().x);
        let h = galley.size().y + small.size().y;
        let bg =
            Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h)).expand2(Vec2::new(10.0, 6.0));
        painter.rect_filled(bg, 8.0, Color32::from_black_alpha(120));
        painter.galley(Pos2::new(x, y), galley.clone(), Color32::WHITE);
        painter.galley(
            Pos2::new(x, y + galley.size().y),
            small,
            Color32::from_gray(200),
        );
        y = bg.bottom() + 10.0;
    }
}

/// Captions in the lower third, fading in and out.
fn captions(player: &Player, ctx: &egui::Context, canvas: Rect, values: &LiveValues) {
    let step = player.current();
    let plan = &player.timeline.plans[player.step];
    let left = (plan.duration - player.t).max(0.0);
    let painter = ctx.layer_painter(layer("captions"));
    let wrap = (canvas.width() - 80.0).clamp(200.0, 1100.0);
    let mut bottom = canvas.top() + canvas.height() * 0.86;
    for (caption, at) in step.captions.iter().zip(&plan.caption_at).rev() {
        let alpha = caption.alpha(player.t - at, left) as f32;
        if alpha <= 0.0 {
            continue;
        }
        let mut galleys = Vec::new();
        for (text, size) in [(Some(&caption.text), 34.0), (caption.sub.as_ref(), 20.0)] {
            let Some(text) = text else { continue };
            let Ok(pieces) = parse_text(text) else {
                continue;
            };
            let style = Style::caption(size, alpha);
            for block in rich::blocks(ctx, &pieces, values, &style, wrap) {
                let mut job = block.job;
                job.halign = egui::Align::Center;
                galleys.push(painter.layout_job(job));
            }
        }
        let height: f32 = galleys.iter().map(|g| g.size().y + 4.0).sum();
        let width = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max);
        let top = bottom - height;
        let band = Rect::from_center_size(
            Pos2::new(canvas.center().x, top + height / 2.0),
            Vec2::new(width + 48.0, height + 20.0),
        );
        painter.rect_filled(band, 14.0, Color32::from_black_alpha((110.0 * alpha) as u8));
        let mut y = top;
        for g in galleys {
            // A centred job lays out around x = 0.
            let pos = Pos2::new(canvas.center().x, y);
            painter.galley(
                pos + Vec2::new(1.0, 1.0),
                g.clone(),
                Color32::from_black_alpha(160),
            );
            painter.galley(pos, g.clone(), Color32::WHITE);
            y += g.size().y + 4.0;
        }
        bottom = band.top() - 12.0;
    }
}

/// Where a card of `size` goes beside `anchor` on `screen`, and the point
/// its arrow touches. An anchor that fills much of the window (the canvas)
/// gets the card inside it.
/// Otherwise the card goes on the side facing the middle of the window, so
/// it covers the canvas rather than the panel the user is asked to use:
/// below the toolbar, above the status bar, beside the side panels.
pub fn place(anchor: Option<Rect>, size: Vec2, screen: Rect) -> (Pos2, Option<Pos2>) {
    const MARGIN: f32 = 12.0;
    const GAP: f32 = 16.0;
    let Some(a) = anchor else {
        return (screen.center() - size / 2.0, None);
    };
    let clamp_x = |x: f32| {
        x.clamp(
            screen.left() + MARGIN,
            (screen.right() - MARGIN - size.x).max(screen.left() + MARGIN),
        )
    };
    let clamp_y = |y: f32| {
        y.clamp(
            screen.top() + MARGIN,
            (screen.bottom() - MARGIN - size.y).max(screen.top() + MARGIN),
        )
    };
    let large = a.width() > (size.x + 4.0 * GAP).max(screen.width() * 0.4)
        && a.height() > (size.y + 4.0 * GAP).max(screen.height() * 0.4);
    if large {
        // Inside (the canvas), in the top-right corner.
        let pos = Pos2::new(a.right() - size.x - 2.0 * GAP, a.top() + 2.0 * GAP);
        return (Pos2::new(clamp_x(pos.x), clamp_y(pos.y)), None);
    }
    #[derive(Clone, Copy)]
    enum Side {
        Below,
        Above,
        Right,
        Left,
    }
    use Side::*;
    let order = if a.bottom() <= screen.top() + screen.height() * 0.12 {
        [Below, Above, Right, Left]
    } else if a.top() >= screen.bottom() - screen.height() * 0.08 {
        [Above, Below, Right, Left]
    } else if a.center().x > screen.left() + screen.width() * 2.0 / 3.0 {
        [Left, Right, Below, Above]
    } else if a.center().x < screen.left() + screen.width() / 3.0 {
        [Right, Left, Below, Above]
    } else {
        [Below, Above, Right, Left]
    };
    for side in order {
        match side {
            Below if a.bottom() + GAP + size.y <= screen.bottom() - MARGIN => {
                let pos = Pos2::new(clamp_x(a.center().x - size.x / 2.0), a.bottom() + GAP);
                return (pos, Some(Pos2::new(a.center().x, a.bottom() + 2.0)));
            }
            Above if a.top() - GAP - size.y >= screen.top() + MARGIN => {
                let pos = Pos2::new(clamp_x(a.center().x - size.x / 2.0), a.top() - GAP - size.y);
                return (pos, Some(Pos2::new(a.center().x, a.top() - 2.0)));
            }
            Right if a.right() + GAP + size.x <= screen.right() - MARGIN => {
                let pos = Pos2::new(a.right() + GAP, clamp_y(a.center().y - size.y / 2.0));
                return (pos, Some(Pos2::new(a.right() + 2.0, a.center().y)));
            }
            Left if a.left() - GAP - size.x >= screen.left() + MARGIN => {
                let pos = Pos2::new(
                    a.left() - GAP - size.x,
                    clamp_y(a.center().y - size.y / 2.0),
                );
                return (pos, Some(Pos2::new(a.left() - 2.0, a.center().y)));
            }
            _ => {}
        }
    }
    (screen.center() - size / 2.0, None)
}

/// The triangle from a card's edge to `tip`.
fn arrow(card: Rect, tip: Pos2) -> [Pos2; 3] {
    const HALF: f32 = 9.0;
    if tip.y <= card.top() {
        let x = tip.x.clamp(card.left() + 18.0, card.right() - 18.0);
        [
            Pos2::new(x - HALF, card.top() + 1.0),
            Pos2::new(x + HALF, card.top() + 1.0),
            tip,
        ]
    } else if tip.y >= card.bottom() {
        let x = tip.x.clamp(card.left() + 18.0, card.right() - 18.0);
        [
            Pos2::new(x - HALF, card.bottom() - 1.0),
            Pos2::new(x + HALF, card.bottom() - 1.0),
            tip,
        ]
    } else if tip.x <= card.left() {
        let y = tip.y.clamp(card.top() + 18.0, card.bottom() - 18.0);
        [
            Pos2::new(card.left() + 1.0, y - HALF),
            Pos2::new(card.left() + 1.0, y + HALF),
            tip,
        ]
    } else {
        let y = tip.y.clamp(card.top() + 18.0, card.bottom() - 18.0);
        [
            Pos2::new(card.right() - 1.0, y - HALF),
            Pos2::new(card.right() - 1.0, y + HALF),
            tip,
        ]
    }
}

/// The anchor a step points at now: what Show me highlights, or else each
/// of the step's list in turn.
fn current_anchor(player: &Player, ctx: &egui::Context) -> Option<(String, Option<Rect>)> {
    let list = &player.current().anchor;
    let name = if let Some(h) = player.highlight() {
        h.to_string()
    } else if list.is_empty() {
        return None;
    } else {
        let turn = (player.t / ANCHOR_TURN).floor().max(0.0) as usize % list.len();
        list[turn].name.clone()
    };
    let rect = if name == "canvas" {
        anchors::get(ctx, "canvas")
    } else {
        anchors::find(ctx, &name)
    };
    Some((name, rect))
}

/// A coach mark: a card with an arrow and a soft ring around its anchor.
fn coach_mark(player: &Player, ctx: &egui::Context, values: &LiveValues, out: &mut Vec<Command>) {
    let step = player.current();
    if step.title.is_none() && step.text.is_none() {
        return;
    }
    let screen = ctx.content_rect();
    let anchor = current_anchor(player, ctx).and_then(|(_, r)| r);
    let id = Id::unique(("ff-coach", player.step));
    let size = ctx
        .memory(|m| m.area_rect(id))
        .map_or(Vec2::new(CARD_WIDTH + 28.0, 140.0), |r| r.size());
    let (pos, tip) = place(anchor, size, screen);
    let tour = !player.is_showcase();
    let last = player.step + 1 == player.demo.steps.len();

    if let Some(a) = anchor {
        let pulse = (player.clock * 2.5).sin() as f32 * 0.5 + 0.5;
        let painter = ctx.layer_painter(layer("spotlight"));
        let accent = theme::colors::ACCENT;
        painter.rect_stroke(
            a.expand(3.0),
            6.0,
            Stroke::new(2.0, accent),
            StrokeKind::Outside,
        );
        painter.rect_stroke(
            a.expand(6.0 + 6.0 * pulse),
            9.0,
            Stroke::new(3.0, accent.gamma_multiply(0.5 * (1.0 - pulse))),
            StrokeKind::Outside,
        );
    }

    let shown = egui::Area::new(id)
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(14)
                .corner_radius(10)
                .show(ui, |ui| {
                    ui.set_width(CARD_WIDTH);
                    if let Some(title) = &step.title {
                        ui.label(RichText::new(title).size(17.0).strong());
                        ui.add_space(4.0);
                    }
                    if let Some(text) = &step.text {
                        let style = Style::panel(ui, 14.0);
                        rich::show(ui, text, values, &style);
                    }
                    if !tour {
                        return;
                    }
                    ui.add_space(8.0);
                    let done = player.step_done();
                    if done {
                        ui.label(
                            RichText::new("✔ Done")
                                .strong()
                                .color(theme::colors::ACCENT),
                        );
                    } else if player.showing() {
                        ui.label(RichText::new("Showing you…").italics().weak());
                    } else if player.can_show_me() {
                        let r = ui
                            .button("▶ Show me")
                            .on_hover_text("Do this step for me, slowly enough to follow");
                        if r.clicked() {
                            out.push(Command::ShowMe);
                        }
                    }
                    if let Some(name) = player.made_bookmark() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("Show me bookmarked this view as “{name}”."))
                                    .small(),
                            );
                            if ui
                                .small_button("Remove it")
                                .on_hover_text("Delete the bookmark Show me made")
                                .clicked()
                            {
                                out.push(Command::RemoveBookmark);
                            }
                        });
                    }
                    ui.add_space(6.0);
                    if last {
                        let buttons: Vec<String> = if step.buttons.is_empty() {
                            vec!["keep".into(), "back".into()]
                        } else {
                            step.buttons.iter().map(|b| b.name.clone()).collect()
                        };
                        ui.horizontal_wrapped(|ui| {
                            for b in buttons {
                                if ui.button(button_label(&b)).clicked() {
                                    out.push(Command::Button(b));
                                }
                            }
                        });
                        return;
                    }
                    if !step.buttons.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for b in &step.buttons {
                                if ui.button(button_label(&b.name)).clicked() {
                                    out.push(Command::Button(b.name.clone()));
                                }
                            }
                        });
                        ui.add_space(6.0);
                    }
                    ui.horizontal(|ui| {
                        if ui
                            .add(egui::Button::new(RichText::new("Skip tour").small()).frame(false))
                            .on_hover_text("Leave the tour (Esc); everything goes back as it was")
                            .clicked()
                        {
                            out.push(Command::Leave(Exit::Restore));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(egui::Button::new("Next").selected(done)).clicked() {
                                out.push(Command::Next);
                            }
                            if player.step > 0 && ui.button("Back").clicked() {
                                out.push(Command::Back);
                            }
                            ui.label(
                                RichText::new(format!(
                                    "{} of {}",
                                    player.step + 1,
                                    player.demo.steps.len()
                                ))
                                .weak()
                                .small(),
                            );
                        });
                    });
                });
        });
    anchors::record(ctx, "demo:card", shown.response.rect);
    if let Some(tip) = tip {
        let card = shown.response.rect;
        let fill = ctx.global_style().visuals.window_fill;
        let stroke = ctx.global_style().visuals.window_stroke;
        let points = arrow(card, tip);
        ctx.layer_painter(shown.response.layer_id)
            .add(Shape::convex_polygon(points.to_vec(), fill, Stroke::NONE));
        ctx.layer_painter(shown.response.layer_id)
            .line_segment([points[0], points[2]], stroke);
        ctx.layer_painter(shown.response.layer_id)
            .line_segment([points[1], points[2]], stroke);
    }
}

fn clock_text(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The Showcase's control bar: scenes, pause, previous and next, Explore
/// from here, Exit, and a time bar.
fn control_bar(player: &Player, ctx: &egui::Context, canvas: Rect, out: &mut Vec<Command>) {
    let total = player.demo.seconds().max(1e-6);
    let elapsed = player.elapsed();
    egui::Area::new(Id::unique("ff-demo-controls"))
        .order(Order::Foreground)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(Pos2::new(canvas.center().x, canvas.bottom() - 18.0))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(Color32::from_black_alpha(190))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.visuals_mut().override_text_color = Some(Color32::from_gray(230));
                    ui.horizontal(|ui| {
                        let paused = player.state == State::Paused;
                        if ui.button("⏮").on_hover_text("Previous scene (←)").clicked() {
                            out.push(Command::Prev);
                        }
                        let play = if paused { "▶" } else { "⏸" };
                        let tip = if paused {
                            "Play (Space)"
                        } else {
                            "Pause (Space)"
                        };
                        if ui.button(play).on_hover_text(tip).clicked() {
                            out.push(Command::TogglePause);
                        }
                        if ui.button("⏭").on_hover_text("Next scene (→)").clicked() {
                            out.push(Command::Next);
                        }
                        ui.add_space(8.0);
                        for (i, step) in player.demo.steps.iter().enumerate() {
                            let (rect, r) =
                                ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
                            let c = rect.center();
                            let painter = ui.painter();
                            if i == player.step {
                                painter.circle_filled(c, 5.5, theme::colors::ACCENT);
                            } else if i < player.step {
                                painter.circle_filled(c, 4.0, Color32::from_gray(200));
                            } else {
                                painter.circle_stroke(
                                    c,
                                    4.0,
                                    Stroke::new(1.5, Color32::from_gray(200)),
                                );
                            }
                            if r.on_hover_text(&step.name).clicked() {
                                out.push(Command::Seek(i));
                            }
                        }
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(format!(
                                "{} / {}",
                                clock_text(elapsed),
                                clock_text(total)
                            ))
                            .monospace(),
                        );
                        ui.add_space(8.0);
                        if ui
                            .button("Explore from here")
                            .on_hover_text("Keep this image and explore it yourself (E)")
                            .clicked()
                        {
                            out.push(Command::Leave(Exit::Keep));
                        }
                        if ui
                            .button("✖ Exit")
                            .on_hover_text("Back to where you were (Esc)")
                            .clicked()
                        {
                            out.push(Command::Leave(Exit::Restore));
                        }
                    });
                    // The time bar, with a tick at each scene.
                    let (bar, _) = ui
                        .allocate_exact_size(Vec2::new(ui.min_rect().width(), 6.0), Sense::hover());
                    let painter = ui.painter();
                    let track = Rect::from_min_size(
                        bar.min + Vec2::new(0.0, 3.0),
                        Vec2::new(bar.width(), 3.0),
                    );
                    painter.rect_filled(track, 1.5, Color32::from_white_alpha(40));
                    let mut done = track;
                    done.max.x =
                        track.min.x + track.width() * (elapsed / total).clamp(0.0, 1.0) as f32;
                    painter.rect_filled(done, 1.5, theme::colors::ACCENT);
                    for i in 1..player.demo.steps.len() {
                        let x = track.min.x
                            + track.width() * (player.demo.step_start(i) / total) as f32;
                        painter.line_segment(
                            [
                                Pos2::new(x, track.min.y - 1.0),
                                Pos2::new(x, track.max.y + 1.0),
                            ],
                            Stroke::new(1.0, Color32::from_white_alpha(120)),
                        );
                    }
                });
        });
}

/// The card at the end of a Showcase.
fn end_card(player: &Player, ctx: &egui::Context, canvas: Rect, out: &mut Vec<Command>) {
    egui::Area::new(Id::unique("ff-demo-end"))
        .order(Order::Foreground)
        .pivot(Align2::CENTER_CENTER)
        .fixed_pos(canvas.center())
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(20)
                .corner_radius(14)
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(&player.demo.title).size(24.0).strong());
                        ui.add_space(4.0);
                        ui.label(RichText::new("The end. What next?").weak());
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if ui
                                .button(RichText::new("Explore from here").strong())
                                .on_hover_text("Keep this image and explore it yourself (E)")
                                .clicked()
                            {
                                out.push(Command::Leave(Exit::Keep));
                            }
                            if ui
                                .button("Replay")
                                .on_hover_text("From the start (Space)")
                                .clicked()
                            {
                                out.push(Command::Replay);
                            }
                            if ui
                                .button("Back to where I was")
                                .on_hover_text("Esc")
                                .clicked()
                            {
                                out.push(Command::Leave(Exit::Restore));
                            }
                        });
                    });
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_go_beside_small_anchors_and_inside_large_ones() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let size = Vec2::new(340.0, 160.0);
        // A toolbar button: the card hangs below it, arrow up.
        let button = Rect::from_min_size(Pos2::new(600.0, 30.0), Vec2::new(28.0, 24.0));
        let (pos, tip) = place(Some(button), size, screen);
        assert!(pos.y > button.bottom());
        assert!(tip.unwrap().y <= pos.y);
        // A status-bar field: above.
        let status = Rect::from_min_size(Pos2::new(300.0, 776.0), Vec2::new(80.0, 20.0));
        let (pos, tip) = place(Some(status), size, screen);
        assert!(pos.y + size.y < status.top());
        assert!(tip.unwrap().y >= pos.y + size.y);
        // The Library panel, tall and narrow on the left: to its right.
        let library = Rect::from_min_size(Pos2::new(0.0, 60.0), Vec2::new(220.0, 710.0));
        let (pos, _) = place(Some(library), size, screen);
        assert!(pos.x > library.right());
        // An Inspector field on the right: to its left, over the canvas,
        // leaving the field free to use.
        let field = Rect::from_min_size(Pos2::new(1000.0, 300.0), Vec2::new(240.0, 22.0));
        let (pos, tip) = place(Some(field), size, screen);
        assert!(pos.x + size.x < field.left());
        assert!(tip.unwrap().x < field.left());
        // The canvas: inside, no arrow.
        let canvas = Rect::from_min_size(Pos2::new(220.0, 60.0), Vec2::new(800.0, 700.0));
        let (pos, tip) = place(Some(canvas), size, screen);
        assert!(canvas.contains(pos) && tip.is_none());
        // Nothing found: centred, no arrow.
        let (pos, tip) = place(None, size, screen);
        assert_eq!(pos, screen.center() - size / 2.0);
        assert!(tip.is_none());
        // Every card stays on screen.
        for x in [0.0, 640.0, 1270.0] {
            for y in [0.0, 400.0, 790.0] {
                let a = Rect::from_min_size(Pos2::new(x, y), Vec2::new(10.0, 10.0));
                let (pos, _) = place(Some(a), size, screen);
                assert!(
                    screen.contains_rect(Rect::from_min_size(pos, size)),
                    "{a:?}"
                );
            }
        }
    }

    #[test]
    fn clock_text_reads_like_a_player() {
        assert_eq!(clock_text(0.0), "0:00");
        assert_eq!(clock_text(23.4), "0:23");
        assert_eq!(clock_text(190.0), "3:10");
    }
}
