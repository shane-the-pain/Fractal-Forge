// SPDX-License-Identifier: GPL-3.0-or-later

//! What the stage shows at a moment of a Showcase: one or more fractal
//! layers (a split screen has two, an evolver grid one per cell, an
//! L-system blending into its next order two), and how much of the last
//! step's final frame or of black lies over them.
//!
//! Like the documents it holds, a picture is computed from the step and
//! the time into it, so the app, a saved movie and `ff-cli` agree on every
//! frame.

use ff_core::Complex;
use ff_formats::demo::{smoothstep, Demo, Step, Target, Transition, TransitionKind};

use super::timeline::{set_order, Special, Timeline, CALM_CROSSFADE};
use crate::document::Document;

/// The whole stage, as fractions of its width and height: left, top,
/// right, bottom.
pub const FULL: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

/// Gap between evolver cells, as a fraction of a cell.
const CELL_GAP: f32 = 0.03;

/// Seconds a new evolver generation takes to fade in.
const CELL_FADE: f64 = 0.4;

/// One fractal image on the stage.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    /// Which layer this is (its step and place), so the stage can keep its
    /// image from one frame to the next.
    pub key: u64,
    /// What it shows.
    pub doc: Document,
    /// Where, as fractions of the stage: left, top, right, bottom.
    pub rect: [f32; 4],
    /// Where in `rect` the view's centre appears, as fractions (the left
    /// half of a split screen holds its set at a quarter of the width).
    pub center_at: [f64; 2],
    /// Opacity.
    pub alpha: f32,
    /// For an L-system, IFS or attractor: the fraction of it drawn so far.
    pub fill: f32,
    /// The fraction of full resolution it renders at (a reveal sharpens
    /// from a quarter).
    pub resolution: f32,
}

/// The stage at one moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    /// Fractal layers, back to front.
    pub layers: Vec<Layer>,
    /// Black over everything, from 0 (none) to 1 (a black frame).
    pub black: f32,
    /// The previous step's last frame over the layers with this opacity
    /// (a crossfade into this step).
    pub previous: f32,
    /// The layer "Explore from here" keeps.
    pub main: usize,
    /// An evolver's picked cell, outlined: its rect on the stage.
    pub highlight: Option<[f32; 4]>,
    /// A point of the plane on a layer that glows (the split screen's
    /// Julia constant on the Mandelbrot set): the layer and the point.
    pub glow: Option<(usize, Complex)>,
    /// A formula being typed: its text and how many characters are typed.
    pub typed: Option<(String, usize)>,
}

/// A layer's key: its step and its place in the step.
pub fn layer_key(step: usize, slot: u32) -> u64 {
    ((step as u64) << 32) | u64::from(slot)
}

