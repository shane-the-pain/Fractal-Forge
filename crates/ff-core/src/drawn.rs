// SPDX-License-Identifier: GPL-3.0-or-later

//! Fractals that are drawn rather than iterated per pixel: L-systems, IFS
//! and the attractor types. A document holds one of these in place of a
//! formula, with up to four parameters (Fractint's `params=`).

use std::sync::Arc;

use crate::attractor::{self, AttractorKind, AttractorType};
use crate::ifs::{robust_bounds, Ifs};
use crate::lsystem::LSystem;

/// Most line segments an L-system draws (about 24 MB on the GPU).
pub const MAX_SEGMENTS: usize = 1 << 20;

/// A drawn fractal.
#[derive(Clone, Debug)]
pub enum Drawn {
    /// An L-system from a `.l` file; `params[0]` is the order.
    LSystem {
        /// The system.
        system: Arc<LSystem>,
        /// The file it came from (`fractint.l`), for saving.
        file: String,
    },
    /// An IFS from a `.ifs` file; `params[0]` 1 colors by map.
    Ifs {
        /// The system.
        system: Arc<Ifs>,
        /// The file it came from, for saving.
        file: String,
    },
    /// An attractor type.
    Attractor(&'static AttractorType),
}

impl PartialEq for Drawn {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Drawn::LSystem {
                    system: a,
                    file: fa,
                },
                Drawn::LSystem {
                    system: b,
                    file: fb,
                },
            ) => Arc::ptr_eq(a, b) && fa == fb,
            (
                Drawn::Ifs {
                    system: a,
                    file: fa,
                },
                Drawn::Ifs {
                    system: b,
                    file: fb,
                },
            ) => Arc::ptr_eq(a, b) && fa == fb,
            (Drawn::Attractor(a), Drawn::Attractor(b)) => a.name == b.name,
            _ => false,
        }
    }
}

impl Drawn {
    /// Fractint's `type=` name.
    pub fn type_name(&self) -> &'static str {
        match self {
            Drawn::LSystem { .. } => "lsystem",
            Drawn::Ifs { system, .. } => {
                if system.three_d {
                    "ifs3d"
                } else {
                    "ifs"
                }
            }
            Drawn::Attractor(t) => t.name,
        }
    }

    /// The entry or type name, for display.
    pub fn title(&self) -> String {
        match self {
            Drawn::LSystem { system, file } => format!("{} ({file})", system.name),
            Drawn::Ifs { system, file } => format!("{} ({file})", system.name),
            Drawn::Attractor(t) => t.title.to_string(),
        }
    }

    /// Labels of the parameters it uses (empty when unused).
    pub fn param_labels(&self) -> [&'static str; 4] {
        match self {
            Drawn::LSystem { .. } => ["Order", "", "", ""],
            Drawn::Ifs { .. } => ["Color by map (0 or 1)", "", "", ""],
            Drawn::Attractor(t) => t.params,
        }
    }

    /// Default parameters (Fractint's).
    pub fn default_params(&self) -> [f64; 4] {
        match self {
            Drawn::LSystem { .. } => [2.0, 0.0, 0.0, 0.0],
            Drawn::Ifs { .. } => [0.0; 4],
            Drawn::Attractor(t) => t.defaults,
        }
    }

    /// The L-system order for these parameters (0 to 30).
    pub fn order(params: [f64; 4]) -> u32 {
        if params[0].is_finite() {
            params[0].clamp(0.0, 30.0) as u32
        } else {
            0
        }
    }

    /// The part of the plane to show by default: x min, x max, y min,
    /// y max. L-systems, IFS and the chaotic attractors are framed from a
    /// sample of their points; the KAM torus and popcorn use Fractint's
    /// windows.
    pub fn frame(&self, params: [f64; 4]) -> [f64; 4] {
        let fallback = [-2.0, 2.0, -1.5, 1.5];
        match self {
            Drawn::LSystem { system, .. } => {
                // Every position the turtle reaches, drawn or not.
                let d = system.draw(Self::order(params), MAX_SEGMENTS);
                pad(d.bounds)
            }
            Drawn::Ifs { system, .. } => system.bounds().map_or(fallback, pad),
            Drawn::Attractor(t) => match t.kind {
                AttractorKind::KamTorus | AttractorKind::Popcorn => t.corners,
                kind => robust_bounds(&attractor::sample(kind, params, 20_000, 1))
                    .map_or(t.corners, pad),
            },
        }
    }
}

