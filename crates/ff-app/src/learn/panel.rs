// SPDX-License-Identifier: GPL-3.0-or-later

//! The Explain panel ("What am I looking at?"): the text about the view at
//! the chosen depth, the "Where c lives" map beside a Julia set, the facts
//! the text was chosen by, outside reading, and the panel's settings.

use std::time::Instant;

use eframe::egui::{self, RichText};
use ff_core::explain::{fact_label, Certainty, Fact, Value, FACTS};
use ff_formats::learn::{fill, Depth};

use crate::demo::anchors;
use crate::demo::rich::{self, LiveValues, Style};
use crate::document::Document;
use crate::settings::{ExplainDepth, Settings};

use super::probe_view::ProbeState;
use super::{parts, CMap, Explain};

/// Body text size in the panel.
const TEXT_SIZE: f32 = 13.5;

/// Side of the "Where c lives" map, in points.
const MAP_SIDE: f32 = 192.0;

/// Facts whose label opens a glossary entry.
pub const FACT_TERMS: &[(&str, &str)] = &[
    ("formula", "iteration"),
    ("c", "Julia constant"),
    ("c_where", "Mandelbrot set"),
    ("c_period", "period"),
    ("c_bulb", "bulb"),
    ("c_escape", "escape"),
    ("c_distance", "distance estimate"),
    ("center_where", "Mandelbrot set"),
    ("center_period", "period"),
    ("center_bulb", "bulb"),
    ("center_escape", "escape"),
    ("mag_exp", "magnification"),
    ("view_width", "complex plane"),
    ("max_iter", "max iterations"),
    ("newton_equation", "Newton's method"),
    ("newton_degree", "root"),
    ("ifs_maps", "iterated function system"),
    ("start_offset", "critical point"),
];

/// What the panel needs from the app for a frame.
pub struct Panel<'a> {
    /// The panel's text.
    pub explain: &'a Explain,
    /// Depth and the panel's own settings.
    pub settings: &'a mut Settings,
    /// Live values for `{mag}` and `{precision}`.
    pub values: &'a LiveValues,
    /// The document (the map moves `c`).
    pub doc: &'a mut Document,
    /// The map's renderer, if there is a GPU.
    pub cmap: Option<&'a mut CMap>,
    /// The canvas's part labels switch.
    pub part_labels: &'a mut bool,
    /// The point probe, for the "This point" section.
    pub probe: &'a mut ProbeState,
    /// The time, for the fade-in.
    pub now: Instant,
    /// Less motion: no fade.
    pub calm: bool,
}

impl std::fmt::Debug for Panel<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Panel").finish_non_exhaustive()
    }
}

/// What the user did in the panel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PanelOut {
    /// Open the glossary: at a term, or at its start (`Some(None)`).
    pub glossary: Option<Option<String>>,
    /// A setting changed and should be saved.
    pub settings_changed: bool,
    /// `c` was moved on the map.
    pub moved_c: bool,
    /// "Probe a point": choose the Probe tool.
    pub probe: bool,
    /// "About this type": the type's Field guide page.
    pub guide: bool,
}

