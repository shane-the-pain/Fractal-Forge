// SPDX-License-Identifier: GPL-3.0-or-later

//! The document: everything that defines the image, independent of the GUI.

use std::path::PathBuf;
use std::sync::Arc;

use ff_color::{ColorSettings, Gradient, Palette};
use ff_core::bigfix::{frac_limbs_for, frac_limbs_for_text};
use ff_core::drawn::{location_for, Drawn};
use ff_core::ir::{FrameConsts, Program, ProgramParams};
use ff_core::{BigComplex, Complex, FeComplex, Location, PrecisionMode, View, DEFAULT_MAX_ITER};
use ff_formats::save::{self, SaveState};
use ff_formats::{ParEntry, ParView};
use ff_formula::builtins::{self, BuiltinType};
use ff_render::FormulaParams;

/// Where the program comes from.
#[derive(Clone, Debug)]
pub enum Source {
    /// A built-in type.
    Builtin(&'static BuiltinType),
    /// A formula from a file.
    Formula {
        /// The compiled formula, `fn` slots unbound.
        program: Arc<Program>,
        /// The file it came from, for display.
        file: String,
        /// Its definition as written, saved next to `.par` entries that use it.
        definition: Arc<str>,
    },
    /// An L-system, IFS or attractor: drawn rather than iterated per pixel.
    /// Its parameters are `params.p[0]` and `params.p[1]` (real, imaginary).
    Drawn(Drawn),
}

impl PartialEq for Source {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Source::Builtin(a), Source::Builtin(b)) => a.name == b.name,
            (
                Source::Formula {
                    program: a,
                    file: fa,
                    ..
                },
                Source::Formula {
                    program: b,
                    file: fb,
                    ..
                },
            ) => Arc::ptr_eq(a, b) && fa == fb,
            (Source::Drawn(a), Source::Drawn(b)) => a == b,
            _ => false,
        }
    }
}

/// What is being explored.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    /// Location.
    pub view: View,
    /// Max iterations at the default view (or always, without auto scaling).
    pub base_max_iter: u32,
    /// Raise max iterations with zoom depth.
    pub auto_max_iter: bool,
    /// Color pass settings.
    pub colors: ColorSettings,
    /// The palette the color pass indexes.
    pub palette: Palette,
    /// Where the palette came from, for display ("Forge", a `.map` file name).
    pub palette_name: String,
    /// The gradient the palette was baked from, while it is still editable
    /// as a gradient.
    pub gradient: Option<Gradient>,
    /// The fractal type or formula.
    pub source: Source,
    /// Parameters as the user set them (the type's rules apply on top).
    pub params: ProgramParams,
    /// The `.map` file the palette came from and the colors it gave, while
    /// the palette is that file's (saving then writes `colors=@name`).
    pub palette_map: Option<(String, Palette)>,
    /// The x magnification factor, rotation and skew (degrees) of the
    /// frame, as in `center-mag`.
    pub frame_terms: [f64; 3],
    /// The `.par` entry the image was loaded from, so saving updates it.
    pub origin: Option<Origin>,
    /// The centre at full precision; `view.center` is its nearest `f64`.
    /// Deep zooms move this one (see [`Document::move_view`]).
    pub precise_center: BigComplex,
    /// The precision mode the user forced from the status bar; `None`
    /// picks one by depth.
    pub precision: Option<PrecisionMode>,
}

/// The `.par` entry an image was loaded from.
#[derive(Clone, Debug, PartialEq)]
pub struct Origin {
    /// The entry name.
    pub name: String,
    /// Its comments.
    pub comments: Vec<String>,
    /// The file it is in.
    pub file: Option<PathBuf>,
    /// Its settings as read (with the arguments Fractal Forge does not use).
    pub view: ParView,
    /// The image as loaded, to tell which settings changed since.
    pub loaded: SaveState,
}

/// Entries a gradient is baked into by default.
pub const GRADIENT_ENTRIES: usize = 1024;

impl Default for Document {
    fn default() -> Self {
        let mandel = builtins::find("mandel").expect("mandel is built in");
        Self {
            view: View::MANDELBROT_DEFAULT,
            base_max_iter: DEFAULT_MAX_ITER,
            auto_max_iter: true,
            colors: ColorSettings::default(),
            palette: Palette::from_gradient(&Gradient::forge(), GRADIENT_ENTRIES),
            palette_name: "Forge".to_string(),
            gradient: Some(Gradient::forge()),
            source: Source::Builtin(mandel),
            params: mandel.default_params(),
            palette_map: None,
            frame_terms: PLAIN_TERMS,
            origin: None,
            precise_center: BigComplex::from_complex(View::MANDELBROT_DEFAULT.center, 1),
            precision: None,
        }
    }
}

/// Magnification from which saved centres carry every digit as text: `f64`
/// holds about 16 significant digits, and a view needs `log10(mag) + 8`.
const TEXT_CENTER_MAG: f64 = 1e8;

/// `frame_terms` of a plain view: no stretch, rotation or skew.
pub const PLAIN_TERMS: [f64; 3] = [1.0, 0.0, 0.0];

impl Document {
    /// The iteration limit actually used.
    pub fn max_iter(&self) -> u32 {
        if self.auto_max_iter {
            self.view.auto_max_iter(self.base_max_iter)
        } else {
            self.base_max_iter
        }
    }

