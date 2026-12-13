// SPDX-License-Identifier: GPL-3.0-or-later

//! Saving an image's settings as a `.par` entry.
//!
//! The app and the command line describe what they show as a [`SaveState`].
//! An image that came from a `.par` entry is saved by updating that entry's
//! [`ParView`]: settings that did not change since loading keep exactly what
//! the entry said (including "not set", the original digits and the
//! arguments Fractal Forge does not use), and changed settings take their new
//! values. An image that did not come from a file is saved with every setting
//! written out. Either way, reading the saved entry back gives the same image.

use ff_core::coloring::{InsideMode, OutsideMode};
use ff_core::ir::{BailoutTest, ProgramParams};
use ff_core::Location;

use crate::par::{clean_entry_name, EmbeddedKind, ParArg, ParEntry, ParView};
use crate::resolve::Resolved;

/// `reset=` for entries Fractal Forge writes: it follows Fractint 20.4.
pub const RESET_VERSION: &str = "2004";

/// What an image is, in the terms a `.par` entry can say.
#[derive(Clone, Debug, PartialEq)]
pub struct SaveState {
    /// `type=`: a built-in type name, or `formula`.
    pub fractal_type: String,
    /// `formulaname=`, for a formula.
    pub formula_name: Option<String>,
    /// `formulafile=`, for a formula read from a file.
    pub formula_file: Option<String>,
    /// `function=`: the `fn1`.. choices the program uses.
    pub functions: Vec<String>,
    /// `params=`: `p1`..`p5` as ten numbers.
    pub params: [f64; 10],
    /// `center-mag=` or `corners=`.
    pub location: Location,
    /// The centre as decimal text, for deep zooms where `location`'s `f64`
    /// centre is too coarse.
    pub center_text: Option<[String; 2]>,
    /// `maxiter=`.
    pub max_iter: u32,
    /// `bailout=`.
    pub bailout: f64,
    /// `bailoutest=`.
    pub bailout_test: BailoutTest,
    /// `inside=`.
    pub inside: InsideMode,
    /// `outside=`.
    pub outside: OutsideMode,
    /// `proximity=`.
    pub proximity: f64,
    /// `cyclerange=`.
    pub cycle_range: [u32; 2],
    /// `colors=`: `@name.map`, or Fractint's inline encoding.
    pub colors: Option<String>,
    /// For L-systems and IFS: the arguments naming the definition
    /// (`lfile=`, `lname=` or `ifsfile=`, `ifs=`), in that order.
    pub file_args: Vec<(String, String)>,
}

/// `p1`..`p5` as the ten numbers `params=` holds.
pub fn params_array(p: &ProgramParams) -> [f64; 10] {
    std::array::from_fn(|i| {
        let c = p.p[i / 2];
        if i % 2 == 0 {
            c.re
        } else {
            c.im
        }
    })
}

/// The `function=` names for the first `count` `fn` slots of `p`.
pub fn function_names(p: &ProgramParams, count: usize) -> Vec<String> {
    p.fns
        .iter()
        .take(count)
        .map(|f| f.name().to_string())
        .collect()
}

/// Fractint's default `proximity=` (its `closeprox`).
pub const DEFAULT_PROXIMITY: f64 = 0.01;

impl SaveState {
    /// [`Self::center_text`] while it still spells the centre of
    /// [`Self::location`] (code that moves the location in `f64` may leave
    /// it behind; it is then ignored).
    pub fn spelled_center(&self) -> Option<[String; 2]> {
        let (Location::CenterMag { center, .. }, Some([x, y])) =
            (&self.location, &self.center_text)
        else {
            return None;
        };
        let near = |text: &str, value: f64| {
            text.trim().parse::<f64>().is_ok_and(|t| {
                t == value || (t - value).abs() <= 4.0 * f64::EPSILON * t.abs().max(value.abs())
            })
        };
        (near(x, center.re) && near(y, center.im)).then(|| [x.clone(), y.clone()])
    }