/// The panel's contents.
pub fn panel_ui(ui: &mut egui::Ui, p: Panel<'_>) -> PanelOut {
    let mut out = PanelOut::default();
    let Panel {
        explain,
        settings,
        values,
        doc,
        cmap,
        part_labels,
        probe,
        now,
        calm,
    } = p;
    // The footer first, so the text scrolls above it.
    egui::Panel::bottom("explain-footer")
        .resizable(false)
        .show_separator_line(true)
        .show(ui, |ui| {
            ui.add_space(2.0);
            let mut hide = !settings.explain_on_open;
            let r = ui
                .checkbox(&mut hide, "Don't show this on opening")
                .on_hover_text(
                    "Keep the panel closed when Fractal Forge starts. View > Explain panel \
                     opens it, and so does the setting in Settings.",
                );
            anchors::record(ui.ctx(), "explain:dont-show", r.rect);
            if r.changed() {
                settings.explain_on_open = !hide;
                out.settings_changed = true;
            }
        });
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("WHAT AM I LOOKING AT?")
                .size(11.0)
                .strong()
                .weak(),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for depth in Depth::ALL.into_iter().rev() {
                let on = settings.explain_depth.depth() == depth;
                let r = ui
                    .selectable_label(on, depth.label())
                    .on_hover_text(depth_help(depth));
                anchors::record(ui.ctx(), format!("explain:{}", depth.label()), r.rect);
                if r.clicked() && !on {
                    settings.explain_depth = ExplainDepth::from_depth(depth);
                    out.settings_changed = true;
                }
            }
        });
    });
    ui.separator();
    let Some(shown) = explain.shown() else {
        ui.label(RichText::new("Working it out…").weak());
        return out;
    };
    let depth = settings.explain_depth.depth();
    egui::ScrollArea::vertical()
        .id_salt("explain-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // The probe first, where a click shows up at once; it does not
            // fade with the view's text.
            if probe.pinned() {
                section(ui, "THIS POINT");
                let offer = super::probe_view::julia_offered(doc);
                probe.section_ui(ui, &doc.colors, doc.palette.len(), offer, TEXT_SIZE);
                ui.add_space(TEXT_SIZE);
                section(ui, "THE VIEW");
            }
            ui.multiply_opacity(explain.opacity(now, calm));
            let style = Style::panel(ui, TEXT_SIZE);
            // The magnification the text was written for, not the one
            // the view is passing through.
            let values = LiveValues {
                mag: shown.subject.mag,
                ..values.clone()
            };
            for (i, block) in shown.blocks.iter().enumerate() {
                if i > 0 {
                    ui.add_space(TEXT_SIZE * 0.8);
                }
                for (j, text) in block.texts(depth).into_iter().enumerate() {
                    if j > 0 {
                        ui.add_space(TEXT_SIZE * 0.35);
                    }
                    let filled = fill(text, &shown.facts);
                    if let Some(term) = rich::show(ui, &filled, &values, &style) {
                        out.glossary = Some(Some(term));
                    }
                }
            }
            if let Some(cmap) = cmap {
                if super::map_doc(doc).is_some() {
                    ui.add_space(TEXT_SIZE);
                    section(ui, "WHERE c LIVES");
                    let side = MAP_SIDE.min(ui.available_width());
                    out.moved_c = cmap.ui(ui, doc, side);
                }
            }
            ui.add_space(TEXT_SIZE);
            let facts = egui::CollapsingHeader::new(RichText::new("Facts").strong())
                .id_salt("explain-facts")
                .default_open(true)
                .show(ui, |ui| {
                    if let Some(term) = facts_ui(ui, shown) {
                        out.glossary = Some(Some(term));
                    }
                });
            anchors::record(ui.ctx(), "explain:facts", facts.header_response.rect);
            ui.add_space(TEXT_SIZE * 0.5);
            section(ui, "GO FURTHER");
            let mut seen: Vec<&str> = Vec::new();
            for link in shown.blocks.iter().flat_map(|b| &b.links) {
                if seen.contains(&link.url.as_str()) {
                    continue;
                }
                seen.push(&link.url);
                ui.hyperlink_to(format!("{} ↗", link.title), &link.url)
                    .on_hover_text(format!("Read more, in your browser: {}", link.url));
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("📖 Glossary")
                    .on_hover_text("Every word these notes link to, explained")
                    .clicked()
                {
                    out.glossary = Some(None);
                }
                if super::guide::page_for_doc(doc).is_some() {
                    let r = ui.button("🧭 About this type").on_hover_text(
                        "This type's Field guide page: the rule, what the parameters do, \
                         where it came from and views to try",
                    );
                    anchors::record(ui.ctx(), "explain:guide", r.rect);
                    if r.clicked() {
                        out.guide = true;
                    }
                }
                if doc.drawn().is_none() && !probe.pinned() {
                    let r = ui.button("📍 Probe a point").on_hover_text(
                        "Follow one point's orbit step by step: where it goes, whether it \
                         escapes, and why it got its color. Click any point with the Probe \
                         tool (P).",
                    );
                    anchors::record(ui.ctx(), "explain:probe", r.rect);
                    if r.clicked() {
                        out.probe = true;
                    }
                }
            });
            // Only where there are parts to label (View > Label the set's
            // parts is always there).
            if parts::applies(doc) {
                let r = ui
                    .checkbox(&mut *part_labels, "Label the set's parts")
                    .on_hover_text(
                        "Outline the main cardioid and the period-2 disk, and label the bulbs \
                         with the length of their cycles",
                    );
                if r.changed() {
                    settings.part_labels = *part_labels;
                    out.settings_changed = true;
                }
            }
        });
    out
}

