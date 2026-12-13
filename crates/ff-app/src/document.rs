// SPDX-License-Identifier: GPL-3.0-or-later

//! The document: everything that defines the image, independent of the GUI.

use std::sync::Arc;

use ff_color::{ColorSettings, Gradient, Palette};
use ff_core::ir::{FrameConsts, Program, ProgramParams};
use ff_core::{Location, View, Viewport, DEFAULT_MAX_ITER};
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
    },
}

impl PartialEq for Source {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Source::Builtin(a), Source::Builtin(b)) => a.name == b.name,
            (
                Source::Formula {
                    program: a,
                    file: fa,
                },
                Source::Formula {
                    program: b,
                    file: fb,
                },
            ) => Arc::ptr_eq(a, b) && fa == fb,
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
        }
    }
}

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
            Source::Formula { .. } => None,
        }
    }

    /// The type or formula name, for display.
    pub fn title(&self) -> String {
        match &self.source {
            Source::Builtin(t) => t.title.to_string(),
            Source::Formula { program, file } => format!("{} ({file})", program.name),
        }
    }

    /// The program to run, `fn` slots unbound.
    pub fn program(&self) -> Arc<Program> {
        match &self.source {
            Source::Builtin(t) => t.program(&self.params.fns),
            Source::Formula { program, .. } => Arc::clone(program),
        }
    }

    /// How many `fn` slots the program uses.
    pub fn fn_count(&self) -> usize {
        match &self.source {
            Source::Builtin(t) => t.fns,
            Source::Formula { program, .. } => usize::from(program.fn_slots),
        }
    }

    /// The parameters the renderer uses.
    pub fn effective_params(&self) -> ProgramParams {
        let mut p = match self.source {
            Source::Builtin(t) => t.effective_params(&self.params),
            Source::Formula { .. } => self.params.clone(),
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
    }

    /// Uses a fixed list of colors (a `.map` file, an edited palette) as the palette.
    pub fn set_palette(&mut self, name: &str, palette: Palette) {
        self.palette = palette;
        self.gradient = None;
        self.palette_name = name.to_string();
    }

    /// Everything the iterate pass needs for a canvas of `size` pixels.
    pub fn formula_params(&self, size: [u32; 2]) -> FormulaParams {
        let viewport = Viewport::new(self.view, size[0], size[1]);
        let map = viewport.pixel_map();
        FormulaParams {
            program: self.effective_params(),
            frame: FrameConsts {
                size,
                center: self.view.center,
                magxmag: [self.view.mag, 1.0],
                rotskew: [0.0, 0.0],
                pixel_step: map.pixel_step(),
            },
            map,
        }
    }

    /// Switches to a built-in type with its default parameters and view.
    pub fn set_builtin(&mut self, t: &'static BuiltinType) {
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
    pub fn set_formula(&mut self, program: Arc<Program>, file: String) {
        self.source = Source::Formula { program, file };
        self.params = ProgramParams::default();
        self.view = Location::Corners {
            corners: ff_formats::resolve::FORMULA_CORNERS,
            third: None,
        }
        .view();
    }

    /// Applies a resolved `.par` entry.
    pub fn apply_resolved(&mut self, r: &ff_formats::Resolved) {
        self.source = match r.builtin {
            Some(t) => Source::Builtin(t),
            None => Source::Formula {
                program: Arc::clone(&r.program),
                file: r.formula_file.clone().unwrap_or_default(),
            },
        };
        self.params = r.params.clone();
        self.view = r.location.view();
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
            (Some(p), Some(name)) => self.set_palette(name, Palette::new(p.clone())),
            (Some(p), None) => self.set_palette("inline colors", Palette::new(p.clone())),
            (None, _) => self.set_palette("Fractint VGA", Palette::vga()),
        }
    }

    /// The type to switch to with the Mandelbrot/Julia toggle, if any.
    pub fn counterpart(&self) -> Option<&'static BuiltinType> {
        let t = self.builtin()?;
        t.julia.or(t.mandel).and_then(builtins::find)
    }

    /// Fractint's Mandelbrot/Julia toggle: from a Mandelbrot-form type, the
    /// Julia set for the point at the centre of the view; back again, the
    /// Mandelbrot form with that point in view.
    pub fn toggle_julia(&mut self) {
        let Some(other) = self.counterpart() else {
            return;
        };
        let Some(current) = self.builtin() else {
            return;
        };
        let fns = self.params.fns;
        let point = self.view.center;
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

    /// The location in Fractint `.par` syntax, e.g. `center-mag=-0.5/0/0.6666667`.
    pub fn center_mag(&self) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;
    use ff_core::Complex;

    #[test]
    fn types_switch_and_julia_toggles() {
        let mut d = Document::default();
        assert_eq!(d.title(), "Mandelbrot");
        d.view.center = Complex::new(-0.75, 0.1);
        d.toggle_julia();
        assert_eq!(d.builtin().map(|t| t.name), Some("julia"));
        assert_eq!(d.params.p[0], Complex::new(-0.75, 0.1));
        assert!(!d.effective_params().ismand);
        d.toggle_julia();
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
