// SPDX-License-Identifier: GPL-3.0-or-later

//! From a `.par` entry's settings to a program the renderer can run.

use std::fmt;
use std::sync::Arc;

use ff_core::attractor;
use ff_core::coloring::{InsideMode, OutsideMode};
use ff_core::drawn::{location_for, Drawn};
use ff_core::ir::{Func, Program, ProgramParams};
use ff_core::{Complex, Location};
use ff_formula::builtins::{self, BuiltinType};
use ff_formula::{FormulaError, FrmFile};

use crate::par::{Embedded, EmbeddedKind, ParView};

/// Fractint's default iteration limit.
pub const FRACTINT_MAX_ITER: u32 = 150;

/// Default corners for `type=formula`, as in Fractint.
pub const FORMULA_CORNERS: [f64; 4] = [-2.0, 2.0, -1.5, 1.5];

/// A fractal ready to render.
#[derive(Clone, Debug)]
pub struct Resolved {
    /// What it is, for messages: the type, or the formula and its file.
    pub title: String,
    /// The program; `fn1`..`fn4` are bound from `params.fns` when compiled.
    pub program: Arc<Program>,
    /// Parameters with the type's rules applied.
    pub params: ProgramParams,
    /// Where to look.
    pub location: Location,
    /// The centre as written, when it has more digits than `location` holds.
    pub center_text: Option<[String; 2]>,
    /// The built-in type, unless this is a formula.
    pub builtin: Option<&'static BuiltinType>,
    /// For a formula: the file it came from.
    pub formula_file: Option<String>,
    /// For a formula: its definition as written (without an `frm:` prefix),
    /// so a saved entry can carry it along.
    pub formula_source: Option<String>,
    /// The entry's coloring settings.
    pub coloring: ParColoring,
    /// For L-systems, IFS and attractors: what to draw. `program` is then
    /// the Mandelbrot set as a stand-in and only `params.max_iter` is used.
    pub drawn: Option<DrawnFractal>,
    /// Settings that were ignored.
    pub warnings: Vec<String>,
}

/// A drawn fractal (L-system, IFS or attractor) and its parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawnFractal {
    /// What to draw.
    pub drawn: Drawn,
    /// `params=`: the first four numbers.
    pub params: [f64; 4],
}

impl DrawnFractal {
    /// The `.par` arguments that name its definition: `lfile=` and
    /// `lname=`, or `ifsfile=` and `ifs=`. Empty for attractors.
    pub fn file_args(&self) -> Vec<(String, String)> {
        match &self.drawn {
            Drawn::LSystem { system, file } => vec![
                ("lfile".to_string(), file.clone()),
                ("lname".to_string(), system.name.clone()),
            ],
            Drawn::Ifs { system, file } => vec![
                ("ifsfile".to_string(), file.clone()),
                ("ifs".to_string(), system.name.clone()),
            ],
            Drawn::Attractor(_) => Vec::new(),
        }
    }
}

/// The coloring settings of a `.par` entry.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParColoring {
    /// `inside=`.
    pub inside: Option<InsideMode>,
    /// `outside=`.
    pub outside: Option<OutsideMode>,
    /// `proximity=`.
    pub proximity: Option<f64>,
    /// `cyclerange=`.
    pub cycle_range: Option<[u32; 2]>,
    /// The palette, 256 colors: from inline `colors=`, or from the map file
    /// once [`crate::disk`] has loaded it.
    pub palette: Option<Vec<[u8; 3]>>,
    /// The `.map` file named by `colors=@name`.
    pub map_name: Option<String>,
}

impl ParColoring {
    /// Reads the coloring settings of `view`, decoding inline colors.
    pub fn from_view(view: &ParView, warnings: &mut Vec<String>) -> Self {
        let mut c = ParColoring {
            inside: view.inside,
            outside: view.outside,
            proximity: view.proximity,
            cycle_range: view.cycle_range,
            ..ParColoring::default()
        };
        if let Some(colors) = view.colors.as_deref().map(str::trim) {
            if let Some(name) = colors.strip_prefix('@') {
                c.map_name = Some(name.trim().to_string());
            } else if !colors.is_empty() {
                let (palette, w) = crate::colors::decode_inline(colors);
                warnings.extend(w.into_iter().map(|w| format!("`colors`: {w}")));
                c.palette = Some(palette);
            }
        }
        c
    }

    /// Whether the entry sets any coloring at all.
    pub fn is_empty(&self) -> bool {
        *self == ParColoring::default()
    }
}

