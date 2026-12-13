// SPDX-License-Identifier: GPL-3.0-or-later

//! The document: everything that defines the image, independent of the GUI.

use ff_color::ColorSettings;
use ff_core::{View, DEFAULT_MAX_ITER};

/// What is being explored.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Document {
    /// Location.
    pub view: View,
    /// Max iterations at the default view (or always, without auto scaling).
    pub base_max_iter: u32,
    /// Raise max iterations with zoom depth.
    pub auto_max_iter: bool,
    /// Color pass settings.
    pub colors: ColorSettings,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            view: View::MANDELBROT_DEFAULT,
            base_max_iter: DEFAULT_MAX_ITER,
            auto_max_iter: true,
            colors: ColorSettings::default(),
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
