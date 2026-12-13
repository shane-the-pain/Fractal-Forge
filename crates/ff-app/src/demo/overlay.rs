// SPDX-License-Identifier: GPL-3.0-or-later

//! The demo's on-screen pieces: fades, captions, readouts, coach marks, the
//! Showcase's control bar and its end card.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Id, LayerId, Order, Pos2, Rect, RichText, Sense,
    Shape, Stroke, StrokeKind, Vec2,
};
use ff_core::Complex;
use ff_formats::demo::{parse_text, Readout, TransitionKind};

use super::picture::Picture;
use super::rich::{self, LiveValues, Style};
use super::stage::{layer_size, positioned};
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
    /// A Showcase's picture this frame.
    pub picture: Option<&'a Picture>,
    /// The fraction of full resolution the stage renders at.
    pub quality: f32,
    /// Whether the Notes panel shows (`None`: the demo has no notes, or
    /// they cannot show now).
    pub notes: Option<bool>,
}

impl std::fmt::Debug for Stage<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stage")
            .field("canvas", &self.canvas)
            .field("canvas_px", &self.canvas_px)
            .finish_non_exhaustive()
    }
}

/// Width of a coach mark's text.
const CARD_WIDTH: f32 = 320.0;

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
    if !player.is_showcase() {
        // A Showcase's fades are part of its stage image.
        fade(player, ctx, canvas);
    }
    let finished = player.state == State::Finished;
    if !finished {
        mark(player, ctx, stage);
        if player.is_showcase() {
            picture_marks(player, ctx, stage);
            typewriter(ctx, stage, canvas);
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
            control_bar(player, ctx, canvas, stage.notes, &mut out);
        }
        // Keep the clock running for fades and the bar's timeout.
        ctx.request_repaint();
    } else {
        // Pulsing rings.
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }
    out
}

/// Draws a Showcase frame's overlays without controls, for a saved movie
/// or `ff-cli`: the same pieces [`draw`] shows over the stage.
pub fn draw_offline(player: &Player, ctx: &egui::Context, stage: &Stage, values: &LiveValues) {
    let canvas = stage.canvas.unwrap_or(ctx.content_rect());
    if player.state == State::Finished {
        end_card(player, ctx, canvas, &mut Vec::new());
        return;
    }
    picture_marks(player, ctx, stage);
    typewriter(ctx, stage, canvas);
    readouts(player, ctx, canvas, values);
    captions(player, ctx, canvas, values);
}

/// Where point `z` of the plane is on layer `index` of the picture.
fn layer_point(stage: &Stage, index: usize, z: Complex) -> Option<Pos2> {
    let canvas = stage.canvas?;
    let layer = stage.picture?.layers.get(index)?;
    let px = layer_size(layer, stage.canvas_px, stage.quality);
    let doc = positioned(&layer.doc, layer.center_at, px);
    let map = LocalFrame::new(px, doc.view.mag, doc.frame_terms).map();
    let (x, y) = to_pixel(&map, z - doc.view.center)?;
    let [x0, y0, x1, y1] = layer.rect;
    let rect = Rect::from_min_max(
        canvas.lerp_inside(Vec2::new(x0, y0)),
        canvas.lerp_inside(Vec2::new(x1, y1)),
    );
    let p = Pos2::new(
        rect.min.x + (x / f64::from(px[0])) as f32 * rect.width(),
        rect.min.y + (y / f64::from(px[1])) as f32 * rect.height(),
    );
    rect.contains(p).then_some(p)
}

/// The split screen's glowing point and the evolver's picked cell.
fn picture_marks(player: &Player, ctx: &egui::Context, stage: &Stage) {
    let (Some(pic), Some(canvas)) = (stage.picture, stage.canvas) else {
        return;
    };
    let painter = ctx.layer_painter(layer("picture"));
    if let Some((index, z)) = pic.glow {
        if let Some(p) = layer_point(stage, index, z) {
            let pulse = 0.5 + 0.5 * (player.clock * 4.0).sin() as f32;
            for (r, a) in [(16.0, 40u8), (10.0, 90), (6.0, 170)] {
                painter.circle_filled(
                    p,
                    r + 3.0 * pulse,
                    Color32::from_rgba_unmultiplied(255, 230, 150, a),
                );
            }
            painter.circle_filled(p, 3.0, Color32::WHITE);
        }
    }
    if let Some([x0, y0, x1, y1]) = pic.highlight {
        let rect = Rect::from_min_max(
            canvas.lerp_inside(Vec2::new(x0, y0)),
            canvas.lerp_inside(Vec2::new(x1, y1)),
        );
        painter.rect_stroke(
            rect.expand(3.0),
            6.0,
            Stroke::new(4.0, theme::colors::ACCENT),
            StrokeKind::Outside,
        );
    }
}