    /// The state a resolved entry describes, as the command line renders it.
    pub fn from_resolved(r: &Resolved) -> SaveState {
        let fn_count = match r.builtin {
            Some(t) => t.fns,
            None => usize::from(r.program.fn_slots),
        };
        let c = &r.coloring;
        let colors = match (&c.map_name, &c.palette) {
            (Some(name), _) => Some(format!("@{name}")),
            (None, Some(p)) => Some(crate::colors::encode_inline(p)),
            (None, None) => None,
        };
        if let Some(d) = &r.drawn {
            let mut params = [0.0; 10];
            params[..4].copy_from_slice(&d.params);
            return SaveState {
                fractal_type: d.drawn.type_name().to_string(),
                formula_name: None,
                formula_file: None,
                functions: Vec::new(),
                params,
                location: r.location,
                center_text: r.center_text.clone(),
                max_iter: r.params.max_iter,
                bailout: r.params.bailout,
                bailout_test: r.params.bailout_test,
                inside: c.inside.unwrap_or_default(),
                outside: c.outside.unwrap_or_default(),
                proximity: c.proximity.unwrap_or(DEFAULT_PROXIMITY),
                cycle_range: c.cycle_range.unwrap_or([1, 255]),
                colors,
                file_args: d.file_args(),
            };
        }
        SaveState {
            fractal_type: r.builtin.map_or("formula", |t| t.name).to_string(),
            formula_name: r.builtin.is_none().then(|| r.program.name.clone()),
            formula_file: if r.builtin.is_none() {
                r.formula_file.clone()
            } else {
                None
            },
            functions: function_names(&r.params, fn_count),
            params: params_array(&r.params),
            location: r.location,
            center_text: r.center_text.clone(),
            max_iter: r.params.max_iter,
            bailout: r.params.bailout,
            bailout_test: r.params.bailout_test,
            inside: c.inside.unwrap_or_default(),
            outside: c.outside.unwrap_or_default(),
            proximity: c.proximity.unwrap_or(DEFAULT_PROXIMITY),
            cycle_range: c.cycle_range.unwrap_or([1, 255]),
            colors,
            file_args: Vec::new(),
        }
    }

    /// A view that writes out every setting, for an image that did not come
    /// from a `.par` entry. Settings at Fractint's defaults are left out.
    pub fn to_view(&self) -> ParView {
        let mut v = ParView {
            reset: Some(RESET_VERSION.to_string()),
            fractal_type: Some(self.fractal_type.clone()),
            formula_name: self.formula_name.clone(),
            formula_file: self.formula_file.clone(),
            functions: self.functions.clone(),
            params: Some(self.params),
            location: Some(self.location),
            center_text: match self.location {
                Location::CenterMag { .. } => self.spelled_center(),
                Location::Corners { .. } => None,
            },
            max_iter: Some(self.max_iter),
            bailout: Some(self.bailout),
            bailout_test: Some(self.bailout_test),
            colors: self.colors.clone(),
            kept: self.file_args.iter().map(|(k, v)| kept_arg(k, v)).collect(),
            ..ParView::default()
        };
        if self.bailout_test == BailoutTest::Mod {
            v.bailout_test = None;
        }
        if self.inside != InsideMode::default() {
            v.inside = Some(self.inside);
        }
        if self.outside != OutsideMode::default() {
            v.outside = Some(self.outside);
        }
        if self.proximity != DEFAULT_PROXIMITY {
            v.proximity = Some(self.proximity);
        }
        if self.cycle_range != [1, 255] {
            v.cycle_range = Some(self.cycle_range);
        }
        v
    }
}