impl Picture {
    /// The picture `t` seconds into step `i` of `demo`.
    pub fn at(timeline: &Timeline, demo: &Demo, i: usize, t: f64) -> Self {
        let plan = &timeline.plans[i];
        let step = &demo.steps[i];
        let t = if t.is_finite() {
            t.clamp(0.0, plan.duration.max(0.0))
        } else {
            0.0
        };
        let doc = plan.doc_at(step, t);
        let mut pic = Picture::default();
        if let Some(tr) = transition(timeline, step, i) {
            if tr.seconds > 0.0 && t < tr.seconds {
                let u = 1.0 - smoothstep(t / tr.seconds) as f32;
                match tr.kind {
                    TransitionKind::FadeFromBlack => pic.black = u,
                    TransitionKind::Crossfade if i > 0 => pic.previous = u,
                    _ => {}
                }
            }
        }
        // A reveal: a formula sharpens in three passes, a drawn type fills in.
        let (resolution, fill) = match step.reveal.filter(|r| *r > 0.0) {
            Some(r) => {
                let u = (t / r).clamp(0.0, 1.0);
                let res = if u < 1.0 / 3.0 {
                    0.25
                } else if u < 2.0 / 3.0 {
                    0.5
                } else {
                    1.0
                };
                (res, u as f32)
            }
            None => (1.0, 1.0),
        };
        let one = |slot: u32, doc: Document, rect: [f32; 4], alpha: f32| Layer {
            key: layer_key(i, slot),
            // A drawing fills in at full resolution: a sharper pass would
            // start it again.
            resolution: if doc.drawn().is_some() {
                1.0
            } else {
                resolution
            },
            doc,
            rect,
            center_at: [0.5, 0.5],
            alpha,
            fill,
        };
        match &plan.special {
            Special::None => {
                pic.layers.push(one(0, doc.clone(), FULL, 1.0));
                // An L-system stepping through its orders blends into the next.
                let order = step
                    .animate
                    .iter()
                    .find(|tr| tr.target == Target::DrawnOrder && tr.steps());
                if let (Some(track), Some(_)) = (order, doc.drawn()) {
                    let (_, next, u) = track.steps_at(t, plan.start.drawn_params()[0]);
                    if u > 0.0 {
                        let mut top = doc.clone();
                        set_order(&mut top, next);
                        pic.layers.push(one(1, top, FULL, u as f32));
                        if u >= 0.5 {
                            pic.main = 1;
                        }
                    }
                }
            }
            Special::Split { left, expand } => {
                let mut l = one(0, (**left).clone(), FULL, 1.0);
                l.center_at = [0.25, 0.5];
                pic.layers.push(l);
                let e = match expand {
                    Some(x) if *x > 0.0 => {
                        smoothstep(((t - (plan.duration - x)) / x).clamp(0.0, 1.0)) as f32
                    }
                    _ => 0.0,
                };
                pic.layers
                    .push(one(1, doc.clone(), [0.5 - 0.5 * e, 0.0, 1.0, 1.0], 1.0));
                // The Julia set is the step's own document: its constant
                // is what moves, and what "Explore from here" keeps.
                pic.main = 1;
                if e < 1.0 {
                    pic.glow = Some((0, doc.params.p[0]));
                }
            }
            Special::Evolver {
                grid,
                interval,
                generations,
                ..
            } => {
                let (g, pick) = plan.special.evolver_at(t).unwrap_or((0, None));
                let since = t - g as f64 * interval;
                let alpha = if g == 0 {
                    1.0
                } else {
                    smoothstep(since / CELL_FADE) as f32
                };
                let n = *grid as usize;
                for (k, cell) in generations[g].iter().enumerate() {
                    let rect = cell_rect(k, n);
                    pic.layers
                        .push(one(100 + k as u32, cell.clone(), rect, alpha));
                }
                let shown = pick.unwrap_or(0).min(pic.layers.len() - 1);
                pic.main = shown;
                pic.highlight = pick.map(|k| cell_rect(k, n));
            }
            Special::Typewriter { done_at, .. } => {
                if let Some((text, n)) = plan.special.typed(t) {
                    pic.typed = Some((text.to_string(), n));
                }
                // The image appears the moment the last character lands.
                if t >= *done_at {
                    pic.layers.push(one(0, doc.clone(), FULL, 1.0));
                }
            }
        }
        pic
    }

    /// The document "Explore from here" keeps, if any layer shows.
    pub fn main_doc(&self) -> Option<&Document> {
        self.layers
            .get(self.main)
            .or_else(|| self.layers.first())
            .map(|l| &l.doc)
    }
}

/// How step `i` begins: as written, or, in a calmer show, with a
/// crossfade where it would cut.
pub fn transition(timeline: &Timeline, step: &Step, i: usize) -> Option<Transition> {
    let calm = Transition {
        kind: TransitionKind::Crossfade,
        seconds: CALM_CROSSFADE,
    };
    match &step.transition {
        Some(tr) if tr.kind == TransitionKind::Cut && timeline.calmer && i > 0 => Some(calm),
        Some(tr) => Some(*tr),
        None if timeline.calmer && i > 0 => Some(calm),
        None => None,
    }
}

