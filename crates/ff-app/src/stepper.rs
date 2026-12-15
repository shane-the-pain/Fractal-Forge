// SPDX-License-Identifier: GPL-3.0-or-later

//! The stepper: which step of something is shown, and playing through the
//! steps. The point probe (M9b) steps through an orbit with it, and Step
//! mode (M11) through an L-system's generations or a formula's iterations.
//! [`buttons`] draws the controls they share: start, back, play, forward,
//! end and the speed.

use std::time::Instant;

use eframe::egui;

/// Where a stepper is, and whether it plays.
#[derive(Clone, Debug)]
pub struct Stepper {
    /// The step shown.
    pub step: usize,
    /// Playing forward.
    pub playing: bool,
    /// Steps a second.
    pub speed: f32,
    /// Part of a step played but not shown yet.
    carry: f32,
    /// When `step` last changed.
    changed: Option<Instant>,
}

impl Stepper {
    /// A stepper at step 0 that plays `speed` steps a second.
    pub fn new(speed: f32) -> Self {
        Self {
            step: 0,
            playing: false,
            speed,
            carry: 0.0,
            changed: None,
        }
    }

    /// When the step last changed.
    pub fn changed(&self) -> Option<Instant> {
        self.changed
    }

    /// Shows `step` (at most `last`). Returns whether the step changed.
    pub fn set(&mut self, step: usize, last: usize, now: Instant) -> bool {
        let step = step.min(last);
        let moved = step != self.step;
        if moved {
            self.changed = Some(now);
        }
        self.step = step;
        moved
    }

    /// Starts over at `step` (it counts as a change), stopped.
    pub fn reset(&mut self, step: usize, now: Instant) {
        self.step = step;
        self.playing = false;
        self.carry = 0.0;
        self.changed = Some(now);
    }

    /// Starts playing from where it is (from the start when at the end).
    pub fn play(&mut self, last: usize, now: Instant) {
        if self.step >= last {
            self.set(0, last, now);
        }
        self.carry = 0.0;
        self.playing = true;
    }

    /// One step back, stopped.
    pub fn back(&mut self, last: usize, now: Instant) -> bool {
        self.playing = false;
        self.set(self.step.saturating_sub(1), last, now)
    }

    /// One step forward, stopped.
    pub fn forward(&mut self, last: usize, now: Instant) -> bool {
        self.playing = false;
        self.set(self.step.saturating_add(1), last, now)
    }

    /// Back to the start, stopped.
    pub fn to_start(&mut self, last: usize, now: Instant) -> bool {
        self.playing = false;
        self.set(0, last, now)
    }

    /// To the last step, stopped.
    pub fn to_end(&mut self, last: usize, now: Instant) -> bool {
        self.playing = false;
        self.set(last, last, now)
    }

    /// Plays or pauses; at the end, plays again from the start.
    pub fn play_pause(&mut self, last: usize, now: Instant) {
        if self.playing {
            self.playing = false;
        } else {
            self.play(last, now);
        }
    }

    /// Plays `dt` seconds on, at most `limit` steps (whatever the speed
    /// says), and stops at `last`. Returns whether the step changed.
    pub fn advance(&mut self, dt: f32, last: usize, limit: usize, now: Instant) -> bool {
        if !self.playing {
            return false;
        }
        self.carry += dt.max(0.0) * self.speed;
        let n = self.carry.floor();
        if n < 1.0 {
            return false;
        }
        self.carry -= n;
        let n = (n as usize).min(limit.max(1));
        let moved = self.set(self.step.saturating_add(n), last, now);
        if self.step >= last {
            self.playing = false;
        }
        moved
    }
}

/// A control the user pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// Back to the start.
    Start,
    /// One step back.
    Back,
    /// Play or pause.
    Play,
    /// One step forward.
    Forward,
    /// To the last step.
    End,
}

/// What the buttons say: the keys shown in their tooltips (back, play,
/// forward), the play button's anchor name for demos, and the speed range.
#[derive(Debug)]
pub struct Labels<'a> {
    /// Keys for back, play and forward.
    pub keys: [&'a str; 3],
    /// The play button's demo anchor.
    pub anchor: &'a str,
    /// The speed slider's range, in steps a second.
    pub speeds: std::ops::RangeInclusive<f32>,
}

/// The shared controls, in a row: start, back, play or pause, forward,
/// end, and the speed. Returns the button pressed, if any.
pub fn buttons(ui: &mut egui::Ui, stepper: &mut Stepper, labels: &Labels) -> Option<Pressed> {
    let [back, play, forward] = labels.keys;
    let mut pressed = None;
    ui.spacing_mut().item_spacing.x = 4.0;
    if ui.button("⏮").on_hover_text("Back to the start").clicked() {
        pressed = Some(Pressed::Start);
    }
    if ui
        .button("⏴")
        .on_hover_text(format!("One step back ({back})"))
        .clicked()
    {
        pressed = Some(Pressed::Back);
    }
    let label = if stepper.playing { "⏸" } else { "▶" };
    let r = ui
        .button(label)
        .on_hover_text(format!("Play or pause ({play})"));
    crate::demo::anchors::record(ui.ctx(), labels.anchor, r.rect);
    if r.clicked() {
        pressed = Some(Pressed::Play);
    }
    if ui
        .button("⏵")
        .on_hover_text(format!("One step forward ({forward})"))
        .clicked()
    {
        pressed = Some(Pressed::Forward);
    }
    if ui.button("⏭").on_hover_text("To the last step").clicked() {
        pressed = Some(Pressed::End);
    }
    ui.spacing_mut().slider_width = 70.0;
    ui.add(
        egui::Slider::new(&mut stepper.speed, labels.speeds.clone())
            .logarithmic(true)
            .max_decimals(1)
            .suffix("/s"),
    )
    .on_hover_text("Steps a second while playing");
    pressed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn steps_stay_in_range_and_play_stops_at_the_end() {
        let t = Instant::now();
        let mut s = Stepper::new(2.0);
        assert!(!s.back(5, t));
        assert!(s.forward(5, t));
        assert_eq!(s.step, 1);
        assert!(s.to_end(5, t));
        assert!(!s.forward(5, t));
        assert_eq!(s.step, 5);
        // At the end, play starts over.
        s.play_pause(5, t);
        assert!(s.playing && s.step == 0);
        assert!(!s.advance(0.25, 5, usize::MAX, t));
        assert!(s.advance(0.25, 5, usize::MAX, t + Duration::from_millis(500)));
        assert_eq!(s.step, 1);
        // A long frame moves several steps, or as few as allowed.
        assert!(s.advance(1.0, 5, 1, t));
        assert_eq!(s.step, 2);
        assert!(s.advance(10.0, 5, usize::MAX, t));
        assert_eq!(s.step, 5);
        assert!(!s.playing);
        assert_eq!(s.changed(), Some(t));
    }
}