impl ParView {
    /// The view to save for an image that was loaded from this view as
    /// `then` and is now `now`. Unchanged settings keep exactly what this
    /// view says; changed ones take their new values. `reset=` is added if
    /// the entry had none, since Fractal Forge always starts from defaults.
    pub fn updated(&self, then: &SaveState, now: &SaveState) -> ParView {
        let mut v = self.clone();
        v.warnings.clear();
        if v.reset.is_none() {
            v.reset = Some(RESET_VERSION.to_string());
        }
        if now.fractal_type != then.fractal_type {
            v.fractal_type = Some(now.fractal_type.clone());
        }
        if now.formula_name != then.formula_name {
            v.formula_name = now.formula_name.clone();
        }
        if now.formula_file != then.formula_file {
            v.formula_file = now.formula_file.clone();
        }
        if now.functions != then.functions {
            v.functions = now.functions.clone();
        }
        if now.params != then.params {
            v.params = Some(now.params);
        }
        if now.location != then.location || now.center_text != then.center_text {
            v.location = Some(now.location);
            v.center_text = match now.location {
                Location::CenterMag { .. } => now.spelled_center(),
                Location::Corners { .. } => None,
            };
        }
        if now.max_iter != then.max_iter {
            v.max_iter = Some(now.max_iter);
        }
        if now.bailout != then.bailout {
            v.bailout = Some(now.bailout);
        }
        if now.bailout_test != then.bailout_test {
            v.bailout_test = Some(now.bailout_test);
        }
        if now.inside != then.inside {
            v.inside = Some(now.inside);
        }
        if now.outside != then.outside {
            v.outside = Some(now.outside);
        }
        if now.proximity != then.proximity {
            v.proximity = Some(now.proximity);
        }
        if now.cycle_range != then.cycle_range {
            v.cycle_range = Some(now.cycle_range);
        }
        if now.colors != then.colors {
            v.colors = now.colors.clone();
        }
        if now.file_args != then.file_args {
            let changed: Vec<&str> = then
                .file_args
                .iter()
                .chain(&now.file_args)
                .map(|(k, _)| k.as_str())
                .collect();
            v.kept.retain(|a| !changed.contains(&a.key.as_str()));
            v.kept
                .extend(now.file_args.iter().map(|(k, val)| kept_arg(k, val)));
        }
        v
    }
}

/// A parameter entry with `view`'s settings.
pub fn entry_for(name: &str, comments: &[String], view: &ParView) -> ParEntry {
    ParEntry {
        name: clean_entry_name(name),
        pos: Default::default(),
        comments: comments.to_vec(),
        args: view.to_args(),
    }
}

/// A definition saved next to an entry (the formula, L-system or IFS it
/// uses), embedded with its prefix so the `.par` file works on its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Definition {
    /// `frm:`, `lsys:` or `ifs:`.
    pub kind: EmbeddedKind,
    /// Its name, without the prefix.
    pub name: String,
    /// The definition as a `.frm`, `.l` or `.ifs` file holds it: from the
    /// name to the closing `}`.
    pub text: String,
}

impl Definition {
    /// A formula definition.
    pub fn formula(name: &str, text: &str) -> Self {
        Self {
            kind: EmbeddedKind::Formula,
            name: name.to_string(),
            text: text.to_string(),
        }
    }

    /// The definition a drawn fractal needs: its L-system or IFS (none for
    /// attractors).
    pub fn for_drawn(drawn: &ff_core::drawn::Drawn) -> Option<Self> {
        use ff_core::drawn::Drawn;
        match drawn {
            Drawn::LSystem { system, .. } => Some(Self {
                kind: EmbeddedKind::LSystem,
                name: system.name.clone(),
                text: system.to_text(),
            }),
            Drawn::Ifs { system, .. } => Some(Self {
                kind: EmbeddedKind::Ifs,
                name: system.name.clone(),
                text: system.to_text(),
            }),
            Drawn::Attractor(_) => None,
        }
    }

    /// The definition with its prefix, as a `.par` file holds it.
    pub fn embedded_text(&self) -> String {
        format!("{}{}", self.kind.prefix(), self.text.trim())
    }
}

/// Text for a `.par` file: the entry, followed by the definition it uses
/// (when given), so the file works on its own.
pub fn entry_text(entry: &ParEntry, definition: Option<&Definition>) -> String {
    let mut text = entry.to_text();
    if let Some(d) = definition {
        text.push('\n');
        text.push_str(&d.embedded_text());
        text.push('\n');
    }
    text
}

