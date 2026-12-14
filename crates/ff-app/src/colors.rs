// SPDX-License-Identifier: GPL-3.0-or-later

//! Coloring in the GUI: the inspector section, color cycling with Fractint's
//! hotkeys, and the palette editor window.
//!
//! Everything here changes only [`Document::colors`] and [`Document::palette`],
//! which the canvas applies with the color pass alone; the fractal is iterated
//! again only when an inside or outside mode needs different orbit data.

use eframe::egui::{self, Color32, Key, Modifiers, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use ff_color::oklab::{oklab_to_oklch, oklab_to_rgb8, oklch_to_oklab, rgb8_to_oklab};
use ff_color::{Blend, ColorMode, Gradient, Palette, RandomStyle, Stop};
use ff_core::coloring::{InsideMode, OutsideMode};

use crate::document::{Document, GRADIENT_ENTRIES};

/// Color cycling state: whether it runs, which way and how fast.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cycling {
    /// Cycling is running.
    pub playing: bool,
    /// +1 forward, -1 reverse.
    pub direction: f32,
    /// Palette entries per second.
    pub speed: f32,
}

impl Default for Cycling {
    fn default() -> Self {
        Self {
            playing: false,
            direction: 1.0,
            speed: 30.0,
        }
    }
}

impl Cycling {
    /// The speed steps the arrow keys move through, in entries per second.
    pub const SPEEDS: [f32; 10] = [1.0, 2.0, 4.0, 8.0, 15.0, 30.0, 60.0, 90.0, 150.0, 240.0];

    /// Next speed step up.
    pub fn faster(&mut self) {
        self.speed = Self::SPEEDS
            .into_iter()
            .find(|&s| s > self.speed + 1e-3)
            .unwrap_or(240.0);
    }

    /// Next speed step down.
    pub fn slower(&mut self) {
        self.speed = Self::SPEEDS
            .into_iter()
            .rev()
            .find(|&s| s < self.speed - 1e-3)
            .unwrap_or(1.0);
    }

    /// Moves the cycling position on by `dt` seconds of playback. The
    /// position wraps after a whole number of turns of both the palette and
    /// the classic cycle range, so it stays small without visible jumps.
    pub fn advance(&self, colors: &mut ff_color::ColorSettings, palette_len: usize, dt: f32) {
        if !self.playing || !(dt.is_finite() && dt > 0.0) {
            return;
        }
        // At most a quarter second per frame, so a stall does not jump.
        colors.cycle += self.direction * self.speed * dt.min(0.25);
        wrap_cycle(colors, palette_len);
    }
}

/// Wraps the cycling position after a whole number of turns of both the
/// palette and the classic cycle range, so it stays small without a
/// visible jump.
pub fn wrap_cycle(colors: &mut ff_color::ColorSettings, palette_len: usize) {
    let [lo, hi] = colors.cycle_range;
    let range = if hi > lo { (hi - lo + 1) as u64 } else { 1 };
    let period = lcm(palette_len.max(1) as u64, range) as f32;
    colors.cycle = colors.cycle.rem_euclid(period);
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

fn lcm(a: u64, b: u64) -> u64 {
    a / gcd(a, b) * b
}

/// Coloring tools that live beside the document: cycling and the editor.
#[derive(Debug)]
pub struct ColorTools {
    /// Color cycling.
    pub cycling: Cycling,
    /// The palette editor window is open.
    pub editor_open: bool,
    /// The palette entry that colors the probe's pixel, once its stepper
    /// is at the end, and how strongly it is lit (0 to 1).
    pub probe_entry: Option<(usize, f32)>,
    editor: Editor,
    seed: u64,
    message: Option<String>,
}

impl Default for ColorTools {
    fn default() -> Self {
        Self {
            cycling: Cycling::default(),
            editor_open: false,
            probe_entry: None,
            editor: Editor::default(),
            seed: 0x5eed,
            message: None,
        }
    }
}

/// Palette editor selection.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Editor {
    /// Selected palette range, inclusive.
    lo: usize,
    hi: usize,
    /// Selected gradient stop.
    stop: usize,
    /// Gamma for the gamma tool.
    gamma: f32,
}

