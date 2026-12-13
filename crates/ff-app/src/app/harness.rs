// SPDX-License-Identifier: GPL-3.0-or-later

//! The whole app in tests, driven through egui's input without a window or
//! a GPU, with a clock that moves one frame at a time.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use eframe::egui::{
    self, Color32, ColorImage, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2,
};

use super::*;
use crate::demo::Command;

/// Seconds per simulated frame.
pub(super) const DT: f32 = 1.0 / 30.0;

/// The whole app in a window of `size` points, with a settings folder of
/// its own, no GPU, and a clock that moves one frame at a time.
pub(super) struct Harness {
    pub(super) ctx: egui::Context,
    pub(super) app: ForgeApp,
    pub(super) size: Vec2,
    pub(super) dir: PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Cmd on macOS, Ctrl elsewhere, as a real key press sets them.
pub(super) fn cmd() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers::MAC_CMD | Modifiers::COMMAND
    } else {
        Modifiers::CTRL | Modifiers::COMMAND
    }
}

pub(super) fn press(key: Key, modifiers: Modifiers, pressed: bool) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    }
}

pub(super) fn button(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

impl Harness {
    /// A first run's app that has already answered the Welcome window.
    pub(super) fn new(size: [f32; 2]) -> Self {
        Self::with_settings(
            size,
            Settings {
                asked_for_fractint_folder: true,
                ..Settings::default()
            },
        )
    }

    pub(super) fn with_settings(size: [f32; 2], settings: Settings) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ff-tour-test-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let mut app = ForgeApp::build(
            settings,
            Some(dir.join(crate::settings::FILE_NAME)),
            Library::default(),
            Bookmarks::load_from(Some(dir.join("bookmarks"))),
            (None, None, Some("no GPU in this test".into())),
        );
        app.test_clock = Some(Instant::now());
        app.test_gpu = true;
        app.test_on_battery = Some(Some(false));
        let mut h = Self {
            ctx,
            app,
            size: Vec2::from(size),
            dir,
        };
        h.frames(3);
        h
    }

    /// One frame with these input events.
    pub(super) fn frame(&mut self, events: Vec<Event>) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            predicted_dt: DT,
            events,
            ..RawInput::default()
        };
        if let Some(t) = self.app.test_clock.as_mut() {
            *t += Duration::from_secs_f32(DT);
        }
        let app = &mut self.app;
        self.ctx
            .run_ui(raw, |ui| app.frame_ui(ui))
            .drop_without_applying_deltas();
    }

    pub(super) fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame(Vec::new());
        }
    }

    pub(super) fn seconds(&mut self, s: f64) {
        self.frames((s / f64::from(DT)).ceil() as usize);
    }

    /// Runs frames until `f` holds, for at most `s` seconds.
    pub(super) fn until(&mut self, s: f64, f: impl Fn(&Self) -> bool) -> bool {
        for _ in 0..(s / f64::from(DT)).ceil() as usize {
            if f(self) {
                return true;
            }
            self.frame(Vec::new());
        }
        f(self)
    }

    pub(super) fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![press(key, modifiers, true)]);
        self.frame(vec![press(key, modifiers, false)]);
    }

    pub(super) fn text(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.into())]);
    }

    pub(super) fn hover(&mut self, p: Pos2) {
        self.frame(vec![Event::PointerMoved(p)]);
    }

    pub(super) fn click(&mut self, p: Pos2) {
        self.frame(vec![
            Event::PointerMoved(p),
            button(p, PointerButton::Primary, true),
        ]);
        self.frame(vec![button(p, PointerButton::Primary, false)]);
    }

    pub(super) fn drag(&mut self, b: PointerButton, from: Pos2, to: Pos2) {
        self.frame(vec![Event::PointerMoved(from), button(from, b, true)]);
        for k in 1..=8 {
            let p = from + (to - from) * (k as f32 / 8.0);
            self.frame(vec![Event::PointerMoved(p)]);
        }
        self.frame(vec![button(to, b, false)]);
    }

    pub(super) fn anchor(&self, name: &str) -> Option<Rect> {
        if name == "canvas" || name.starts_with("demo:") || name.starts_with("welcome:") {
            anchors::get(&self.ctx, name)
        } else {
            anchors::find(&self.ctx, name)
        }
    }

    pub(super) fn canvas(&self) -> Rect {
        self.anchor("canvas").expect("the canvas is drawn")
    }

    /// A point of the canvas, in fractions of its size, clear of the coach
    /// mark (which sits in the canvas's top-right corner).
    pub(super) fn on_canvas(&self, u: f32, v: f32) -> Pos2 {
        let c = self.canvas();
        Pos2::new(c.left() + u * c.width(), c.top() + v * c.height())
    }

    pub(super) fn start_tour(&mut self, step: usize) {
        self.app.start_demo_at(demo::Source::Bundled(TOUR), step);
        assert!(self.app.player.is_some(), "the Tour starts");
        self.frames(2);
    }

    pub(super) fn player(&self) -> &Player {
        self.app.player.as_ref().expect("the Tour is playing")
    }

    pub(super) fn step(&self) -> Option<usize> {
        self.app.player.as_ref().map(Player::step_index)
    }

    pub(super) fn done(&self) -> bool {
        self.app.player.as_ref().is_some_and(Player::step_done)
    }

    pub(super) fn command(&mut self, c: Command) {
        self.app.demo_commands(vec![c]);
        self.frame(Vec::new());
    }

    /// The GPU's part of a bookmark: its image arrives.
    pub(super) fn bookmark_image_arrives(&mut self) {
        assert!(
            self.app.pending_bookmark.is_some(),
            "a bookmark is waiting for its image"
        );
        self.app
            .save_bookmark(&ColorImage::filled([8, 6], Color32::DARK_BLUE));
        self.frame(Vec::new());
    }

    /// Everything a demo must put back, as text (the Tour's resume step
    /// aside: leaving part way is meant to set it).
    pub(super) fn fingerprint(&self) -> String {
        let a = &self.app;
        let v = &a.view;
        let settings = Settings {
            tour_step: None,
            ..a.settings.clone()
        };
        format!(
            "{:?}\n{}\n{:?}\n{:?}\n{:?}\n{:?} {:?} {} {} {:?}\n{:?} {}",
            a.doc,
            a.history.fingerprint(),
            a.dock,
            a.inspector_tab,
            settings,
            v.tool,
            v.quality,
            v.crosshair,
            v.orbits,
            v.zoom_box,
            a.colors.cycling,
            a.julia_preview
        )
    }
}
