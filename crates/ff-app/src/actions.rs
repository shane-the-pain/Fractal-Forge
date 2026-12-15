// SPDX-License-Identifier: GPL-3.0-or-later

//! Every command in the app, with its menu, toolbar button and keys.
//!
//! The toolbar, the menu bar, the keyboard handler and the Help > Keyboard
//! sheet are all built from [`ACTIONS`], so a command cannot exist without
//! a key, and the sheet cannot drift from what the keys do. Fractint's own
//! hotkeys are mapped where Fractint had one (`classic`); the `shortcut` is
//! the modern equivalent (Cmd on macOS, Ctrl elsewhere).

use eframe::egui::{Key, KeyboardShortcut, Modifiers};

/// A command.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// Open a file.
    Open,
    /// Save the image as a `.par` entry.
    SavePar,
    /// Save the canvas as a PNG.
    SaveImage,
    /// Export a large image.
    Export,
    /// Export a zoom or color cycling movie.
    ExportMovie,
    /// Back to the previous view.
    Undo,
    /// Forward again.
    Redo,
    /// Left-drag draws a zoom box.
    ToolBox,
    /// Left-click zooms in, Option/Alt-click zooms out.
    ToolClick,
    /// Left-drag pans.
    ToolPan,
    /// Left-click pins the point probe.
    ToolProbe,
    /// Zoom in 2× at the centre.
    ZoomIn,
    /// Zoom out 2× at the centre.
    ZoomOut,
    /// Fractint's zoom box: grow it (or start one).
    ZoomBoxIn,
    /// Fractint's zoom box: shrink it.
    ZoomBoxOut,
    /// Back to the type's default view.
    ResetView,
    /// Mandelbrot/Julia toggle at the cursor.
    JuliaToggle,
    /// The floating Julia preview.
    JuliaPreview,
    /// Orbit trace for the point under the cursor.
    Orbits,
    /// Crosshair over the canvas.
    Crosshair,
    /// The Explain panel: what am I looking at?
    Explain,
    /// Outlines and labels for the parts of the Mandelbrot set.
    PartLabels,
    /// The probe's stepper: one step back.
    ProbeBack,
    /// The probe's stepper: one step forward.
    ProbeForward,
    /// The probe's stepper: play or pause.
    ProbePlay,
    /// The Julia preview follows the probe's `c`.
    ProbeJulia,
    /// Takes the probe away.
    ProbeClear,
    /// Step mode: the rule one iteration at a time.
    StepMode,
    /// Open or close the Rules panel.
    RulesPanel,
    /// Start or stop color cycling.
    CyclePlay,
    /// Full or half resolution.
    RenderQuality,
    /// Next precision mode (auto, f32, perturbation, floatexp).
    Precision,
    /// Bookmark the image.
    Bookmark,
    /// Focus the Library search box.
    Search,
    /// Choose a fractal type.
    ChooseType,
    /// The evolver: a grid of variations.
    Evolver,
    /// Inspector: Parameters.
    TabParameters,
    /// Inspector: Location.
    TabLocation,
    /// Inspector: Coloring.
    TabColoring,
    /// Inspector: Palette.
    TabPalette,
    /// Light or dark theme.
    Theme,
    /// The settings window.
    Settings,
    /// The keyboard sheet.
    Keyboard,
    /// The glossary window.
    Glossary,
    /// The Field guide window.
    FieldGuide,
    /// The Demo picker: the Tour, the Showcase and demo files.
    Demos,
    /// Start recording a demo, or stop and edit the steps.
    RecordDemo,
    /// While recording a demo: a step boundary here.
    MarkStep,
    /// A new formula in the formula editor.
    NewFormula,
    /// Show or hide the formula editor.
    FormulaEditor,
}

/// Where a command lives in the menu bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    /// File.
    File,
    /// Edit.
    Edit,
    /// View.
    View,
    /// Fractal.
    Fractal,
    /// Color.
    Color,
    /// Help.
    Help,
}

impl Menu {
    /// Menus in menu-bar order.
    pub const ALL: [Menu; 6] = [
        Menu::File,
        Menu::Edit,
        Menu::View,
        Menu::Fractal,
        Menu::Color,
        Menu::Help,
    ];

