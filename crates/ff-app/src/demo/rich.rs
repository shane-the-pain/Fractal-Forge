// SPDX-License-Identifier: GPL-3.0-or-later

//! Demo text on screen: the light markdown of coach marks, captions and
//! notes, with key chips and live values.
//!
//! A key chip (`{key:Undo}`) shows the command's key from [`ACTIONS`] as
//! this platform writes it ("⌘Z", "Ctrl+Z", "Space"), so demo text cannot
//! drift from the keymap. Live values (`{mag}`, `{precision}`, ...) show
//! what the app is doing right now.
//!
//! [`ACTIONS`]: crate::actions::ACTIONS

use eframe::egui::{self, text::LayoutJob, Align, Color32, FontId, TextFormat};
use ff_core::Complex;
use ff_formats::demo::{parse_text, Live, Piece};

use crate::actions;
use crate::document::Document;

/// Values a demo's text can show as they change.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveValues {
    /// Magnification.
    pub mag: f64,
    /// The arithmetic of the image on screen: f32, perturbation or floatexp.
    pub precision: String,
    /// Max iterations in use.
    pub iterations: u32,
    /// Milliseconds the last frame took.
    pub frame_ms: f64,
    /// Iterate passes so far (the app's counter).
    pub dispatches: u64,
    /// Iterate passes since the step began.
    pub rerenders: u64,
    /// The fractal type's name.
    pub type_name: String,
    /// The parameters p1 to p5.
    pub params: [Complex; 5],
    /// The Julia constant, for a Julia-form type.
    pub julia_c: Option<Complex>,
}

impl LiveValues {
    /// The values `doc` gives (the app adds the renderer's).
    pub fn of(doc: &Document) -> Self {
        let julia_c = doc
            .builtin()
            .filter(|t| !t.mandel_form && t.mandel.is_some())
            .map(|_| doc.params.p[0]);
        Self {
            mag: doc.view.mag,
            precision: "f32".into(),
            iterations: doc.max_iter(),
            type_name: doc.title(),
            params: doc.params.p,
            julia_c,
            ..Self::default()
        }
    }
}

/// The key a chip shows for command `name`: its modern shortcut, or
/// Fractint's key when it has only that.
pub fn chip_text(ctx: &egui::Context, name: &str) -> String {
    let Some(action) = actions::by_name(name) else {
        return name.to_string();
    };
    let info = actions::info(action);
    info.shortcut
        .or(info.classic)
        .map(|s| actions::shortcut_text(ctx, &s))
        .unwrap_or_default()
}

/// A magnification below 10 as shown: plainly, to two figures ("0.67").
pub fn small_mag(mag: f64) -> Option<String> {
    (mag.is_finite() && mag > 0.0 && mag < 10.0).then(|| {
        if mag < 1.0 {
            format!("{mag:.2}")
        } else {
            format!("{mag:.1}")
        }
    })
}

/// The exponent of a magnification as shown: one decimal up to 10^10,
/// whole numbers deeper.
pub fn mag_exponent(mag: f64) -> String {
    let e = if mag > 0.0 && mag.is_finite() {
        mag.log10()
    } else {
        0.0
    };
    if e.abs() < 10.0 {
        format!("{e:.1}")
    } else {
        format!("{e:.0}")
    }
}

fn complex(c: Complex) -> String {
    let sign = if c.im < 0.0 { '-' } else { '+' };
    format!("{:.4} {sign} {:.4}i", c.re, c.im.abs())
}

/// A live value as plain text (magnification as `10^2.2`).
pub fn live_text(live: Live, v: &LiveValues) -> String {
    match live {
        Live::Mag => small_mag(v.mag).unwrap_or_else(|| format!("10^{}", mag_exponent(v.mag))),
        Live::Precision => v.precision.clone(),
        Live::Iterations => v.iterations.to_string(),
        Live::FrameMs => format!("{:.1} ms", v.frame_ms),
        Live::Rerenders => v.rerenders.to_string(),
        Live::Type => v.type_name.clone(),
        Live::Param(k) => complex(v.params[usize::from(k).min(4)]),
        Live::JuliaC => complex(v.julia_c.unwrap_or(v.params[0])),
    }
}

/// How demo text looks.
#[derive(Clone, Copy, Debug)]
pub struct Style {
    /// Body size in points.
    pub size: f32,
    /// Body color.
    pub color: Color32,
    /// Bold text and live values.
    pub strong: Color32,
    /// Behind key chips.
    pub chip_fill: Color32,
    /// Key chip text.
    pub chip_color: Color32,
    /// Behind code.
    pub code_fill: Color32,
    /// Glossary terms (underlined; hover for a definition).
    pub term: Color32,
    /// A click on a glossary term opens the glossary (where the app can
    /// show it: not over a Showcase).
    pub term_click: bool,
}

