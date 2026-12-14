// SPDX-License-Identifier: GPL-3.0-or-later

//! What the Explain panel says, and when it changes: the facts about the
//! view and the text blocks they select, worked out again only once the
//! view has settled (the 400 ms History waits), so the text never flickers
//! while you pan or zoom.

use std::time::{Duration, Instant};

use ff_core::explain::{facts, Facts, Subject};
use ff_formats::learn::{self as content, ExplainBlock};

use crate::history::SETTLE;

/// Most text blocks the panel shows.
pub const MAX_BLOCKS: usize = 5;

/// Seconds new text takes to fade in.
const FADE_SECONDS: f32 = 0.3;

/// The panel's text and the view it is about.
#[derive(Clone, Debug)]
pub struct Shown {
    /// The view.
    pub subject: Subject,
    /// What the engine worked out about it.
    pub facts: Facts,
    /// The blocks to show, first first.
    pub blocks: Vec<&'static ExplainBlock>,
    /// When the blocks last changed (their fade-in starts then).
    pub changed_at: Instant,
    /// How long working it out took.
    pub took: Duration,
}

/// The Explain panel's state.
#[derive(Debug, Default)]
pub struct Explain {
    /// A changed view and when it was first seen, waiting to settle.
    pending: Option<(Subject, Instant)>,
    shown: Option<Shown>,
    /// How many times the text was worked out (tests count them).
    pub updates: u64,
}

impl Explain {
    /// Follows the view: the first view is explained at once; after that a
    /// change waits until the view has stayed the same for [`SETTLE`].
    /// Returns whether the text was worked out again.
    pub fn observe(&mut self, subject: Subject, now: Instant) -> bool {
        let Some(shown) = &self.shown else {
            self.update(subject, now);
            return true;
        };
        if shown.subject == subject {
            self.pending = None;
            return false;
        }
        match &self.pending {
            Some((waiting, since)) if *waiting == subject => {
                if now.duration_since(*since) >= SETTLE {
                    self.update(subject, now);
                    return true;
                }
            }
            _ => self.pending = Some((subject, now)),
        }
        false
    }

    /// Whether a change is waiting to settle.
    pub fn unsettled(&self) -> bool {
        self.pending.is_some()
    }

    /// The text shown, if any.
    pub fn shown(&self) -> Option<&Shown> {
        self.shown.as_ref()
    }

    /// Forgets the text (the panel closed), so that it is worked out at
    /// once when the panel opens again.
    pub fn reset(&mut self) {
        self.shown = None;
        self.pending = None;
    }

    /// How far the text has faded in (0 to 1); `calm` skips the fade.
    pub fn opacity(&self, now: Instant, calm: bool) -> f32 {
        match &self.shown {
            Some(s) if !calm => (now.saturating_duration_since(s.changed_at).as_secs_f32()
                / FADE_SECONDS)
                .clamp(0.0, 1.0),
            _ => 1.0,
        }
    }

    fn update(&mut self, subject: Subject, now: Instant) {
        let start = Instant::now();
        let facts = facts(&subject);
        let blocks = content::select(&content::bundled().blocks, &facts, MAX_BLOCKS);
        let took = start.elapsed();
        // Text that says the same thing stays put; new text fades in.
        let same = self.shown.as_ref().is_some_and(|s| {
            s.blocks.len() == blocks.len()
                && s.blocks.iter().zip(&blocks).all(|(a, b)| a.id == b.id)
        });
        let changed_at = match (&self.shown, same) {
            (Some(s), true) => s.changed_at,
            _ => now,
        };
        self.shown = Some(Shown {
            subject,
            facts,
            blocks,
            changed_at,
            took,
        });
        self.pending = None;
        self.updates += 1;
    }
}
