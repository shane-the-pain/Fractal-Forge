// SPDX-License-Identifier: GPL-3.0-or-later

//! The undo history: every view (and every change of type, parameters or
//! colors) that stays put for a moment becomes an entry, with a thumbnail
//! once its image is finished. Undo and Redo walk the entries; the History
//! list in the Library jumps to any of them.

use std::time::{Duration, Instant};

use eframe::egui;

use crate::document::Document;

/// How long a change must stay before it becomes a history entry, so that a
/// drag or a scroll gesture makes one entry instead of hundreds.
pub const SETTLE: Duration = Duration::from_millis(400);

/// Thumbnail size (longest side, in pixels).
pub const THUMB_SIZE: u32 = 112;

/// One state of the document.
#[derive(Clone)]
pub struct Entry {
    /// Unique within the session (for thumbnails arriving later).
    pub id: u64,
    /// The document as it was.
    pub doc: Document,
    /// What it shows, for the list.
    pub label: String,
    /// Its image, once rendered.
    pub thumbnail: Option<egui::TextureHandle>,
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entry")
            .field("id", &self.id)
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

/// The undo history. It clones whole (thumbnails are shared handles), so
/// a demo can put it back exactly as it was.
#[derive(Clone, Debug)]
pub struct History {
    entries: Vec<Entry>,
    /// The entry the document is at (or was last at).
    index: usize,
    /// A change not settled yet, and when it was last seen to change.
    pending: Option<(Document, Instant)>,
    next_id: u64,
    /// Most entries kept.
    pub limit: usize,
}

/// A short description of a document for the History list.
pub fn label(doc: &Document) -> String {
    format!("{} · 10^{:.1}", name(doc), doc.view.mag_exponent())
}

/// The entry, type or formula a document shows.
fn name(doc: &Document) -> String {
    match &doc.origin {
        Some(o) => o.name.clone(),
        None => match doc.builtin() {
            Some(t) => t.name.to_string(),
            None => doc.title(),
        },
    }
}

/// The label of `doc` after `prev`: where only its colors changed, it says
/// so, rather than repeat the place.
fn change_label(prev: &Document, doc: &Document) -> String {
    let mut same_place = prev.clone();
    same_place.colors = doc.colors;
    same_place.palette = doc.palette.clone();
    same_place.base_max_iter = doc.base_max_iter;
    same_place.auto_max_iter = doc.auto_max_iter;
    if same_place.differs_from(doc) {
        label(doc)
    } else if prev.palette != doc.palette {
        format!("{} · palette {}", name(doc), doc.palette_name)
    } else if prev.colors.mode != doc.colors.mode {
        format!("{} · {}", name(doc), doc.colors.mode.label())
    } else if prev.colors != doc.colors {
        format!("{} · coloring", name(doc))
    } else {
        format!("{} · iterations", name(doc))
    }
}

impl History {
    /// A history starting at `doc`.
    pub fn new(doc: &Document) -> Self {
        Self {
            entries: vec![Entry {
                id: 0,
                doc: doc.clone(),
                label: label(doc),
                thumbnail: None,
            }],
            index: 0,
            pending: None,
            next_id: 1,
            limit: 200,
        }
    }

    /// The entries, oldest first.
    #[cfg(test)]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Everything that makes this history what it is, as text, so tests
    /// can tell whether two histories are the same.
    #[cfg(test)]
    pub fn fingerprint(&self) -> String {
        let entries: Vec<String> = self
            .entries
            .iter()
            .map(|e| format!("{}:{}:{:?}", e.id, e.label, e.doc))
            .collect();
        format!(
            "{entries:?} at {} pending {:?} next {} limit {}",
            self.index,
            self.pending.as_ref().map(|(d, t)| (format!("{d:?}"), *t)),
            self.next_id,
            self.limit
        )
    }

    /// Notes the document as it is at `now`; a change that has stayed for
    /// [`SETTLE`] becomes a new entry (dropping any redo entries). Returns
    /// true if an entry was added.
    pub fn observe(&mut self, doc: &Document, now: Instant) -> bool {
        if !doc.differs_from(&self.entries[self.index].doc) {
            self.pending = None;
            return false;
        }
        match &mut self.pending {
            Some((d, since)) if !doc.differs_from(d) => {
                if now.duration_since(*since) >= SETTLE {
                    self.commit(doc);
                    return true;
                }
            }
            _ => self.pending = Some((doc.clone(), now)),
        }
        false
    }

    /// Whether a change is waiting to settle.
    pub fn unsettled(&self) -> bool {
        self.pending.is_some()
    }

    /// Adds `doc` as the newest entry now.
    pub fn commit(&mut self, doc: &Document) {
        self.pending = None;
        if !doc.differs_from(&self.entries[self.index].doc) {
            return;
        }
        let label = change_label(&self.entries[self.index].doc, doc);
        self.entries.truncate(self.index + 1);
        self.entries.push(Entry {
            id: self.next_id,
            doc: doc.clone(),
            label,
            thumbnail: None,
        });
        self.next_id += 1;
        if self.entries.len() > self.limit {
            let extra = self.entries.len() - self.limit;
            self.entries.drain(..extra);
        }
        self.index = self.entries.len() - 1;
    }

    /// Whether Undo has somewhere to go.
    pub fn can_undo(&self, doc: &Document) -> bool {
        self.index > 0 || doc.differs_from(&self.entries[self.index].doc)
    }

    /// Whether Redo has somewhere to go.
    pub fn can_redo(&self) -> bool {
        self.index + 1 < self.entries.len()
    }