impl ColorTools {
    /// Handles Fractint's cycling hotkeys and advances cycling by `dt`
    /// seconds. Call once per frame before the canvas, so the arrow keys
    /// change the speed instead of panning while cycling runs.
    pub fn frame(&mut self, ctx: &egui::Context, doc: &mut Document, dt: f32) {
        if !ctx.egui_wants_keyboard_input() {
            let mut randomize = None;
            ctx.input_mut(|i| {
                if i.consume_key(Modifiers::NONE, Key::C) {
                    self.cycling.playing = !self.cycling.playing;
                }
                if !self.cycling.playing {
                    return;
                }
                if i.consume_key(Modifiers::NONE, Key::Plus)
                    || i.consume_key(Modifiers::NONE, Key::Equals)
                {
                    self.cycling.direction = 1.0;
                }
                if i.consume_key(Modifiers::NONE, Key::Minus) {
                    self.cycling.direction = -1.0;
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowUp)
                    || i.consume_key(Modifiers::NONE, Key::ArrowRight)
                {
                    self.cycling.faster();
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowDown)
                    || i.consume_key(Modifiers::NONE, Key::ArrowLeft)
                {
                    self.cycling.slower();
                }
                if i.consume_key(Modifiers::SHIFT, Key::Enter) {
                    randomize = Some(RandomStyle::Banded);
                } else if i.consume_key(Modifiers::NONE, Key::Enter) {
                    randomize = Some(RandomStyle::Smooth);
                }
                if i.consume_key(Modifiers::NONE, Key::Escape) {
                    self.cycling.playing = false;
                }
            });
            if let Some(style) = randomize {
                self.randomize(doc, style);
            }
        }
        self.cycling.advance(&mut doc.colors, doc.palette.len(), dt);
        if self.cycling.playing {
            ctx.request_repaint();
        }
    }

    fn randomize(&mut self, doc: &mut Document, style: RandomStyle) {
        self.seed = self
            .seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let len = if doc.colors.mode == ColorMode::Classic {
            256
        } else {
            GRADIENT_ENTRIES
        };
        doc.set_palette("random", Palette::random(self.seed, style, len));
    }

