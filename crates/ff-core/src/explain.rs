// SPDX-License-Identifier: GPL-3.0-or-later

//! The facts engine behind the Explain panel ("What am I looking at?").
//!
//! Given what is on screen (a [`Subject`]: the type, its parameters and the
//! view), [`facts`] works out things that can be said about it: whether the
//! Julia constant `c` lies in the Mandelbrot set, the period of the cycle its
//! orbits settle into, which bulb it sits in, how deep the view is, and so
//! on. The panel picks its text by these facts, so every sentence it shows
//! is about this image.
//!
//! **Honesty.** A fact is only computed where the mathematics behind it holds
//! for the type: the statements about the Mandelbrot set and connected Julia
//! sets are made for unicritical polynomials `z^d + c` only (the critical
//! orbit, the orbit of 0, decides everything there). Each fact also says how
//! sure it is ([`Certainty`]): *decided* (an escape or an attracting cycle
//! was found, or a closed-form test passed) or *likely* (the orbit stayed
//! bounded as far as it was followed). Text written for decided facts never
//! shows for likely ones.

use std::collections::BTreeMap;
use std::fmt;

use crate::Complex;

/// How sure a fact is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Certainty {
    /// Probably so: the computation found nothing against it within its
    /// limits (an orbit that stayed bounded for every step followed).
    Likely,
    /// Shown by the computation (an escape, an attracting cycle, a closed
    /// form test, or exact arithmetic).
    Decided,
}

/// A fact's value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Yes or no.
    Bool(bool),
    /// A whole number (a period, a step count).
    Int(i64),
    /// A number.
    Num(f64),
    /// A word or a short phrase.
    Text(String),
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Bool(b) => write!(f, "{}", if *b { "yes" } else { "no" }),
            Value::Int(n) => write!(f, "{}", group_digits(*n)),
            Value::Num(x) => write!(f, "{}", short_number(*x)),
            Value::Text(s) => f.write_str(s),
        }
    }
}

/// One fact.
#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    /// Its value.
    pub value: Value,
    /// How sure it is.
    pub certainty: Certainty,
}

/// Every fact the engine can state: name, label in the Facts list (empty
/// for facts that only choose text), and a one-line meaning.
pub const FACTS: &[(&str, &str, &str)] = &[
    ("type", "", "The type's name as in .par files"),
    ("type_title", "Type", "The fractal type"),
    (
        "form",
        "",
        "mandelbrot, julia, newton, formula, drawn or other",
    ),
    ("partner", "", "The type the Julia toggle switches to"),
    (
        "degree",
        "Degree",
        "The power d in z^d + c: how many times z is multiplied by itself each step",
    ),
    ("formula", "Rule", "What one step of the iteration does"),
    (
        "arms",
        "",
        "How many times the set for a higher power repeats around its center (d - 1)",
    ),
    (
        "set_name",
        "",
        "The set c is placed in: the Mandelbrot set, or its relative for z^d + c",
    ),
    (
        "c",
        "c",
        "The Julia constant: the point of the Mandelbrot set this Julia set belongs to",
    ),
    (
        "c_where",
        "c is",
        "Where c lies: inside the Mandelbrot set, outside it, or on its edge",
    ),
    (
        "c_period",
        "Cycle length",
        "Orbits settle into a loop of this many points",
    ),
    (
        "c_component",
        "",
        "cardioid, bulb or component: the part of the set c lies in",
    ),
    (
        "c_bulb",
        "Bulb",
        "The bulb c lies in, named by how its cycle turns (1/3 turns a third each step)",
    ),
    (
        "c_escape",
        "Escapes after",
        "Steps the orbit of 0 took to get so far out that it can never come back",
    ),
    (
        "c_distance",
        "Distance to the set",
        "About how far c is from the Mandelbrot set",
    ),
    (
        "c_misiurewicz",
        "",
        "c is a Misiurewicz point: the orbit of 0 lands exactly on a repelling cycle",
    ),
    (
        "center_where",
        "Center is",
        "Where the middle of the screen lies: inside the set, outside it, or on its edge",
    ),
    (
        "center_period",
        "Center's cycle",
        "Orbits at the middle of the screen settle into a loop of this many points",
    ),
    (
        "center_component",
        "",
        "cardioid, bulb or component: the part of the set at the middle of the screen",
    ),
    (
        "center_bulb",
        "Center's bulb",
        "The bulb at the middle of the screen",
    ),
    (
        "center_escape",
        "Center escapes after",
        "Steps the middle of the screen took to escape",
    ),
    (
        "mag_exp",
        "Magnification",
        "Power of ten of the magnification",
    ),
    (
        "deep",
        "",
        "The view is deeper than 64-bit numbers can reach",
    ),
    (
        "view_width",
        "View width",
        "Width of the screen in the complex plane",
    ),
    (
        "scale",
        "",
        "How small the view is, compared with things of known size",
    ),
    (
        "max_iter",
        "Max iterations",
        "How many steps each point gets before it counts as inside",
    ),
    (
        "coloring",
        "",
        "What the colors outside the set show, as a clause",
    ),
    (
        "inside",
        "",
        "How points that never escaped are colored, as a clause",
    ),
    (
        "start_offset",
        "Start offset",
        "Where every orbit starts is moved by this much (p1)",
    ),
    (
        "newton_equation",
        "Equation",
        "The equation Newton's method is solving",
    ),
    ("newton_degree", "Roots", "How many roots the equation has"),
    (
        "drawn_kind",
        "",
        "lsystem, ifs, attractor (one orbit) or orbits (many), for drawn types",
    ),
    (
        "drawn_name",
        "",
        "The system or attractor drawn (the Type row already names it)",
    ),
    (
        "ifs_maps",
        "Maps",
        "How many maps, each making one copy of the picture, there are",
    ),
    (
        "ifs_shrink",
        "Largest stretch",
        "The most any one map stretches a distance: below 1, every map shrinks",
    ),
    (
        "ifs_contracting",
        "",
        "Every map shrinks distances, so the picture is made of smaller copies of itself",
    ),
];

