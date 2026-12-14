// SPDX-License-Identifier: GPL-3.0-or-later

//! What is on screen, as the facts engine sees it: the type, its form and
//! parameters, the view and the coloring, in the terms of
//! [`ff_core::explain::Subject`].

use ff_color::{ColorMode, ColorSettings};
use ff_core::attractor::AttractorKind;
use ff_core::drawn::Drawn;
use ff_core::explain::{DrawnSubject, Form, Subject};
use ff_core::{Complex, InsideMode, OutsideMode};
use ff_formula::builtins::{BuiltinType, Group};

use crate::document::{Document, Source};
use crate::navigate::LocalFrame;

/// Highest power of `z^p + c` counted as a polynomial for the power types.
const MAX_DEGREE: f64 = 64.0;

/// Canvas size assumed before the canvas has been drawn.
const DEFAULT_SIZE: [u32; 2] = [1280, 960];

/// The subject of `doc` on a canvas of `size` pixels.
pub fn subject(doc: &Document, size: [u32; 2]) -> Subject {
    let size = if size[0] >= 2 && size[1] >= 2 {
        size
    } else {
        DEFAULT_SIZE
    };
    let map = LocalFrame::new(size, doc.view.mag, doc.frame_terms).map();
    let mut s = Subject {
        type_name: String::new(),
        type_title: doc.title(),
        form: Form::Other,
        unicritical: None,
        partner: doc.counterpart().map(|t| t.title.to_string()),
        param: Complex::ZERO,
        center: doc.view.center,
        mag: doc.view.mag,
        view_width: f64::from(size[0]) * map.step_x.norm(),
        max_iter: doc.max_iter(),
        coloring: coloring(&doc.colors),
        inside: inside(&doc.colors),
        newton_degree: None,
        drawn: None,
    };
    match &doc.source {
        Source::Builtin(t) => {
            s.type_name = t.name.to_string();
            s.type_title = t.title.to_string();
            s.form = form(t);
            s.unicritical = unicritical(t, &doc.params.p);
            s.param = match s.form {
                Form::Julia => doc.params.p[0],
                Form::Mandelbrot if t.params[0].starts_with("Start offset") => doc.params.p[0],
                _ => Complex::ZERO,
            };
            if matches!(t.name, "newton" | "newtbasin") {
                // As the formula does: trunc(real(p1)), 3 below 2.
                let n = doc.params.p[0].re.trunc();
                s.newton_degree = Some(if n < 2.0 { 3.0 } else { n });
            }
        }
        Source::Formula { program, .. } => {
            s.type_name = program.name.clone();
            s.type_title = program.name.clone();
            s.form = Form::Formula;
        }
        Source::Drawn(d) => {
            s.type_name = d.type_name().to_string();
            s.form = Form::Drawn;
            s.drawn = Some(drawn(d));
        }
    }
    s
}

/// The kind of picture a built-in type makes.
pub fn form(t: &BuiltinType) -> Form {
    if t.mandel_form {
        Form::Mandelbrot
    } else if t.group == Group::Newton {
        Form::Newton
    } else if t.mandel.is_some() || t.params[0] == "Parameter (re)" {
        Form::Julia
    } else {
        Form::Other
    }
}

/// `d` when the type iterates `z^d + c` from the critical point 0 (the
/// Mandelbrot form adds the start offset, which the facts engine checks).
pub fn unicritical(t: &BuiltinType, p: &[Complex; 5]) -> Option<u32> {
    match t.name {
        "mandel" | "julia" => Some(2),
        "mandel4" | "julia4" => Some(4),
        // z^p2 + c: a polynomial only for whole powers.
        "manzpower" | "julzpower" => {
            let e = p[1];
            (e.im == 0.0 && e.re.fract() == 0.0 && (2.0..=MAX_DEGREE).contains(&e.re))
                .then_some(e.re as u32)
        }
        _ => None,
    }
}

fn drawn(d: &Drawn) -> DrawnSubject {
    match d {
        Drawn::LSystem { system, .. } => DrawnSubject::LSystem {
            name: system.name.clone(),
        },
        Drawn::Ifs { system, .. } => DrawnSubject::Ifs {
            name: system.name.clone(),
            stretch: system.maps.iter().map(|m| m.stretch()).collect(),
        },
        Drawn::Attractor(t) => DrawnSubject::Attractor {
            name: if t.kind == AttractorKind::Popcorn {
                "the Popcorn type".into()
            } else {
                format!("the {}", t.title)
            },
            settles: !matches!(t.kind, AttractorKind::KamTorus | AttractorKind::Popcorn),
        },
    }
}

/// What the colors outside show, as a clause after "Here".
fn coloring(c: &ColorSettings) -> String {
    let text = match c.mode {
        ColorMode::Smooth => {
            "the colors count the steps each point took to escape, smoothed so the bands blend \
             into each other"
        }
        ColorMode::LogSmooth => {
            "the colors follow the smoothed count of steps each point took to escape, on a \
             logarithmic scale so the bands keep a similar width at every depth"
        }
        ColorMode::Distance => "the colors show each point's estimated distance from the set",
        ColorMode::Angle => "the colors show the angle at which each orbit escaped",
        ColorMode::Classic => match c.outside {
            OutsideMode::Iter => "the colors count the steps each point took to escape",
            OutsideMode::Real => {
                "the colors count the steps each point took to escape, plus the real part of \
                 where its orbit ended"
            }
            OutsideMode::Imag => {
                "the colors count the steps each point took to escape, plus the imaginary part \
                 of where its orbit ended"
            }
            OutsideMode::Mult => {
                "the colors count the steps each point took to escape, scaled by where its \
                 orbit ended"
            }
            OutsideMode::Summ => {
                "the colors count the steps each point took to escape, plus both parts of where \
                 its orbit ended"
            }
            OutsideMode::Atan => "the colors show the angle at which each orbit escaped",
            OutsideMode::Fmod => "the colors show how close each orbit came to the origin",
            OutsideMode::Tdis => "the colors show how far each orbit travelled before escaping",
            OutsideMode::Color(_) => "every point that escaped gets the same color",
        },
    };
    text.to_string()
}

/// How points that never escaped are colored, as a clause after "are".
fn inside(c: &ColorSettings) -> String {
    let text = match c.inside {
        InsideMode::Color(_) => "painted one color",
        InsideMode::MaxIter => "painted the color of the last step",
        InsideMode::Zmag => "colored by how far from 0 their orbit ended",
        InsideMode::Bof60 => "colored by how close their orbit came to 0",
        InsideMode::Bof61 => "colored by the step at which their orbit came closest to 0",
        InsideMode::EpsCross => "colored by whether their orbit came close to an axis",
        InsideMode::StarTrail => "colored by the slopes of their first 16 steps (star trails)",
        InsideMode::Period => "colored by the length of the loop their orbit settled into",
        InsideMode::Fmod => "colored by how close their orbit came to the origin",
        InsideMode::Atan => "colored by the angle of where their orbit ended",
    };
    text.to_string()
}