    /// The inspector's Coloring tab: mode, inside and outside, smoothing.
    pub fn coloring_ui(&mut self, ui: &mut egui::Ui, doc: &mut Document) {
        egui::Grid::new("coloring")
            .num_columns(2)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                ui.label("Mode");
                egui::ComboBox::from_id_salt("color-mode")
                    .selected_text(doc.colors.mode.label())
                    .show_ui(ui, |ui| {
                        for m in ColorMode::ALL {
                            ui.selectable_value(&mut doc.colors.mode, m, m.label());
                        }
                    });
                ui.end_row();

                ui.label("Inside");
                inside_ui(ui, &mut doc.colors.inside);
                ui.end_row();
                if doc.colors.mode == ColorMode::Classic {
                    ui.label("Outside");
                    outside_ui(ui, &mut doc.colors.outside);
                    ui.end_row();
                    ui.label("Cycle range");
                    ui.horizontal(|ui| {
                        let [lo, hi] = &mut doc.colors.cycle_range;
                        ui.add(egui::DragValue::new(lo).range(0..=255));
                        ui.label("to");
                        ui.add(egui::DragValue::new(hi).range(0..=255));
                        if *lo > *hi {
                            std::mem::swap(lo, hi);
                        }
                    });
                    ui.end_row();
                } else {
                    let label = crate::scrub::scrub_label(
                        ui,
                        "Density",
                        &mut doc.colors.density,
                        0.005,
                        0.01..=8.0,
                    );
                    let slider = ui.add(
                        egui::Slider::new(&mut doc.colors.density, 0.01..=8.0).logarithmic(true),
                    );
                    crate::demo::anchors::record(
                        ui.ctx(),
                        "field:density",
                        label.rect.union(slider.rect),
                    );
                    ui.end_row();
                    crate::scrub::scrub_label(
                        ui,
                        "Offset",
                        &mut doc.colors.offset,
                        0.002,
                        0.0..=1.0,
                    );
                    ui.add(egui::Slider::new(&mut doc.colors.offset, 0.0..=1.0));
                    ui.end_row();
                    if matches!(doc.colors.inside, InsideMode::Color(_)) {
                        ui.label("Inside color");
                        let mut rgb = doc.colors.inside_color.map(ff_color::to_u8);
                        if egui::color_picker::color_edit_button_srgb(ui, &mut rgb).changed() {
                            doc.colors.inside_color = rgb.map(|v| f32::from(v) / 255.0);
                        }
                        ui.end_row();
                    }
                    ui.label("");
                    ui.checkbox(&mut doc.colors.edge_shading, "Edge shading")
                        .on_hover_text(
                            "Darken pixels close to the set, from the distance estimate",
                        );
                    ui.end_row();
                }
                let uses_proximity =
                    matches!(doc.colors.inside, InsideMode::EpsCross | InsideMode::Fmod)
                        || (doc.colors.mode == ColorMode::Classic
                            && doc.colors.outside == OutsideMode::Fmod);
                if uses_proximity {
                    crate::scrub::scrub_label(
                        ui,
                        "Proximity",
                        &mut doc.colors.proximity,
                        0.001,
                        1e-6..=1e6,
                    );
                    ui.add(
                        egui::DragValue::new(&mut doc.colors.proximity)
                            .speed(0.001)
                            .range(1e-6..=1e6),
                    );
                    ui.end_row();
                }
            });
        ui.add_space(4.0);
        ui.label(
            RichText::new("Recoloring and cycling never re-iterate the fractal.")
                .weak()
                .small(),
        );
    }

    /// The inspector's Palette tab: the palette, cycling and the editor.
    pub fn palette_ui(&mut self, ui: &mut egui::Ui, doc: &mut Document) {
        ui.horizontal(|ui| {
            let label = ui.label("Palette");
            let combo = egui::ComboBox::from_id_salt("palette")
                .selected_text(doc.palette_name.clone())
                .show_ui(ui, |ui| self.palette_menu(ui, doc));
            crate::demo::anchors::record(
                ui.ctx(),
                "field:palette",
                label.rect.union(combo.response.rect),
            );
            if ui
                .button("⧉")
                .on_hover_text("Open the editor in its own window")
                .clicked()
            {
                self.editor_open = true;
            }
        });
        ui.add_space(4.0);
        let cycling = ui.horizontal_wrapped(|ui| {
            let c = &mut self.cycling;
            let label = if c.playing { "⏸ Pause" } else { "▶ Cycle" };
            if ui
                .button(label)
                .on_hover_text("Color cycling (C). While cycling: + and - set the direction, the arrow keys the speed, Enter a random palette")
                .clicked()
            {
                c.playing = !c.playing;
            }
            let dir = if c.direction > 0.0 { "→" } else { "←" };
            if ui.button(dir).on_hover_text("Direction (+ / -)").clicked() {
                c.direction = -c.direction;
            }
            ui.add(
                egui::Slider::new(&mut c.speed, 1.0..=240.0)
                    .logarithmic(true)
                    .suffix(" /s")
                    .max_decimals(0),
            )
            .on_hover_text("Speed in palette entries per second (↑ / ↓ while cycling)");
        });
        crate::demo::anchors::record(ui.ctx(), "field:cycling", cycling.response.rect);
        if let Some(m) = &self.message {
            ui.label(RichText::new(m).small());
        }
        ui.separator();
        if !self.editor_open {
            self.editor_ui(ui, doc);
        } else {
            ui.label(RichText::new("The editor is open in its own window.").weak());
        }
    }

    /// Toggles cycling (the toolbar button and `c`).
    pub fn toggle_cycling(&mut self) {
        self.cycling.playing = !self.cycling.playing;
    }

    fn palette_menu(&mut self, ui: &mut egui::Ui, doc: &mut Document) {
        for (name, g) in Gradient::presets() {
            if ui
                .selectable_label(doc.palette_name == name, name)
                .clicked()
            {
                doc.set_gradient(name, g, GRADIENT_ENTRIES);
            }
        }
        ui.separator();
        if ui
            .selectable_label(doc.palette_name == "Fractint VGA", "Fractint VGA")
            .clicked()
        {
            doc.set_palette("Fractint VGA", Palette::vga());
        }
        if ui.button("Random smooth").clicked() {
            self.randomize(doc, RandomStyle::Smooth);
        }
        if ui.button("Random banded").clicked() {
            self.randomize(doc, RandomStyle::Banded);
        }
        ui.separator();
        if ui.button("Load .map…").clicked() {
            self.message = load_map(doc);
        }
        if ui.button("Save .map…").clicked() {
            self.message = save_map(doc);
        }
    }

    /// The palette editor window, when open.
    pub fn editor_window(&mut self, ctx: &egui::Context, doc: &mut Document) {
        let mut open = self.editor_open;
        egui::Window::new("Palette editor")
            .open(&mut open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .default_width(560.0)
            .resizable(true)
            .show(ctx, |ui| self.editor_ui(ui, doc));
        self.editor_open = open;
    }

    fn editor_ui(&mut self, ui: &mut egui::Ui, doc: &mut Document) {
        let e = &mut self.editor;
        if e.gamma <= 0.0 {
            e.gamma = 1.0;
        }
        let last = doc.palette.len() - 1;
        e.lo = e.lo.min(last);
        e.hi = e.hi.clamp(e.lo, last);

        // Rows wrap rather than run past a narrow inspector: a row wider
        // than the panel would also widen, and so clip, every row after it.
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&doc.palette_name).strong());
            ui.label(format!("{} colors", doc.palette.len()));
            if ui.button("Load .map…").clicked() {
                self.message = load_map(doc);
            }
            if ui.button("Save .map…").clicked() {
                self.message = save_map(doc);
            }
        });
        let e = &mut self.editor;
        let marker = self.probe_entry.filter(|&(i, _)| i < doc.palette.len());
        if let Some((lo, hi)) = palette_strip(ui, &doc.palette, Some((e.lo, e.hi)), marker) {
            (e.lo, e.hi) = (lo, hi);
        }
        if let Some((i, _)) = marker {
            ui.label(
                RichText::new(format!(
                    "📍 The probe's pixel gets entry {i} of {}",
                    doc.palette.len()
                ))
                .small()
                .weak(),
            );
        }

        // Gradient stops, while the palette is still a gradient.
        if let Some(mut g) = doc.gradient.clone() {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Gradient").strong());
                ui.label(
                    RichText::new("double-click the strip to add a stop")
                        .weak()
                        .small(),
                );
            });
            if gradient_ui(ui, &mut g, &mut e.stop) {
                let entries = doc.palette.len();
                let name = doc.palette_name.clone();
                doc.set_gradient(&name, g, entries);
            }
        }

        ui.separator();
        ui.label(RichText::new("Range tools").strong());
        let mut tool: Option<RangeTool> = None;
        let (lo, hi, gamma) = (e.lo, e.hi, e.gamma);
        ui.horizontal(|ui| {
            ui.label("Entries");
            ui.add(egui::DragValue::new(&mut e.lo).range(0..=last));
            ui.label("to");
            ui.add(egui::DragValue::new(&mut e.hi).range(0..=last));
            if ui.button("All").clicked() {
                (e.lo, e.hi) = (0, last);
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Reverse").clicked() {
                tool = Some(Box::new(move |p| p.reverse(lo..=hi)));
            }
            if ui.button("Invert").clicked() {
                tool = Some(Box::new(move |p| p.invert(lo..=hi)));
            }
            if ui.button("Rotate ◀").clicked() {
                tool = Some(Box::new(move |p| p.rotate(lo..=hi, -1)));
            }
            if ui.button("Rotate ▶").clicked() {
                tool = Some(Box::new(move |p| p.rotate(lo..=hi, 1)));
            }
            if ui
                .button("Interpolate")
                .on_hover_text("Blend from the first to the last color of the range (OKLab)")
                .clicked()
            {
                tool = Some(Box::new(move |p| p.interpolate(lo..=hi, Blend::Oklab)));
            }
            ui.add(
                egui::DragValue::new(&mut e.gamma)
                    .range(0.1..=5.0)
                    .speed(0.01)
                    .prefix("γ "),
            );
            if ui.button("Gamma").clicked() {
                tool = Some(Box::new(move |p| p.gamma(lo..=hi, gamma)));
            }
        });
        if let Some(tool) = tool {
            let mut p = doc.palette.clone();
            tool(&mut p);
            let name = edited_name(&doc.palette_name);
            doc.set_palette(&name, p);
        }

        // Fractint's 16 × 16 grid, for palettes of 256 colors.
        ui.separator();
        if doc.palette.len() == 256 {
            ui.label(RichText::new("Palette grid").strong())
                .on_hover_text("Click to select an entry, Shift-click to extend the range");
            let e = &mut self.editor;
            if let Some(changed) = grid_ui(ui, &doc.palette, &mut e.lo, &mut e.hi) {
                let mut p = doc.palette.clone();
                p.set(changed.0, changed.1);
                let name = edited_name(&doc.palette_name);
                doc.set_palette(&name, p);
            }
        } else if ui
            .button("Resample to 256 colors for the grid")
            .on_hover_text("Classic palettes have 256 entries")
            .clicked()
        {
            let p = doc.palette.resized(256);
            let name = edited_name(&doc.palette_name);
            doc.set_palette(&name, p);
        }
    }
}