/// Whether `name` is a fact the engine knows.
pub fn is_fact(name: &str) -> bool {
    FACTS.iter().any(|(n, ..)| *n == name)
}

/// The label and meaning of a fact, if it has a label.
pub fn fact_label(name: &str) -> Option<(&'static str, &'static str)> {
    FACTS
        .iter()
        .find(|(n, l, _)| *n == name && !l.is_empty())
        .map(|(_, l, m)| (*l, *m))
}

/// The facts about a view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    map: BTreeMap<&'static str, Fact>,
}

impl Facts {
    /// The fact named `name`.
    pub fn get(&self, name: &str) -> Option<&Fact> {
        self.map.get(name)
    }

    /// The fact named `name` if it is decided.
    pub fn decided(&self, name: &str) -> Option<&Value> {
        self.get(name)
            .filter(|f| f.certainty == Certainty::Decided)
            .map(|f| &f.value)
    }

    /// The fact as text, if known.
    pub fn text(&self, name: &str) -> Option<String> {
        self.get(name).map(|f| f.value.to_string())
    }

    /// Every fact, by name.
    pub fn iter(&self) -> impl Iterator<Item = (&'static str, &Fact)> {
        self.map.iter().map(|(k, v)| (*k, v))
    }

    fn set(&mut self, name: &'static str, value: Value, certainty: Certainty) {
        debug_assert!(is_fact(name), "unknown fact {name}");
        self.map.insert(name, Fact { value, certainty });
    }

    fn sure(&mut self, name: &'static str, value: Value) {
        self.set(name, value, Certainty::Decided);
    }
}

/// The kind of picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Each pixel is a parameter `c`; the orbit of the start point is followed.
    Mandelbrot,
    /// One parameter `c`; each pixel is a starting point `z`.
    Julia,
    /// A root finder: each pixel is coloured by the root it converges to.
    Newton,
    /// A user formula.
    Formula,
    /// An L-system, IFS or attractor.
    Drawn,
    /// Any other escape-time type.
    Other,
}

impl Form {
    fn word(self) -> &'static str {
        match self {
            Form::Mandelbrot => "mandelbrot",
            Form::Julia => "julia",
            Form::Newton => "newton",
            Form::Formula => "formula",
            Form::Drawn => "drawn",
            Form::Other => "other",
        }
    }
}

/// A drawn type, as far as the facts need it.
#[derive(Clone, Debug, PartialEq)]
pub enum DrawnSubject {
    /// An L-system.
    LSystem {
        /// Its name.
        name: String,
    },
    /// An iterated function system.
    Ifs {
        /// Its name.
        name: String,
        /// The most each map stretches a distance: the largest singular
        /// value of its linear part (below 1 for a map that shrinks).
        stretch: Vec<f64>,
    },
    /// An attractor or other orbit plot.
    Attractor {
        /// Its name as a phrase ("the Lorenz attractor").
        name: String,
        /// The picture is one orbit settling onto an attractor (Lorenz,
        /// Hénon); otherwise it is many orbits drawn together (the KAM
        /// torus, popcorn).
        settles: bool,
    },
}

/// What is on screen, as the facts engine needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct Subject {
    /// The type's name (`mandel`, `julia`, a formula's name).
    pub type_name: String,
    /// The name shown ("Mandelbrot").
    pub type_title: String,
    /// The kind of picture.
    pub form: Form,
    /// For `z^d + c` with the critical point at 0 and no start offset: `d`.
    /// `None` for any other rule, which keeps the facts that hold only for
    /// these polynomials from being stated.
    pub unicritical: Option<u32>,
    /// The type the Julia toggle switches to ("Julia").
    pub partner: Option<String>,
    /// The Julia constant (Julia form) or start offset (Mandelbrot form).
    pub param: Complex,
    /// The middle of the screen.
    pub center: Complex,
    /// Magnification.
    pub mag: f64,
    /// Width of the view in the complex plane.
    pub view_width: f64,
    /// Max iterations in use.
    pub max_iter: u32,
    /// What the outside colors show, as a clause that follows "Here"
    /// ("the colors count the steps each point took to escape").
    pub coloring: String,
    /// How inside points are colored, as a clause that follows "are"
    /// ("painted one color").
    pub inside: String,
    /// Newton types: the degree of `z^n - 1`.
    pub newton_degree: Option<f64>,
    /// Drawn types.
    pub drawn: Option<DrawnSubject>,
}

impl Default for Subject {
    fn default() -> Self {
        Self {
            type_name: "mandel".into(),
            type_title: "Mandelbrot".into(),
            form: Form::Mandelbrot,
            unicritical: Some(2),
            partner: Some("Julia".into()),
            param: Complex::ZERO,
            center: Complex::new(-0.5, 0.0),
            mag: 2.0 / 3.0,
            view_width: 4.0,
            max_iter: 500,
            coloring: "the colors count the steps each point took to escape".into(),
            inside: "painted one color".into(),
            newton_degree: None,
            drawn: None,
        }
    }
}

