// SPDX-License-Identifier: GPL-3.0-or-later

//! Settings kept between runs, as TOML in the OS config folder:
//! `~/Library/Application Support/Fractal Forge` on macOS, `%APPDATA%\Fractal
//! Forge` on Windows, `$XDG_CONFIG_HOME/fractal-forge` (or
//! `~/.config/fractal-forge`) elsewhere. `FF_CONFIG_DIR` overrides the folder.
//! The file holds paths on this computer, so it never leaves it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::canvas::Quality;
use crate::navigate::Tool;

/// The settings file's name.
pub const FILE_NAME: &str = "settings.toml";

/// What Fractal Forge remembers between runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Folders the Library indexes, such as an old Fractint folder.
    pub library_folders: Vec<PathBuf>,
    /// Whether the first-run question about a Fractint folder was answered.
    pub asked_for_fractint_folder: bool,
    /// The `.par` file parameters were last saved to.
    pub last_par_file: Option<PathBuf>,
    /// The folder images were last saved to.
    pub last_image_dir: Option<PathBuf>,
    /// Light theme instead of the default dark one.
    pub light_theme: bool,
    /// Render quality.
    pub quality: Quality,
    /// What a left-drag on the canvas does.
    pub tool: Tool,
    /// Lines through the centre of the canvas.
    pub crosshair: bool,
    /// The floating Julia preview.
    pub julia_preview: bool,
    /// Undo history length (0 means the default).
    pub history_limit: usize,
    /// The Welcome window offers the Tour (first run).
    pub offer_tour: bool,
    /// The Tour step to resume at, after leaving the Tour part way.
    pub tour_step: Option<usize>,
    /// The Notes panel beside the Showcase ("What's happening").
    pub demo_notes: bool,
    /// Play the Showcase when the app has been idle (attract mode).
    pub attract: bool,
    /// Minutes of idleness before attract mode starts (1 to 60).
    pub attract_minutes: u32,
    /// Attract mode has said once why it started.
    pub attract_explained: bool,
    /// Calmer demos: slower cameras and cycling, crossfades for cuts.
    /// `None` follows the system's "Reduce motion".
    pub calmer_demos: Option<bool>,
    /// Pixels rendered beyond each edge of the canvas ahead of a pan, in
    /// physical screen pixels (0 is off).
    pub overscan: u32,
    /// Whether deep-zoom images get that margin too (it adds to every
    /// deep image's time).
    pub overscan_deep: bool,
    /// The Explain panel ("What am I looking at?") is open when the app
    /// starts (its "Don't show this on opening" box clears this).
    pub explain_on_open: bool,
    /// How much the Explain panel says.
    pub explain_depth: ExplainDepth,
    /// Labels on the Mandelbrot set's cardioid and bulbs.
    pub part_labels: bool,
}

/// How much the Explain panel says (stored by name).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExplainDepth {
    /// A museum label.
    #[default]
    Plain,
    /// A popular-science book.
    More,
    /// Lecture notes.
    Math,
}

impl ExplainDepth {
    /// As the learning content's depth.
    pub fn depth(self) -> ff_formats::learn::Depth {
        use ff_formats::learn::Depth;
        match self {
            ExplainDepth::Plain => Depth::Plain,
            ExplainDepth::More => Depth::More,
            ExplainDepth::Math => Depth::Math,
        }
    }

    /// From the learning content's depth.
    pub fn from_depth(d: ff_formats::learn::Depth) -> Self {
        use ff_formats::learn::Depth;
        match d {
            Depth::Plain => ExplainDepth::Plain,
            Depth::More => ExplainDepth::More,
            Depth::Math => ExplainDepth::Math,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            library_folders: Vec::new(),
            asked_for_fractint_folder: false,
            last_par_file: None,
            last_image_dir: None,
            light_theme: false,
            quality: Quality::default(),
            tool: Tool::default(),
            crosshair: false,
            julia_preview: false,
            history_limit: 0,
            offer_tour: true,
            tour_step: None,
            demo_notes: false,
            attract: true,
            attract_minutes: DEFAULT_ATTRACT_MINUTES,
            attract_explained: false,
            calmer_demos: None,
            overscan: crate::canvas::DEFAULT_OVERSCAN,
            overscan_deep: true,
            explain_on_open: true,
            explain_depth: ExplainDepth::Plain,
            part_labels: false,
        }
    }
}

/// Minutes of idleness before attract mode starts, unless the settings
/// say otherwise.
pub const DEFAULT_ATTRACT_MINUTES: u32 = 5;

/// Undo history length unless the settings say otherwise.
pub const DEFAULT_HISTORY: usize = 200;