/// A small heading.
fn section(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(11.0).strong().weak());
}

/// What each depth adds, for its tooltip.
fn depth_help(depth: Depth) -> &'static str {
    match depth {
        Depth::Plain => "Plain words, no formulas",
        Depth::More => "More background: history, names, what to try next",
        Depth::Math => "The mathematics behind it, with the terms mathematicians use",
    }
}

/// The facts with labels, in the engine's order. Returns a glossary term
/// whose label was clicked.
fn facts_ui(ui: &mut egui::Ui, shown: &super::Shown) -> Option<String> {
    let mut clicked = None;
    egui::Grid::new("explain-facts-grid")
        .num_columns(2)
        .spacing([10.0, 3.0])
        .striped(false)
        .show(ui, |ui| {
            for (name, _, meaning) in FACTS {
                let (Some(fact), Some((label, _))) = (shown.facts.get(name), fact_label(name))
                else {
                    continue;
                };
                let term = FACT_TERMS.iter().find(|(f, _)| f == name).map(|(_, t)| *t);
                let r = match term {
                    Some(_) => ui.link(label),
                    None => ui.label(label),
                }
                .on_hover_text(*meaning);
                if r.clicked() {
                    clicked = term.map(str::to_string);
                }
                let mut text = RichText::new(fact_text(name, fact, shown)).monospace();
                if fact.certainty == Certainty::Likely {
                    text = text.italics();
                }
                let r = ui.label(text);
                if fact.certainty == Certainty::Likely {
                    r.on_hover_text(
                        "Likely: nothing the computation found says otherwise, but it cannot \
                         be certain",
                    );
                }
                ui.end_row();
            }
        });
    clicked
}

/// A fact's value as the Facts list shows it.
/// `value` followed by `noun`, plural unless the value is 1.
fn count(value: &str, noun: &str) -> String {
    if value == "1" {
        format!("1 {noun}")
    } else {
        format!("{value} {noun}s")
    }
}

pub fn fact_text(name: &str, fact: &Fact, shown: &super::Shown) -> String {
    let value = fact.value.to_string();
    let text = match (name, &fact.value) {
        ("mag_exp", _) => rich::small_mag(shown.subject.mag)
            .unwrap_or_else(|| format!("10^{}", rich::mag_exponent(shown.subject.mag))),
        ("c_where" | "center_where", Value::Text(w)) => match w.as_str() {
            "inside" => "inside the set".into(),
            "outside" => "outside the set".into(),
            "edge" => "on the edge".into(),
            _ => value,
        },
        ("c_escape" | "center_escape", _) => count(&value, "step"),
        ("c_period" | "center_period", _) => count(&value, "point"),
        ("c_distance", _) => format!("about {value}"),
        ("ifs_shrink", _) => format!("× {value}"),
        _ => value,
    };
    if fact.certainty == Certainty::Likely {
        format!("{text} (likely)")
    } else {
        text
    }
}