/// Why an entry cannot be rendered.
#[derive(Debug)]
pub enum ResolveError {
    /// `type=` names no type Fractal Forge knows.
    UnknownType(String),
    /// `type=formula` without `formulaname=`, or a formula file that could not be read.
    MissingFormula(String),
    /// The formula does not compile.
    Formula(FormulaError),
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ResolveError::UnknownType(t) => write!(f, "fractal type `{t}` is not supported (yet)"),
            ResolveError::MissingFormula(m) => f.write_str(m),
            ResolveError::Formula(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ResolveError {}

fn functions(names: &[String], fns: &mut [Func; 4], warnings: &mut Vec<String>) {
    for (slot, name) in fns.iter_mut().zip(names) {
        match Func::fn_choice(name) {
            Some(f) => *slot = f,
            None => warnings.push(format!("unknown function `{name}` ignored")),
        }
    }
}

fn params_from(values: &[f64; 10]) -> [Complex; 5] {
    std::array::from_fn(|i| Complex::new(values[2 * i], values[2 * i + 1]))
}

/// Resolves a built-in type with the entry's settings applied.
pub fn resolve_builtin(t: &'static BuiltinType, view: &ParView) -> Resolved {
    let mut warnings = Vec::new();
    let mut params = t.default_params();
    if let Some(p) = &view.params {
        params.p = params_from(p);
    }
    functions(&view.functions, &mut params.fns, &mut warnings);
    if let Some(b) = view.bailout {
        params.bailout = b;
    }
    if let Some(test) = view.bailout_test {
        params.bailout_test = test;
    }
    params.max_iter = view.max_iter.unwrap_or(FRACTINT_MAX_ITER);
    let params = t.effective_params(&params);
    let coloring = ParColoring::from_view(view, &mut warnings);
    Resolved {
        title: t.name.to_string(),
        program: t.program(&params.fns),
        params,
        center_text: view.center_text.clone(),
        location: view.location.unwrap_or(Location::Corners {
            corners: t.corners,
            third: None,
        }),
        builtin: Some(t),
        formula_file: None,
        formula_source: None,
        coloring,
        drawn: None,
        warnings,
    }
}

/// Resolves an entry's settings. `embedded` holds the formulas of the `.par`
/// file itself, which win over `formulafile=`; `open_frm` reads a formula file
/// by the name the entry gives.
pub fn resolve(
    view: &ParView,
    embedded: &FrmFile,
    open_frm: &mut dyn FnMut(&str) -> Result<FrmFile, String>,
) -> Result<Resolved, ResolveError> {
    let type_name = view.fractal_type.as_deref().unwrap_or("mandel");
    if let Some(r) = resolve_drawn(view, &[], &mut |name| {
        Err(format!("`{name}` is not available here"))
    }) {
        return r;
    }
    if type_name != "formula" {
        let t = builtins::find(type_name)
            .ok_or_else(|| ResolveError::UnknownType(type_name.to_string()))?;
        return Ok(resolve_builtin(t, view));
    }

    let name = view.formula_name.as_deref().ok_or_else(|| {
        ResolveError::MissingFormula("`type=formula` needs `formulaname=`".into())
    })?;
    let (program, source, definition) = if let Some(entry) = embedded.find(name) {
        let p = embedded.compile(entry).map_err(ResolveError::Formula)?;
        (
            p,
            embedded
                .file_name
                .clone()
                .unwrap_or_else(|| "this file".to_string()),
            embedded.definition(entry).to_string(),
        )
    } else {
        let file_name = view.formula_file.as_deref().unwrap_or("fractint.frm");
        let file = open_frm(file_name).map_err(ResolveError::MissingFormula)?;
        let p = file.compile_named(name).map_err(ResolveError::Formula)?;
        let definition = file
            .find(name)
            .map(|e| file.definition(e).to_string())
            .unwrap_or_default();
        (p, file_name.to_string(), definition)
    };

    let mut warnings = Vec::new();
    let mut params = ProgramParams::default();
    if let Some(p) = &view.params {
        params.p = params_from(p);
    }
    functions(&view.functions, &mut params.fns, &mut warnings);
    if let Some(b) = view.bailout {
        params.bailout = b;
    }
    if let Some(test) = view.bailout_test {
        params.bailout_test = test;
    }
    params.max_iter = view.max_iter.unwrap_or(FRACTINT_MAX_ITER);
    let coloring = ParColoring::from_view(view, &mut warnings);
    Ok(Resolved {
        title: format!("{} ({source})", program.name),
        program: Arc::new(program),
        params,
        center_text: view.center_text.clone(),
        location: view.location.unwrap_or(Location::Corners {
            corners: FORMULA_CORNERS,
            third: None,
        }),
        builtin: None,
        formula_file: Some(source),
        formula_source: Some(definition),
        coloring,
        drawn: None,
        warnings,
    })
}

/// Whether `type=` names a drawn type: `lsystem`, `ifs`, `ifs3d` or one of
/// the attractors.
pub fn is_drawn_type(name: &str) -> bool {
    matches!(name, "lsystem" | "ifs" | "ifs3d") || attractor::find(name).is_some()
}

/// Reads a `.l` or `.ifs` file by the name an entry gives: the file's name
/// as found, and its text.
pub type OpenText<'a> = &'a mut dyn FnMut(&str) -> Result<(String, String), String>;

/// The last argument `key` that the view keeps as written.
fn kept<'v>(view: &'v ParView, key: &str) -> Option<&'v str> {
    view.kept
        .iter()
        .rev()
        .find(|a| a.key == key)
        .map(|a| a.value.trim())
        .filter(|v| !v.is_empty())
}