/// Puts an entry into the `.par` file `text`: in place of an existing entry
/// with the same name and prefix (ignoring case), or at the end of the file.
/// Everything else is kept byte for byte. `entry_text` holds the entry
/// written out, starting with its (possibly prefixed) name. Files with DOS
/// line ends (CRLF) get the new entry with CRLF too.
pub fn upsert_entry(
    text: &str,
    prefix: Option<EmbeddedKind>,
    name: &str,
    entry_text: &str,
) -> String {
    let crlf = text.contains("\r\n");
    let nl = if crlf { "\r\n" } else { "\n" };
    let converted;
    let entry_text = if crlf {
        converted = entry_text
            .trim_end()
            .replace("\r\n", "\n")
            .replace('\n', "\r\n");
        converted.as_str()
    } else {
        entry_text.trim_end()
    };
    for e in ff_formula::source::scan_entries(text) {
        let (p, n) = e.split_prefix();
        let same_kind = match prefix {
            None => matches!(p, None | Some("par:")),
            Some(kind) => p == Some(kind.prefix()),
        };
        if same_kind && n.eq_ignore_ascii_case(name) {
            let mut out = String::with_capacity(text.len() + entry_text.len());
            out.push_str(&text[..e.span.start]);
            out.push_str(entry_text);
            out.push_str(&text[e.span.end..]);
            return out;
        }
    }
    let mut out = text.trim_end().to_string();
    if !out.is_empty() {
        out.push_str(nl);
        out.push_str(nl);
    }
    out.push_str(entry_text);
    out.push_str(nl);
    out
}

/// Saves `entry` (and the definition it uses, embedded) into the `.par`
/// file text `existing`: entries with the same names are replaced, others
/// kept.
pub fn save_into(existing: &str, entry: &ParEntry, definition: Option<&Definition>) -> String {
    let mut text = upsert_entry(existing, None, &entry.name, &entry.to_text());
    if let Some(d) = definition {
        text = upsert_entry(&text, Some(d.kind), &d.name, &d.embedded_text());
    }
    text
}