/// A palette edit chosen in the editor, applied after the UI pass.
type RangeTool = Box<dyn FnOnce(&mut Palette)>;

fn edited_name(name: &str) -> String {
    if name.ends_with("(edited)") {
        name.to_string()
    } else {
        format!("{name} (edited)")
    }
}

fn inside_ui(ui: &mut egui::Ui, inside: &mut InsideMode) {
    ui.horizontal(|ui| {
        let text = match *inside {
            InsideMode::Color(_) => "color".to_string(),
            other => other.name().to_string(),
        };
        egui::ComboBox::from_id_salt("inside")
            .selected_text(text)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(matches!(inside, InsideMode::Color(_)), "color")
                    .clicked()
                {
                    *inside = InsideMode::Color(1);
                }
                for m in InsideMode::NAMED {
                    ui.selectable_value(inside, m, m.name());
                }
            });
        if let InsideMode::Color(i) = inside {
            ui.add(egui::DragValue::new(i).range(0..=255))
                .on_hover_text("Palette index (classic mode)");
        }
    });
}

fn outside_ui(ui: &mut egui::Ui, outside: &mut OutsideMode) {
    ui.horizontal(|ui| {
        let text = match *outside {
            OutsideMode::Color(_) => "color".to_string(),
            other => other.name().to_string(),
        };
        egui::ComboBox::from_id_salt("outside")
            .selected_text(text)
            .show_ui(ui, |ui| {
                for m in OutsideMode::NAMED {
                    ui.selectable_value(outside, m, m.name());
                }
                if ui
                    .selectable_label(matches!(outside, OutsideMode::Color(_)), "color")
                    .clicked()
                {
                    *outside = OutsideMode::Color(15);
                }
            });
        if let OutsideMode::Color(i) = outside {
            ui.add(egui::DragValue::new(i).range(0..=255));
        }
    });
}