    /// The menu's title.
    pub fn title(self) -> &'static str {
        match self {
            Menu::File => "File",
            Menu::Edit => "Edit",
            Menu::View => "View",
            Menu::Fractal => "Fractal",
            Menu::Color => "Color",
            Menu::Help => "Help",
        }
    }
}

/// A command's name, place and keys.
#[derive(Clone, Copy, Debug)]
pub struct ActionInfo {
    /// The command.
    pub action: Action,
    /// Menu and tooltip text.
    pub label: &'static str,
    /// What it does, for the keyboard sheet and tooltips.
    pub help: &'static str,
    /// Its menu.
    pub menu: Menu,
    /// Whether the toolbar has a button for it.
    pub toolbar: bool,
    /// The modern shortcut.
    pub shortcut: Option<KeyboardShortcut>,
    /// Fractint's key for it, when Fractint had one.
    pub classic: Option<KeyboardShortcut>,
}

const fn key(modifiers: Modifiers, key: Key) -> Option<KeyboardShortcut> {
    Some(KeyboardShortcut::new(modifiers, key))
}

/// The probe's commands, which need a pinned probe.
pub const PROBE_KEYS: [Action; 5] = [
    Action::ProbeBack,
    Action::ProbeForward,
    Action::ProbePlay,
    Action::ProbeJulia,
    Action::ProbeClear,
];

const NONE: Modifiers = Modifiers::NONE;
const CMD: Modifiers = Modifiers::COMMAND;
const CTRL: Modifiers = Modifiers::CTRL;
const SHIFT: Modifiers = Modifiers::SHIFT;
const CMD_SHIFT: Modifiers = Modifiers {
    alt: false,
    ctrl: false,
    shift: true,
    mac_cmd: false,
    command: true,
};

macro_rules! action {
    ($action:ident, $label:expr, $help:expr, $menu:ident, $toolbar:expr, $shortcut:expr, $classic:expr) => {
        ActionInfo {
            action: Action::$action,
            label: $label,
            help: $help,
            menu: Menu::$menu,
            toolbar: $toolbar,
            shortcut: $shortcut,
            classic: $classic,
        }
    };
}