/// The formula being typed, in a code panel on the left.
fn typewriter(ctx: &egui::Context, stage: &Stage, canvas: Rect) {
    let Some((text, typed)) = stage.picture.and_then(|p| p.typed.as_ref()) else {
        return;
    };
    let shown: String = text.chars().take(*typed).collect();
    let done = *typed >= text.chars().count();
    let painter = ctx.layer_painter(layer("typewriter"));
    let font = FontId::monospace((canvas.height() / 34.0).clamp(12.0, 28.0));
    let mut body = shown;
    if !done {
        body.push('▌');
    } else if let Some(doc) = stage.picture.and_then(Picture::main_doc) {
        if text.contains("fn1") {
            body.push_str(&format!("\n\nfn1 = {}", doc.params.fns[0].name()));
        }
    }
    let galley = painter.layout(
        body,
        font,
        Color32::from_rgb(220, 235, 255),
        canvas.width() * 0.4,
    );
    let pos = Pos2::new(
        canvas.left() + canvas.width() * 0.05,
        canvas.center().y - galley.size().y / 2.0,
    );
    let bg = Rect::from_min_size(pos, galley.size()).expand(18.0);
    painter.rect_filled(bg, 12.0, Color32::from_black_alpha(185));
    painter.galley(pos, galley, Color32::WHITE);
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

/// Where a coach mark's card goes: in the bottom-right corner of the
/// canvas (of the window when the canvas is too small for it), whatever the
/// step points at, so the card stays in one place while the user reads it.
/// Returns the corner the card's bottom-right corner sits at.
pub fn corner(canvas: Option<Rect>, size: Vec2, screen: Rect) -> Pos2 {
    const MARGIN: f32 = 16.0;
    let fits = |r: &Rect| r.width() >= size.x + 2.0 * MARGIN && r.height() >= size.y + 2.0 * MARGIN;
    let area = canvas.filter(fits).unwrap_or(screen);
    let p = area.right_bottom() - Vec2::splat(MARGIN);
    // On screen whatever happens.
    Pos2::new(
        p.x.clamp(screen.left() + size.x.min(screen.width()), screen.right()),
        p.y.clamp(screen.top() + size.y.min(screen.height()), screen.bottom()),
    )
}

/// What a step points at now, ringed on screen: what Show me highlights,
/// or else every anchor of the step's list.
fn pointed_at(player: &Player, ctx: &egui::Context) -> Vec<Rect> {
    let names: Vec<String> = match player.highlight() {
        Some(h) => vec![h.to_string()],
        None => player
            .current()
            .anchor
            .iter()
            .map(|a| a.name.clone())
            .collect(),
    };
    names
        .iter()
        .filter_map(|name| {
            if name == "canvas" {
                anchors::get(ctx, "canvas")
            } else {
                anchors::find(ctx, name)
            }
        })
        .collect()
}

/// A coach mark: a card in the corner of the canvas, and a soft pulsing
/// ring around each thing the step points at.
fn coach_mark(player: &Player, ctx: &egui::Context, values: &LiveValues, out: &mut Vec<Command>) {
    let step = player.current();
    if step.title.is_none() && step.text.is_none() {
        return;
    }
    let screen = ctx.content_rect();
    let id = Id::unique(("ff-coach", player.step));
    let size = ctx
        .memory(|m| m.area_rect(id))
        .map_or(Vec2::new(CARD_WIDTH + 28.0, 140.0), |r| r.size());
    let at = corner(anchors::get(ctx, "canvas"), size, screen);
    let tour = !player.is_showcase();
    let last = player.step + 1 == player.demo.steps.len();

    let pulse = (player.clock * 2.5).sin() as f32 * 0.5 + 0.5;
    let painter = ctx.layer_painter(layer("spotlight"));
    let accent = theme::colors::ACCENT;
    for a in pointed_at(player, ctx) {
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
        .pivot(Align2::RIGHT_BOTTOM)
        .fixed_pos(at)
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
}

fn clock_text(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The Showcase's control bar: scenes, pause, previous and next, Explore
/// from here, Exit, and a time bar.
fn control_bar(
    player: &Player,
    ctx: &egui::Context,
    canvas: Rect,
    notes: Option<bool>,
    out: &mut Vec<Command>,
) {
    let total = player.clock_total().max(1e-6);
    let elapsed = player.clock_elapsed();
    let speed = player.timeline().speed();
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
                        if let Some(on) = notes {
                            let button = ui
                                .selectable_label(on, "Notes")
                                .on_hover_text("What's happening, beside the show (N)");
                            anchors::record(ui.ctx(), "demo:notes-button", button.rect);
                            if button.clicked() {
                                out.push(Command::ToggleNotes);
                            }
                        }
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
                            + track.width() * (player.demo.step_start(i) / speed / total) as f32;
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
                            if player.demo.kind != ff_formats::demo::DemoKind::Tour
                                && ui.button("Take the tour").clicked()
                            {
                                out.push(Command::Button("demo:tour".into()));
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
    fn cards_sit_in_the_canvas_corner() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let size = Vec2::new(348.0, 180.0);
        // The bottom-right corner of the canvas, inside it.
        let canvas = Rect::from_min_size(Pos2::new(220.0, 60.0), Vec2::new(800.0, 700.0));
        let at = corner(Some(canvas), size, screen);
        let card = Rect::from_min_max(at - size, at);
        assert!(canvas.contains_rect(card), "{card:?}");
        assert!((canvas.right() - card.right() - 16.0).abs() < 1e-3);
        assert!((canvas.bottom() - card.bottom() - 16.0).abs() < 1e-3);
        // A canvas too small for the card: the window's corner.
        let small = Rect::from_min_size(Pos2::new(220.0, 60.0), Vec2::new(300.0, 150.0));
        assert_eq!(corner(Some(small), size, screen), Pos2::new(1264.0, 784.0));
        assert_eq!(corner(None, size, screen), Pos2::new(1264.0, 784.0));
        // Always on screen, however small the window.
        let tiny = Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 120.0));
        let at = corner(None, size, tiny);
        assert!(at.x <= tiny.right() && at.y <= tiny.bottom());
    }

    #[test]
    fn clock_text_reads_like_a_player() {
        assert_eq!(clock_text(0.0), "0:00");
        assert_eq!(clock_text(23.4), "0:23");
        assert_eq!(clock_text(190.0), "3:10");
    }
}