    /// The built-in type, if the source is one.
    pub fn builtin(&self) -> Option<&'static BuiltinType> {
        match self.source {
            Source::Builtin(t) => Some(t),
            Source::Formula { .. } | Source::Drawn(_) => None,
        }
    }

    /// The L-system, IFS or attractor, if the source is one.
    pub fn drawn(&self) -> Option<&Drawn> {
        match &self.source {
            Source::Drawn(d) => Some(d),
            _ => None,
        }
    }

    /// A drawn fractal's four parameters.
    pub fn drawn_params(&self) -> [f64; 4] {
        let [a, b] = [self.params.p[0], self.params.p[1]];
        [a.re, a.im, b.re, b.im]
    }

    /// Sets a drawn fractal's four parameters.
    pub fn set_drawn_params(&mut self, v: [f64; 4]) {
        self.params.p[0] = Complex::new(v[0], v[1]);
        self.params.p[1] = Complex::new(v[2], v[3]);
    }

    /// The type or formula name, for display.
    pub fn title(&self) -> String {
        match &self.source {
            Source::Builtin(t) => t.title.to_string(),
            Source::Formula { program, file, .. } => format!("{} ({file})", program.name),
            Source::Drawn(d) => d.title(),
        }
    }

    /// The program to run, `fn` slots unbound. Drawn fractals have none:
    /// they get the Mandelbrot set as a stand-in that nothing runs.
    pub fn program(&self) -> Arc<Program> {
        match &self.source {
            Source::Builtin(t) => t.program(&self.params.fns),
            Source::Formula { program, .. } => Arc::clone(program),
            Source::Drawn(_) => builtins::find("mandel")
                .expect("mandel is built in")
                .program(&self.params.fns),
        }
    }

    /// How many `fn` slots the program uses.
    pub fn fn_count(&self) -> usize {
        match &self.source {
            Source::Builtin(t) => t.fns,
            Source::Formula { program, .. } => usize::from(program.fn_slots),
            Source::Drawn(_) => 0,
        }
    }

    /// The parameters the renderer uses.
    pub fn effective_params(&self) -> ProgramParams {
        let mut p = match self.source {
            Source::Builtin(t) => t.effective_params(&self.params),
            Source::Formula { .. } | Source::Drawn(_) => self.params.clone(),
        };
        p.max_iter = self.max_iter();
        self.colors.apply_tracks(&mut p);
        p
    }

    /// Uses `gradient` as the palette, baked to `entries` colors.
    pub fn set_gradient(&mut self, name: &str, gradient: Gradient, entries: usize) {
        self.palette = Palette::from_gradient(&gradient, entries);
        self.gradient = Some(gradient);
        self.palette_name = name.to_string();
        self.palette_map = None;
    }

    /// Uses a fixed list of colors (an edited or generated palette) as the palette.
    pub fn set_palette(&mut self, name: &str, palette: Palette) {
        self.palette = palette;
        self.gradient = None;
        self.palette_name = name.to_string();
        self.palette_map = None;
    }

    /// Uses the colors of the `.map` file `name` as the palette.
    pub fn set_map_palette(&mut self, name: &str, palette: Palette) {
        self.set_palette(name, palette.clone());
        self.palette_map = Some((name.to_string(), palette));
    }

    /// Fraction limbs the centre needs at this depth (for canvases up to 8K
    /// pixels high).
    fn center_limbs(&self) -> usize {
        frac_limbs_for(self.view.frame_height() / 8192.0)
    }

    /// Brings [`Self::precise_center`] in line with `view.center` after code
    /// that moved the view in `f64` (a new type, the Julia toggle, an edited
    /// centre): the extra digits stay only while `view.center` is still their
    /// nearest `f64`. Also adds precision as the view gets deeper.
    pub fn sync_precise_center(&mut self) {
        let limbs = self.center_limbs();
        if self.precise_center.to_complex() != self.view.center {
            self.precise_center = BigComplex::from_complex(self.view.center, limbs);
        } else if self.precise_center.frac_limbs() < limbs {
            self.precise_center = self.precise_center.with_frac(limbs);
        }
    }

    /// Moves the centre by `offset`, applied at full precision however small
    /// it is, and sets the magnification.
    pub fn move_view(&mut self, offset: Complex, mag: f64) {
        self.sync_precise_center();
        self.view.mag = mag;
        self.sync_precise_center();
        if offset != Complex::ZERO {
            self.precise_center = self.precise_center.offset(FeComplex::from_complex(offset));
        }
        self.view.center = self.precise_center.to_complex();
    }

    /// The centre as decimal text, when the view is too deep for `f64` to
    /// hold it. An unmoved view loaded from a `.par` entry keeps its text.
    pub fn center_text(&self) -> Option<[String; 2]> {
        if self.view.mag < TEXT_CENTER_MAG {
            return None;
        }
        if let Some([x, y]) = self
            .origin
            .as_ref()
            .and_then(|o| o.loaded.center_text.as_ref())
        {
            let limbs = self.precise_center.frac_limbs();
            if BigComplex::parse(x, y, limbs).as_ref() == Some(&self.precise_center) {
                return Some([x.clone(), y.clone()]);
            }
        }
        let digits = self.view.mag.log10() as usize + 8;
        Some([
            self.precise_center.re.to_decimal(digits),
            self.precise_center.im.to_decimal(digits),
        ])
    }

    /// The location, with the stretch, rotation and skew of a loaded entry.
    pub fn location(&self) -> Location {
        let [xmag, rotation, skew] = self.frame_terms;
        Location::CenterMag {
            center: self.view.center,
            mag: self.view.mag,
            xmag,
            rotation,
            skew,
        }
    }

    /// The image in the terms a `.par` entry can say.
    pub fn save_state(&self) -> SaveState {
        let (fractal_type, formula_name, formula_file) = match &self.source {
            Source::Builtin(t) => (t.name.to_string(), None, None),
            Source::Formula { program, file, .. } => (
                "formula".to_string(),
                Some(program.name.clone()),
                file.to_ascii_lowercase()
                    .ends_with(".frm")
                    .then(|| file.clone()),
            ),
            Source::Drawn(d) => (d.type_name().to_string(), None, None),
        };
        let file_args = match &self.source {
            Source::Drawn(d) => ff_formats::DrawnFractal {
                drawn: d.clone(),
                params: self.drawn_params(),
            }
            .file_args(),
            _ => Vec::new(),
        };
        let params = match &self.source {
            Source::Drawn(_) => {
                let mut all = [0.0; 10];
                all[..4].copy_from_slice(&self.drawn_params());
                all
            }
            _ => save::params_array(&self.params),
        };
        let colors = match &self.palette_map {
            Some((name, p)) if *p == self.palette => format!("@{name}"),
            // Fractint palettes hold 256 colors.
            _ => ff_formats::colors::encode_inline(self.palette.resized(256).colors()),
        };
        SaveState {
            fractal_type,
            formula_name,
            formula_file,
            functions: save::function_names(&self.params, self.fn_count()),
            params,
            location: self.location(),
            center_text: self.center_text(),
            max_iter: self.max_iter(),
            bailout: self.params.bailout,
            bailout_test: self.params.bailout_test,
            inside: self.colors.inside,
            outside: self.colors.outside,
            // The shortest decimal that gives the same f32, so 0.01 stays 0.01.
            proximity: self
                .colors
                .proximity
                .to_string()
                .parse()
                .unwrap_or(save::DEFAULT_PROXIMITY),
            cycle_range: self.colors.cycle_range,
            colors: Some(colors),
            file_args,
        }
    }

    /// The `.par` entry for this image, named `name`, and the formula it uses
    /// (name and definition) to save next to it. An image loaded from an
    /// entry keeps that entry's unchanged settings and extra arguments.
    pub fn par_entry(
        &self,
        name: &str,
        comments: &[String],
    ) -> (ParEntry, Option<save::Definition>) {
        let now = self.save_state();
        let view = match &self.origin {
            Some(o) => o.view.updated(&o.loaded, &now),
            None => now.to_view(),
        };
        let entry = save::entry_for(name, comments, &view);
        let formula = match &self.source {
            Source::Formula {
                program,
                definition,
                ..
            } if !definition.trim().is_empty() => {
                Some(save::Definition::formula(&program.name, definition))
            }
            Source::Drawn(d) => save::Definition::for_drawn(d),
            _ => None,
        };
        (entry, formula)
    }

    /// The `.par` text for this image: the entry, then its formula as an
    /// embedded `frm:` definition. PNG files carry this text.
    pub fn par_text(&self, name: &str, comments: &[String]) -> String {
        let (entry, definition) = self.par_entry(name, comments);
        save::entry_text(&entry, definition.as_ref())
    }

    /// A name for saving: the entry it came from, or one made from the type.
    pub fn suggested_name(&self) -> String {
        match &self.origin {
            Some(o) => o.name.clone(),
            None => {
                let base = match &self.source {
                    Source::Builtin(t) => t.name.to_string(),
                    Source::Formula { program, .. } => program.name.clone(),
                    Source::Drawn(Drawn::LSystem { system, .. }) => system.name.clone(),
                    Source::Drawn(Drawn::Ifs { system, .. }) => system.name.clone(),
                    Source::Drawn(Drawn::Attractor(t)) => t.name.to_string(),
                };
                ff_formats::par::clean_entry_name(&format!("{base}_view"))
            }
        }
    }

    /// Everything the iterate pass needs for a canvas of `size` pixels.
    pub fn formula_params(&self, size: [u32; 2]) -> FormulaParams {
        let location = self.location();
        let map = location.pixel_map(size);
        let (magxmag, rotskew) = location.mag_terms();
        FormulaParams {
            program: self.effective_params(),
            frame: FrameConsts {
                size,
                center: self.view.center,
                magxmag,
                rotskew,
                pixel_step: map.pixel_step(),
            },
            map,
        }
    }

    /// Whether `other` shows a different image (for the undo history):
    /// anything but the color-cycling position and the precision override.
    pub fn differs_from(&self, other: &Document) -> bool {
        let mut a = self.colors;
        let mut b = other.colors;
        a.cycle = 0.0;
        b.cycle = 0.0;
        a != b
            || self.view != other.view
            || !same_value(&self.precise_center, &other.precise_center)
            || self.frame_terms != other.frame_terms
            || self.source != other.source
            || self.params != other.params
            || self.base_max_iter != other.base_max_iter
            || self.auto_max_iter != other.auto_max_iter
            || self.palette != other.palette
    }

    /// Switches to a built-in type with its default parameters and view.
    pub fn set_builtin(&mut self, t: &'static BuiltinType) {
        self.origin = None;
        self.frame_terms = PLAIN_TERMS;
        self.source = Source::Builtin(t);
        self.params = t.default_params();
        self.params.max_iter = self.base_max_iter;
        self.view = Location::Corners {
            corners: t.corners,
            third: None,
        }
        .view();
    }

    /// Switches to a formula with default parameters at Fractint's formula view.
    pub fn set_formula(&mut self, program: Arc<Program>, file: String, definition: &str) {
        self.origin = None;
        self.frame_terms = PLAIN_TERMS;
        self.source = Source::Formula {
            program,
            file,
            definition: definition.into(),
        };
        self.params = ProgramParams::default();
        self.view = Location::Corners {
            corners: ff_formats::resolve::FORMULA_CORNERS,
            third: None,
        }
        .view();
    }

    /// Shows a formula from the formula editor. With `keep_view`, the
    /// view, parameters and functions stay as they are, so an edit (or a
    /// copy of what is on the canvas) redraws in place; a built-in type's
    /// rules (its bailout and Mandelbrot form) carry over as plain
    /// parameters. Otherwise it opens at Fractint's formula view.
    pub fn preview_formula(
        &mut self,
        program: Arc<Program>,
        file: String,
        definition: &str,
        keep_view: bool,
    ) {
        if !keep_view || self.drawn().is_some() {
            self.set_formula(program, file, definition);
            return;
        }
        if let Source::Builtin(t) = self.source {
            let mut p = t.effective_params(&self.params);
            // The cardioid shortcut is the type's alone; the smoothing degree
            // stays, so the copy looks the same until its power is changed.
            p.interior_shortcut = false;
            self.params = p;
        }
        self.origin = None;
        self.source = Source::Formula {
            program,
            file,
            definition: definition.into(),
        };
    }

    /// Switches to an L-system, IFS or attractor with its default
    /// parameters, framed to fit. Lines and per-map colors use Fractint's
    /// palette; densities keep a gradient.
    pub fn set_drawn(&mut self, drawn: Drawn) {
        self.origin = None;
        self.frame_terms = PLAIN_TERMS;
        self.params = ProgramParams::default();
        self.set_drawn_params(drawn.default_params());
        self.params.max_iter = self.base_max_iter;
        self.view = location_for(drawn.frame(self.drawn_params())).view();
        self.sync_precise_center();
        self.use_drawn_colors(&drawn, self.drawn_params());
        self.source = Source::Drawn(drawn);
    }

    /// Shows a changed version of the L-system or IFS on the canvas (from
    /// the Rules panel), keeping the view, its parameters and colors.
    pub fn edit_drawn(&mut self, drawn: Drawn) {
        self.origin = None;
        self.source = Source::Drawn(drawn);
    }

    /// The colors a drawn fractal opens with (see [`ColorSettings::drawn`]).
    fn use_drawn_colors(&mut self, drawn: &Drawn, params: [f64; 4]) {
        let inside_color = self.colors.inside_color;
        if drawn.indexed(params) {
            self.colors = ColorSettings::drawn(true);
            if self.palette_name != "Fractint VGA" {
                self.set_palette("Fractint VGA", Palette::vga());
            }
        } else {
            self.colors = ColorSettings::drawn(false);
            if self.palette_name == "Fractint VGA" {
                self.set_gradient("Forge", Gradient::forge(), GRADIENT_ENTRIES);
            }
        }
        self.colors.inside_color = inside_color;
    }

    /// The type's whole view, where Reset view goes.
    pub fn home_view(&self) -> View {
        let corners = match &self.source {
            Source::Builtin(t) => t.corners,
            Source::Formula { .. } => ff_formats::resolve::FORMULA_CORNERS,
            Source::Drawn(d) => return location_for(d.frame(self.drawn_params())).view(),
        };
        Location::Corners {
            corners,
            third: None,
        }
        .view()
    }

    /// Frames an L-system, IFS or attractor to fit the window.
    pub fn refit_drawn(&mut self) {
        if let Source::Drawn(d) = &self.source {
            self.frame_terms = PLAIN_TERMS;
            self.view = location_for(d.frame(self.drawn_params())).view();
            self.sync_precise_center();
        }
    }

    /// Applies a resolved `.par` entry. The caller records where it came
    /// from in [`Self::origin`] (see [`Self::loaded_from`]).
    pub fn apply_resolved(&mut self, r: &ff_formats::Resolved) {
        self.origin = None;
        if let Some(d) = &r.drawn {
            self.params = ProgramParams::default();
            self.set_drawn_params(d.params);
            self.params.max_iter = r.params.max_iter;
            self.view = r.location.view();
            self.frame_terms = PLAIN_TERMS;
            if let Location::CenterMag {
                xmag,
                rotation,
                skew,
                ..
            } = r.location
            {
                self.frame_terms = [xmag, rotation, skew];
            }
            self.precise_center = BigComplex::from_complex(self.view.center, self.center_limbs());
            self.base_max_iter = r.params.max_iter;
            self.auto_max_iter = false;
            self.use_drawn_colors(&d.drawn, d.params);
            let c = &r.coloring;
            if let Some(range) = c.cycle_range {
                self.colors.cycle_range = range;
            }
            match (&c.palette, &c.map_name) {
                (Some(p), Some(name)) => self.set_map_palette(name, Palette::new(p.clone())),
                (Some(p), None) => self.set_palette("inline colors", Palette::new(p.clone())),
                (None, _) => {}
            }
            self.source = Source::Drawn(d.drawn.clone());
            return;
        }
        self.source = match r.builtin {
            Some(t) => Source::Builtin(t),
            None => Source::Formula {
                program: Arc::clone(&r.program),
                file: r.formula_file.clone().unwrap_or_default(),
                definition: r.formula_source.as_deref().unwrap_or_default().into(),
            },
        };
        self.params = r.params.clone();
        self.view = r.location.view();
        let limbs = self.center_limbs();
        self.precise_center = r
            .center_text
            .as_ref()
            .and_then(|[x, y]| {
                let limbs = limbs
                    .max(frac_limbs_for_text(x))
                    .max(frac_limbs_for_text(y));
                BigComplex::parse(x, y, limbs)
            })
            .unwrap_or_else(|| BigComplex::from_complex(self.view.center, limbs));
        self.view.center = self.precise_center.to_complex();
        self.frame_terms = match r.location {
            Location::CenterMag {
                xmag,
                rotation,
                skew,
                ..
            } => [xmag, rotation, skew],
            Location::Corners { .. } => PLAIN_TERMS,
        };
        self.base_max_iter = r.params.max_iter;
        self.auto_max_iter = false;
        // A .par entry looks as it did in Fractint: classic coloring, its
        // inside= and outside=, and its palette (the VGA palette if none).
        let c = &r.coloring;
        let mut colors =
            ColorSettings::classic(c.inside.unwrap_or_default(), c.outside.unwrap_or_default());
        if let Some(p) = c.proximity {
            colors.proximity = p as f32;
        }
        if let Some(range) = c.cycle_range {
            colors.cycle_range = range;
        }
        colors.inside_color = self.colors.inside_color;
        self.colors = colors;
        match (&c.palette, &c.map_name) {
            (Some(p), Some(name)) => self.set_map_palette(name, Palette::new(p.clone())),
            (Some(p), None) => self.set_palette("inline colors", Palette::new(p.clone())),
            (None, _) => self.set_palette("Fractint VGA", Palette::vga()),
        }
    }

    /// Records that the image now shown was loaded from `entry` of `file`
    /// (after [`Self::apply_resolved`]), so saving updates that entry.
    pub fn loaded_from(&mut self, entry: &ParEntry, view: &ParView, file: Option<PathBuf>) {
        self.origin = Some(Origin {
            name: entry.name.clone(),
            comments: entry.comments.clone(),
            file,
            view: view.clone(),
            loaded: self.save_state(),
        });
    }

    /// The type to switch to with the Mandelbrot/Julia toggle, if any.
    pub fn counterpart(&self) -> Option<&'static BuiltinType> {
        let t = self.builtin()?;
        t.julia.or(t.mandel).and_then(builtins::find)
    }

    /// Fractint's Mandelbrot/Julia toggle: from a Mandelbrot-form type, the
    /// Julia set for the point `at` (the cursor; the centre of the view if
    /// `None`); back again, the Mandelbrot form with that point in view.
    pub fn toggle_julia(&mut self, at: Option<Complex>) {
        let Some(other) = self.counterpart() else {
            return;
        };
        let Some(current) = self.builtin() else {
            return;
        };
        let fns = self.params.fns;
        let point = at.unwrap_or(self.view.center);
        self.frame_terms = PLAIN_TERMS;
        if current.mandel_form {
            let mut params = other.default_params();
            params.p[0] = point;
            params.p[1..].copy_from_slice(&self.params.p[1..]);
            params.fns = fns;
            params.bailout = self.params.bailout;
            params.bailout_test = self.params.bailout_test;
            self.source = Source::Builtin(other);
            self.params = params;
            self.view = Location::Corners {
                corners: other.corners,
                third: None,
            }
            .view();
        } else {
            let julia_point = self.params.p[0];
            let mut params = other.default_params();
            params.p[1..].copy_from_slice(&self.params.p[1..]);
            params.fns = fns;
            params.bailout = self.params.bailout;
            params.bailout_test = self.params.bailout_test;
            self.source = Source::Builtin(other);
            self.params = params;
            let mut view = Location::Corners {
                corners: other.corners,
                third: None,
            }
            .view();
            view.center = julia_point;
            view.mag *= 4.0;
            self.view = view;
        }
    }

    /// Fractal Forge's coloring settings that a `.par` entry cannot hold,
    /// as `key = value` lines (stored in PNG files and bookmarks).
    pub fn look_text(&self) -> String {
        let c = &self.colors;
        let [r, g, b] = c.inside_color;
        format!(
            "mode = {}\ndensity = {}\noffset = {}\ncycle = {}\ninside_color = {r} {g} {b}\nedge_shading = {}\nauto_max_iter = {}\nbase_max_iter = {}\n",
            c.mode.key(),
            c.density,
            c.offset,
            c.cycle,
            c.edge_shading,
            self.auto_max_iter,
            self.base_max_iter,
        )
    }

    /// Applies settings written by [`Self::look_text`]; unknown or broken
    /// lines are skipped.
    pub fn apply_look(&mut self, text: &str) {
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            let num = |v: &str| v.parse::<f32>().ok().filter(|x| x.is_finite());
            match key.trim() {
                "mode" => {
                    if let Some(m) = ff_color::ColorMode::from_key(value) {
                        self.colors.mode = m;
                    }
                }
                "density" => self.colors.density = num(value).unwrap_or(self.colors.density),
                "offset" => self.colors.offset = num(value).unwrap_or(self.colors.offset),
                "cycle" => self.colors.cycle = num(value).unwrap_or(self.colors.cycle),
                "inside_color" => {
                    let v: Vec<f32> = value.split_whitespace().filter_map(num).collect();
                    if let [r, g, b] = v[..] {
                        self.colors.inside_color = [r, g, b].map(|c| c.clamp(0.0, 1.0));
                    }
                }
                "edge_shading" => self.colors.edge_shading = value == "true",
                "auto_max_iter" => self.auto_max_iter = value == "true",
                "base_max_iter" => {
                    if let Ok(n) = value.parse::<u32>() {
                        self.base_max_iter = n.clamp(2, 10_000_000);
                    }
                }
                _ => {}
            }
        }
    }

    /// The location in Fractint `.par` syntax, e.g. `center-mag=-0.5/0/0.6666667`.
    pub fn center_mag(&self) -> String {
        if let Some([x, y]) = self.center_text() {
            let mag = format!("{:.6e}", self.view.mag);
            let (mantissa, exponent) = mag.split_once('e').unwrap_or((&mag, "0"));
            return format!(
                "center-mag={x}/{y}/{}e{exponent}",
                trim(mantissa.to_string())
            );
        }
        // Enough digits to pin the location to well under a pixel at f32 depths.
        let digits = (self.view.mag.log10().max(0.0) as usize) + 8;
        format!(
            "center-mag={}/{}/{}",
            trim(format!("{:.*}", digits, self.view.center.re)),
            trim(format!("{:.*}", digits, self.view.center.im)),
            trim(format!("{:.7}", self.view.mag)),
        )
    }
}

