// SPDX-License-Identifier: GPL-3.0-or-later

//! A headless GPU for the app's tests, and turns at it: a test that times
//! frames runs alone.

use std::cell::RefCell;
use std::sync::{Condvar, Mutex, PoisonError};

/// A headless GPU, or `None` (the test then passes with a note) unless
/// `FF_REQUIRE_GPU` is set, as in CI. The test shares the GPU with other
/// tests until it ends, but not with one running [`alone`].
pub fn gpu() -> Option<ff_render::GpuContext> {
    take_turn(false);
    match ff_render::GpuContext::new_headless(ff_render::BackendChoice::Auto) {
        Ok(ctx) => Some(ctx),
        Err(e) if std::env::var_os("FF_REQUIRE_GPU").is_some() => {
            panic!("FF_REQUIRE_GPU is set but no GPU is available: {e}")
        }
        Err(e) => {
            eprintln!("skipping a GPU test: {e}");
            None
        }
    }
}

/// Waits until no other test is using the GPU, then keeps it to this test
/// until it ends. For tests that time frames: on a software adapter (WARP,
/// lavapipe) the other tests' work would slow them down, and their limits
/// are for a GPU of their own. Call it before [`gpu`].
pub fn alone() {
    take_turn(true);
}

/// How the tests are sharing the GPU.
struct Turns {
    /// Tests sharing it.
    sharing: usize,
    /// A test has it to itself.
    alone: bool,
}

static TURNS: Mutex<Turns> = Mutex::new(Turns {
    sharing: 0,
    alone: false,
});
static TURN_ENDED: Condvar = Condvar::new();

/// A test's turn at the GPU. Each test runs on a thread of its own, which
/// ends with it (after a panic too), and the turn ends with the thread.
struct Turn {
    alone: bool,
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut turns = TURNS.lock().unwrap_or_else(PoisonError::into_inner);
        if self.alone {
            turns.alone = false;
        } else {
            turns.sharing -= 1;
        }
        TURN_ENDED.notify_all();
    }
}

thread_local! {
    static MINE: RefCell<Option<Turn>> = const { RefCell::new(None) };
}

fn take_turn(alone: bool) {
    MINE.with(|mine| {
        let mut mine = mine.borrow_mut();
        if let Some(turn) = mine.as_ref() {
            // A test may make several GPUs on its one turn, but one that
            // shares cannot go on alone: it would wait for itself.
            assert!(turn.alone || !alone, "call `alone()` before `gpu()`");
            return;
        }
        let mut turns = TURNS.lock().unwrap_or_else(PoisonError::into_inner);
        while turns.alone || (alone && turns.sharing > 0) {
            turns = TURN_ENDED
                .wait(turns)
                .unwrap_or_else(PoisonError::into_inner);
        }
        if alone {
            turns.alone = true;
        } else {
            turns.sharing += 1;
        }
        *mine = Some(Turn { alone });
    });
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn a_test_alone_never_runs_beside_one_sharing() {
        // Threads stand in for tests: each takes a turn, notes while it
        // runs, and its turn ends with its thread.
        let sharing = Arc::new(AtomicUsize::new(0));
        let alone = Arc::new(AtomicBool::new(false));
        let mut threads = Vec::new();
        for i in 0..9 {
            let (sharing, alone) = (Arc::clone(&sharing), Arc::clone(&alone));
            threads.push(std::thread::spawn(move || {
                if i % 3 == 1 {
                    super::alone();
                    assert!(!alone.swap(true, Ordering::SeqCst), "two alone");
                    assert_eq!(sharing.load(Ordering::SeqCst), 0, "alone beside others");
                    std::thread::sleep(Duration::from_millis(5));
                    alone.store(false, Ordering::SeqCst);
                } else {
                    super::take_turn(false);
                    sharing.fetch_add(1, Ordering::SeqCst);
                    assert!(!alone.load(Ordering::SeqCst), "sharing beside one alone");
                    std::thread::sleep(Duration::from_millis(5));
                    sharing.fetch_sub(1, Ordering::SeqCst);
                }
            }));
        }
        for t in threads {
            t.join().expect("no test ran beside one alone");
        }
    }
}