/// The definition `name` of `kind`: embedded in the `.par` file, or read
/// from `file` with `open_text`. Returns the file name to save and its text.
fn definition_text(
    kind: EmbeddedKind,
    name: &str,
    file: &str,
    embedded: &[Embedded],
    open_text: OpenText,
) -> Result<(String, String), ResolveError> {
    if let Some(e) = embedded
        .iter()
        .find(|e| e.kind == kind && e.name.eq_ignore_ascii_case(name))
    {
        return Ok((file.to_string(), e.text.clone()));
    }
    let (_, text) = open_text(file).map_err(ResolveError::MissingFormula)?;
    // Saved entries name the file as the entry did, not as found on disk.
    Ok((file.to_string(), text))
}

/// Resolves an entry of a drawn type ([`is_drawn_type`]); `None` for every
/// other type. Definitions embedded in the `.par` file (`lsys:`, `ifs:`) win
/// over `lfile=` and `ifsfile=`, which `open_text` reads. L-systems are
/// framed to fit the drawing, as Fractint does; IFS and attractors use the
/// entry's corners when it has them.
pub fn resolve_drawn(
    view: &ParView,
    embedded: &[Embedded],
    open_text: OpenText,
) -> Option<Result<Resolved, ResolveError>> {
    let type_name = view.fractal_type.as_deref().unwrap_or("mandel");
    if !is_drawn_type(type_name) {
        return None;
    }
    Some(resolve_drawn_type(type_name, view, embedded, open_text))
}

