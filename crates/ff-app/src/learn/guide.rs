// SPDX-License-Identifier: GPL-3.0-or-later

//! The Field guide window (Help > Field guide, and "About this type" in the
//! Library, the Inspector and the Explain panel): one page for each fractal
//! type or family of types and a few topic pages, from
//! [`ff_formats::learn::guide`].
//!
//! Every page has the same outline: the rule (at the Explain panel's depth),
//! what the parameters do (with scrubbers that change the view on screen
//! when it shows the page's type), where it came from, uses in the real
//! world, related pages and terms, "Try it" views and outside reading. A
//! formula from the user's own `.frm` file gets a page made from its source
//! and its comments ([`FormulaPage`]).

use eframe::egui::{self, RichText};
use ff_core::drawn::Drawn;
use ff_core::ir::{Func, Predef};
use ff_formats::learn::{field_guide, Depth, GuidePage, GuideTry, PageKind};
use ff_formats::ParColoring;

use crate::demo::anchors;
use crate::demo::rich::{self, LiveValues, Style};
use crate::demo::scene;
use crate::document::{Document, Source};
use crate::scrub::scrub_label;
use crate::settings::{ExplainDepth, Settings};

/// Body text size.
const TEXT_SIZE: f32 = 13.5;

/// The page shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    /// A bundled page, by id.
    Page(String),
    /// The page made from the formula on screen.
    Formula,
}

/// The Field guide window's state.
#[derive(Debug, Default)]
pub struct FieldGuide {
    /// Whether it is open.
    pub open: bool,
    /// The page shown (the first page if none).
    pub shown: Option<Shown>,
    /// What the list is filtered by.
    pub search: String,
    /// Pages shown before, for Back.
    back: Vec<Shown>,
}

/// What the user did in the window.
#[derive(Debug, Default)]
pub struct GuideOut {
    /// Open the glossary at a term.
    pub term: Option<String>,
    /// A "Try it" view to load.
    pub load: Option<Document>,
    /// The depth changed and settings should be saved.
    pub settings_changed: bool,
    /// A "Try it" view could not be made (a message for the status bar).
    pub error: Option<String>,
}

/// The page about the document's type: the formula's own page for a
/// formula, the bundled page for anything else.
pub fn page_for_doc(doc: &Document) -> Option<Shown> {
    match &doc.source {
        Source::Formula { .. } => Some(Shown::Formula),
        Source::Builtin(t) => page_id(t.name),
        Source::Drawn(d) => page_id(d.type_name()),
    }
}

/// The bundled page about type `name`.
pub fn page_id(name: &str) -> Option<Shown> {
    field_guide()
        .page_for_type(name)
        .map(|p| Shown::Page(p.id.clone()))
}

/// The one-line summary of type `name`'s page, as plain text (the
/// Library's tooltip).
pub fn line_for_type(name: &str) -> Option<String> {
    field_guide().page_for_type(name).map(|p| plain(&p.line))
}

/// Demo text without its markup, for tooltips.
pub fn plain(s: &str) -> String {
    match ff_formats::demo::parse_text(s) {
        Ok(pieces) => ff_formats::demo::text_plain(&pieces),
        Err(_) => s.to_string(),
    }
}

/// The document a "Try it" button loads: the scene as the guide's scene
/// library has it, in Fractal Forge's own look unless the scene sets its
/// colors (drawn types keep the colors they are drawn with), then the
/// try's `look` on top.
pub fn try_doc(t: &GuideTry) -> Result<Document, String> {
    let guide = field_guide();
    let resolved = guide.scenes.resolve(&t.scene)?;
    let mut doc = scene::scene_doc(&guide.scenes, &t.scene)?;
    if resolved.drawn.is_none() && resolved.coloring == ParColoring::default() {
        let fresh = Document::default();
        doc.colors = fresh.colors;
        doc.palette = fresh.palette;
        doc.palette_name = fresh.palette_name;
        doc.gradient = fresh.gradient;
        doc.palette_map = None;
    }
    scene::apply_look(&mut doc, &t.look);
    Ok(doc)
}

