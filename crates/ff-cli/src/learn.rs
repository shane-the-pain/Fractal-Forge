// SPDX-License-Identifier: GPL-3.0-or-later

//! `ff-cli learn`: the learning content without a window. It checks the
//! bundled Explain blocks, glossary and Field guide, and renders the Field
//! guide's "Try it" views as stills.
//!
//! A still is made from the app's own [`try_doc`] by the stage renderer the
//! Showcase stills use, so it is the view the button loads.

use ff_app::demo::picture::{Layer, Picture, FULL};
use ff_app::demo::stage::StageRenderer;
use ff_app::document::Document;
use ff_app::learn::guide::try_doc;
use ff_formats::learn::{self, GuideTry};
use ff_render::GpuContext;

/// One "Try it" view of the Field guide.
#[derive(Clone, Debug)]
pub struct TryView {
    /// The page's id.
    pub page: String,
    /// Its place among the page's tries, from 1.
    pub number: usize,
    /// The try itself.
    pub view: GuideTry,
}

/// Every "Try it" view of the bundled Field guide, page by page; with
/// `page`, only that page's (an error if there is no such page).
pub fn try_views(page: Option<&str>) -> Result<Vec<TryView>, String> {
    let guide = learn::field_guide();
    if let Some(id) = page {
        if guide.page(id).is_none() {
            return Err(format!("the Field guide has no page called `{id}`"));
        }
    }
    Ok(guide
        .pages
        .iter()
        .filter(|p| page.is_none_or(|id| p.id == id))
        .flat_map(|p| {
            p.tries.iter().enumerate().map(|(i, t)| TryView {
                page: p.id.clone(),
                number: i + 1,
                view: t.clone(),
            })
        })
        .collect())
}

/// A still's file name: the page, the try's number and its title, such as
/// `mandelbrot-1-the-whole-set.png`.
pub fn still_name(view: &TryView) -> String {
    let mut slug = String::new();
    for c in view.view.title.to_lowercase().chars() {
        let plain = match c {
            'á' | 'à' | 'â' | 'ä' => "a",
            'é' | 'è' | 'ê' | 'ë' => "e",
            'í' | 'ì' | 'î' | 'ï' => "i",
            'ó' | 'ò' | 'ô' | 'ö' => "o",
            'ú' | 'ù' | 'û' | 'ü' => "u",
            'ń' | 'ñ' => "n",
            'ś' => "s",
            'ł' => "l",
            'λ' => "lambda",
            // A power after a number stays apart from it: 10⁴ is "10-4",
            // while z² is "z2".
            '²' | '³' | '⁴' => {
                if slug.ends_with(|d: char| d.is_ascii_digit()) {
                    slug.push('-');
                }
                slug.push(match c {
                    '²' => '2',
                    '³' => '3',
                    _ => '4',
                });
                continue;
            }
            // Apostrophes join words: "Barnsley's" is "barnsleys".
            '\'' | '’' => continue,
            c if c.is_ascii_alphanumeric() => {
                slug.push(c);
                continue;
            }
            _ => "",
        };
        if !plain.is_empty() {
            slug.push_str(plain);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    format!(
        "{}-{}-{}.png",
        view.page,
        view.number,
        slug.trim_end_matches('-')
    )
}

/// Problems in the bundled learning content, one line each, as
/// `file:line:column: message`. None for a good build.
pub fn check() -> Vec<String> {
    learn::bundled()
        .errors
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// Renders "Try it" views on a headless GPU.
#[derive(Debug)]
pub struct TryStills {
    gpu: GpuContext,
    stage: StageRenderer,
}

impl TryStills {
    /// A renderer on `gpu`.
    pub fn new(gpu: GpuContext) -> Self {
        let stage = StageRenderer::new(&gpu.device, &gpu.queue);
        Self { gpu, stage }
    }

    /// The GPU, as "adapter · backend".
    pub fn adapter(&self) -> String {
        self.gpu.summary()
    }

    /// The view `t` loads, `size` pixels, as 8-bit sRGB RGBA rows.
    pub fn render(&mut self, t: &GuideTry, size: [u32; 2]) -> Result<Vec<u8>, String> {
        self.render_doc(try_doc(t)?, size)
    }

    /// `doc`, `size` pixels, as 8-bit sRGB RGBA rows.
    pub fn render_doc(&mut self, doc: Document, size: [u32; 2]) -> Result<Vec<u8>, String> {
        let picture = Picture {
            layers: vec![Layer {
                key: 0,
                doc,
                rect: FULL,
                center_at: [0.5, 0.5],
                alpha: 1.0,
                fill: 1.0,
                resolution: 1.0,
            }],
            ..Picture::default()
        };
        let (device, queue) = (&self.gpu.device, &self.gpu.queue);
        self.stage
            .render(device, queue, &picture, size, 1.0, None)?;
        self.stage
            .read_rgba8(device, queue)
            .ok_or_else(|| "nothing was rendered".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_has_tries_and_names_are_tidy() {
        let views = try_views(None).unwrap();
        assert!(!views.is_empty());
        for v in &views {
            let name = still_name(v);
            assert!(
                name.starts_with(&format!("{}-{}-", v.page, v.number)),
                "{name}"
            );
            assert!(
                name.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.'),
                "{name}"
            );
        }
        let mut names: Vec<String> = views.iter().map(still_name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), views.len(), "two stills share a name");
        assert!(try_views(Some("no-such-page")).is_err());
    }

    #[test]
    fn names_spell_accents_and_apostrophes_plainly() {
        let view = |title: &str| TryView {
            page: "attractors".into(),
            number: 2,
            view: GuideTry {
                title: title.into(),
                ..GuideTry::default()
            },
        };
        assert_eq!(
            still_name(&view("Rössler's folded band")),
            "attractors-2-rosslers-folded-band.png"
        );
        assert_eq!(
            still_name(&view("λ times sin z, at 2 × 10⁴")),
            "attractors-2-lambda-times-sin-z-at-2-10-4.png"
        );
    }

    #[test]
    fn the_bundled_content_checks_clean() {
        assert_eq!(check(), Vec::<String>::new());
    }
}
