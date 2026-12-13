// SPDX-License-Identifier: GPL-3.0-or-later

//! Attract mode: when the app has been idle for a while, the Showcase plays
//! by itself, like a kiosk or a screensaver, until any input ends it.
//!
//! Idle means no input in the window, no job running (a render, an export,
//! a movie, the evolver, colors cycling), no window or question open, the
//! window visible and not minimized, and no demo playing. Any of those
//! starts the wait again. On battery power attract mode does not start
//! (the system is asked once a minute while it would), so an unattended
//! laptop does not drain its battery on the GPU.
//!
//! The rules take the time as an argument, so tests drive them with a
//! clock of their own.

use std::time::{Duration, Instant};

use crate::settings::Settings;

/// Seconds between questions about the battery while attract mode waits
/// for mains power.
pub const BATTERY_RECHECK: f64 = 60.0;

/// Seconds the first attract mode explains itself.
pub const EXPLAIN_SECONDS: f64 = 5.0;

/// What explains attract mode the first time it starts.
pub const EXPLANATION: &str =
    "Showcase playing because the app was idle. Turn this off in Settings.";

/// What the app is doing this frame, as far as attract mode cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activity {
    /// Mouse, keyboard or trackpad input in the window.
    pub input: bool,
    /// A render, export, movie, evolver or cycling job is running.
    pub busy: bool,
    /// A window or a question is open over the canvas.
    pub dialog: bool,
    /// The window is visible: not minimized, not hidden behind others.
    pub visible: bool,
    /// A demo is playing.
    pub demo: bool,
}

impl Default for Activity {
    /// An idle frame.
    fn default() -> Self {
        Self {
            input: false,
            busy: false,
            dialog: false,
            visible: true,
            demo: false,
        }
    }
}

impl Activity {
    /// Whether nothing is happening that attract mode must wait out.
    fn idle(&self) -> bool {
        !self.input && !self.busy && !self.dialog && self.visible && !self.demo
    }
}

/// What attract mode asks of the app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Nothing to do.
    Wait,
    /// Play the Showcase in a loop.
    Start,
    /// Input arrived: end the Showcase, everything as it was, and swallow
    /// the input.
    Stop,
}

/// Attract mode's state (see the module notes).
#[derive(Debug, Default)]
pub struct Attract {
    /// Since when the app has been idle.
    since: Option<Instant>,
    /// When the battery was last asked about (and said "battery").
    battery_asked: Option<Instant>,
    /// Attract mode is playing.
    playing: bool,
}

impl Attract {
    /// Whether attract mode is playing.
    pub fn playing(&self) -> bool {
        self.playing
    }

    /// Looks at this frame at time `now` and says what to do. `on_battery`
    /// is asked only when attract mode would otherwise start.
    pub fn update(
        &mut self,
        now: Instant,
        activity: Activity,
        settings: &Settings,
        on_battery: &mut dyn FnMut() -> Option<bool>,
    ) -> Decision {
        if self.playing {
            if activity.input {
                self.playing = false;
                self.since = Some(now);
                return Decision::Stop;
            }
            if !activity.demo {
                // The show ended some other way.
                self.playing = false;
                self.since = Some(now);
            }
            return Decision::Wait;
        }
        if !settings.attract || !activity.idle() {
            self.since = Some(now);
            return Decision::Wait;
        }
        let since = *self.since.get_or_insert(now);
        if seconds(now, since) < settings.attract_after() {
            return Decision::Wait;
        }
        if self
            .battery_asked
            .is_some_and(|at| seconds(now, at) < BATTERY_RECHECK)
        {
            return Decision::Wait;
        }
        if on_battery() == Some(true) {
            self.battery_asked = Some(now);
            return Decision::Wait;
        }
        self.battery_asked = None;
        self.playing = true;
        Decision::Start
    }

    /// How long until attract mode could start, if nothing happens: the
    /// app asks for a frame then (egui draws only when something changes).
    pub fn wake_in(&self, now: Instant, settings: &Settings) -> Option<Duration> {
        if self.playing || !settings.attract {
            return None;
        }
        let since = self.since?;
        let mut left = settings.attract_after() - seconds(now, since);
        if let Some(at) = self.battery_asked {
            left = left.max(BATTERY_RECHECK - seconds(now, at));
        }
        Some(Duration::from_secs_f64(left.max(0.0) + 0.05))
    }
}