fn color32(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Draws the palette as a strip; with `selection`, dragging selects a range,
/// which is returned when it changes.
/// The palette as a strip, with the editor's selection, and `marker`: an
/// entry outlined and lit with a strength from 0 to 1 (the probe's).
fn palette_strip(
    ui: &mut egui::Ui,
    palette: &Palette,
    selection: Option<(usize, usize)>,
    marker: Option<(usize, f32)>,
) -> Option<(usize, usize)> {
    let width = ui.available_width().clamp(120.0, 900.0);
    let sense = if selection.is_some() {
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 22.0), sense);
    let painter = ui.painter_at(rect);
    let n = palette.len();
    let columns = (rect.width().round() as usize).max(1);
    for x in 0..columns {
        let i = x * n / columns;
        let r = Rect::from_min_max(
            Pos2::new(rect.left() + x as f32, rect.top()),
            Pos2::new(rect.left() + x as f32 + 1.0, rect.bottom()),
        );
        painter.rect_filled(r, 0.0, color32(palette.get(i)));
    }
    let index_at = |x: f32| -> usize {
        (((x - rect.left()) / rect.width()).clamp(0.0, 0.9999) * n as f32) as usize
    };
    if let Some((i, lit)) = marker {
        let x = rect.left() + rect.width() * (i as f32 + 0.5) / n as f32;
        let half = (rect.width() / n as f32 * 0.5).max(3.0);
        let entry = Rect::from_min_max(
            Pos2::new(x - half, rect.top() + 1.0),
            Pos2::new(x + half, rect.bottom() - 1.0),
        );
        if lit > 0.0 {
            painter.rect_filled(entry, 1.0, Color32::from_white_alpha((lit * 170.0) as u8));
        }
        painter.rect_stroke(
            entry,
            1.0,
            Stroke::new(3.0, Color32::from_black_alpha(200)),
            egui::StrokeKind::Outside,
        );
        painter.rect_stroke(
            entry,
            1.0,
            Stroke::new(1.5, Color32::WHITE),
            egui::StrokeKind::Outside,
        );
    }
    let mut result = None;
    if let Some((lo, hi)) = selection {
        let x_of = |i: usize| rect.left() + rect.width() * i as f32 / n as f32;
        let sel = Rect::from_min_max(
            Pos2::new(x_of(lo), rect.top()),
            Pos2::new(x_of(hi + 1), rect.bottom()),
        );
        painter.rect_stroke(
            sel,
            0.0,
            Stroke::new(2.0, Color32::WHITE),
            egui::StrokeKind::Inside,
        );
        if let Some(pos) = response.interact_pointer_pos() {
            let i = index_at(pos.x);
            if response.drag_started() || response.clicked() {
                result = Some((i, i));
            } else if response.dragged() {
                let start = ui
                    .input(|inp| inp.pointer.press_origin())
                    .map_or(i, |p| index_at(p.x));
                result = Some((start.min(i), start.max(i)));
            }
        }
    }
    result
}