/// Cell `k` of an `n` by `n` grid, row by row.
pub fn cell_rect(k: usize, n: usize) -> [f32; 4] {
    let n = n.max(1);
    let (row, col) = ((k / n) as f32, (k % n) as f32);
    let size = 1.0 / n as f32;
    let gap = size * CELL_GAP;
    [
        col * size + gap,
        row * size + gap,
        (col + 1.0) * size - gap,
        (row + 1.0) * size - gap,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use ff_formats::demo;

    const PAR: &str = "\
Whole {
 reset type=mandel center-mag=-0.5/0/0.6666667
}
Rabbit {
 reset type=julia center-mag=0/0/0.6666667 params=-0.123/0.745
}
Plant {
 reset type=lsystem lfile=t.l lname=Plant params=1
}
lsys:Plant {
 Angle 8
 Axiom X
 X=F[+X][-X]FX
 F=FF
}
frm:Cubic {
 z = pixel:
 z = z*z*z + c, |z| < 4
}
Cubic {
 reset type=formula formulafile=t.frm formulaname=Cubic
}
";

    fn load(steps: &str) -> (Demo, Timeline) {
        let text = format!(
            "[demo]\nid = \"p\"\ntitle = \"P\"\nkind = \"showcase\"\npar = \"p.par\"\nseed = 7\n{steps}"
        );
        let (d, s, _) = demo::load(Some("p.ffdemo"), &text, Some("p.par"), Some(PAR))
            .unwrap_or_else(|e| panic!("{e:?}"));
        let tl = Timeline::build(&d, &s, &Document::default()).unwrap();
        (d, tl)
    }

    #[test]
    fn fades_crossfades_and_reveals_follow_the_clock() {
        let (d, tl) = load(
            "[[step]]\nname = \"a\"\nload = \"Whole\"\nduration = 6\nreveal = 3\n\
             transition = { kind = \"fade-from-black\", seconds = 2 }\n\
             [[step]]\nname = \"b\"\nduration = 4\n\
             transition = { kind = \"crossfade\", seconds = 1 }\n",
        );
        let p = Picture::at(&tl, &d, 0, 0.0);
        assert_eq!(
            (p.black, p.layers[0].resolution, p.layers[0].fill),
            (1.0, 0.25, 0.0)
        );
        let p = Picture::at(&tl, &d, 0, 1.5);
        assert!(p.black > 0.0 && p.black < 1.0);
        assert_eq!(p.layers[0].resolution, 0.5);
        let p = Picture::at(&tl, &d, 0, 3.0);
        assert_eq!(
            (p.black, p.layers[0].resolution, p.layers[0].fill),
            (0.0, 1.0, 1.0)
        );
        assert_eq!(Picture::at(&tl, &d, 1, 0.0).previous, 1.0);
        assert_eq!(Picture::at(&tl, &d, 1, 1.0).previous, 0.0);
        // The timeline's clock: steps follow each other.
        assert_eq!(tl.total(), 10.0);
        assert_eq!(tl.locate(7.5), (1, 1.5));
        assert_eq!(tl.locate(99.0), (1, 4.0));
        assert_eq!(tl.start_of(1), 6.0);
    }

    #[test]
    fn a_split_screen_slides_its_right_side_over() {
        let (d, tl) = load(
            "[[step]]\nname = \"s\"\nduration = 10\n\
             split = { left = \"Whole\", right = \"Rabbit\", expand = 2 }\n\
             animate = [{ target = \"julia.c\", path = [[-0.75, 0.0], [0.25, 0.0]] }]\n",
        );
        let p = Picture::at(&tl, &d, 0, 5.0);
        assert_eq!(p.layers.len(), 2);
        assert_eq!(p.layers[0].center_at, [0.25, 0.5]);
        assert!(p.layers[0].doc.builtin().unwrap().mandel_form);
        assert_eq!(p.layers[1].rect, [0.5, 0.0, 1.0, 1.0]);
        // The right side is the Julia set of the glowing point on the left.
        let (layer, c) = p.glow.unwrap();
        assert_eq!(layer, 0);
        assert_eq!(c, p.layers[1].doc.params.p[0]);
        assert!((c.re - -0.25).abs() < 1e-9, "{c:?}");
        // The moving Julia set is what the readouts and "Explore from
        // here" follow.
        assert_eq!(p.main, 1);
        let end = Picture::at(&tl, &d, 0, 10.0);
        assert_eq!(end.layers[1].rect, FULL);
        assert_eq!(end.main, 1);
        assert!(end.glow.is_none());
    }

    #[test]
    fn an_evolver_breeds_the_same_generations_every_time() {
        let steps = "[[step]]\nname = \"e\"\nload = \"Rabbit\"\nduration = 7\n\
             evolver = { grid = 4, generations = 2, interval = 3.0, strength = 0.5 }\n";
        let (d, tl) = load(steps);
        let p = Picture::at(&tl, &d, 0, 0.5);
        assert_eq!(p.layers.len(), 16);
        assert!(p.highlight.is_none());
        // The first cell is the parent; the others vary it.
        assert_eq!(p.layers[0].doc, tl.plans[0].start);
        assert!(p.layers[1..].iter().all(|l| l.doc != p.layers[0].doc));
        // Near the end of a generation one cell is picked...
        let picking = Picture::at(&tl, &d, 0, 2.5);
        let pick = picking.main;
        assert!(pick > 0);
        assert_eq!(picking.highlight, Some(cell_rect(pick, 4)));
        // ...and it is the parent of the next.
        let next = Picture::at(&tl, &d, 0, 3.2);
        assert_eq!(next.layers[0].doc, picking.layers[pick].doc);
        assert!(next.layers[0].alpha > 0.0 && next.layers[0].alpha < 1.0);
        // The same seed breeds the same cells.
        let (d2, tl2) = load(steps);
        assert_eq!(Picture::at(&tl2, &d2, 0, 3.2), next);
    }

    #[test]
    fn a_typed_formula_appears_when_its_last_character_lands() {
        let (d, tl) = load(
            "[[step]]\nname = \"w\"\nload = \"Cubic\"\nduration = 8\n\
             typewriter = { formula = \"Cubic\", chars_per_second = 20, start = 0.5 }\n",
        );
        let Special::Typewriter { done_at, text, .. } = &tl.plans[0].special else {
            panic!("no typewriter");
        };
        assert!(text.contains("z*z*z"));
        let before = Picture::at(&tl, &d, 0, done_at - 0.1);
        assert!(before.layers.is_empty());
        let (_, n) = before.typed.clone().unwrap();
        assert!(n > 0 && n < text.chars().count());
        let after = Picture::at(&tl, &d, 0, *done_at);
        assert_eq!(after.layers.len(), 1);
        assert_eq!(after.typed.unwrap().1, text.chars().count());
    }

    #[test]
    fn an_l_system_blends_into_its_next_order() {
        let (d, tl) = load(
            "[[step]]\nname = \"g\"\nload = \"Plant\"\nduration = 12\n\
             animate = [{ target = \"drawn.order\", from = 1, to = 4, every = 2.0, blend = 1.0 }]\n",
        );
        let order = |l: &Layer| l.doc.drawn_params()[0];
        let p = Picture::at(&tl, &d, 0, 0.5);
        assert_eq!(p.layers.len(), 1);
        assert_eq!(order(&p.layers[0]), 1.0);
        let p = Picture::at(&tl, &d, 0, 1.5);
        assert_eq!(p.layers.len(), 2);
        assert_eq!((order(&p.layers[0]), order(&p.layers[1])), (1.0, 2.0));
        assert!(p.layers[1].alpha > 0.0 && p.layers[1].alpha < 1.0);
        let p = Picture::at(&tl, &d, 0, 11.0);
        assert_eq!(p.layers.len(), 1);
        assert_eq!(order(&p.layers[0]), 4.0);
    }
}