impl Style {
    /// Text in a card or panel, in the current theme.
    pub fn panel(ui: &egui::Ui, size: f32) -> Self {
        let v = ui.visuals();
        Self {
            size,
            color: v.text_color(),
            strong: v.strong_text_color(),
            chip_fill: v.widgets.inactive.bg_fill,
            chip_color: v.strong_text_color(),
            code_fill: v.code.bg_color,
            term: v.hyperlink_color,
            term_click: true,
        }
    }

    /// Caption text: light on the image, `alpha` (0 to 1) visible.
    pub fn caption(size: f32, alpha: f32) -> Self {
        let a = |c: Color32| c.gamma_multiply(alpha.clamp(0.0, 1.0));
        Self {
            size,
            color: a(Color32::from_gray(235)),
            strong: a(Color32::WHITE),
            chip_fill: a(Color32::from_white_alpha(46)),
            chip_color: a(Color32::WHITE),
            code_fill: a(Color32::from_white_alpha(30)),
            term: a(Color32::WHITE),
            term_click: false,
        }
    }
}

/// A paragraph or bullet item, laid out as one job.
#[derive(Clone, Debug)]
pub struct Block {
    /// A bullet item.
    pub bullet: bool,
    /// Its text.
    pub job: LayoutJob,
    /// Glossary terms in it: the characters they cover (counted in
    /// characters, as egui's cursors are) and the term.
    pub terms: Vec<(std::ops::Range<usize>, String)>,
}

/// Width of a bullet and its gap.
const BULLET_INDENT: f32 = 16.0;

/// Lays out demo text, `wrap` points wide.
pub fn blocks(
    ctx: &egui::Context,
    pieces: &[Piece],
    values: &LiveValues,
    style: &Style,
    wrap: f32,
) -> Vec<Block> {
    let new_job = |bullet: bool| {
        let mut job = LayoutJob::default();
        job.wrap.max_width = if bullet { wrap - BULLET_INDENT } else { wrap };
        job
    };
    let body = TextFormat {
        font_id: FontId::proportional(style.size),
        color: style.color,
        ..TextFormat::default()
    };
    let mut out = Vec::new();
    let mut current = Block {
        bullet: false,
        job: new_job(false),
        terms: Vec::new(),
    };
    let flush = |current: &mut Block, bullet: bool, out: &mut Vec<Block>| {
        let done = std::mem::replace(
            current,
            Block {
                bullet,
                job: new_job(bullet),
                terms: Vec::new(),
            },
        );
        if !done.job.text.trim().is_empty() {
            out.push(done);
        }
    };
    for piece in pieces {
        let job = &mut current.job;
        match piece {
            Piece::Term { term, text } => {
                let f = TextFormat {
                    color: style.term,
                    underline: egui::Stroke::new(1.0, style.term.gamma_multiply(0.55)),
                    ..body.clone()
                };
                let start = job.text.chars().count();
                job.append(text, 0.0, f);
                let end = job.text.chars().count();
                current.terms.push((start..end, term.clone()));
            }
            Piece::Text {
                text,
                bold,
                italic,
                code,
            } => {
                let mut f = body.clone();
                if *bold {
                    f.color = style.strong;
                }
                f.italics = *italic;
                if *code {
                    f.font_id = FontId::monospace(style.size * 0.92);
                    f.background = style.code_fill;
                }
                job.append(text, 0.0, f);
            }
            Piece::Key(name) => {
                let f = TextFormat {
                    font_id: FontId::monospace(style.size * 0.9),
                    color: style.chip_color,
                    background: style.chip_fill,
                    ..TextFormat::default()
                };
                job.append(&format!("\u{2009}{}\u{2009}", chip_text(ctx, name)), 0.0, f);
            }
            Piece::Live(Live::Mag) => {
                // 10 with the exponent raised.
                let f = TextFormat {
                    color: style.strong,
                    ..body.clone()
                };
                if let Some(small) = small_mag(values.mag) {
                    job.append(&small, 0.0, f);
                    continue;
                }
                job.append("10", 0.0, f.clone());
                let raised = TextFormat {
                    font_id: FontId::proportional(style.size * 0.66),
                    valign: Align::TOP,
                    ..f
                };
                job.append(&mag_exponent(values.mag), 0.0, raised);
            }
            Piece::Live(live) => {
                let f = TextFormat {
                    color: style.strong,
                    ..body.clone()
                };
                job.append(&live_text(*live, values), 0.0, f);
            }
            Piece::Paragraph => flush(&mut current, false, &mut out),
            Piece::Bullet => flush(&mut current, true, &mut out),
        }
    }
    flush(&mut current, false, &mut out);
    out
}

