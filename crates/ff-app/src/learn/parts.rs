// SPDX-License-Identifier: GPL-3.0-or-later

//! Labels for the parts of the Mandelbrot set (View > Label the set's
//! parts): the main cardioid and the period-2 disk outlined, and the
//! primary bulbs labeled with their periods. Everything is computed: the
//! cardioid is `c = e^{it}/2 − e^{2it}/4`, the period-2 disk is
//! `|c + 1| = 1/4`, and the p/q bulb sits where its internal angle says
//! ([`ff_core::explain::bulb_disk`]). The other bulbs are not exactly
//! disks, so they are labeled but not outlined. The labels fade out past a
//! magnification of 10^3, where the parts they name are off screen or too
//! large to need them.

use std::f64::consts::TAU;

use eframe::egui::{self, Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke};
use ff_core::explain::bulb_disk;
use ff_core::Complex;

use crate::document::Document;
use crate::navigate::{to_pixel, LocalFrame};

/// Points on the cardioid's outline.
const CARDIOID_POINTS: usize = 1024;

/// Points on the period-2 disk's outline.
const DISK_POINTS: usize = 256;

/// Bulbs up to this period are labeled.
const MAX_PERIOD: u32 = 12;

/// Smallest bulb radius on screen, in points, that gets a period label.
const MIN_RADIUS: f32 = 8.0;

/// Bulb radius on screen, in points, from which the label names the bulb.
const NAME_RADIUS: f32 = 34.0;

/// Whether the labels apply to `doc`: the quadratic Mandelbrot set,
/// iterated from 0 (no start offset).
pub fn applies(doc: &Document) -> bool {
    let Some(t) = doc.builtin() else {
        return false;
    };
    t.mandel_form
        && super::subject::unicritical(t, &doc.params.p) == Some(2)
        && doc.params.p[0] == Complex::ZERO
}

/// How visible the labels are at magnification `mag`: fully up to
/// 10^2.5, fading to nothing at 10^3.
pub fn opacity(mag: f64) -> f32 {
    if !(mag.is_finite() && mag > 0.0) {
        return 0.0;
    }
    ((3.0 - mag.log10()) / 0.5).clamp(0.0, 1.0) as f32
}

/// One label: where, how big the part is on screen, and what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    /// Its centre on screen.
    pub at: Pos2,
    /// The part's radius on screen, in points.
    pub radius: f32,
    /// The part's name ("1/3 bulb"), shown when there is room.
    pub name: String,
    /// The length of its cycle.
    pub period: u32,
}

/// The labels for the view, in points; `screen` maps the plane to the
/// screen.
pub fn labels(screen: &dyn Fn(Complex) -> Option<Pos2>) -> Vec<Label> {
    let mut out = Vec::new();
    let mut add = |center: Complex, radius: f64, name: String, period: u32| {
        let (Some(at), Some(edge)) = (screen(center), screen(center + Complex::new(radius, 0.0)))
        else {
            return;
        };
        out.push(Label {
            at,
            radius: at.distance(edge),
            name,
            period,
        });
    };
    // The cardioid's widest part is about 0.4 across around −0.15.
    add(Complex::new(-0.15, 0.0), 0.35, "main cardioid".into(), 1);
    add(Complex::new(-1.0, 0.0), 0.25, "1/2 bulb".into(), 2);
    for q in 3..=MAX_PERIOD {
        for p in 1..q {
            if gcd(p, q) == 1 {
                let (center, radius) = bulb_disk(p, q);
                add(center, radius, format!("{p}/{q} bulb"), q);
            }
        }
    }
    out
}

/// Draws the overlay on the canvas `rect` for `doc` in `frame`;
/// `from_px` maps canvas pixels to points.
pub fn draw(
    painter: &Painter,
    doc: &Document,
    frame: &LocalFrame,
    rect: Rect,
    from_px: impl Fn(f64, f64) -> Pos2,
) {
    let alpha = opacity(doc.view.mag);
    if alpha <= 0.0 {
        return;
    }
    let map = frame.map();
    let center = doc.view.center;
    let screen = |c: Complex| to_pixel(&map, c - center).map(|(x, y)| from_px(x, y));
    // Outlines: the cardioid and the period-2 disk, exactly.
    let cardioid: Vec<Option<Pos2>> = (0..=CARDIOID_POINTS)
        .map(|k| {
            let t = TAU * k as f64 / CARDIOID_POINTS as f64;
            let (s1, c1) = t.sin_cos();
            let (s2, c2) = (2.0 * t).sin_cos();
            screen(Complex::new(c1 / 2.0 - c2 / 4.0, s1 / 2.0 - s2 / 4.0))
        })
        .collect();
    let disk: Vec<Option<Pos2>> = (0..=DISK_POINTS)
        .map(|k| {
            let t = TAU * k as f64 / DISK_POINTS as f64;
            screen(Complex::new(-1.0 + 0.25 * t.cos(), 0.25 * t.sin()))
        })
        .collect();
    let near = rect.expand(rect.width().max(rect.height()));
    for outline in [&cardioid, &disk] {
        for run in runs(outline, near) {
            painter.add(Shape::line(
                run.clone(),
                Stroke::new(3.0, Color32::from_black_alpha((150.0 * alpha) as u8)),
            ));
            painter.add(Shape::line(
                run,
                Stroke::new(1.3, Color32::from_white_alpha((220.0 * alpha) as u8)),
            ));
        }
    }
    for label in labels(&screen) {
        if !rect.contains(label.at) || label.radius < MIN_RADIUS {
            continue;
        }
        let (lines, size) = if label.radius >= NAME_RADIUS {
            (
                vec![
                    (label.name.clone(), 13.0),
                    (format!("period {}", label.period), 11.5),
                ],
                13.0,
            )
        } else {
            let size = (label.radius * 0.9).clamp(9.0, 13.0);
            (vec![(label.period.to_string(), size)], size)
        };
        let total = lines.iter().map(|(_, s)| s * 1.25).sum::<f32>();
        let mut y = label.at.y - total / 2.0 + size * 0.6;
        for (text, s) in lines {
            let at = Pos2::new(label.at.x, y);
            let font = FontId::proportional(s);
            painter.text(
                at + egui::vec2(1.0, 1.0),
                Align2::CENTER_CENTER,
                &text,
                font.clone(),
                Color32::from_black_alpha((200.0 * alpha) as u8),
            );
            painter.text(
                at,
                Align2::CENTER_CENTER,
                &text,
                font,
                Color32::from_white_alpha((235.0 * alpha) as u8),
            );
            y += s * 1.25;
        }
    }
}

/// The stretches of an outline whose points are on screen or near it
/// (points far off screen are left out rather than drawn at huge
/// coordinates).
fn runs(points: &[Option<Pos2>], near: Rect) -> Vec<Vec<Pos2>> {
    let mut out = Vec::new();
    let mut run: Vec<Pos2> = Vec::new();
    for p in points {
        match p {
            Some(p) if near.contains(*p) => run.push(*p),
            _ => {
                if run.len() >= 2 {
                    out.push(std::mem::take(&mut run));
                } else {
                    run.clear();
                }
            }
        }
    }
    if run.len() >= 2 {
        out.push(run);
    }
    out
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}