/// A kept argument, for building views by hand.
pub fn kept_arg(key: &str, value: &str) -> ParArg {
    ParArg {
        key: key.to_ascii_lowercase(),
        value: value.to_string(),
        pos: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::par::ParFile;
    use crate::resolve::resolve;
    use ff_core::Complex;
    use ff_formula::FrmFile;

    fn no_files(name: &str) -> Result<FrmFile, String> {
        Err(format!("no `{name}` here"))
    }

    fn load(text: &str, name: &str) -> (ParView, Resolved) {
        let f = ParFile::parse(Some("t.par"), text);
        let view = f.find(name).expect("entry").view();
        let r = resolve(&view, &f.formulas, &mut no_files).expect("resolves");
        (view, r)
    }

    const FILE: &str = "\
Deep { ; a comment
  reset=1960 type=julia* passes=1 center-mag=+0.00290330359295909123/-0.5/2.5e13
  params=0.3/0.6 float=y maxiter=500 inside=bof60 colors=@altern.map
  }
Plain { type=mandel }
";

    #[test]
    fn unchanged_entries_save_as_they_were() {
        let (view, r) = load(FILE, "Deep");
        let then = SaveState::from_resolved(&r);
        let saved = view.updated(&then, &then);
        let args = saved.to_args();
        let text: Vec<String> = args
            .iter()
            .map(|a| format!("{}={}", a.key, a.value))
            .collect();
        assert_eq!(
            text,
            [
                "reset=1960",
                "type=julia*",
                "center-mag=+0.00290330359295909123/-0.5/2.5e13",
                "params=0.3/0.6",
                "maxiter=500",
                "inside=bof60",
                "passes=1",
                "float=y",
                "colors=@altern.map"
            ]
        );
        // A plain entry gains reset= and nothing else.
        let (view, r) = load(FILE, "Plain");
        let then = SaveState::from_resolved(&r);
        let args = view.updated(&then, &then).to_args();
        assert_eq!(args.len(), 2);
        assert_eq!(args[0].value, RESET_VERSION);
    }

    #[test]
    fn changed_settings_take_new_values() {
        let (view, r) = load(FILE, "Deep");
        let then = SaveState::from_resolved(&r);
        let mut now = then.clone();
        now.max_iter = 2000;
        now.location = Location::from_view(ff_core::View {
            center: Complex::new(-0.743_643_887_037_158_7, 0.131_825_904_205_311_97),
            mag: 1.0 / 3.0,
        });
        now.colors = Some("000zzz".into());
        let saved = view.updated(&then, &now);
        let entry = entry_for("Deep 2", &["new".into()], &saved);
        assert_eq!(entry.name, "Deep_2");
        let text = entry.to_text();
        assert!(text.contains("maxiter=2000"), "{text}");
        assert!(
            text.contains("center-mag=-0.7436438870371587/0.13182590420531198/0.3333333333333333"),
            "{text}"
        );
        // Reading it back gives exactly the new state.
        let (view2, r2) = load(&text, "Deep_2");
        assert_eq!(SaveState::from_resolved(&r2).location, now.location);
        assert_eq!(view2.max_iter, Some(2000));
        assert_eq!(view2.colors.as_deref(), Some("000zzz"));
        assert_eq!(view2.kept.len(), 2);
    }

    #[test]
    fn new_images_write_every_setting() {
        let mut r = load(
            "A { type=formula formulaname=Ring }\nfrm:Ring { z = pixel: z = z*z + p1, |z| <= 4 }",
            "A",
        )
        .1;
        r.params.max_iter = 321;
        let state = SaveState::from_resolved(&r);
        assert_eq!(state.formula_name.as_deref(), Some("Ring"));
        let entry = entry_for("New", &[], &state.to_view());
        let text = entry_text(
            &entry,
            Some(&Definition::formula(
                "Ring",
                "Ring { z = pixel: z = z*z + p1, |z| <= 4 }",
            )),
        );
        let f = ParFile::parse(None, &text);
        assert_eq!(f.embedded.len(), 1);
        let r2 = resolve(&f.entries[0].view(), &f.formulas, &mut no_files).unwrap();
        assert_eq!(SaveState::from_resolved(&r2).max_iter, 321);
        assert_eq!(r2.location, r.location);
        assert_eq!(
            f.entries[0].get("reset").map(|a| a.value.as_str()),
            Some(RESET_VERSION)
        );
    }

    #[test]
    fn saving_replaces_entries_with_the_same_name() {
        let existing = "; my views\nOne { type=mandel }\n\nTwo { type=julia }\nfrm:F { z = 0: z = z + 1, |z| < 4 }\n";
        let entry = ParEntry {
            name: "two".into(),
            pos: Default::default(),
            comments: vec![],
            args: vec![kept_arg("type", "mandel"), kept_arg("maxiter", "99")],
        };
        let out = save_into(
            existing,
            &entry,
            Some(&Definition::formula("f", "F { z = 1: z = z * 2, |z| < 4 }")),
        );
        assert!(
            out.starts_with("; my views\nOne { type=mandel }\n\ntwo"),
            "{out}"
        );
        let f = ParFile::parse(None, &out);
        assert_eq!(f.entries.len(), 2);
        assert_eq!(f.find("two").unwrap().get("maxiter").unwrap().value, "99");
        assert_eq!(f.embedded.len(), 1);
        assert!(f.embedded[0].text.contains("z * 2"));
        let added = save_into(
            &out,
            &ParEntry {
                name: "Three".into(),
                ..entry.clone()
            },
            None,
        );
        assert_eq!(ParFile::parse(None, &added).entries.len(), 3);
        assert!(added.starts_with(&out.trim_end().to_string()));

        // Files from DOS keep their CRLF line ends, new text included.
        let dos = existing.replace('\n', "\r\n");
        let out = save_into(
            &dos,
            &entry,
            Some(&Definition::formula(
                "f",
                "F {\n z = 1:\n z = z * 2, |z| < 4 }",
            )),
        );
        assert!(!out.replace("\r\n", "").contains('\n'), "{out:?}");
        let f = ParFile::parse(None, &out);
        assert_eq!(f.entries.len(), 2);
        assert_eq!(f.embedded.len(), 1);
        assert!(out.starts_with("; my views\r\nOne { type=mandel }\r\n\r\ntwo"));
    }
}