/// Magnification past which `f64` pixel coordinates run out.
pub const DEEP_MAG: f64 = 1e13;

/// The facts about `s`.
pub fn facts(s: &Subject) -> Facts {
    let mut f = Facts::default();
    f.sure("type", Value::Text(s.type_name.clone()));
    f.sure("type_title", Value::Text(s.type_title.clone()));
    f.sure("form", Value::Text(s.form.word().into()));
    if let Some(p) = &s.partner {
        f.sure("partner", Value::Text(p.clone()));
    }
    if s.form != Form::Drawn {
        f.sure("max_iter", Value::Int(i64::from(s.max_iter)));
        f.sure("coloring", Value::Text(s.coloring.clone()));
        f.sure("inside", Value::Text(s.inside.clone()));
    }
    // Scale.
    if s.mag.is_finite() && s.mag > 0.0 {
        f.sure("mag_exp", Value::Num(s.mag.log10()));
        f.sure("deep", Value::Bool(s.mag > DEEP_MAG));
    }
    if s.view_width.is_finite() && s.view_width > 0.0 {
        f.sure("view_width", Value::Text(width_text(s.view_width)));
        if s.form != Form::Drawn {
            if let Some(text) = scale_text(s.view_width / SET_WIDTH) {
                f.sure("scale", Value::Text(text));
            }
        }
    }
    // A start offset moves every orbit's start away from the critical
    // point, and the set is no longer the one the theory describes.
    let offset = s.form == Form::Mandelbrot && s.param != Complex::ZERO;
    if let Some(d) = s.unicritical.filter(|&d| d >= 2 && !offset) {
        f.sure("degree", Value::Int(i64::from(d)));
        f.sure("formula", Value::Text(format!("z{} + c", superscript(d))));
        if d >= 3 {
            f.sure("arms", Value::Int(i64::from(d - 1)));
        }
        let set_name = if d == 2 {
            "the Mandelbrot set".to_string()
        } else {
            format!("the Mandelbrot set for z{} + c", superscript(d))
        };
        f.sure("set_name", Value::Text(set_name));
        match s.form {
            Form::Julia => point_facts(&mut f, "c", s.param, d, true),
            // Deeper, the centre in `f64` is no longer the point on screen.
            Form::Mandelbrot if s.mag <= DEEP_MAG => {
                point_facts(&mut f, "center", s.center, d, false);
            }
            _ => {}
        }
    }
    if s.form == Form::Julia {
        f.sure("c", Value::Text(complex_text(s.param)));
    }
    if offset {
        f.sure("start_offset", Value::Text(complex_text(s.param)));
    }
    if let Some(n) = s.newton_degree {
        if n.is_finite() && n >= 2.0 && n.fract() == 0.0 && n <= 1e6 {
            f.sure("newton_degree", Value::Int(n as i64));
            f.sure(
                "newton_equation",
                Value::Text(format!("z{} − 1 = 0", superscript(n as u32))),
            );
        }
    }
    match &s.drawn {
        Some(DrawnSubject::LSystem { name }) => {
            f.sure("drawn_kind", Value::Text("lsystem".into()));
            f.sure("drawn_name", Value::Text(name.clone()));
        }
        Some(DrawnSubject::Ifs { name, stretch }) => {
            f.sure("drawn_kind", Value::Text("ifs".into()));
            f.sure("drawn_name", Value::Text(name.clone()));
            f.sure("ifs_maps", Value::Int(stretch.len() as i64));
            let most = stretch.iter().copied().fold(0.0_f64, f64::max);
            if most.is_finite() && !stretch.is_empty() {
                f.sure("ifs_shrink", Value::Num(most));
                f.sure("ifs_contracting", Value::Bool(most < 1.0));
            }
        }
        Some(DrawnSubject::Attractor { name, settles }) => {
            let kind = if *settles { "attractor" } else { "orbits" };
            f.sure("drawn_kind", Value::Text(kind.into()));
            f.sure("drawn_name", Value::Text(name.clone()));
        }
        None => {}
    }
    f
}

/// Facts about one point `c` of the parameter plane of `z^d + c`, named
/// `prefix_where` and so on. `julia` adds the distance and Misiurewicz facts
/// (a Julia set's look depends on them).
fn point_facts(f: &mut Facts, prefix: &'static str, c: Complex, d: u32, julia: bool) {
    let name = |what: &str| -> &'static str {
        FACTS
            .iter()
            .map(|(n, ..)| *n)
            .find(|n| n.strip_prefix(prefix).and_then(|r| r.strip_prefix('_')) == Some(what))
            .unwrap_or("type")
    };
    let has = |what: &str| name(what) != "type";
    match critical_orbit(c, d) {
        Orbit::Escaped { steps, distance } => {
            f.sure(name("where"), Value::Text("outside".into()));
            f.sure(name("escape"), Value::Int(i64::from(steps)));
            if julia && has("distance") {
                if let Some(dist) = distance {
                    f.set(name("distance"), Value::Num(dist), Certainty::Likely);
                }
            }
        }
        Orbit::Attracting { period } => {
            f.sure(name("where"), Value::Text("inside".into()));
            f.sure(name("period"), Value::Int(i64::from(period)));
            let (component, bulb) = component(c, d, period);
            f.sure(name("component"), Value::Text(component.into()));
            if let Some((p, q)) = bulb {
                f.sure(name("bulb"), Value::Text(format!("{p}/{q}")));
            }
        }
        Orbit::Misiurewicz { exact } => {
            let certainty = if exact {
                Certainty::Decided
            } else {
                Certainty::Likely
            };
            f.set(name("where"), Value::Text("edge".into()), certainty);
            if julia && has("misiurewicz") {
                f.set(name("misiurewicz"), Value::Bool(true), certainty);
            }
        }
        Orbit::Neutral { period } => {
            f.set(name("where"), Value::Text("edge".into()), Certainty::Likely);
            f.set(
                name("period"),
                Value::Int(i64::from(period)),
                Certainty::Likely,
            );
        }
        Orbit::Bounded => {
            f.set(
                name("where"),
                Value::Text("inside".into()),
                Certainty::Likely,
            );
        }
    }
}