/// `bounds` (x min, x max, y min, y max) with a 3% margin on each side,
/// as drawn fractals are framed.
pub fn pad(b: [f64; 4]) -> [f64; 4] {
    let mx = (b[1] - b[0]).max(1e-9) * 0.03;
    let my = (b[3] - b[2]).max(1e-9) * 0.03;
    [b[0] - mx, b[1] + mx, b[2] - my, b[3] + my]
}

/// A location showing `frame` (x min, x max, y min, y max) whole with
/// square pixels: the frame widened to Fractint's 4:3 shape.
pub fn location_for(frame: [f64; 4]) -> crate::Location {
    let [x0, x1, y0, y1] = frame;
    let (cx, cy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
    let mut w = (x1 - x0).abs().max(1e-12);
    let mut h = (y1 - y0).abs().max(1e-12);
    if w / h > 4.0 / 3.0 {
        h = w * 0.75;
    } else {
        w = h * 4.0 / 3.0;
    }
    crate::Location::Corners {
        corners: [cx - w * 0.5, cx + w * 0.5, cy - h * 0.5, cy + h * 0.5],
        third: None,
    }
}

impl Drawn {
    /// Whether pixels hold colors (lines, KAM orbits, IFS colored by map)
    /// rather than densities.
    pub fn indexed(&self, params: [f64; 4]) -> bool {
        match self {
            Drawn::LSystem { .. } => true,
            Drawn::Ifs { .. } => params[0] == 1.0,
            Drawn::Attractor(t) => t.kind == AttractorKind::KamTorus,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_titles_and_frames() {
        let l = Drawn::LSystem {
            system: Arc::new(LSystem::new("Sq", 4, "F+F+F+F", &[])),
            file: "my.l".into(),
        };
        assert_eq!(l.type_name(), "lsystem");
        assert_eq!(l.title(), "Sq (my.l)");
        let f = l.frame([0.0; 4]);
        assert!(f[0] < 0.0 && f[1] > 1.0 && f[2] < 0.0 && f[3] > 1.0);
        assert_eq!(Drawn::order([3.7, 0.0, 0.0, 0.0]), 3);
        assert_eq!(Drawn::order([f64::NAN, 0.0, 0.0, 0.0]), 0);
        let k = Drawn::Attractor(attractor::find("kamtorus").unwrap());
        assert_eq!(k.frame(k.default_params()), [-1.0, 1.0, -0.75, 0.75]);
        let lz = Drawn::Attractor(attractor::find("lorenz").unwrap());
        let b = lz.frame(lz.default_params());
        assert!(
            b[0] < -5.0 && b[1] > 5.0 && b[2] > -1.0 && b[3] > 20.0,
            "{b:?}"
        );
        assert_eq!(lz, Drawn::Attractor(attractor::find("lorenz").unwrap()));
        assert_ne!(lz, k);
        assert!(k.indexed(k.default_params()) && !lz.indexed(lz.default_params()));
    }

    #[test]
    fn locations_keep_pixels_square() {
        let map = location_for([0.0, 4.0, 0.0, 1.0]).pixel_map([400, 300]);
        assert!((map.step_x.re - map.step_y.im).abs() < 1e-12);
        assert!((map.step_x.re * 400.0 - 4.0).abs() < 1e-9);
        let tall = location_for([0.0, 1.0, 0.0, 4.0]).pixel_map([400, 300]);
        assert!((tall.step_y.im * 300.0 - 4.0).abs() < 1e-9);
    }
}