/// Every command, in menu order.
pub const ACTIONS: &[ActionInfo] = &[
    action!(Open, "Open…", "Open a .par, .frm, .map, .l or .ifs file, or a saved PNG", File, true, key(CMD, Key::O), key(NONE, Key::R)),
    action!(NewFormula, "New formula", "Write a fractal formula of your own, starting from a template, with a live preview", File, false, key(CMD, Key::N), None),
    action!(SavePar, "Save parameters…", "Save this image as a .par entry", File, true, key(CMD, Key::S), key(NONE, Key::B)),
    action!(SaveImage, "Save image…", "Save the canvas as a PNG with its parameters inside", File, true, key(CMD_SHIFT, Key::S), key(NONE, Key::S)),
    action!(Export, "Export…", "Render a large image (up to 16K) to a PNG file", File, true, key(CMD_SHIFT, Key::E), None),
    action!(ExportMovie, "Export movie…", "A zoom through views you pick, or a looping color cycle, as MP4 or GIF (with ffmpeg) or PNG frames", File, false, key(CMD_SHIFT, Key::M), None),
    action!(Bookmark, "Bookmark this view", "Keep this image in the Library's Bookmarks", File, true, key(CMD, Key::D), None),
    action!(RecordDemo, "Record demo…", "Turn what you do into a demo: each view you settle on becomes a step; press it again to stop, then name, caption, time and save the steps", File, false, key(CMD_SHIFT, Key::R), None),
    action!(MarkStep, "Mark a demo step", "While recording a demo: start a new step here, even if nothing changed", File, false, key(CMD_SHIFT, Key::K), None),
    action!(Settings, "Settings…", "Theme, render quality, mouse tool and library folders", File, false, key(CMD, Key::Comma), None),
    action!(Undo, "Undo", "Back to the previous view", Edit, true, key(CMD, Key::Z), key(NONE, Key::Backslash)),
    action!(Redo, "Redo", "Forward to the next view", Edit, true, key(CMD_SHIFT, Key::Z), key(CMD, Key::Y)),
    action!(Search, "Search the Library", "Find types, entries and bookmarks; Up/Down and Enter pick one", Edit, false, key(CMD, Key::F), key(NONE, Key::Slash)),
    action!(ToolBox, "Zoom box tool", "Left-drag draws a box to zoom into", View, true, key(NONE, Key::Num1), None),
    action!(ToolClick, "Click zoom tool", "Click zooms in 2×, Option/Alt-click zooms out", View, true, key(NONE, Key::Num2), None),
    action!(ToolPan, "Pan tool", "Left-drag moves the image (right-drag always does)", View, true, key(NONE, Key::Num3), None),
    action!(ToolProbe, "Probe tool", "Click a point to see its orbit step by step, why it got its color and the cycle it settles into; with no probe yet, P probes the centre", View, true, key(NONE, Key::P), None),
    action!(ZoomIn, "Zoom in", "Zoom in 2× at the centre", View, true, key(CMD, Key::Equals), None),
    action!(ZoomOut, "Zoom out", "Zoom out 2× at the centre", View, true, key(CMD, Key::Minus), None),
    action!(ZoomBoxIn, "Zoom box smaller", "Fractint's zoom box: shrink it (arrows move it, Enter zooms in, Ctrl+Enter out, Esc cancels)", View, false, None, key(NONE, Key::PageUp)),
    action!(ZoomBoxOut, "Zoom box larger", "Fractint's zoom box: grow it; at full size it goes away", View, false, None, key(NONE, Key::PageDown)),
    action!(ResetView, "Reset view", "Back to the type's default view", View, true, key(NONE, Key::Home), None),
    action!(JuliaPreview, "Julia preview", "A live Julia set for the point under the cursor", View, true, None, key(NONE, Key::J)),
    action!(Orbits, "Orbits", "Trace the orbit of the point under the cursor", View, true, None, key(NONE, Key::O)),
    action!(Crosshair, "Crosshair", "Lines through the centre of the canvas", View, false, None, key(NONE, Key::K)),
    action!(Explain, "Explain panel", "What am I looking at? A panel that explains the view in words, and follows you as you explore", View, true, key(CMD_SHIFT, Key::I), None),
    action!(FormulaEditor, "Formula editor", "Write and edit .frm formulas with a live preview, error underlines, autocomplete and help on every word", View, false, key(CMD_SHIFT, Key::U), None),
    action!(PartLabels, "Label the set's parts", "Outline the Mandelbrot set's main cardioid and label its bulbs with the length of their cycles", View, false, key(CMD_SHIFT, Key::L), None),
    action!(ProbeBack, "Probe: step back", "The probe's orbit (or Step mode), one step back", View, false, key(NONE, Key::Comma), None),
    action!(ProbeForward, "Probe: step forward", "The probe's orbit (or Step mode), one step forward", View, false, key(NONE, Key::Period), None),
    action!(ProbePlay, "Probe: play or pause", "Play the probe's orbit (or Step mode) step by step, or pause it", View, false, key(NONE, Key::Enter), None),
    action!(ProbeJulia, "Probe: show its Julia set", "The Julia preview follows the probe's c and draws the same orbit in the Julia set", View, false, key(SHIFT, Key::J), None),
    action!(ProbeClear, "Probe: take it away", "Remove the probe and its orbit", View, false, key(NONE, Key::Escape), None),
    action!(RulesPanel, "Rules panel", "Change an L-system's rules or an IFS's maps and watch the picture change; in Step mode, drag an IFS copy's handles on the canvas", View, false, key(CMD_SHIFT, Key::Y), None),
    action!(StepMode, "Step mode", "Watch the rule work one iteration at a time: an L-system grows a generation per step, a formula gets one more iteration per step; , and . step, Enter plays, Esc leaves", View, true, key(NONE, Key::G), None),
    action!(RenderQuality, "Render quality", "Full resolution, or half for speed", View, true, None, key(NONE, Key::V)),
    action!(Theme, "Light or dark theme", "Switch between the dark and light themes", View, false, key(CMD_SHIFT, Key::T), None),
    action!(ChooseType, "Choose type…", "Pick a fractal type", Fractal, false, None, key(NONE, Key::T)),
    action!(Evolver, "Evolver…", "A grid of variations on the image; click one to take it and evolve from there", Fractal, false, key(CMD, Key::E), key(CTRL, Key::E)),
    action!(JuliaToggle, "Mandelbrot/Julia toggle", "The Julia set for the point under the cursor, or back to the Mandelbrot form", Fractal, true, None, key(NONE, Key::Space)),
    action!(Precision, "Precision mode", "Auto, f32, perturbation or floatexp", Fractal, false, None, key(NONE, Key::F)),
    action!(TabParameters, "Parameters", "Inspector: type, p1..p5, functions, bailout, iterations", Fractal, false, None, key(NONE, Key::Z)),
    action!(TabLocation, "Location", "Inspector: centre, magnification, rotation, skew", Fractal, false, None, key(NONE, Key::L)),
    action!(TabColoring, "Coloring", "Inspector: inside, outside, smoothing, density, offset", Color, false, None, key(NONE, Key::X)),
    action!(TabPalette, "Palette", "Inspector: palette editor and cycling", Color, false, None, key(NONE, Key::E)),
    action!(CyclePlay, "Color cycling", "Start or stop cycling; while it runs: +/- direction, arrows speed, Enter random palette, Esc stop", Color, true, None, key(NONE, Key::C)),
    action!(Keyboard, "Keyboard", "This list of keys", Help, false, key(NONE, Key::F1), key(NONE, Key::Questionmark)),
    action!(Glossary, "Glossary", "Words used in the app and about fractals, explained, with links to read more", Help, false, key(CMD_SHIFT, Key::G), None),
    action!(FieldGuide, "Field guide", "A page for each fractal type: the rule in plain words, what the parameters do, where it came from, real-world uses and views to try", Help, false, key(CMD_SHIFT, Key::F), None),
    action!(Demos, "Demos…", "The interactive Tour, the hands-free Showcase, and demo files", Help, false, key(CMD_SHIFT, Key::D), None),
];