/// Shows demo text in `ui`; text that does not parse shows as written.
/// Glossary terms show their short definition on hover; the term clicked,
/// if any, is returned (the caller opens the glossary at it).
pub fn show(ui: &mut egui::Ui, text: &str, values: &LiveValues, style: &Style) -> Option<String> {
    let Ok(pieces) = parse_text(text) else {
        ui.label(text);
        return None;
    };
    let wrap = ui.available_width();
    let all = blocks(ui.ctx(), &pieces, values, style, wrap);
    let n = all.len();
    let mut clicked = None;
    for (i, block) in all.into_iter().enumerate() {
        if block.bullet {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_sized(
                    [BULLET_INDENT, style.size],
                    egui::Label::new(egui::RichText::new("•").color(style.color)),
                );
                if let Some(t) = block_ui(ui, block, style.term_click) {
                    clicked = Some(t);
                }
            });
        } else if let Some(t) = block_ui(ui, block, style.term_click) {
            clicked = Some(t);
        }
        if i + 1 < n {
            ui.add_space(style.size * 0.35);
        }
    }
    clicked
}

/// One block: a plain label, or, with glossary terms in it, text that
/// knows which term is under the pointer (and, if `click`, which was
/// clicked).
fn block_ui(ui: &mut egui::Ui, block: Block, click: bool) -> Option<String> {
    if block.terms.is_empty() {
        ui.add(egui::Label::new(block.job).wrap());
        return None;
    }
    let mut job = block.job;
    job.wrap.max_width = job.wrap.max_width.min(ui.available_width());
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let sense = if click {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(galley.size(), sense);
    let hovered_term = response.hover_pos().and_then(|p| {
        let index = galley.cursor_from_pos(p - rect.min).index.0;
        // Past the end of a row the cursor sits after the last character.
        let inside = galley.rect.translate(rect.min.to_vec2()).contains(p);
        block
            .terms
            .iter()
            .find(|(range, _)| inside && range.contains(&index))
            .map(|(_, term)| term.clone())
    });
    // Each term is an anchor (`term:orbit`), for coach marks and tests.
    for (range, term) in &block.terms {
        let start = galley.pos_from_cursor(egui::text::CCursor::new(range.start));
        let end = galley.pos_from_cursor(egui::text::CCursor::new(range.end));
        let first_row = if (start.min.y - end.min.y).abs() < 0.5 {
            egui::Rect::from_min_max(start.min, egui::pos2(end.min.x, start.max.y))
        } else {
            egui::Rect::from_min_max(start.min, egui::pos2(galley.rect.max.x, start.max.y))
        };
        super::anchors::record(
            ui.ctx(),
            format!("term:{}", term.to_lowercase()),
            first_row.translate(rect.min.to_vec2()),
        );
    }
    ui.painter()
        .galley(rect.min, galley, ui.visuals().text_color());
    let term = hovered_term?;
    if click {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let entry = ff_formats::learn::glossary().find(&term);
    if let Some(entry) = entry {
        let short = entry.short.clone();
        let name = entry.name.clone();
        response.clone().on_hover_ui_at_pointer(|ui| {
            ui.set_max_width(320.0);
            ui.label(egui::RichText::new(name).strong());
            let plain = match parse_text(&short) {
                Ok(p) => ff_formats::demo::text_plain(&p),
                Err(_) => short.clone(),
            };
            ui.label(plain);
            if click {
                ui.label(egui::RichText::new("Click for more").small().weak());
            }
        });
    }
    (click && response.clicked()).then_some(term)
}

/// Demo text as plain text, for tests.
#[cfg(test)]
pub fn plain(ctx: &egui::Context, text: &str, values: &LiveValues) -> String {
    match parse_text(text) {
        Ok(pieces) => pieces
            .iter()
            .map(|p| match p {
                Piece::Text { text, .. } => text.clone(),
                Piece::Key(name) => chip_text(ctx, name),
                Piece::Live(live) => live_text(*live, values),
                Piece::Term { text, .. } => text.clone(),
                Piece::Paragraph => "\n\n".into(),
                Piece::Bullet => "\n• ".into(),
            })
            .collect::<String>()
            .trim()
            .to_string(),
        Err(_) => text.to_string(),
    }
}