fn resolve_drawn_type(
    type_name: &str,
    view: &ParView,
    embedded: &[Embedded],
    open_text: OpenText,
) -> Result<Resolved, ResolveError> {
    let mut warnings = Vec::new();
    let missing =
        |what: &str| ResolveError::MissingFormula(format!("`type={type_name}` needs `{what}=`"));
    let drawn = match type_name {
        "lsystem" => {
            let name = kept(view, "lname").ok_or_else(|| missing("lname"))?;
            let file = kept(view, "lfile").unwrap_or("fractint.l");
            let (file, text) =
                definition_text(EmbeddedKind::LSystem, name, file, embedded, open_text)?;
            let entry = crate::lsys::find(&text, name).ok_or_else(|| {
                ResolveError::MissingFormula(format!("no L-system `{name}` in `{file}`"))
            })?;
            warnings.extend(entry.warnings.into_iter().map(|w| format!("{name}: {w}")));
            let system = entry
                .system
                .map_err(|e| ResolveError::MissingFormula(format!("{name}: {e}")))?;
            Drawn::LSystem {
                system: Arc::new(system),
                file,
            }
        }
        "ifs" | "ifs3d" => {
            let name = kept(view, "ifs")
                .or_else(|| kept(view, "ifs3d"))
                .ok_or_else(|| missing("ifs"))?;
            let file = kept(view, "ifsfile").unwrap_or("fractint.ifs");
            let (file, text) = definition_text(EmbeddedKind::Ifs, name, file, embedded, open_text)?;
            let entry = crate::ifs::find(&text, name).ok_or_else(|| {
                ResolveError::MissingFormula(format!("no IFS `{name}` in `{file}`"))
            })?;
            warnings.extend(entry.warnings.into_iter().map(|w| format!("{name}: {w}")));
            let system = entry
                .system
                .map_err(|e| ResolveError::MissingFormula(format!("{name}: {e}")))?;
            Drawn::Ifs {
                system: Arc::new(system),
                file,
            }
        }
        other => Drawn::Attractor(
            attractor::find(other).ok_or_else(|| ResolveError::UnknownType(other.to_string()))?,
        ),
    };
    let mut params = drawn.default_params();
    if let Some(p) = &view.params {
        params.copy_from_slice(&p[..4]);
    }
    let location = match (&drawn, view.location) {
        (Drawn::LSystem { .. }, _) | (_, None) => location_for(drawn.frame(params)),
        (_, Some(location)) => location,
    };
    let mandel = builtins::find("mandel").expect("mandel is built in");
    let mut program_params = mandel.default_params();
    program_params.max_iter = view.max_iter.unwrap_or(FRACTINT_MAX_ITER);
    let coloring = ParColoring::from_view(view, &mut warnings);
    Ok(Resolved {
        title: drawn.title(),
        program: mandel.program(&program_params.fns),
        params: program_params,
        location,
        center_text: match (&drawn, view.location) {
            (Drawn::LSystem { .. }, _) => None,
            _ => view.center_text.clone(),
        },
        builtin: None,
        formula_file: None,
        formula_source: None,
        coloring,
        drawn: Some(DrawnFractal { drawn, params }),
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::par::ParFile;

    const FILE: &str = "\
Plain { type=julia params=0.25/0.5 maxiter=99 inside=bof60 outside=summ colors=000zzz cyclerange=2/200 }
Mapped { type=mandel colors=@blues.map inside=0 outside=nonsense proximity=0.5 }
Fns { type=fn*fn function=cos/exp/bogus }
Embedded { type=formula formulaname=Squarer formulafile=elsewhere.frm params=1/2/3 }
External { type=formula formulafile=mine.frm formulaname=Cuber }
Missing { type=formula formulafile=none.frm formulaname=X }
Unknown { type=lyapunov }
frm:Squarer { z = pixel: z = sqr(z) + p1, |z| <= 4 }
";

    fn open(name: &str) -> Result<FrmFile, String> {
        match name {
            "mine.frm" => Ok(FrmFile::parse(
                Some(name),
                "Cuber { z = pixel: z = z^3 + p1, |z| <= 4 }",
            )),
            _ => Err(format!("cannot open `{name}`")),
        }
    }

    fn get(name: &str) -> Result<Resolved, ResolveError> {
        let f = ParFile::parse(Some("t.par"), FILE);
        let e = f.find(name).expect("entry");
        resolve(&e.view(), &f.formulas, &mut open)
    }

    #[test]
    fn builtin_types_take_the_entry_settings() {
        let r = get("Plain").unwrap();
        assert_eq!(r.title, "julia");
        assert_eq!(r.params.p[0], Complex::new(0.25, 0.5));
        assert_eq!(r.params.max_iter, 99);
        assert!(!r.params.ismand);
        assert!(matches!(r.location, Location::Corners { .. }));
        let f = get("Fns").unwrap();
        assert_eq!(f.params.fns[..2], [Func::Cos, Func::Exp]);
        assert_eq!(f.warnings.len(), 1);
        assert_eq!(f.params.max_iter, FRACTINT_MAX_ITER);
    }

    #[test]
    fn coloring_settings_are_read() {
        let p = get("Plain").unwrap();
        assert_eq!(p.coloring.inside, Some(InsideMode::Bof60));
        assert_eq!(p.coloring.outside, Some(OutsideMode::Summ));
        assert_eq!(p.coloring.cycle_range, Some([2, 200]));
        let pal = p.coloring.palette.expect("inline colors");
        assert_eq!(pal[0], [0, 0, 0]);
        assert_eq!(pal[1], [255, 255, 255]);
        let m = get("Mapped").unwrap();
        assert_eq!(m.coloring.map_name.as_deref(), Some("blues.map"));
        assert_eq!(m.coloring.inside, Some(InsideMode::Color(0)));
        assert_eq!(m.coloring.outside, None);
        assert_eq!(m.coloring.proximity, Some(0.5));
        assert!(m.coloring.palette.is_none());
        assert!(get("Fns").unwrap().coloring.is_empty());
    }

    #[test]
    fn formulas_come_from_the_file_or_a_formula_file() {
        let e = get("Embedded").unwrap();
        assert_eq!(e.title, "Squarer (t.par)");
        assert_eq!(
            e.formula_source.as_deref(),
            Some("Squarer { z = pixel: z = sqr(z) + p1, |z| <= 4 }")
        );
        assert_eq!(e.formula_file.as_deref(), Some("t.par"));
        assert_eq!(e.params.p[1], Complex::new(3.0, 0.0));
        let x = get("External").unwrap();
        assert_eq!(x.title, "Cuber (mine.frm)");
        assert!(matches!(
            get("Missing"),
            Err(ResolveError::MissingFormula(_))
        ));
        assert!(matches!(get("Unknown"), Err(ResolveError::UnknownType(_))));
    }
}