impl FieldGuide {
    /// Opens the window at `page` (or as it was).
    pub fn show(&mut self, page: Option<Shown>) {
        self.open = true;
        if let Some(page) = page {
            self.go(page);
        }
    }

    /// Opens or closes the window.
    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    fn go(&mut self, page: Shown) {
        if self.shown.as_ref() != Some(&page) {
            if let Some(old) = self.shown.take() {
                self.back.push(old);
                if self.back.len() > 50 {
                    self.back.remove(0);
                }
            }
            self.shown = Some(page);
        }
        self.search.clear();
    }

    /// The pages the search finds, in list order.
    fn found(&self) -> Vec<&'static GuidePage> {
        let g = field_guide();
        if self.search.trim().is_empty() {
            g.pages.iter().collect()
        } else {
            g.search(&self.search)
        }
    }

    /// The window, when open.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        doc: &mut Document,
        settings: &mut Settings,
    ) -> GuideOut {
        let mut out = GuideOut::default();
        if !self.open {
            return out;
        }
        let mut open = true;
        egui::Window::new("Field guide")
            .open(&mut open)
            .default_size([760.0, 560.0])
            .min_width(520.0)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                anchors::record(ui.ctx(), "window:Field guide", ui.max_rect());
                let height = ui.available_height().max(260.0);
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(190.0);
                        self.list_ui(ui, doc, height);
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("guide-page")
                            .max_height(height)
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.page_ui(ui, doc, settings, &mut out));
                    });
                });
            });
        self.open = open;
        out
    }

    fn list_ui(&mut self, ui: &mut egui::Ui, doc: &Document, height: f32) {
        ui.horizontal(|ui| {
            ui.label("🔍");
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Find a page")
                    .desired_width(150.0),
            );
        });
        ui.add_space(4.0);
        let found = self.found();
        let searching = !self.search.trim().is_empty();
        if searching {
            if let Some(first) = found.first() {
                if !found
                    .iter()
                    .any(|p| Some(&Shown::Page(p.id.clone())) == self.shown.as_ref())
                {
                    self.shown = Some(Shown::Page(first.id.clone()));
                }
            }
        }
        let mut pick = None;
        egui::ScrollArea::vertical()
            .id_salt("guide-list")
            .max_height(height - 30.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if !searching {
                    if let Source::Formula { program, .. } = &doc.source {
                        heading(ui, "ON SCREEN");
                        let on = self.shown == Some(Shown::Formula);
                        if ui
                            .selectable_label(on, format!("ƒ {}", program.name))
                            .on_hover_text("The formula on screen: its source, explained")
                            .clicked()
                        {
                            pick = Some(Shown::Formula);
                        }
                        ui.add_space(6.0);
                    }
                }
                if found.is_empty() {
                    ui.label(RichText::new("No page matches").weak());
                }
                for (kind, title) in [(PageKind::Type, "FRACTALS"), (PageKind::Topic, "IDEAS")] {
                    let pages: Vec<&&GuidePage> = found.iter().filter(|p| p.kind == kind).collect();
                    if pages.is_empty() {
                        continue;
                    }
                    heading(ui, title);
                    for p in pages {
                        let shown = Shown::Page(p.id.clone());
                        let on = self.shown.as_ref() == Some(&shown);
                        if ui
                            .selectable_label(on, &p.title)
                            .on_hover_text(plain(&p.line))
                            .clicked()
                        {
                            pick = Some(shown);
                        }
                    }
                    ui.add_space(6.0);
                }
            });
        if let Some(p) = pick {
            let search = std::mem::take(&mut self.search);
            self.go(p);
            // Picking from a search keeps the search, so the list stays.
            self.search = search;
        }
    }

    fn page_ui(
        &mut self,
        ui: &mut egui::Ui,
        doc: &mut Document,
        settings: &mut Settings,
        out: &mut GuideOut,
    ) {
        let shown = self.shown.clone().or_else(|| {
            field_guide()
                .pages
                .first()
                .map(|p| Shown::Page(p.id.clone()))
        });
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!self.back.is_empty(), egui::Button::new("⬅ Back"))
                .on_hover_text("The page you were on before")
                .clicked()
            {
                if let Some(page) = self.back.pop() {
                    self.shown = Some(page);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for depth in Depth::ALL.into_iter().rev() {
                    let on = settings.explain_depth.depth() == depth;
                    if ui
                        .selectable_label(on, depth.label())
                        .on_hover_text(depth_help(depth))
                        .clicked()
                        && !on
                    {
                        settings.explain_depth = ExplainDepth::from_depth(depth);
                        out.settings_changed = true;
                    }
                }
                ui.label(RichText::new("Depth").weak());
            });
        });
        ui.separator();
        let depth = settings.explain_depth.depth();
        match shown {
            Some(Shown::Formula) => match FormulaPage::of(doc) {
                Some(page) => {
                    if let Some(next) = page.ui(ui, doc, out) {
                        self.go(next);
                    }
                }
                None => {
                    ui.label(
                        RichText::new(
                            "The formula's page shows while a formula from a .frm file is on \
                             screen.",
                        )
                        .weak(),
                    );
                }
            },
            Some(Shown::Page(id)) => {
                if let Some(page) = field_guide().page(&id) {
                    if let Some(next) = page_ui(ui, page, doc, depth, out) {
                        self.go(next);
                    }
                }
            }
            None => {}
        }
    }
}