/// Drops trailing zeros (and a trailing dot) from a fixed-point number.
fn trim(mut s: String) -> String {
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        s = "0".into();
    }
    s
}

/// What a scroll gesture should do to the view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollAction {
    /// Zoom by this factor around the pointer (above 1 zooms in).
    Zoom(f64),
    /// Move the image by this many points.
    Pan(f32, f32),
    /// Leave it to egui's own pinch/ctrl-scroll zoom handling.
    Ignore,
}

/// Where a scroll event came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollSource {
    /// A mouse wheel, or a device the platform does not identify.
    WheelOrUnknown,
    /// Fingers on a trackpad, or momentum after them (macOS reports this).
    Trackpad,
}

/// Unit of a scroll delta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollUnit {
    /// Points.
    Point,
    /// Lines.
    Line,
    /// Pages.
    Page,
}

/// Zoom factor per wheel notch.
pub const WHEEL_ZOOM_PER_LINE: f64 = 1.2;

/// Roughly how many points one wheel line scrolls.
const POINTS_PER_LINE: f32 = 50.0;

/// Maps a scroll event to an action.
///
/// A mouse wheel zooms around the pointer, as in Fractint-era explorers and
/// XaoS. A trackpad pans with two fingers and zooms with a pinch, as in every
/// macOS map or photo app. Ctrl/Cmd+scroll is a zoom gesture that egui already
/// reports as a pinch, so it is ignored here to avoid zooming twice.
pub fn scroll_action(
    source: ScrollSource,
    unit: ScrollUnit,
    delta: [f32; 2],
    zoom_modifier: bool,
) -> ScrollAction {
    if zoom_modifier {
        return ScrollAction::Ignore;
    }
    match source {
        ScrollSource::Trackpad => {
            let scale = match unit {
                ScrollUnit::Point => 1.0,
                ScrollUnit::Line => POINTS_PER_LINE,
                ScrollUnit::Page => POINTS_PER_LINE * 10.0,
            };
            ScrollAction::Pan(delta[0] * scale, delta[1] * scale)
        }
        ScrollSource::WheelOrUnknown => {
            let lines = match unit {
                ScrollUnit::Point => delta[1] / POINTS_PER_LINE,
                ScrollUnit::Line => delta[1],
                ScrollUnit::Page => delta[1] * 10.0,
            };
            if lines == 0.0 {
                ScrollAction::Ignore
            } else {
                ScrollAction::Zoom(WHEEL_ZOOM_PER_LINE.powf(f64::from(lines)))
            }
        }
    }
}