/// What the orbit of the critical point 0 does under `z ↦ z^d + c`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Orbit {
    /// It left every disk the set fits in: `c` is outside the set.
    Escaped {
        /// Steps until `|z| > max(2, |c|)`.
        steps: u32,
        /// Estimated distance from `c` to the set, when the estimate is sound.
        distance: Option<f64>,
    },
    /// It settles on an attracting cycle: `c` is inside the set, in a
    /// component of that period.
    Attracting {
        /// The cycle's length.
        period: u32,
    },
    /// It lands on a repelling cycle: `c` is a Misiurewicz point, on the
    /// boundary of the set.
    Misiurewicz {
        /// The landing was exact (equal numbers in `f64`, as for Gaussian
        /// integers such as `c = i`), not just to within rounding.
        exact: bool,
    },
    /// It approaches a cycle whose multiplier has modulus 1 (to rounding):
    /// `c` is on the boundary of a component.
    Neutral {
        /// The cycle's length.
        period: u32,
    },
    /// It stayed bounded for every step followed, with no cycle found.
    Bounded,
}

/// Steps the critical orbit is followed for.
const ORBIT_STEPS: u32 = 50_000;

/// Longest cycle looked for.
const MAX_PERIOD: u32 = 4096;

/// Steps followed exactly, looking for a landing on a cycle.
const EXACT_STEPS: usize = 64;

/// `z^n` for a small whole `n`.
fn powi(z: Complex, n: u32) -> Complex {
    let mut out = Complex::new(1.0, 0.0);
    for _ in 0..n {
        out = out * z;
    }
    out
}

/// The orbit of 0 under `z ↦ z^d + c` (see [`Orbit`]).
pub fn critical_orbit(c: Complex, d: u32) -> Orbit {
    let d = d.max(2);
    let radius = c.norm().max(2.0);
    // Exact landings: with numbers small Gaussian integers (c = i), f64
    // arithmetic is exact, and a repeat is a true repeat.
    let mut seen: Vec<Complex> = Vec::with_capacity(EXACT_STEPS);
    let mut z = Complex::ZERO;
    // dz/dc, for the distance estimate.
    let mut dz = Complex::ZERO;
    let df = f64::from(d);
    for step in 0..ORBIT_STEPS {
        if step as usize <= EXACT_STEPS {
            if let Some(j) = seen.iter().position(|&w| w == z) {
                // z_step == z_j: a cycle of length step - j, reached after j steps.
                let period = (step as usize - j) as u32;
                let lambda = multiplier(&seen[j..], d);
                if j > 0 && lambda.norm() > 1.0 {
                    return Orbit::Misiurewicz { exact: true };
                }
                // 0 itself is periodic: the centre of a component (superattracting).
                return Orbit::Attracting { period };
            }
            seen.push(z);
        }
        if z.norm() > radius {
            return Orbit::Escaped {
                steps: step,
                distance: distance_estimate(z, dz, c, d),
            };
        }
        dz = powi(z, d - 1) * dz.scale(df) + Complex::new(1.0, 0.0);
        z = powi(z, d) + c;
        if !(z.re.is_finite() && z.im.is_finite()) {
            return Orbit::Escaped {
                steps: step,
                distance: None,
            };
        }
    }
    // Bounded: look for the cycle it settled near.
    let start = z;
    let tol = 1e-10 * start.norm().max(1.0);
    let mut w = start;
    let mut cycle = vec![start];
    for p in 1..=MAX_PERIOD {
        w = powi(w, d) + c;
        if (w - start).norm() < tol {
            let lambda = multiplier(&cycle, d).norm();
            return if lambda < 1.0 - 1e-6 {
                Orbit::Attracting { period: p }
            } else if lambda <= 1.0 + 1e-6 {
                Orbit::Neutral { period: p }
            } else {
                Orbit::Misiurewicz { exact: false }
            };
        }
        cycle.push(w);
    }
    Orbit::Bounded
}

/// The multiplier of a cycle of `z^d + c`: the product of `d z^(d-1)`.
fn multiplier(cycle: &[Complex], d: u32) -> Complex {
    cycle.iter().fold(Complex::new(1.0, 0.0), |acc, &z| {
        acc * powi(z, d - 1).scale(f64::from(d))
    })
}