    /// Goes back one entry. A change not yet settled is kept as an entry
    /// first, so Redo can bring it back.
    pub fn undo(&mut self, doc: &mut Document) {
        if doc.differs_from(&self.entries[self.index].doc) {
            self.commit(doc);
        }
        if self.index > 0 {
            self.go_to(self.index - 1, doc);
        }
    }

    /// Goes forward one entry.
    pub fn redo(&mut self, doc: &mut Document) {
        if self.can_redo() {
            self.go_to(self.index + 1, doc);
        }
    }

    /// Shows entry `i`. Color cycling keeps its position.
    pub fn go_to(&mut self, i: usize, doc: &mut Document) {
        let Some(entry) = self.entries.get(i) else {
            return;
        };
        let cycle = doc.colors.cycle;
        let precision = doc.precision;
        *doc = entry.doc.clone();
        doc.colors.cycle = cycle;
        doc.precision = precision;
        self.index = i;
        self.pending = None;
    }

    /// The id of the current entry if it has no thumbnail yet and `doc` still
    /// shows it.
    pub fn wants_thumbnail(&self, doc: &Document) -> Option<u64> {
        let e = &self.entries[self.index];
        (e.thumbnail.is_none() && !doc.differs_from(&e.doc)).then_some(e.id)
    }

    /// Stores a thumbnail for entry `id`, if it is still there.
    pub fn set_thumbnail(&mut self, ctx: &egui::Context, id: u64, image: egui::ColorImage) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            e.thumbnail = Some(ctx.load_texture(
                format!("history-{id}"),
                image,
                egui::TextureOptions::LINEAR,
            ));
        }
    }

    /// The History section of the Library: newest first. Returns the entry
    /// the user picked.
    pub fn ui(&self, ui: &mut egui::Ui) -> Option<usize> {
        let mut picked = None;
        for (i, e) in self.entries.iter().enumerate().rev() {
            let current = i == self.index;
            ui.horizontal(|ui| {
                let size = egui::vec2(56.0, 36.0);
                match &e.thumbnail {
                    Some(t) => {
                        let r = ui.add(
                            egui::Image::new(t)
                                .fit_to_exact_size(size)
                                .sense(egui::Sense::click()),
                        );
                        if r.clicked() {
                            picked = Some(i);
                        }
                    }
                    None => {
                        let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
                        ui.painter()
                            .rect_filled(rect, 2.0, ui.visuals().faint_bg_color);
                        if r.clicked() {
                            picked = Some(i);
                        }
                    }
                }
                if ui.selectable_label(current, &e.label).clicked() {
                    picked = Some(i);
                }
            });
        }
        picked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(doc: &Document, re: f64) -> Document {
        let mut d = doc.clone();
        d.view.center.re = re;
        d.sync_precise_center();
        d
    }

    #[test]
    fn labels_say_what_changed() {
        let start = Document::default();
        let moved = moved(&start, -0.3);
        assert_eq!(change_label(&start, &moved), label(&moved));
        let mut recolored = start.clone();
        recolored.colors.mode = ff_color::ColorMode::Distance;
        assert_eq!(
            change_label(&start, &recolored),
            "mandel · Distance estimate"
        );
        let mut repainted = start.clone();
        repainted.set_palette("VGA", ff_color::Palette::vga());
        assert_eq!(change_label(&start, &repainted), "mandel · palette VGA");
    }

    #[test]
    fn settled_changes_become_entries_and_undo_redo_walk_them() {
        let start = Document::default();
        let mut h = History::new(&start);
        let t0 = Instant::now();
        // A drag: many changes in a row make one entry once they settle.
        let mut doc = moved(&start, -0.4);
        assert!(!h.observe(&doc, t0));
        doc = moved(&start, -0.3);
        assert!(!h.observe(&doc, t0 + Duration::from_millis(100)));
        assert!(!h.observe(&doc, t0 + Duration::from_millis(300)));
        assert!(h.observe(&doc, t0 + Duration::from_millis(600)));
        assert_eq!(h.entries().len(), 2);
        // Cycling colors is not a change.
        doc.colors.cycle += 10.0;
        assert!(!h.observe(&doc, t0 + Duration::from_secs(2)));
        assert!(!h.unsettled());

        h.undo(&mut doc);
        assert_eq!(doc.view.center.re, start.view.center.re);
        assert_eq!(doc.colors.cycle, 10.0, "cycling keeps its place");
        assert!(h.can_redo());
        h.redo(&mut doc);
        assert_eq!(doc.view.center.re, -0.3);
    }

    #[test]
    fn undo_keeps_an_unsettled_change_for_redo() {
        let start = Document::default();
        let mut h = History::new(&start);
        let mut doc = moved(&start, 0.25);
        h.observe(&doc, Instant::now());
        assert!(h.can_undo(&doc));
        h.undo(&mut doc);
        assert_eq!(doc.view.center.re, start.view.center.re);
        h.redo(&mut doc);
        assert_eq!(doc.view.center.re, 0.25);
    }

    #[test]
    fn a_new_change_drops_the_redo_entries_and_the_limit_holds() {
        let start = Document::default();
        let mut h = History::new(&start);
        h.limit = 3;
        let mut doc = start.clone();
        for re in [0.1, 0.2, 0.3] {
            doc = moved(&doc, re);
            h.commit(&doc);
        }
        assert_eq!(h.entries().len(), 3);
        h.undo(&mut doc);
        h.undo(&mut doc);
        assert_eq!(doc.view.center.re, 0.1);
        doc = moved(&doc, 0.9);
        h.commit(&doc);
        assert!(!h.can_redo());
        let res: Vec<f64> = h.entries().iter().map(|e| e.doc.view.center.re).collect();
        assert_eq!(res, vec![0.1, 0.9]);
    }
}