/// A small heading.
fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(11.0).strong().weak());
}

/// A section heading on a page.
fn section(ui: &mut egui::Ui, text: &str) {
    ui.add_space(TEXT_SIZE * 0.9);
    ui.label(
        RichText::new(text.to_uppercase())
            .size(11.5)
            .strong()
            .weak(),
    );
    ui.add_space(2.0);
}

/// What each depth adds, for its tooltip.
fn depth_help(depth: Depth) -> &'static str {
    match depth {
        Depth::Plain => "Plain words, no formulas",
        Depth::More => "More background: names, how it works, what to look for",
        Depth::Math => "The mathematics behind it, with the terms mathematicians use",
    }
}

/// Shows demo text; a clicked glossary term goes to `out`.
fn text(ui: &mut egui::Ui, s: &str, out: &mut GuideOut) {
    let style = Style::panel(ui, TEXT_SIZE);
    if let Some(term) = rich::show(ui, s, &LiveValues::default(), &style) {
        out.term = Some(term);
    }
}

/// One bundled page. Returns another page to go to.
fn page_ui(
    ui: &mut egui::Ui,
    page: &GuidePage,
    doc: &mut Document,
    depth: Depth,
    out: &mut GuideOut,
) -> Option<Shown> {
    let mut next = None;
    ui.label(RichText::new(&page.title).size(20.0).strong());
    ui.add_space(4.0);
    let style = Style::panel(ui, TEXT_SIZE + 0.5);
    let line_style = Style {
        color: style.strong,
        ..style
    };
    if let Some(term) = rich::show(ui, &page.line, &LiveValues::default(), &line_style) {
        out.term = Some(term);
    }
    section(ui, page.rule_heading());
    for (i, t) in page.rule.texts(depth).into_iter().enumerate() {
        if i > 0 {
            ui.add_space(TEXT_SIZE * 0.4);
        }
        text(ui, t, out);
    }
    if depth == Depth::Plain && (page.rule.more.is_some() || page.rule.math.is_some()) {
        ui.label(
            RichText::new("More and Math, at the top, say more.")
                .small()
                .weak(),
        );
    }
    if let Some(params) = &page.params {
        section(ui, ff_formats::learn::guide::PARAMS);
        text(ui, params, out);
        ui.add_space(4.0);
        let on_screen = page_for_doc(doc) == Some(Shown::Page(page.id.clone()));
        if on_screen {
            ui.label(
                RichText::new("Change them here and watch the view:")
                    .small()
                    .weak(),
            );
            scrubbers(ui, doc);
        } else if !page.tries.is_empty() {
            ui.label(
                RichText::new("Load a view below to change them here and watch what happens.")
                    .small()
                    .weak(),
            );
        }
    }
    section(ui, ff_formats::learn::guide::HISTORY);
    text(ui, &page.history, out);
    section(ui, ff_formats::learn::guide::WORLD);
    text(ui, &page.world, out);
    if !page.related.is_empty() || !page.terms.is_empty() {
        section(ui, "See also");
        ui.horizontal_wrapped(|ui| {
            for id in &page.related {
                if let Some(other) = field_guide().page(id) {
                    if ui
                        .link(format!("📖 {}", other.title))
                        .on_hover_text(plain(&other.line))
                        .clicked()
                    {
                        next = Some(Shown::Page(id.clone()));
                    }
                }
            }
            for term in &page.terms {
                if ui
                    .link(term.as_str())
                    .on_hover_text("In the glossary")
                    .clicked()
                {
                    out.term = Some(term.clone());
                }
            }
        });
    }
    if !page.tries.is_empty() {
        section(ui, "Try it");
        ui.horizontal_wrapped(|ui| {
            for t in &page.tries {
                let r = ui
                    .button(format!("▶ {}", t.title))
                    .on_hover_text("Load this view (Undo goes back)");
                anchors::record(ui.ctx(), format!("guide:try:{}", t.title), r.rect);
                if r.clicked() {
                    match try_doc(t) {
                        Ok(d) => out.load = Some(d),
                        Err(e) => out.error = Some(e),
                    }
                }
            }
        });
    }
    if !page.links.is_empty() {
        section(ui, "Read more");
        for link in &page.links {
            ui.hyperlink_to(format!("{} ↗", link.title), &link.url)
                .on_hover_text(format!("Opens in your browser: {}", link.url));
        }
    }
    next
}

