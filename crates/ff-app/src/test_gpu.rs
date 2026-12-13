// SPDX-License-Identifier: GPL-3.0-or-later

//! A headless GPU for the app's tests.

/// A headless GPU, or `None` (the test then passes with a note) unless
/// `FF_REQUIRE_GPU` is set, as in CI.
pub fn gpu() -> Option<ff_render::GpuContext> {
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