/// Distance from `c` to the set by the standard estimate `|z| ln|z| / |z'|`,
/// after following the escaped orbit further so the estimate is sound.
fn distance_estimate(mut z: Complex, mut dz: Complex, c: Complex, d: u32) -> Option<f64> {
    let df = f64::from(d);
    for _ in 0..64 {
        if z.norm() > 1e8 {
            break;
        }
        dz = powi(z, d - 1) * dz.scale(df) + Complex::new(1.0, 0.0);
        z = powi(z, d) + c;
    }
    let r = z.norm();
    let dr = dz.norm();
    (r > 1e8 && dr > 0.0 && r.is_finite() && dr.is_finite())
        .then(|| r * r.ln() / dr)
        .filter(|x| x.is_finite() && *x > 0.0)
}

/// The part of the quadratic set (`d = 2`) that a point inside it, with an
/// attracting cycle of `period`, lies in, and its bulb as `(p, q)`.
fn component(c: Complex, d: u32, period: u32) -> (&'static str, Option<(u32, u32)>) {
    if d != 2 {
        // Higher powers have no cardioid; their parts are just components.
        return ("component", None);
    }
    if in_main_cardioid(c) || period == 1 {
        return ("cardioid", None);
    }
    if (c + Complex::new(1.0, 0.0)).norm() <= 0.25 {
        return ("bulb", Some((1, 2)));
    }
    if let Some(p) = rotation(c, period) {
        if near_primary_bulb(c, p, period) {
            return ("bulb", Some((p, period)));
        }
    }
    ("component", None)
}

/// The closed-form test for the main cardioid of the Mandelbrot set.
pub fn in_main_cardioid(c: Complex) -> bool {
    let x = c.re - 0.25;
    let q = x * x + c.im * c.im;
    q * (q + x) <= 0.25 * c.im * c.im
}

/// The point where the `p/q` bulb touches the main cardioid.
pub fn bulb_root(p: u32, q: u32) -> Complex {
    let t = std::f64::consts::TAU * f64::from(p) / f64::from(q);
    let e = Complex::new(t.cos(), t.sin());
    e.scale(0.5) - (e * e).scale(0.25)
}

/// About where the `p/q` bulb's centre is, and its radius: the bulb sits
/// on the cardioid's outward normal at its root, with a radius close to
/// `sin(πp/q) / q²` (exact for the 1/2 disk).
pub fn bulb_disk(p: u32, q: u32) -> (Complex, f64) {
    let t = std::f64::consts::TAU * f64::from(p) / f64::from(q);
    let e = Complex::new(t.cos(), t.sin());
    // c'(t) = i (e - e²) / 2; the outward normal is c' turned a quarter clockwise.
    let tangent = (e - e * e) * Complex::new(0.0, 0.5);
    let len = tangent.norm();
    let normal = if len > 0.0 {
        (tangent * Complex::new(0.0, -1.0)).scale(1.0 / len)
    } else {
        Complex::new(-1.0, 0.0)
    };
    let radius = (std::f64::consts::PI * f64::from(p) / f64::from(q)).sin() / f64::from(q * q);
    (bulb_root(p, q) + normal.scale(radius), radius)
}

fn near_primary_bulb(c: Complex, p: u32, q: u32) -> bool {
    let (centre, radius) = bulb_disk(p, q);
    (c - centre).norm() < 1.5 * radius
}

