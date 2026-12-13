// SPDX-License-Identifier: GPL-3.0-or-later

//! Scenes and looks: turning a demo's `load` and `look` into a document.

use ff_color::{Blend, ColorMode, Gradient, Palette};
use ff_formats::demo::{Look, SceneLibrary};

use crate::document::{Document, GRADIENT_ENTRIES};

/// Fractint's own palette, by the name demos use for it.
pub const VGA: &str = "Fractint VGA";

/// The document scene `name` shows: the entry resolved like a Library
/// pick, starting from the default document so that a demo looks the same
/// whatever the user had open.
pub fn scene_doc(scenes: &SceneLibrary, name: &str) -> Result<Document, String> {
    let resolved = scenes.resolve(name)?;
    let mut doc = Document::default();
    doc.apply_resolved(&resolved);
    if let Some(entry) = scenes.par.find(name) {
        doc.loaded_from(entry, &entry.view(), None);
    }
    doc.sync_precise_center();
    Ok(doc)
}

/// The palette preset `name` (see `ff_formats::demo::PRESET_NAMES`), with
/// the gradient it was baked from.
pub fn preset(name: &str) -> Option<(Palette, Option<Gradient>)> {
    if name == VGA {
        return Some((Palette::vga(), None));
    }
    Gradient::presets()
        .into_iter()
        .find(|(n, _)| *n == name)
        .map(|(_, g)| (Palette::from_gradient(&g, GRADIENT_ENTRIES), Some(g)))
}

/// Uses palette preset `name`; false if there is no such preset.
pub fn use_preset(doc: &mut Document, name: &str) -> bool {
    match preset(name) {
        Some((palette, Some(gradient))) => {
            doc.set_gradient(name, gradient, palette.len());
            true
        }
        Some((palette, None)) => {
            doc.set_palette(name, palette);
            true
        }
        None => false,
    }
}

/// Uses a blend of presets `a` and `b`, `u` (0 to 1) of the way to `b`.
/// The blend is perceptual (OKLab), entry by entry at the larger size.
pub fn blend_presets(doc: &mut Document, a: &str, b: &str, u: f64) {
    if u <= 0.0 || a == b {
        use_preset(doc, a);
        return;
    }
    if u >= 1.0 {
        use_preset(doc, b);
        return;
    }
    let (Some((pa, _)), Some((pb, _))) = (preset(a), preset(b)) else {
        return;
    };
    let n = pa.len().max(pb.len());
    let (pa, pb) = (pa.resized(n), pb.resized(n));
    let colors = (0..n)
        .map(|i| Blend::Oklab.mix(pa.get(i), pb.get(i), u as f32))
        .collect();
    doc.set_palette(&format!("{a} to {b}"), Palette::new(colors));
}

/// Applies a step's `look` on top of the document.
pub fn apply_look(doc: &mut Document, look: &Look) {
    let c = &mut doc.colors;
    if let Some(mode) = look.mode.as_deref().and_then(ColorMode::from_key) {
        c.mode = mode;
    }
    if let Some(v) = look.density {
        c.density = v;
    }
    if let Some(v) = look.offset {
        c.offset = v;
    }
    if let Some(v) = look.inside_color {
        c.inside_color = v.map(|x| x.clamp(0.0, 1.0));
    }
    if let Some(v) = look.edge_shading {
        c.edge_shading = v;
    }
    if let Some(name) = &look.palette {
        use_preset(doc, name);
    }
    if let Some(n) = look.max_iter {
        doc.base_max_iter = n.clamp(2, 10_000_000);
        doc.params.max_iter = doc.base_max_iter;
    }
    if let Some(auto) = look.auto_max_iter {
        doc.auto_max_iter = auto;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_demo_palette_name_is_a_preset() {
        for name in ff_formats::demo::PRESET_NAMES {
            assert!(preset(name).is_some(), "{name} is not a palette preset");
        }
        // And every preset the app offers can be named.
        for (name, _) in Gradient::presets() {
            assert!(ff_formats::demo::PRESET_NAMES.contains(&name), "{name}");
        }
    }

    #[test]
    fn every_demo_mode_key_is_a_coloring_mode() {
        let keys: Vec<&str> = ColorMode::ALL.iter().map(|m| m.key()).collect();
        assert_eq!(keys, ff_formats::demo::MODE_KEYS);
    }

    #[test]
    fn looks_and_blends_apply() {
        let mut doc = Document::default();
        apply_look(
            &mut doc,
            &Look {
                mode: Some("distance".into()),
                density: Some(2.0),
                palette: Some("Ice".into()),
                max_iter: Some(900),
                auto_max_iter: Some(false),
                ..Look::default()
            },
        );
        assert_eq!(doc.colors.mode, ColorMode::Distance);
        assert_eq!(doc.colors.density, 2.0);
        assert_eq!(doc.palette_name, "Ice");
        assert_eq!(doc.max_iter(), 900);
        blend_presets(&mut doc, "Ice", "Ember", 0.5);
        assert_eq!(doc.palette_name, "Ice to Ember");
        let (ice, _) = preset("Ice").unwrap();
        assert_ne!(doc.palette, ice);
        blend_presets(&mut doc, "Ice", "Ember", 1.0);
        assert_eq!(doc.palette_name, "Ember");
    }
}
