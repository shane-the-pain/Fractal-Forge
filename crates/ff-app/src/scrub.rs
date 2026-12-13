// SPDX-License-Identifier: GPL-3.0-or-later

//! Scrubbable labels: drag a field's label sideways to change the field,
//! as in the SPEC's inspector ("every field is scrubbable by dragging its
//! label"). Shift drags ten times finer.

use std::ops::RangeInclusive;

use eframe::egui::{self, emath::Numeric, Sense};

/// A label that changes `value` by `speed` per point dragged sideways.
pub fn scrub_label<T: Numeric>(
    ui: &mut egui::Ui,
    text: &str,
    value: &mut T,
    speed: f64,
    range: RangeInclusive<T>,
) -> egui::Response {
    let response = ui
        .add(egui::Label::new(text).sense(Sense::drag()))
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
        .on_hover_text("Drag sideways to change; Shift for fine steps");
    if response.dragged() {
        let fine = if ui.input(|i| i.modifiers.shift) {
            0.1
        } else {
            1.0
        };
        let dx = f64::from(response.drag_delta().x);
        let v = scrubbed(
            value.to_f64(),
            dx * speed * fine,
            range.start().to_f64(),
            range.end().to_f64(),
        );
        *value = T::from_f64(v);
    }
    response
}

/// `value + delta`, kept inside `lo..=hi`.
fn scrubbed(value: f64, delta: f64, lo: f64, hi: f64) -> f64 {
    let v = value + delta;
    if v.is_finite() {
        v.clamp(lo.min(hi), hi.max(lo))
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrubbing_stays_in_range() {
        assert_eq!(scrubbed(1.0, 0.5, 0.0, 2.0), 1.5);
        assert_eq!(scrubbed(1.0, 5.0, 0.0, 2.0), 2.0);
        assert_eq!(scrubbed(1.0, f64::NAN, 0.0, 2.0), 1.0);
    }
}