impl Settings {
    /// The undo history length to use.
    pub fn history_len(&self) -> usize {
        if self.history_limit == 0 {
            DEFAULT_HISTORY
        } else {
            self.history_limit.clamp(10, 10_000)
        }
    }

    /// Seconds of idleness before attract mode starts.
    pub fn attract_after(&self) -> f64 {
        f64::from(self.attract_minutes.clamp(1, 60)) * 60.0
    }

    /// Whether demos play calmer: the setting, or else the system's
    /// "Reduce motion" (`reduce_motion`).
    pub fn calmer(&self, reduce_motion: bool) -> bool {
        self.calmer_demos.unwrap_or(reduce_motion)
    }
}

/// The folder settings live in, if the OS tells us one.
pub fn config_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("FF_CONFIG_DIR") {
        return Some(PathBuf::from(dir));
    }
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Application Support/Fractal Forge"))
    } else if cfg!(windows) {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Fractal Forge"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| home().map(|h| h.join(".config")))
            .map(|d| d.join("fractal-forge"))
    }
}

impl Settings {
    /// Where the settings file is.
    pub fn path() -> Option<PathBuf> {
        config_dir().map(|d| d.join(FILE_NAME))
    }

    /// Reads the settings; a missing or unreadable file gives the defaults.
    pub fn load() -> Settings {
        Self::path().map_or_else(Settings::default, |p| Self::load_from(&p))
    }

    /// Reads settings from `path`; a missing or unreadable file gives the defaults.
    pub fn load_from(path: &Path) -> Settings {
        let mut settings = match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).unwrap_or_else(|e| {
                log::warn!("{}: {e}; using default settings", path.display());
                Settings::default()
            }),
            Err(_) => Settings::default(),
        };
        // A file edited by hand may ask for any margin.
        settings.overscan = settings.overscan.min(crate::canvas::MAX_OVERSCAN);
        settings
    }

    /// Writes the settings file.
    pub fn save(&self) -> Result<(), String> {
        let path = Self::path().ok_or("no config folder on this system")?;
        self.save_to(&path)
    }

    /// Writes settings to `path`, creating its folder. The file is replaced
    /// in one step, so a crash never leaves half a file.
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_tolerate_bad_files() {
        let dir = std::env::temp_dir().join(format!("ff-settings-{}", std::process::id()));
        let path = dir.join("nested").join(FILE_NAME);
        assert_eq!(Settings::load_from(&path), Settings::default());
        let s = Settings {
            library_folders: vec![PathBuf::from("/tmp/fractint")],
            asked_for_fractint_folder: true,
            last_par_file: Some(PathBuf::from("/tmp/my.par")),
            last_image_dir: None,
            light_theme: true,
            quality: Quality::Half,
            tool: Tool::Pan,
            crosshair: true,
            julia_preview: true,
            history_limit: 50,
            offer_tour: false,
            tour_step: Some(4),
            demo_notes: true,
            attract: false,
            attract_minutes: 12,
            attract_explained: true,
            calmer_demos: Some(true),
            overscan: 64,
            overscan_deep: false,
            explain_on_open: false,
            explain_depth: ExplainDepth::Math,
            part_labels: true,
        };
        s.save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path), s);
        // Unknown keys are ignored and missing ones take defaults.
        std::fs::write(&path, "asked_for_fractint_folder = true\nfuture_key = 3\n").unwrap();
        let loaded = Settings::load_from(&path);
        assert!(loaded.asked_for_fractint_folder);
        assert!(loaded.library_folders.is_empty());
        // Settings files from before the Tour offer it, and from before the
        // Showcase play it when idle, without notes, calmer as the system says.
        assert!(loaded.offer_tour);
        assert_eq!(loaded.tour_step, None);
        assert!(loaded.attract && !loaded.demo_notes);
        assert_eq!(loaded.attract_after(), 300.0);
        assert!(loaded.calmer(true) && !loaded.calmer(false));
        // From before the Explain panel: it opens, in plain words.
        assert!(loaded.explain_on_open && !loaded.part_labels);
        assert_eq!(loaded.explain_depth, ExplainDepth::Plain);
        assert_eq!(loaded.overscan, crate::canvas::DEFAULT_OVERSCAN);
        // A margin edited by hand is kept within the largest one offered.
        std::fs::write(&path, "overscan = 4000000000\n").unwrap();
        assert_eq!(
            Settings::load_from(&path).overscan,
            crate::canvas::MAX_OVERSCAN
        );
        // A broken file gives the defaults.
        std::fs::write(&path, "library_folders = [").unwrap();
        assert_eq!(Settings::load_from(&path), Settings::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
