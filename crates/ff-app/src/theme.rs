// SPDX-License-Identifier: GPL-3.0-or-later

//! Light and dark themes, after the colors of `docs/gui-mockup.html`.

use eframe::egui::{self, Color32, Stroke, Theme, Visuals};

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// Mockup palette.
pub mod colors {
    use super::{hex, Color32};
    /// Window background.
    pub const BG: Color32 = hex(0x14161a);
    /// Panels.
    pub const PANEL: Color32 = hex(0x1b1e24);
    /// Raised surfaces (fields, buttons).
    pub const PANEL2: Color32 = hex(0x22262e);
    /// Separators.
    pub const LINE: Color32 = hex(0x2d323c);
    /// Body text.
    pub const TEXT: Color32 = hex(0xe6e8ec);
    /// Accent (selection, focus).
    pub const ACCENT: Color32 = hex(0x5aa9ff);
    /// Secondary accent (warnings, highlights).
    pub const ACCENT2: Color32 = hex(0xffb347);
    /// Toolbar and status bar.
    pub const BAR: Color32 = hex(0x101216);
}

/// The dark theme (default: it frames fractal images best).
pub fn dark() -> Visuals {
    use colors::*;
    let mut v = Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = BG;
    v.faint_bg_color = PANEL2;
    v.override_text_color = Some(TEXT);
    v.hyperlink_color = ACCENT;
    v.warn_fg_color = ACCENT2;
    v.selection.bg_fill = ACCENT.linear_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.window_stroke = Stroke::new(1.0, LINE);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.weak_bg_fill = PANEL2;
    v.widgets.inactive.bg_fill = PANEL2;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT.linear_multiply(0.6));
    v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    v
}

/// The light theme.
pub fn light() -> Visuals {
    let mut v = Visuals::light();
    v.hyperlink_color = hex(0x1f6fd1);
    v.selection.bg_fill = hex(0x5aa9ff).linear_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0, hex(0x1f6fd1));
    v
}

/// Installs both themes and selects dark.
pub fn install(ctx: &egui::Context) {
    ctx.set_visuals_of(Theme::Dark, dark());
    ctx.set_visuals_of(Theme::Light, light());
    ctx.set_theme(Theme::Dark);
}

/// Background for the toolbar and status bar in the current theme.
pub fn bar_fill(ctx: &egui::Context) -> Color32 {
    match ctx.theme() {
        Theme::Dark => colors::BAR,
        Theme::Light => hex(0xe9ebef),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parses_channels() {
        assert_eq!(hex(0x5aa9ff), Color32::from_rgb(0x5a, 0xa9, 0xff));
    }

    #[test]
    fn dark_is_dark_and_light_is_light() {
        assert!(dark().dark_mode);
        assert!(!light().dark_mode);
    }
}