/// Scrubbers for the parameters of the type on screen.
pub fn scrubbers(ui: &mut egui::Ui, doc: &mut Document) {
    if let Some(drawn) = doc.drawn().cloned() {
        let mut p = doc.drawn_params();
        let before = p;
        egui::Grid::new("guide-drawn-params")
            .num_columns(2)
            .spacing([8.0, 4.0])
            .show(ui, |ui| match &drawn {
                Drawn::LSystem { .. } => {
                    let mut order = Drawn::order(p);
                    scrub_label(ui, "Order", &mut order, 0.05, 0..=30);
                    ui.add(egui::DragValue::new(&mut order).speed(0.05).range(0..=30));
                    p[0] = f64::from(order);
                    ui.end_row();
                }
                Drawn::Ifs { .. } => {
                    let mut by_map = p[0] == 1.0;
                    ui.label("Color");
                    ui.checkbox(&mut by_map, "By map");
                    p[0] = if by_map { 1.0 } else { 0.0 };
                    ui.end_row();
                }
                Drawn::Attractor(t) => {
                    for (i, label) in t.params.iter().enumerate() {
                        if label.is_empty() {
                            continue;
                        }
                        scrub_label(ui, label, &mut p[i], 0.001, -1e6..=1e6);
                        ui.add(
                            egui::DragValue::new(&mut p[i])
                                .speed(0.001)
                                .max_decimals(12),
                        );
                        ui.end_row();
                    }
                }
            });
        if p != before {
            doc.set_drawn_params(p);
            if matches!(drawn, Drawn::LSystem { .. }) {
                doc.refit_drawn();
            }
        }
        return;
    }
    let labels: Vec<(usize, String)> = match doc.builtin() {
        Some(t) => (0..6)
            .filter(|&i| !t.params[i].is_empty())
            .map(|i| (i, t.params[i].to_string()))
            .collect(),
        None => {
            let program = doc.program();
            let used = [Predef::P1, Predef::P2, Predef::P3, Predef::P4, Predef::P5];
            (0..10)
                .filter(|i| program.predef(used[i / 2]).is_some())
                .map(|i| {
                    (
                        i,
                        format!("p{} ({})", i / 2 + 1, if i % 2 == 0 { "re" } else { "im" }),
                    )
                })
                .collect()
        }
    };
    egui::Grid::new("guide-params")
        .num_columns(2)
        .spacing([8.0, 4.0])
        .show(ui, |ui| {
            for (i, label) in labels {
                let c = &mut doc.params.p[i / 2];
                let v = if i % 2 == 0 { &mut c.re } else { &mut c.im };
                scrub_label(ui, &label, v, 0.001, -1e6..=1e6);
                ui.add(egui::DragValue::new(v).speed(0.001).max_decimals(12));
                ui.end_row();
            }
            for slot in 0..doc.fn_count().min(4) {
                ui.label(format!("fn{}", slot + 1));
                let current = doc.params.fns[slot];
                egui::ComboBox::from_id_salt(("guide-fn", slot))
                    .selected_text(current.name())
                    .show_ui(ui, |ui| {
                        for f in Func::FN_CHOICES {
                            ui.selectable_value(&mut doc.params.fns[slot], f, f.name());
                        }
                    });
                ui.end_row();
            }
            scrub_label(
                ui,
                "Max iterations",
                &mut doc.base_max_iter,
                5.0,
                2..=10_000_000,
            );
            ui.add(
                egui::DragValue::new(&mut doc.base_max_iter)
                    .speed(5.0)
                    .range(2..=10_000_000),
            );
            ui.end_row();
        });
}