/// How the attracting cycle turns around the fixed point α of `z² + c`
/// (the one that is attracting in the main cardioid): `p` when each step
/// moves `p` places around α among the `q` cycle points, the same `p` for
/// every step, with `p` and `q` coprime.
fn rotation(c: Complex, q: u32) -> Option<u32> {
    if q < 2 {
        return None;
    }
    // α = (1 - sqrt(1 - 4c)) / 2.
    let alpha = (Complex::new(1.0, 0.0) - sqrt(Complex::new(1.0, 0.0) - c.scale(4.0))).scale(0.5);
    // The cycle: follow 0 until it settles, then take q points.
    let mut z = Complex::ZERO;
    for _ in 0..ORBIT_STEPS {
        z = z.sqr() + c;
    }
    let mut points = Vec::with_capacity(q as usize);
    for _ in 0..q {
        points.push(z);
        z = z.sqr() + c;
    }
    let angle = |w: Complex| (w - alpha).im.atan2((w - alpha).re);
    let mut order: Vec<usize> = (0..q as usize).collect();
    order.sort_by(|&a, &b| angle(points[a]).total_cmp(&angle(points[b])));
    let mut place = vec![0usize; q as usize];
    for (rank, &i) in order.iter().enumerate() {
        place[i] = rank;
    }
    let qn = q as usize;
    let step = (place[1 % qn] + qn - place[0]) % qn;
    let consistent = (0..qn).all(|i| (place[(i + 1) % qn] + qn - place[i]) % qn == step);
    (consistent && step > 0 && gcd(step as u32, q) == 1).then_some(step as u32)
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// The principal square root.
fn sqrt(z: Complex) -> Complex {
    let r = z.norm();
    let re = ((r + z.re) * 0.5).max(0.0).sqrt();
    let im = ((r - z.re) * 0.5).max(0.0).sqrt();
    Complex::new(re, if z.im < 0.0 { -im } else { im })
}

/// Width of the whole Mandelbrot set, about -2 to 0.47.
pub const SET_WIDTH: f64 = 2.5;

/// Things of known size, in metres, for scale comparisons: at most a
/// factor of ten apart from 10^6 m down to an atom, then the few lengths
/// physics names below that.
const SIZES: &[(f64, &str)] = &[
    (1.0e6, "Great Britain, end to end"),
    (1.0e5, "the distance a car drives in an hour"),
    (2.0e4, "a big city"),
    (8.0e2, "a ten-minute walk"),
    (1.0e2, "a football field"),
    (1.2e1, "a bus"),
    (1.8, "a person"),
    (1.8e-1, "a hand"),
    (2.4e-2, "a coin"),
    (1.0e-3, "a grain of sand"),
    (7.0e-5, "a human hair"),
    (1.0e-5, "a living cell"),
    (1.0e-6, "a bacterium"),
    (1.0e-7, "a virus"),
    (5.0e-9, "a protein molecule"),
    (1.0e-10, "an atom"),
    (1.0e-14, "an atom's nucleus"),
    (1.7e-15, "a proton"),
    (
        1.0e-19,
        "the smallest distance particle colliders can probe",
    ),
];

/// The Planck length in metres: no smaller length means anything in physics.
const PLANCK: f64 = 1.6e-35;

/// "If the whole set were as wide as the Earth, this view would be about
/// as wide as a coin", for a view `ratio` of the set's width; `None` for
/// views wider than a tenth of the set, which need no comparison.
pub fn scale_text(ratio: f64) -> Option<String> {
    if !(ratio.is_finite() && ratio > 0.0) || ratio > 0.1 {
        return None;
    }
    // The largest "whole set" whose view lands on something of known size
    // keeps the comparison in everyday sizes for as long as it can.
    let anchors: [(f64, &str); 3] = [
        (1.27e7, "the Earth"),
        (9.46e15, "a light year"),
        (8.8e26, "the observable universe"),
    ];
    let (whole, whole_name) = anchors
        .iter()
        .copied()
        .find(|(w, _)| w * ratio >= 1.0e-10)
        .unwrap_or(anchors[2]);
    let view = whole * ratio;
    let lead = format!("If the whole set were as wide as {whole_name}, this view would be");
    if view < PLANCK {
        return Some(format!(
            "{lead} narrower than the Planck length, the smallest length that means anything \
             in physics."
        ));
    }
    let (size, name) = nearest_size(view);
    let decades = (view / size).log10();
    let len = length_text(view);
    Some(if decades.abs() <= 0.5 {
        format!("{lead} about as wide as {name} ({len}).")
    } else if decades < 0.0 {
        format!(
            "{lead} {len} across, {} times narrower than {name}.",
            times((-decades).round() as i32)
        )
    } else {
        format!(
            "{lead} {len} across, {} times wider than {name}.",
            times(decades.round() as i32)
        )
    })
}

/// 10^k in words where that reads well.
fn times(k: i32) -> String {
    match k {
        1 => "ten".into(),
        2 => "a hundred".into(),
        3 => "a thousand".into(),
        4 => "ten thousand".into(),
        5 => "a hundred thousand".into(),
        6 => "a million".into(),
        7 => "ten million".into(),
        8 => "a hundred million".into(),
        9 => "a billion".into(),
        10 => "ten billion".into(),
        11 => "a hundred billion".into(),
        12 => "a trillion".into(),
        _ => format!("10^{k}"),
    }
}

fn nearest_size(metres: f64) -> (f64, &'static str) {
    SIZES
        .iter()
        .copied()
        .min_by(|a, b| {
            (a.0 / metres)
                .log10()
                .abs()
                .total_cmp(&(b.0 / metres).log10().abs())
        })
        .unwrap_or((1.0, "a meter"))
}

/// A length in metres, in a unit that suits it.
pub fn length_text(m: f64) -> String {
    let units: [(f64, &str); 7] = [
        (9.46e15, "light years"),
        (1e3, "km"),
        (1.0, "m"),
        (1e-2, "cm"),
        (1e-3, "mm"),
        (1e-6, "µm"),
        (1e-9, "nm"),
    ];
    if m >= 9.46e18 {
        return format!("{} light years", sci(m / 9.46e15));
    }
    for (size, unit) in units {
        if m >= size {
            return format!("{} {unit}", short_number(m / size));
        }
    }
    format!("{} m", sci(m))
}

/// A view width in the complex plane.
fn width_text(w: f64) -> String {
    if (1e-3..1e4).contains(&w) {
        short_number(w)
    } else {
        sci(w)
    }
}

/// `1.2 × 10^-9`.
fn sci(x: f64) -> String {
    if x == 0.0 || !x.is_finite() {
        return format!("{x}");
    }
    let e = x.abs().log10().floor();
    let m = x / 10f64.powf(e);
    format!("{m:.1} × 10^{e:.0}")
}

/// A number to about three significant figures, without needless zeros.
pub fn short_number(x: f64) -> String {
    if !x.is_finite() {
        return format!("{x}");
    }
    if x == 0.0 {
        // Also -0, and log10 below would be -inf.
        return "0".into();
    }
    if !(1e-3..1e7).contains(&x.abs()) {
        return sci(x);
    }
    let digits = if x.abs() >= 100.0 {
        0
    } else if x.abs() >= 10.0 {
        1
    } else if x.abs() >= 1.0 {
        2
    } else {
        // Three significant figures below 1.
        (2 - x.abs().log10().floor() as i32).clamp(2, 6) as usize
    };
    let s = format!("{x:.digits$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

/// `1234567` as `1,234,567`.
fn group_digits(n: i64) -> String {
    let s = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

/// A complex number as text, `-0.1226 + 0.7449i`.
pub fn complex_text(c: Complex) -> String {
    let sign = if c.im < 0.0 { '-' } else { '+' };
    format!("{:.4} {sign} {:.4}i", c.re, c.im.abs())
}

/// `²`, `³`, `⁴`...
fn superscript(n: u32) -> String {
    const DIGITS: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];
    n.to_string()
        .chars()
        .map(|c| DIGITS[c.to_digit(10).unwrap_or(0) as usize])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn julia(c: Complex) -> Facts {
        facts(&Subject {
            type_name: "julia".into(),
            type_title: "Julia".into(),
            form: Form::Julia,
            partner: Some("Mandelbrot".into()),
            param: c,
            center: Complex::ZERO,
            mag: 2.0 / 3.0,
            ..Subject::default()
        })
    }

    fn text(f: &Facts, name: &str) -> String {
        f.decided(name)
            .map(|v| v.to_string())
            .unwrap_or_else(|| panic!("{name} not decided: {:?}", f.get(name)))
    }

    #[test]
    fn known_points_of_the_mandelbrot_set() {
        // The period-2 disk (the "basilica" Julia set).
        let f = julia(Complex::new(-1.0, 0.0));
        assert_eq!(text(&f, "c_where"), "inside");
        assert_eq!(text(&f, "c_period"), "2");
        assert_eq!(text(&f, "c_bulb"), "1/2");
        assert_eq!(text(&f, "c_component"), "bulb");

        // The centre of the 1/3 bulb (the "Douady rabbit").
        let f = julia(Complex::new(-0.122_561, 0.744_862));
        assert_eq!(text(&f, "c_where"), "inside");
        assert_eq!(text(&f, "c_period"), "3");
        assert_eq!(text(&f, "c_bulb"), "1/3");
        // Its mirror image is the 2/3 bulb.
        let f = julia(Complex::new(-0.122_561, -0.744_862));
        assert_eq!(text(&f, "c_bulb"), "2/3");

        // c = i: 0, i, -1+i, -i, -1+i, ... lands on a repelling 2-cycle.
        let f = julia(Complex::new(0.0, 1.0));
        assert_eq!(text(&f, "c_where"), "edge");
        assert_eq!(text(&f, "c_misiurewicz"), "yes");

        // c = 0.3 is outside (right of the cusp at 0.25): Cantor dust.
        let f = julia(Complex::new(0.3, 0.0));
        assert_eq!(text(&f, "c_where"), "outside");
        assert!(f.decided("c_escape").is_some());
        assert!(f.get("c_distance").is_some());
        assert!(f.get("c_period").is_none());

        // The real period-3 minibrot near -1.7549 is a period-3 component
        // but no bulb: it does not touch the cardioid.
        let f = julia(Complex::new(-1.754_877_67, 0.0));
        assert_eq!(text(&f, "c_period"), "3");
        assert_eq!(text(&f, "c_component"), "component");
        assert!(f.get("c_bulb").is_none());

        // A period-4 bulb on the 1/2 bulb (centre near -1.3107): a
        // component, not a bulb of the cardioid.
        let f = julia(Complex::new(-1.310_702_64, 0.0));
        assert_eq!(text(&f, "c_period"), "4");
        assert_eq!(text(&f, "c_component"), "component");
        assert!(f.get("c_bulb").is_none());

        // c = -2, the tip: 0, -2, 2, 2, ... lands on the repelling fixed point 2.
        let f = julia(Complex::new(-2.0, 0.0));
        assert_eq!(text(&f, "c_where"), "edge");
        assert_eq!(text(&f, "c_misiurewicz"), "yes");

        // c = 0: the main cardioid, a single fixed point (the circle).
        let f = julia(Complex::ZERO);
        assert_eq!(text(&f, "c_component"), "cardioid");
        assert_eq!(text(&f, "c_period"), "1");
    }

    #[test]
    fn the_default_view_centre_is_in_the_cardioid() {
        let f = facts(&Subject::default());
        assert_eq!(text(&f, "center_where"), "inside");
        assert_eq!(text(&f, "center_component"), "cardioid");
        assert_eq!(text(&f, "center_period"), "1");
        assert_eq!(text(&f, "formula"), "z² + c");
        assert!(f.get("scale").is_none(), "the whole set needs no scale");
    }

    #[test]
    fn more_bulbs_are_named_by_their_rotation() {
        for (p, q) in [(1, 4), (3, 4), (1, 5), (2, 5), (1, 7), (3, 7)] {
            let (centre, _) = bulb_disk(p, q);
            let f = julia(centre);
            assert_eq!(f.decided("c_period"), Some(&Value::Int(i64::from(q))));
            assert_eq!(
                text(&f, "c_bulb"),
                format!("{p}/{q}"),
                "{p}/{q} at {centre:?}"
            );
        }
    }

    #[test]
    fn the_cusp_and_bulb_edges_are_not_claimed_inside() {
        // On the boundary of the cardioid: the cusp, c = 1/4 (parabolic).
        let f = julia(Complex::new(0.25, 0.0));
        assert_ne!(f.decided("c_where"), Some(&Value::Text("inside".into())));
        // A point where the 1/2 disk meets the cardioid.
        let f = julia(Complex::new(-0.75, 0.0));
        assert_ne!(f.decided("c_where"), Some(&Value::Text("inside".into())));
    }

    #[test]
    fn higher_degrees_use_the_same_tests() {
        let base = Subject {
            type_name: "julia4".into(),
            form: Form::Julia,
            unicritical: Some(4),
            ..Subject::default()
        };
        let f = facts(&Subject {
            param: Complex::ZERO,
            ..base.clone()
        });
        assert_eq!(text(&f, "c_where"), "inside");
        assert_eq!(text(&f, "formula"), "z⁴ + c");
        let f = facts(&Subject {
            param: Complex::new(1.0, 0.0),
            ..base
        });
        assert_eq!(text(&f, "c_where"), "outside");
    }

    #[test]
    fn other_types_get_no_set_membership_claims() {
        for form in [Form::Julia, Form::Mandelbrot, Form::Other, Form::Formula] {
            let f = facts(&Subject {
                type_name: "lambda".into(),
                form,
                unicritical: None,
                param: Complex::new(0.85, 0.6),
                ..Subject::default()
            });
            for name in ["c_where", "c_period", "center_where", "degree", "formula"] {
                assert!(f.get(name).is_none(), "{name} for {form:?}");
            }
        }
        // A start offset changes the set: no claims about the centre, and
        // the offset is reported instead.
        let f = facts(&Subject {
            param: Complex::new(0.1, 0.0),
            ..Subject::default()
        });
        for name in ["center_where", "degree", "formula"] {
            assert!(f.get(name).is_none(), "{name}");
        }
        assert_eq!(text(&f, "start_offset"), "0.1000 + 0.0000i");
    }

    #[test]
    fn deep_centres_are_not_judged_in_f64() {
        let f = facts(&Subject {
            center: Complex::new(-1.0, 0.0),
            mag: 1e20,
            view_width: 1e-19,
            ..Subject::default()
        });
        assert!(f.get("center_where").is_none());
        assert_eq!(f.decided("deep"), Some(&Value::Bool(true)));
        assert_eq!(f.decided("degree"), Some(&Value::Int(2)));
    }

    #[test]
    fn ifs_facts() {
        let s = |stretch: Vec<f64>| Subject {
            form: Form::Drawn,
            unicritical: None,
            partner: None,
            drawn: Some(DrawnSubject::Ifs {
                name: "fern".into(),
                stretch,
            }),
            ..Subject::default()
        };
        let f = facts(&s(vec![0.16, 0.85, 0.34, 0.37]));
        assert_eq!(f.decided("ifs_maps"), Some(&Value::Int(4)));
        assert_eq!(f.decided("ifs_contracting"), Some(&Value::Bool(true)));
        assert_eq!(text(&f, "ifs_shrink"), "0.85");
        let f = facts(&s(vec![0.5, 1.2]));
        assert_eq!(f.decided("ifs_contracting"), Some(&Value::Bool(false)));
        // Drawn pictures have no iteration count or scale comparison.
        assert!(f.get("max_iter").is_none() && f.get("scale").is_none());
    }

    #[test]
    fn scale_comparisons() {
        assert_eq!(scale_text(0.5), None);
        let s = scale_text(1e-9).unwrap();
        assert_eq!(
            s,
            "If the whole set were as wide as the Earth, this view would be about as wide as \
             a coin (1.27 cm)."
        );
        let s = scale_text(1e-20).unwrap();
        assert!(
            s.contains("a light year") && s.contains("a human hair"),
            "{s}"
        );
        let s = scale_text(1e-40).unwrap();
        assert!(
            s.contains("observable universe") && s.contains("ten times wider"),
            "{s}"
        );
        let s = scale_text(1e-55).unwrap();
        assert!(
            s.contains("times narrower than the smallest distance"),
            "{s}"
        );
        let s = scale_text(1e-70).unwrap();
        assert!(s.contains("Planck"), "{s}");
        // Every depth to 10^300 gives a sentence.
        for e in 1..300 {
            assert!(scale_text(10f64.powi(-e)).is_some(), "10^-{e}");
        }
    }

    #[test]
    fn numbers_read_well() {
        assert_eq!(short_number(2.5), "2.5");
        // A view at magnification 1 has mag_exp 0.
        assert_eq!(short_number(0.0), "0");
        assert_eq!(short_number(-0.0), "0");
        assert_eq!(short_number(0.012_34), "0.0123");
        assert_eq!(short_number(123.4), "123");
        assert_eq!(short_number(1e-9), "1.0 × 10^-9");
        assert_eq!(Value::Int(1_234_567).to_string(), "1,234,567");
        assert_eq!(
            complex_text(Complex::new(-0.1226, -0.7449)),
            "-0.1226 - 0.7449i"
        );
        assert_eq!(superscript(12), "¹²");
    }

    #[test]
    fn facts_are_quick() {
        // Worst case: a point inside the set near its edge (no early exit).
        let start = std::time::Instant::now();
        let _ = julia(Complex::new(-0.75, 0.01));
        let _ = julia(Complex::new(0.2499, 0.0));
        assert!(start.elapsed().as_millis() < 200, "{:?}", start.elapsed());
    }

    #[test]
    fn every_fact_set_is_listed() {
        let mut subjects = vec![Subject::default()];
        for c in [
            Complex::new(-1.0, 0.0),
            Complex::new(0.0, 1.0),
            Complex::new(0.3, 0.0),
        ] {
            subjects.push(Subject {
                form: Form::Julia,
                param: c,
                mag: 1e20,
                view_width: 1e-19,
                ..Subject::default()
            });
        }
        subjects.push(Subject {
            form: Form::Drawn,
            unicritical: None,
            drawn: Some(DrawnSubject::Ifs {
                name: "fern".into(),
                stretch: vec![0.16, 0.85, 0.34, 0.37],
            }),
            ..Subject::default()
        });
        for s in subjects {
            for (name, _) in facts(&s).iter() {
                assert!(is_fact(name), "{name}");
            }
        }
    }
}