/// Gradient stop editor. Returns true when the gradient changed.
fn gradient_ui(ui: &mut egui::Ui, g: &mut Gradient, selected: &mut usize) -> bool {
    let mut stops: Vec<Stop> = g.stops().to_vec();
    let mut blend = g.blend();
    let mut changed = false;
    *selected = (*selected).min(stops.len() - 1);

    let width = ui.available_width().clamp(120.0, 900.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 34.0), Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    let bar = Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.top() + 20.0));
    for x in 0..(bar.width().round() as usize).max(1) {
        let t = x as f32 / bar.width();
        let r = Rect::from_min_max(
            Pos2::new(bar.left() + x as f32, bar.top()),
            Pos2::new(bar.left() + x as f32 + 1.0, bar.bottom()),
        );
        painter.rect_filled(r, 0.0, color32(g.sample_rgb8(t)));
    }
    for (i, s) in stops.iter().enumerate() {
        let x = rect.left() + s.pos * rect.width();
        let tip = Pos2::new(x, bar.bottom());
        let pts = vec![
            tip,
            Pos2::new(x - 6.0, rect.bottom()),
            Pos2::new(x + 6.0, rect.bottom()),
        ];
        let outline = if i == *selected {
            Stroke::new(2.0, Color32::WHITE)
        } else {
            Stroke::new(1.0, Color32::DARK_GRAY)
        };
        painter.add(egui::Shape::convex_polygon(pts, color32(s.color), outline));
    }
    let pos_at = |x: f32| ((x - rect.left()) / rect.width()).clamp(0.0, 1.0);
    if let Some(p) = response.interact_pointer_pos() {
        if response.drag_started() || response.clicked() {
            // Pick the nearest stop.
            let t = pos_at(p.x);
            if let Some((i, _)) = stops
                .iter()
                .enumerate()
                .min_by(|a, b| (a.1.pos - t).abs().total_cmp(&(b.1.pos - t).abs()))
            {
                *selected = i;
            }
        } else if response.dragged() && *selected > 0 && *selected + 1 < stops.len() {
            // Inner stops move between their neighbours; the ends stay put so
            // the gradient keeps looping.
            let lo = stops[*selected - 1].pos;
            let hi = stops[*selected + 1].pos;
            stops[*selected].pos = pos_at(p.x).clamp(lo, hi);
            changed = true;
        }
    }
    if response.double_clicked() {
        if let Some(p) = response.interact_pointer_pos() {
            let t = pos_at(p.x);
            let at = stops.iter().position(|s| s.pos > t).unwrap_or(stops.len());
            if at > 0 && at < stops.len() {
                stops.insert(
                    at,
                    Stop {
                        pos: t,
                        color: g.sample_rgb8(t),
                    },
                );
                *selected = at;
                changed = true;
            }
        }
    }

    ui.horizontal_wrapped(|ui| {
        let s = &mut stops[*selected];
        ui.label(format!("Stop {} at {:.3}", *selected + 1, s.pos));
        if egui::color_picker::color_edit_button_srgb(ui, &mut s.color).changed() {
            changed = true;
        }
        // OKLCH sliders: lightness, chroma, hue.
        let [l, c, h] = oklab_to_oklch(rgb8_to_oklab(s.color));
        let (mut l2, mut c2, mut h2) = (l, c, h);
        ui.add(
            egui::DragValue::new(&mut l2)
                .range(0.0..=1.0)
                .speed(0.005)
                .prefix("L "),
        );
        ui.add(
            egui::DragValue::new(&mut c2)
                .range(0.0..=0.4)
                .speed(0.002)
                .prefix("C "),
        );
        ui.add(
            egui::DragValue::new(&mut h2)
                .range(0.0..=360.0)
                .speed(1.0)
                .prefix("h "),
        );
        if (l2, c2, h2) != (l, c, h) {
            s.color = oklab_to_rgb8(oklch_to_oklab([l2, c2, h2]));
            changed = true;
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ui
            .button("Remove stop")
            .on_hover_text("The first and last stops stay")
            .clicked()
            && *selected > 0
            && *selected + 1 < stops.len()
        {
            stops.remove(*selected);
            *selected -= 1;
            changed = true;
        }
        ui.label("Blend");
        let before = blend;
        egui::ComboBox::from_id_salt("blend")
            .selected_text(match blend {
                Blend::Oklab => "OKLab",
                Blend::Srgb => "sRGB",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut blend, Blend::Oklab, "OKLab");
                ui.selectable_value(&mut blend, Blend::Srgb, "sRGB");
            });
        changed |= blend != before;
    });
    // Keep the loop closed: the last stop mirrors the first when both sit at the ends.
    if stops.len() >= 2 && stops[0].pos == 0.0 && stops[stops.len() - 1].pos == 1.0 {
        if *selected == 0 {
            let first = stops[0].color;
            let n = stops.len();
            stops[n - 1].color = first;
        } else if *selected == stops.len() - 1 {
            stops[0].color = stops[stops.len() - 1].color;
        }
    }
    if changed {
        if let Ok(new) = Gradient::new(stops) {
            *g = new.with_blend(blend);
        } else {
            changed = false;
        }
    }
    changed
}