/// What a line of a formula does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineRole {
    /// The header, the closing brace, a blank or a comment.
    Other,
    /// Before the `:`: runs once for each pixel.
    Start,
    /// After it: runs every step.
    Step,
    /// The last statement: the orbit goes on while it is true.
    Test,
}

impl LineRole {
    /// What the role means, for its note.
    pub fn note(self) -> &'static str {
        match self {
            LineRole::Other => "",
            LineRole::Start => "start: runs once for each pixel",
            LineRole::Step => "every step",
            LineRole::Test => "the test: the orbit goes on while this is true (not 0)",
        }
    }
}

/// The page made from the formula on screen: its source, each line with
/// what it does, the comments that came with it and what it uses.
#[derive(Clone, Debug, PartialEq)]
pub struct FormulaPage {
    /// The formula's name.
    pub name: String,
    /// The file it came from.
    pub file: String,
    /// Each line of the definition with its role.
    pub lines: Vec<(String, LineRole)>,
    /// Its comments, without the `;`.
    pub comments: Vec<String>,
    /// The parameters it reads (`p1`..`p5`).
    pub params: Vec<&'static str>,
    /// How many `fn` slots it uses.
    pub fns: usize,
    /// Whether it uses the bailout test of the Parameters tab.
    pub bailtest: bool,
}

impl FormulaPage {
    /// The page for the document's formula, if it shows one.
    pub fn of(doc: &Document) -> Option<FormulaPage> {
        let Source::Formula {
            program,
            file,
            definition,
        } = &doc.source
        else {
            return None;
        };
        let mut page = Self::from_source(&program.name, file, definition);
        let used = [
            (Predef::P1, "p1"),
            (Predef::P2, "p2"),
            (Predef::P3, "p3"),
            (Predef::P4, "p4"),
            (Predef::P5, "p5"),
        ];
        page.params = used
            .iter()
            .filter(|(p, _)| program.predef(*p).is_some())
            .map(|(_, n)| *n)
            .collect();
        page.fns = usize::from(program.fn_slots);
        page.bailtest = program.uses_bailtest();
        Some(page)
    }

