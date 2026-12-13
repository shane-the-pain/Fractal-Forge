# Progress

Tick each acceptance criterion from SPEC.md as it passes, with evidence.

## M0 Skeleton

Scope (SPEC.md): Cargo workspace with all seven crates; eframe window with docked empty panels; wgpu f32 Mandelbrot in the canvas with wheel zoom and drag pan; GitHub Actions builds and tests on all three OSes.

| Scope item | Evidence |
| --- | --- |
| Workspace with all seven crates | `crates/ff-core`, `ff-formula`, `ff-formats`, `ff-render`, `ff-color`, `ff-app`, `ff-cli`; each has unit tests. `ff-formula` and `ff-formats` are placeholders until M1 to M3 |
| eframe window with docked panels | `docs/screenshots/m0-default-view.png` (Library, Canvas, Inspector in egui_dock; toolbar and status bar) |
| wgpu f32 Mandelbrot with wheel zoom and drag pan | `docs/screenshots/m0-wheel-zoom.png` (14 wheel notches from the default view); drag pan, keyboard and Home reset checked by driving the app under Xvfb; mapping logic in `ff-app` `document::tests::wheel_zooms_trackpad_pans` and `ff-core` `view::tests::*` |
| GPU output is correct | `ff-render/tests/gpu_oracle.rs` (GPU records vs CPU reference: 0 disagreements on stable pixels on lavapipe); `ff-cli/tests/golden.rs` (3 golden images, also checked against an f64 CPU render) |
| GitHub Actions on all three OSes | `.github/workflows/ci.yml`: clippy, tests with `FF_REQUIRE_GPU=1`, release build, render and benchmark on macOS arm64 (Metal), Windows (DX12) and Linux (Vulkan); plus rustfmt and a gitleaks secret scan |

- [ ] 1920×1080 Mandelbrot at default view renders in under 16 ms on an M1-class MacBook
- [ ] Same binary runs on Vulkan, Metal and DX12 backends