/// Fractint's 16 × 16 palette grid. Returns an edited entry.
fn grid_ui(
    ui: &mut egui::Ui,
    palette: &Palette,
    lo: &mut usize,
    hi: &mut usize,
) -> Option<(usize, [u8; 3])> {
    let cell = ((ui.available_width() - 8.0) / 16.0).clamp(10.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(cell * 16.0), Sense::click());
    let painter = ui.painter_at(rect);
    for i in 0..256 {
        let (row, col) = (i / 16, i % 16);
        let r = Rect::from_min_size(
            Pos2::new(
                rect.left() + col as f32 * cell,
                rect.top() + row as f32 * cell,
            ),
            Vec2::splat(cell),
        )
        .shrink(1.0);
        painter.rect_filled(r, 2.0, color32(palette.get(i)));
        if (*lo..=*hi).contains(&i) {
            painter.rect_stroke(
                r,
                2.0,
                Stroke::new(1.5, Color32::WHITE),
                egui::StrokeKind::Outside,
            );
        }
    }
    if response.clicked() {
        if let Some(p) = response.interact_pointer_pos() {
            let col = ((p.x - rect.left()) / cell) as usize;
            let row = ((p.y - rect.top()) / cell) as usize;
            let i = (row.min(15) * 16 + col.min(15)).min(255);
            if ui.input(|inp| inp.modifiers.shift) {
                *lo = (*lo).min(i);
                *hi = (*hi).max(i);
            } else {
                *lo = i;
                *hi = i;
            }
        }
    }
    let mut edited = None;
    ui.horizontal_wrapped(|ui| {
        let mut c = palette.get(*lo);
        ui.label(format!("Entry {lo}"));
        if egui::color_picker::color_edit_button_srgb(ui, &mut c).changed() {
            edited = Some((*lo, c));
        }
        ui.label(
            RichText::new(format!("R {} G {} B {}", c[0], c[1], c[2]))
                .monospace()
                .small(),
        );
    });
    edited
}