    /// The page's text parts from a definition as written.
    pub fn from_source(name: &str, file: &str, definition: &str) -> FormulaPage {
        let mut lines = Vec::new();
        let mut comments = Vec::new();
        // Where the body starts and ends: after the first `{`, before the
        // last `}`.
        let mut depth = 0usize;
        let mut seen_colon = false;
        let mut has_colon = false;
        let mut body_lines: Vec<usize> = Vec::new();
        for (i, raw) in definition.lines().enumerate() {
            let code = raw.split(';').next().unwrap_or("");
            if let Some(c) = raw.split_once(';').map(|(_, c)| c.trim()) {
                if !c.is_empty() {
                    comments.push(c.to_string());
                }
            }
            let inside = depth > 0;
            let mut role = if inside {
                LineRole::Step
            } else {
                LineRole::Other
            };
            for ch in code.chars() {
                match ch {
                    '{' => {
                        depth += 1;
                        role = LineRole::Other;
                    }
                    '}' => depth = depth.saturating_sub(1),
                    ':' if depth > 0 => has_colon = true,
                    _ => {}
                }
            }
            // The code on the line, without the brace that ends the body.
            let work = if inside && depth == 0 {
                code.rsplit_once('}').map_or(code, |(before, _)| before)
            } else {
                code
            };
            if role == LineRole::Step && work.trim().is_empty() && depth == 0 {
                role = LineRole::Other;
            }
            lines.push((raw.trim_end().to_string(), role));
            if role == LineRole::Step && !work.trim().is_empty() {
                body_lines.push(i);
            }
        }
        // Lines up to the one with the `:` are the start; with no `:`
        // everything runs every step.
        if has_colon {
            for &i in &body_lines {
                if seen_colon {
                    break;
                }
                let (text, role) = &mut lines[i];
                *role = LineRole::Start;
                let code = text.split(';').next().unwrap_or("");
                if let Some((before, after)) = code.split_once(':') {
                    seen_colon = true;
                    if before.trim().is_empty() && !after.trim().is_empty() {
                        *role = LineRole::Step;
                    }
                }
            }
        }
        // The last line that runs every step is the test, unless it closes
        // an `if` block (then the last value worked out decides).
        if let Some(&last) = body_lines.last() {
            let (text, role) = &mut lines[last];
            let word = text
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if *role == LineRole::Step && !["endif", "else"].contains(&word.as_str()) {
                *role = LineRole::Test;
            }
        }
        FormulaPage {
            name: name.to_string(),
            file: file.to_string(),
            lines,
            comments,
            params: Vec::new(),
            fns: 0,
            bailtest: false,
        }
    }

    /// The page. Returns another page to go to.
    fn ui(&self, ui: &mut egui::Ui, doc: &mut Document, out: &mut GuideOut) -> Option<Shown> {
        let mut next = None;
        ui.label(RichText::new(&self.name).size(20.0).strong());
        ui.add_space(4.0);
        let line = self
            .comments
            .first()
            .cloned()
            .unwrap_or_else(|| format!("A formula from {}.", self.file_name()));
        ui.label(RichText::new(line).size(TEXT_SIZE + 0.5).strong());
        section(ui, ff_formats::learn::guide::RULE);
        text(
            ui,
            "Each pixel runs this formula. The lines before the colon set the start once; \
             the rest runs every step, and the last value decides whether the orbit goes on \
             (anything but 0 means go on).",
            out,
        );
        ui.add_space(4.0);
        egui::Frame::group(ui.style()).show(ui, |ui| {
            egui::Grid::new("guide-formula")
                .num_columns(2)
                .spacing([14.0, 2.0])
                .show(ui, |ui| {
                    for (line, role) in &self.lines {
                        ui.label(RichText::new(line).monospace());
                        ui.label(RichText::new(role.note()).small().weak());
                        ui.end_row();
                    }
                });
        });
        section(ui, ff_formats::learn::guide::PARAMS);
        let mut uses: Vec<String> = self.params.iter().map(|p| format!("`{p}`")).collect();
        uses.extend((1..=self.fns).map(|i| format!("`fn{i}`")));
        let mut said = if uses.is_empty() {
            "It reads no parameters, so there is nothing to change here.".to_string()
        } else {
            format!(
                "It reads {}. Change them here and watch the view:",
                uses.join(", ")
            )
        };
        if self.bailtest {
            said.push_str(" (It also uses the Bailout setting, on the Parameters tab.)");
        }
        text(ui, &said, out);
        scrubbers(ui, doc);
        section(ui, ff_formats::learn::guide::HISTORY);
        let from = format!("It comes from **{}**.", self.file_name());
        text(ui, &from, out);
        if self.comments.len() > 1 {
            ui.add_space(4.0);
            for c in &self.comments[1..] {
                ui.label(RichText::new(c).italics());
            }
        }
        section(ui, "See also");
        if ui.link("📖 Formulas: how a .frm file works").clicked() {
            next = Some(Shown::Page("formulas".into()));
        }
        next
    }