/// Seconds from `then` to `now` (0 if `then` is later).
fn seconds(now: Instant, then: Instant) -> f64 {
    now.saturating_duration_since(then).as_secs_f64()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake clock: `t` seconds after a fixed start.
    struct Clock(Instant);

    impl Clock {
        fn at(&self, t: f64) -> Instant {
            self.0 + Duration::from_secs_f64(t)
        }
    }

    fn settings() -> Settings {
        Settings::default()
    }

    /// Runs frames every half second from `from` to `to` with `activity`,
    /// and returns the first decision that is not Wait, and when.
    fn run(
        a: &mut Attract,
        clock: &Clock,
        (from, to): (f64, f64),
        activity: Activity,
        s: &Settings,
        battery: Option<bool>,
    ) -> Option<(Decision, f64)> {
        let mut t = from;
        while t <= to {
            let d = a.update(clock.at(t), activity, s, &mut || battery);
            if d != Decision::Wait {
                return Some((d, t));
            }
            t += 0.5;
        }
        None
    }

    #[test]
    fn it_starts_after_the_idle_time_and_any_input_stops_it() {
        let clock = Clock(Instant::now());
        let s = settings();
        assert_eq!(s.attract_after(), 300.0);
        let mut a = Attract::default();
        let started = run(&mut a, &clock, (0.0, 400.0), Activity::default(), &s, None);
        assert_eq!(started, Some((Decision::Start, 300.0)));
        assert!(a.playing());
        // While it plays, frames without input change nothing...
        let playing = Activity {
            demo: true,
            ..Activity::default()
        };
        assert_eq!(run(&mut a, &clock, (300.5, 900.0), playing, &s, None), None);
        // ...and the first input stops it.
        let touched = Activity {
            input: true,
            demo: true,
            ..Activity::default()
        };
        assert_eq!(
            a.update(clock.at(901.0), touched, &s, &mut || None),
            Decision::Stop
        );
        assert!(!a.playing());
        // Then the wait starts again from that input.
        let again = run(
            &mut a,
            &clock,
            (901.5, 2000.0),
            Activity::default(),
            &s,
            None,
        );
        assert_eq!(again, Some((Decision::Start, 1201.0)));
    }

    #[test]
    fn the_setting_turns_it_off_and_sets_the_time() {
        let clock = Clock(Instant::now());
        let mut s = settings();
        s.attract = false;
        let mut a = Attract::default();
        assert_eq!(
            run(&mut a, &clock, (0.0, 4000.0), Activity::default(), &s, None),
            None
        );
        s.attract = true;
        s.attract_minutes = 1;
        let mut a = Attract::default();
        assert_eq!(
            run(&mut a, &clock, (0.0, 100.0), Activity::default(), &s, None),
            Some((Decision::Start, 60.0))
        );
        // Out-of-range minutes are clamped to 1 to 60.
        s.attract_minutes = 1000;
        assert_eq!(s.attract_after(), 3600.0);
        s.attract_minutes = 0;
        assert_eq!(s.attract_after(), 60.0);
    }

    /// Each rule on its own keeps attract mode from starting, and once it
    /// no longer holds the full idle time is needed again.
    #[test]
    fn every_idle_rule_holds_it_back() {
        let s = settings();
        let rules: [(&str, Activity); 5] = [
            (
                "input",
                Activity {
                    input: true,
                    ..Activity::default()
                },
            ),
            (
                "a job",
                Activity {
                    busy: true,
                    ..Activity::default()
                },
            ),
            (
                "a window open",
                Activity {
                    dialog: true,
                    ..Activity::default()
                },
            ),
            (
                "hidden or minimized",
                Activity {
                    visible: false,
                    ..Activity::default()
                },
            ),
            (
                "a demo playing",
                Activity {
                    demo: true,
                    ..Activity::default()
                },
            ),
        ];
        for (name, busy) in rules {
            let clock = Clock(Instant::now());
            let mut a = Attract::default();
            // Idle for four minutes, then the rule holds for an hour.
            assert_eq!(
                run(&mut a, &clock, (0.0, 240.0), Activity::default(), &s, None),
                None,
                "{name}"
            );
            assert_eq!(
                run(&mut a, &clock, (240.5, 3840.0), busy, &s, None),
                None,
                "{name}"
            );
            // The wait starts over when it stops holding.
            let after = run(
                &mut a,
                &clock,
                (3840.5, 9000.0),
                Activity::default(),
                &s,
                None,
            );
            assert_eq!(after, Some((Decision::Start, 4140.0)), "{name}");
        }
    }

    #[test]
    fn on_battery_it_waits_for_mains_power() {
        let clock = Clock(Instant::now());
        let s = settings();
        let mut a = Attract::default();
        let mut asked = 0;
        let mut t = 0.0;
        while t <= 600.0 {
            let mut battery = || {
                asked += 1;
                Some(true)
            };
            assert_eq!(
                a.update(clock.at(t), Activity::default(), &s, &mut battery),
                Decision::Wait
            );
            t += 0.5;
        }
        // Asked once a minute from the fifth minute, not every frame.
        assert_eq!(asked, 6);
        assert!(!a.playing());
        // Plugged in, it starts at the next question.
        let started = run(
            &mut a,
            &clock,
            (600.5, 700.0),
            Activity::default(),
            &s,
            Some(false),
        );
        assert_eq!(started, Some((Decision::Start, 660.0)));
        // A system that does not say is taken as mains power.
        let mut b = Attract::default();
        assert_eq!(
            run(&mut b, &clock, (0.0, 400.0), Activity::default(), &s, None),
            Some((Decision::Start, 300.0))
        );
    }

    #[test]
    fn it_asks_for_a_frame_when_it_could_start() {
        let clock = Clock(Instant::now());
        let s = settings();
        let mut a = Attract::default();
        assert_eq!(a.wake_in(clock.at(0.0), &s), None);
        a.update(clock.at(0.0), Activity::default(), &s, &mut || None);
        let wake = a.wake_in(clock.at(100.0), &s).unwrap().as_secs_f64();
        assert!((wake - 200.05).abs() < 1e-6, "{wake}");
        a.update(clock.at(300.0), Activity::default(), &s, &mut || None);
        assert!(a.playing());
        assert_eq!(a.wake_in(clock.at(300.0), &s), None);
    }

    #[test]
    fn a_show_ended_another_way_is_no_longer_attract_mode() {
        let clock = Clock(Instant::now());
        let s = settings();
        let mut a = Attract::default();
        run(&mut a, &clock, (0.0, 300.0), Activity::default(), &s, None);
        assert!(a.playing());
        a.update(clock.at(301.0), Activity::default(), &s, &mut || None);
        assert!(!a.playing());
    }
}