/// Asks for a `.map` file and loads it as the palette. Returns a message.
fn load_map(doc: &mut Document) -> Option<String> {
    let path = rfd::FileDialog::new()
        .set_title("Load a Fractint palette")
        .add_filter("Fractint palette", &["map", "MAP"])
        .pick_file()?;
    match ff_formats::disk::read_map(&path) {
        Ok((colors, warnings)) => {
            let name = path
                .file_name()
                .map_or_else(|| "palette".into(), |n| n.to_string_lossy().into_owned());
            doc.set_map_palette(&name, Palette::new(colors));
            Some(if warnings.is_empty() {
                format!("Loaded {name}")
            } else {
                format!("Loaded {name} with warnings: {}", warnings.join("; "))
            })
        }
        Err(e) => Some(e),
    }
}

/// Asks where to save the palette as a `.map` file. Returns a message.
fn save_map(doc: &Document) -> Option<String> {
    let path = rfd::FileDialog::new()
        .set_title("Save the palette as a Fractint .map file")
        .add_filter("Fractint palette", &["map"])
        .set_file_name("palette.map")
        .save_file()?;
    let text = ff_formats::map::write_map(doc.palette.colors());
    Some(match std::fs::write(&path, text) {
        Ok(()) => format!(
            "Saved {}",
            path.file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
        ),
        Err(e) => format!("Could not save: {e}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_color::ColorSettings;

    #[test]
    fn speeds_step_like_fractint() {
        let mut c = Cycling {
            speed: 30.0,
            ..Cycling::default()
        };
        c.faster();
        assert_eq!(c.speed, 60.0);
        for _ in 0..20 {
            c.faster();
        }
        assert_eq!(c.speed, 240.0);
        for _ in 0..20 {
            c.slower();
        }
        assert_eq!(c.speed, 1.0);
        c.speed = 40.0;
        c.slower();
        assert_eq!(c.speed, 30.0);
    }

    #[test]
    fn advance_moves_and_wraps_the_position() {
        let mut colors = ColorSettings::default();
        let mut c = Cycling::default();
        c.advance(&mut colors, 256, 1.0);
        assert_eq!(colors.cycle, 0.0, "paused cycling does nothing");
        c.playing = true;
        c.advance(&mut colors, 256, 0.1);
        assert!((colors.cycle - 3.0).abs() < 1e-4);
        c.direction = -1.0;
        c.advance(&mut colors, 256, 0.2);
        // Wrapped below zero to the period: lcm(256, 255) entries.
        assert!(
            (colors.cycle - (256.0 * 255.0 - 3.0)).abs() < 1e-2,
            "{}",
            colors.cycle
        );
        // A long stall moves at most a quarter second.
        let before = colors.cycle;
        c.advance(&mut colors, 256, 10.0);
        assert!((before - colors.cycle - 7.5).abs() < 1e-2);
    }

    #[test]
    fn hotkeys_drive_cycling_and_randomize() {
        let ctx = egui::Context::default();
        let mut doc = Document::default();
        let mut tools = ColorTools::default();
        let key = |k: Key, modifiers: Modifiers| egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let run = |events: Vec<egui::Event>, tools: &mut ColorTools, doc: &mut Document| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| tools.frame(ui.ctx(), doc, 0.1));
            out.textures_delta.clear();
        };
        run(vec![key(Key::C, Modifiers::NONE)], &mut tools, &mut doc);
        assert!(tools.cycling.playing);
        assert!(doc.colors.cycle > 0.0);
        run(vec![key(Key::Minus, Modifiers::NONE)], &mut tools, &mut doc);
        assert_eq!(tools.cycling.direction, -1.0);
        run(
            vec![key(Key::ArrowUp, Modifiers::NONE)],
            &mut tools,
            &mut doc,
        );
        assert_eq!(tools.cycling.speed, 60.0);
        let before = doc.palette.clone();
        run(vec![key(Key::Enter, Modifiers::NONE)], &mut tools, &mut doc);
        assert_ne!(doc.palette, before);
        assert_eq!(doc.palette_name, "random");
        run(vec![key(Key::C, Modifiers::NONE)], &mut tools, &mut doc);
        assert!(!tools.cycling.playing);
        // Arrow keys are left for panning when not cycling.
        run(
            vec![key(Key::ArrowUp, Modifiers::NONE)],
            &mut tools,
            &mut doc,
        );
        assert_eq!(tools.cycling.speed, 60.0);
    }

    #[test]
    fn edited_names() {
        assert_eq!(edited_name("Forge"), "Forge (edited)");
        assert_eq!(edited_name("Forge (edited)"), "Forge (edited)");
    }
}