/// The entry for `action`.
pub fn info(action: Action) -> &'static ActionInfo {
    ACTIONS
        .iter()
        .find(|a| a.action == action)
        .expect("every action is listed in ACTIONS")
}

/// The command a demo file names (`ff_formats::demo::ACTION_NAMES`): the
/// `Action` variant's name, such as `JuliaToggle`.
pub fn by_name(name: &str) -> Option<Action> {
    ACTIONS
        .iter()
        .map(|a| a.action)
        .find(|a| format!("{a:?}") == name)
}

/// A shortcut as text, e.g. "⌘S" or "Ctrl+S".
pub fn shortcut_text(ctx: &eframe::egui::Context, s: &KeyboardShortcut) -> String {
    if s.logical_key == Key::Space && s.modifiers.is_none() {
        return "Space".into();
    }
    ctx.format_shortcut(s)
}

/// Both keys of a command, for tooltips: "⌘S or B".
pub fn keys_text(ctx: &eframe::egui::Context, a: &ActionInfo) -> String {
    let keys: Vec<String> = [a.shortcut, a.classic]
        .iter()
        .flatten()
        .map(|s| shortcut_text(ctx, s))
        .collect();
    keys.join(" or ")
}

/// Whether a shortcut is a key without Cmd, Ctrl or Alt, which must not
/// fire while a text field has the keyboard.
pub fn is_plain(s: &KeyboardShortcut) -> bool {
    !(s.modifiers.command || s.modifiers.ctrl || s.modifiers.mac_cmd || s.modifiers.alt)
        && s.logical_key != Key::F1
}

fn modifier_count(m: Modifiers) -> u32 {
    u32::from(m.alt) + u32::from(m.ctrl) + u32::from(m.shift) + u32::from(m.command || m.mac_cmd)
}