    fn file_name(&self) -> &str {
        if self.file.is_empty() {
            "a formula file"
        } else {
            std::path::Path::new(&self.file)
                .file_name()
                .and_then(|f| f.to_str())
                .unwrap_or(&self.file)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formula_lines_are_told_apart() {
        let def = "Forge3 { ; a cubic\n  c = pixel, z = 0.6:\n  z = z*z*z + c*fn1(z),\n  |z| <= 16 ; stay small\n}";
        let page = FormulaPage::from_source("Forge3", "showcase.par", def);
        let roles: Vec<LineRole> = page.lines.iter().map(|(_, r)| *r).collect();
        assert_eq!(
            roles,
            [
                LineRole::Other,
                LineRole::Start,
                LineRole::Step,
                LineRole::Test,
                LineRole::Other
            ]
        );
        assert_eq!(page.comments, ["a cubic", "stay small"]);

        // No colon: every line runs every step; an if block's end is not
        // the test.
        let def = "Two {\n z = z*z + pixel\n if (real(z) > 1)\n  z = 0\n endif\n}";
        let page = FormulaPage::from_source("Two", "", def);
        let roles: Vec<LineRole> = page.lines.iter().map(|(_, r)| *r).collect();
        assert_eq!(
            roles,
            [
                LineRole::Other,
                LineRole::Step,
                LineRole::Step,
                LineRole::Step,
                LineRole::Step,
                LineRole::Other
            ]
        );
        // The colon on a line of its own.
        let def = "Three {\n z = pixel\n :\n z = z*z\n |z| < 4\n}";
        let page = FormulaPage::from_source("Three", "", def);
        let roles: Vec<LineRole> = page.lines.iter().map(|(_, r)| *r).collect();
        assert_eq!(
            roles,
            [
                LineRole::Other,
                LineRole::Start,
                LineRole::Start,
                LineRole::Step,
                LineRole::Test,
                LineRole::Other
            ]
        );
    }

    #[test]
    fn every_try_loads() {
        for page in &field_guide().pages {
            for t in &page.tries {
                let doc = try_doc(t).unwrap_or_else(|e| panic!("{}: {e}", page.id));
                if let Some(mode) = &t.look.mode {
                    assert_eq!(doc.colors.mode.key(), mode, "{} {}", page.id, t.title);
                }
                // A try shows the page's own type.
                let shown = page_for_doc(&doc);
                assert!(
                    shown == Some(Shown::Page(page.id.clone()))
                        || page.kind == PageKind::Topic
                        || matches!(doc.source, Source::Formula { .. }),
                    "{} `{}` shows {shown:?}",
                    page.id,
                    t.title
                );
            }
        }
    }

    #[test]
    fn about_this_type_finds_a_page_for_every_type() {
        for t in ff_formula::BUILTIN_TYPES {
            assert!(page_id(t.name).is_some(), "{}", t.name);
            assert!(line_for_type(t.name).is_some(), "{}", t.name);
        }
        // Every drawn type: the attractors, L-systems and both kinds of IFS.
        let drawn = ff_core::attractor::ATTRACTOR_TYPES
            .iter()
            .map(|t| t.name)
            .chain(["lsystem", "ifs", "ifs3d"]);
        for name in drawn {
            assert!(page_id(name).is_some(), "{name}");
            assert!(line_for_type(name).is_some(), "{name}");
        }
        let mut doc = Document::default();
        assert_eq!(page_for_doc(&doc), Some(Shown::Page("mandelbrot".into())));
        doc.set_drawn(Drawn::Attractor(
            ff_core::attractor::find("lorenz").expect("lorenz"),
        ));
        assert!(matches!(page_for_doc(&doc), Some(Shown::Page(_))));
    }

    #[test]
    fn the_window_goes_back() {
        let mut g = FieldGuide::default();
        g.show(Some(Shown::Page("mandelbrot".into())));
        g.show(Some(Shown::Page("julia".into())));
        g.show(Some(Shown::Page("julia".into())));
        assert_eq!(g.back, [Shown::Page("mandelbrot".into())]);
        assert!(g.open);
    }
}