/// Whether two centres are the same number, however many limbs each keeps.
pub(crate) fn same_value(a: &BigComplex, b: &BigComplex) -> bool {
    let limbs = a.frac_limbs().max(b.frac_limbs());
    a.with_frac(limbs) == b.with_frac(limbs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bush() -> Drawn {
        let text = "Bush {\n Angle 16\n Axiom ++++F\n F=FF-[-F+F+F]+[+F-F-F]\n}";
        let system = ff_formats::lsys::find(text, "Bush")
            .unwrap()
            .system
            .unwrap();
        Drawn::LSystem {
            system: Arc::new(system),
            file: "mine.l".into(),
        }
    }

    /// Saves `doc` as a `.par` entry and loads it back the way the Library
    /// does (embedded definitions first).
    fn saved_and_loaded(doc: &Document) -> Document {
        let text = doc.par_text("Test", &[]);
        let par = ff_formats::ParFile::parse(Some("t.par"), &text);
        let view = par.entries[0].view();
        let r = ff_formats::resolve_drawn(&view, &par.embedded, &mut |n| {
            Err(format!("{n} is not here"))
        })
        .expect("a drawn type")
        .unwrap_or_else(|e| panic!("{e}: {text}"));
        let mut back = Document::default();
        back.apply_resolved(&r);
        back
    }

    #[test]
    fn drawn_types_open_framed_and_save_back() {
        let mut doc = Document::default();
        doc.set_drawn(bush());
        assert!(doc.builtin().is_none());
        assert_eq!(doc.fn_count(), 0);
        assert_eq!(doc.drawn_params(), [2.0, 0.0, 0.0, 0.0]);
        assert_eq!(
            doc.palette_name, "Fractint VGA",
            "lines use Fractint's colors"
        );
        assert!(doc.title().starts_with("Bush"));
        doc.set_drawn_params([4.0, 0.0, 0.0, 0.0]);
        let back = saved_and_loaded(&doc);
        assert_eq!(back.drawn().map(Drawn::type_name), Some("lsystem"));
        assert_eq!(back.drawn_params()[0], 4.0);
        assert_eq!(back.save_state().file_args, doc.save_state().file_args);

        let lorenz = ff_core::attractor::find("lorenz").unwrap();
        doc.set_drawn(Drawn::Attractor(lorenz));
        assert_eq!(doc.palette_name, "Forge", "densities go back to a gradient");
        doc.set_drawn_params([0.01, 5.0, 15.0, 1.0]);
        let back = saved_and_loaded(&doc);
        assert_eq!(back.drawn_params(), [0.01, 5.0, 15.0, 1.0]);
        assert_eq!(back.view, doc.view, "attractors keep their place");
        assert!(!back.differs_from(&back.clone()));
        // A new type takes the canvas back to iterating.
        doc.set_builtin(builtins::find("mandel").unwrap());
        assert!(doc.drawn().is_none());
    }
    use ff_core::Complex;

    #[test]
    fn looks_round_trip_and_broken_ones_change_nothing_wild() {
        let mut d = Document::default();
        d.colors.mode = ff_color::ColorMode::Distance;
        d.colors.density = 3.5;
        d.colors.edge_shading = true;
        // Where color cycling stopped is part of the image.
        d.colors.cycle = 37.25;
        d.base_max_iter = 1234;
        let mut e = Document::default();
        e.apply_look(&d.look_text());
        assert_eq!(e.colors, d.colors);
        assert_eq!(e.base_max_iter, 1234);
        let before = e.colors;
        for junk in [
            "",
            "=",
            "mode",
            "mode = nonsense\ndensity = NaN\noffset = inf",
            "inside_color = 1 2\ninside_color = 5 -3 1e30 4\ninside_color = 5 -3 1e30",
            "base_max_iter = -1\nbase_max_iter = 99999999999",
            "\u{0}\u{ffff}=\u{1f600}",
        ] {
            e.apply_look(junk);
        }
        assert_eq!(e.colors.mode, before.mode);
        assert_eq!(e.colors.density, before.density);
        assert_eq!(e.colors.inside_color, [1.0, 0.0, 1.0]);
        assert_eq!(e.base_max_iter, 1234);
    }

    #[test]
    fn syncing_the_precise_centre_is_not_a_change() {
        let start = Document::default();
        let mut d = start.clone();
        d.sync_precise_center();
        assert!(!d.differs_from(&start));
        d.view.center.re += 1e-3;
        d.sync_precise_center();
        assert!(d.differs_from(&start));
    }

    #[test]
    fn types_switch_and_julia_toggles() {
        let mut d = Document::default();
        assert_eq!(d.title(), "Mandelbrot");
        d.view.center = Complex::new(-0.75, 0.1);
        d.toggle_julia(None);
        assert_eq!(d.builtin().map(|t| t.name), Some("julia"));
        assert_eq!(d.params.p[0], Complex::new(-0.75, 0.1));
        assert!(!d.effective_params().ismand);
        d.toggle_julia(None);
        assert_eq!(d.builtin().map(|t| t.name), Some("mandel"));
        assert_eq!(d.view.center, Complex::new(-0.75, 0.1));
        let newton = builtins::find("newton").unwrap();
        d.set_builtin(newton);
        assert_eq!(d.counterpart().map(|t| t.name), None);
        assert_eq!(d.program().name, "newton");
        let fp = d.formula_params([64, 48]);
        assert_eq!(fp.map.size, [64, 48]);
        assert_eq!(fp.program.max_iter, d.max_iter());
    }

    #[test]
    fn coloring_modes_decide_what_is_iterated() {
        use ff_core::{InsideMode, InsideTrack, OutsideMode, OutsideTrack};
        let mut d = Document::default();
        let plain = d.effective_params();
        assert_eq!(plain.inside_track, InsideTrack::FinalZ);
        assert!(plain.interior_shortcut);
        // Cycling and palette changes leave the iterate parameters alone.
        d.colors.cycle += 17.0;
        d.set_palette("VGA", Palette::vga());
        assert_eq!(d.effective_params(), plain);
        // Orbit-following modes change them.
        d.colors.inside = InsideMode::Bof60;
        let p = d.effective_params();
        assert_eq!(p.inside_track, InsideTrack::MinOrbit);
        assert!(!p.interior_shortcut);
        // outside= only matters in classic mode.
        d.colors.outside = OutsideMode::Tdis;
        assert_eq!(d.effective_params().outside_track, OutsideTrack::FinalZ);
        d.colors.mode = ff_color::ColorMode::Classic;
        assert_eq!(d.effective_params().outside_track, OutsideTrack::Distance);
        let frame = ff_color::ColorFrame::for_params(&d.effective_params());
        assert_eq!(frame.max_iter, d.max_iter());
    }

    #[test]
    fn par_entries_open_in_classic_colors() {
        let par = ff_formats::ParFile::parse(
            Some("t.par"),
            "A { type=julia inside=zmag colors=000zzz }\nB { type=mandel }",
        );
        let mut d = Document::default();
        let a = ff_formats::resolve(&par.find("A").unwrap().view(), &par.formulas, &mut |_| {
            Err("none".into())
        })
        .unwrap();
        d.apply_resolved(&a);
        assert_eq!(d.colors.mode, ff_color::ColorMode::Classic);
        assert_eq!(d.colors.inside, ff_core::InsideMode::Zmag);
        assert_eq!(d.palette.get(1), [255, 255, 255]);
        assert!(d.gradient.is_none());
        let b = ff_formats::resolve(&par.find("B").unwrap().view(), &par.formulas, &mut |_| {
            Err("none".into())
        })
        .unwrap();
        d.apply_resolved(&b);
        assert_eq!(d.palette, Palette::vga());
        assert_eq!(d.palette_name, "Fractint VGA");
    }

    #[test]
    fn deep_centres_survive_loading_panning_and_saving() {
        let zeros = "0".repeat(60);
        let (x, y) = (format!("0.{zeros}6"), format!("1.{zeros}4"));
        let text = format!("Deep {{ type=mandel center-mag={x}/{y}/1e60 maxiter=900 }}");
        let par = ff_formats::ParFile::parse(Some("t.par"), &text);
        let entry = par.find("Deep").unwrap();
        let r =
            ff_formats::resolve(&entry.view(), &par.formulas, &mut |_| Err("none".into())).unwrap();
        let mut d = Document::default();
        d.apply_resolved(&r);
        d.loaded_from(entry, &entry.view(), None);
        assert_eq!(d.precise_center.re.to_decimal(80), x);
        assert_eq!(d.precise_center.im.to_decimal(80), y);
        assert_eq!(d.view.center, d.precise_center.to_complex());
        // Unmoved, the entry keeps its text.
        assert_eq!(d.center_text(), Some([x.clone(), y.clone()]));
        assert!(d.par_text("Deep", &[]).contains(&y[..40]));

        // A pan far below f64's resolution moves only the precise centre.
        let before = d.view.center;
        d.move_view(Complex::new(0.0, 2e-61), d.view.mag);
        assert_eq!(d.view.center, before);
        d.sync_precise_center();
        assert_eq!(d.precise_center.im.to_decimal(70), format!("1.{zeros}6"));
        let [_, saved_y] = d.center_text().unwrap();
        assert_eq!(saved_y, format!("1.{zeros}6"));

        // Zooming in adds precision; an f64 edit of the centre resets it.
        let limbs = d.precise_center.frac_limbs();
        d.move_view(Complex::ZERO, 1e200);
        assert!(d.precise_center.frac_limbs() > limbs);
        d.view.center = Complex::new(-0.75, 0.1);
        d.sync_precise_center();
        assert_eq!(d.precise_center.to_complex(), Complex::new(-0.75, 0.1));
    }

    #[test]
    fn saving_keeps_rotation_when_the_view_moves() {
        let par = ff_formats::ParFile::parse(
            Some("t.par"),
            "R { type=mandel center-mag=-0.5/0.1/2/1.25/30/-5 maxiter=99 }",
        );
        let e = par.find("R").unwrap();
        let view = e.view();
        let r = ff_formats::resolve(&view, &par.formulas, &mut |_| Err("none".into())).unwrap();
        let mut d = Document::default();
        d.apply_resolved(&r);
        d.loaded_from(e, &view, None);
        // Unchanged: written as it was read.
        let (entry, _) = d.par_entry("R", &[]);
        assert_eq!(
            entry.get("center-mag").unwrap().value,
            "-0.5/0.1/2/1.25/30/-5"
        );
        // Zoomed: the new centre and magnification, the same frame terms.
        d.view.mag = 4.0;
        let (entry, _) = d.par_entry("R", &[]);
        assert_eq!(
            entry.get("center-mag").unwrap().value,
            "-0.5/0.1/4/1.25/30/-5"
        );
        assert_eq!(entry.get("maxiter").unwrap().value, "99");
    }

    #[test]
    fn default_document() {
        let d = Document::default();
        assert_eq!(d.max_iter(), DEFAULT_MAX_ITER);
        assert_eq!(d.center_mag(), "center-mag=-0.5/0/0.6666667");
    }

    #[test]
    fn manual_max_iter_ignores_depth() {
        let mut d = Document {
            auto_max_iter: false,
            base_max_iter: 123,
            ..Document::default()
        };
        d.view.mag = 1e5;
        assert_eq!(d.max_iter(), 123);
        d.auto_max_iter = true;
        assert!(d.max_iter() > 123);
    }

    #[test]
    fn center_mag_keeps_enough_digits_when_zoomed() {
        let d = Document {
            view: View {
                center: Complex::new(-0.743_643_887_037, 0.131_825_904_205),
                mag: 2.5e4,
            },
            ..Document::default()
        };
        assert_eq!(
            d.center_mag(),
            "center-mag=-0.743643887037/0.131825904205/25000"
        );
    }

    #[test]
    fn wheel_zooms_trackpad_pans() {
        assert_eq!(
            scroll_action(
                ScrollSource::WheelOrUnknown,
                ScrollUnit::Line,
                [0.0, 1.0],
                false
            ),
            ScrollAction::Zoom(1.2)
        );
        match scroll_action(
            ScrollSource::WheelOrUnknown,
            ScrollUnit::Line,
            [0.0, -2.0],
            false,
        ) {
            ScrollAction::Zoom(f) => assert!((f - 1.0 / 1.44).abs() < 1e-12),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            scroll_action(
                ScrollSource::Trackpad,
                ScrollUnit::Point,
                [3.0, -4.0],
                false
            ),
            ScrollAction::Pan(3.0, -4.0)
        );
        assert_eq!(
            scroll_action(ScrollSource::Trackpad, ScrollUnit::Point, [3.0, -4.0], true),
            ScrollAction::Ignore
        );
        assert_eq!(
            scroll_action(
                ScrollSource::WheelOrUnknown,
                ScrollUnit::Line,
                [5.0, 0.0],
                false
            ),
            ScrollAction::Ignore
        );
    }
}
