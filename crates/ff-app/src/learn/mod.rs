// SPDX-License-Identifier: GPL-3.0-or-later

//! Learning features (SPEC.md M9, `docs/specs/learn.md`).
//!
//! - The **Explain panel** ("What am I looking at?"): a docked panel that
//!   says in words what is on screen, at three depths, chosen and filled
//!   from facts the engine works out about the view
//!   ([`ff_core::explain`]), with the text from
//!   [`ff_formats::learn`]. It follows the document, not the pointer, and
//!   changes only once the view has settled.
//! - The **glossary**: every `[[term]]` in learning and demo text shows its
//!   one-line definition on hover and opens the glossary window on click.
//! - **Where c lives**: beside a Julia set, the Mandelbrot set with `c`
//!   marked; dragging the marker moves `c`.
//! - **Labels for the parts of the set**: the main cardioid and the
//!   period-2 disk outlined, and the bulbs labeled with their periods.
//! - The **Field guide**: a page for each type or family of types, with
//!   "Try it" views ([`guide`]).

pub(crate) mod cmap;
mod explain;
mod glossary;
pub mod guide;
mod panel;
pub mod parts;
pub mod probe;
pub mod probe_view;
pub mod subject;
#[cfg(test)]
mod tests;

pub use cmap::{map_doc, CMap};
pub use explain::{Explain, Shown, MAX_BLOCKS};
pub use glossary::GlossaryWindow;
pub use guide::FieldGuide;
pub use panel::{panel_ui, Panel, PanelOut, FACT_TERMS};
pub use subject::subject;

/// The learning features' state in the app.
#[derive(Debug, Default)]
pub struct Learn {
    /// The Explain panel's text and when it last changed.
    pub explain: Explain,
    /// The glossary window.
    pub glossary: GlossaryWindow,
    /// The Field guide window.
    pub guide: FieldGuide,
    /// The "Where c lives" map's renderer, made when first needed (none
    /// without a GPU).
    pub cmap: Option<CMap>,
}