/// The commands whose keys were pressed this frame. Plain keys are skipped
/// while a text field has the keyboard, and so are the commands in `skip`
/// (keys the caller handles itself this frame).
pub fn pressed(ctx: &eframe::egui::Context, skip: &[Action]) -> Vec<Action> {
    let typing = ctx.egui_wants_keyboard_input();
    // egui matches Cmd+S also when Shift is down, so Cmd+Shift+S goes first.
    let mut keys: Vec<(KeyboardShortcut, Action)> = ACTIONS
        .iter()
        .filter(|a| !skip.contains(&a.action))
        .flat_map(|a| {
            [a.shortcut, a.classic]
                .into_iter()
                .flatten()
                .map(|s| (s, a.action))
        })
        .filter(|(s, _)| !(typing && is_plain(s)))
        .collect();
    keys.sort_by_key(|(s, _)| std::cmp::Reverse(modifier_count(s.modifiers)));
    let mut out = Vec::new();
    ctx.input_mut(|i| {
        for (s, action) in &keys {
            if i.consume_shortcut(s) && !out.contains(action) {
                out.push(*action);
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SPEC.md M5: "Every action in the Layout table is reachable by mouse
    /// and by keyboard." Each command has a menu entry (mouse) and a key.
    #[test]
    fn every_action_has_a_key_and_a_menu_entry() {
        for a in ACTIONS {
            assert!(
                a.shortcut.is_some() || a.classic.is_some(),
                "{:?} has no key",
                a.action
            );
            assert!(!a.label.is_empty() && !a.help.is_empty());
        }
    }

    /// No two commands share a key.
    #[test]
    fn keys_are_unique() {
        let mut seen: Vec<(KeyboardShortcut, Action)> = Vec::new();
        for a in ACTIONS {
            for s in [a.shortcut, a.classic].iter().flatten() {
                if let Some((_, other)) = seen.iter().find(|(k, _)| k == s) {
                    panic!("{:?} and {:?} share a key", a.action, other);
                }
                seen.push((*s, a.action));
            }
        }
    }

    /// The Layout table's toolbar: Open, Save, Export, Undo/Redo, zoom tools
    /// (box, click, drag-pan), Julia toggle, Orbits, Cycle play/pause and
    /// Render quality all have buttons.
    #[test]
    fn the_layout_tables_toolbar_is_complete() {
        use Action::*;
        for action in [
            Open,
            SavePar,
            SaveImage,
            Export,
            Undo,
            Redo,
            ToolBox,
            ToolClick,
            ToolPan,
            JuliaToggle,
            Orbits,
            CyclePlay,
            RenderQuality,
        ] {
            assert!(info(action).toolbar, "{action:?} needs a toolbar button");
        }
    }

    /// Demo files name commands from one list in `ff-formats`, checked
    /// without the app; it must be this table exactly.
    #[test]
    fn demo_files_name_exactly_these_commands() {
        let names: Vec<String> = ACTIONS.iter().map(|a| format!("{:?}", a.action)).collect();
        let mut ours = names.clone();
        let mut theirs: Vec<String> = ff_formats::demo::ACTION_NAMES
            .iter()
            .map(|s| s.to_string())
            .collect();
        ours.sort();
        theirs.sort();
        assert_eq!(ours, theirs);
        for n in &names {
            assert_eq!(by_name(n).map(|a| format!("{a:?}")), Some(n.clone()));
        }
        assert_eq!(by_name("Fly"), None);
    }

    /// Fractint's own keys from SPEC.md's interaction rules are mapped.
    #[test]
    fn classic_hotkeys_are_mapped() {
        let classic = |k: Key| {
            ACTIONS
                .iter()
                .find(|a| a.classic == Some(KeyboardShortcut::new(NONE, k)))
                .map(|a| a.action)
        };
        assert_eq!(classic(Key::T), Some(Action::ChooseType));
        assert_eq!(classic(Key::X), Some(Action::TabColoring));
        assert_eq!(classic(Key::Z), Some(Action::TabParameters));
        assert_eq!(classic(Key::C), Some(Action::CyclePlay));
        assert_eq!(classic(Key::O), Some(Action::Orbits));
        assert_eq!(classic(Key::Space), Some(Action::JuliaToggle));
        assert_eq!(classic(Key::PageUp), Some(Action::ZoomBoxIn));
        assert_eq!(classic(Key::PageDown), Some(Action::ZoomBoxOut));
    }
}
