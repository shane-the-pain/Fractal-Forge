# Progress

Tick each acceptance criterion from SPEC.md as it passes, with evidence.

## M0 Skeleton

Scope (SPEC.md): Cargo workspace with all seven crates; eframe window with docked empty panels; wgpu f32 Mandelbrot in the canvas with wheel zoom and drag pan; GitHub Actions builds and tests on all three OSes.

| Scope item | Evidence |
| --- | --- |
| Workspace with all seven crates | `crates/ff-core`, `ff-formula`, `ff-formats`, `ff-render`, `ff-color`, `ff-app`, `ff-cli`; each has unit tests. `ff-formula` and `ff-formats` are placeholders until M1 to M3 |
| eframe window with docked panels | `docs/screenshots/m0-default-view.png` (Library, Canvas, Inspector in egui_dock; toolbar and status bar) |
| wgpu f32 Mandelbrot with wheel zoom and drag pan | `docs/screenshots/m0-wheel-zoom.png` (14 wheel notches from the default view); drag pan, keyboard and Home reset checked by driving the app under Xvfb; mapping logic in `ff-app` `document::tests::wheel_zooms_trackpad_pans` and `ff-core` `view::tests::*` |
| GPU output is correct | `ff-render/tests/gpu_oracle.rs` (GPU records vs CPU reference: 0 disagreements on stable pixels on lavapipe); `ff-cli/tests/golden.rs` (3 golden images, also checked against an f64 CPU render). Both pass on Metal, DX12 and Vulkan in CI run [49060777972](https://github.com/shane-the-pain/Fractal-Forge/actions/runs/49060777972) |
| GitHub Actions on all three OSes | `.github/workflows/ci.yml`: clippy, tests with `FF_REQUIRE_GPU=1`, release build, render and benchmark on macOS arm64 (Metal), Windows (DX12) and Linux (Vulkan); plus rustfmt and a gitleaks secret scan. All five jobs green in run [49060777972](https://github.com/shane-the-pain/Fractal-Forge/actions/runs/49060777972) (commit `4afa8be`) |

- [x] 1920×1080 Mandelbrot at default view renders in under 16 ms on an M1-class MacBook
  - Evidence: CI run [49060777972](https://github.com/shane-the-pain/Fractal-Forge/actions/runs/49060777972), job "macOS arm64 (Metal)". GitHub's `macos-15` runner is an Apple M1 (3 vCPUs) whose GPU is exposed to the VM as "Apple Paravirtual device". `ff-cli bench --backend metal --frames 60`, default view, max_iter 500: median 5.04 ms, p95 10.40 ms, min 4.04 ms (wall time from submit to done; this adapter has no GPU timestamps).
  - To confirm on bare metal, run `cargo run -p ff-cli --release -- bench` on a MacBook and add the result here.
- [x] Same binary runs on Vulkan, Metal and DX12 backends
  - Evidence: CI run [49060777972](https://github.com/shane-the-pain/Fractal-Forge/actions/runs/49060777972). The same source builds on each OS and picks its backend at runtime (`--backend`, default auto). Tests with `FF_REQUIRE_GPU=1` (GPU oracle and golden images included), `ff-cli render` and `ff-cli bench` passed on all three; the 1920×1080 renders are the run's `render-metal`, `render-dx12` and `render-vulkan` artifacts.

| CI adapter | Backend | 1920×1080 wall median (ms) | p95 (ms) | GPU median (ms) |
| --- | --- | --- | --- | --- |
| Apple Paravirtual device (M1 runner) | Metal | 5.04 | 10.40 | n/a |
| llvmpipe (software Vulkan) | Vulkan | 67.24 | 72.49 | 66.99 |
| Microsoft Basic Render Driver (WARP, software) | DX12 | 122.98 | 186.06 | 122.40 |

The Linux and Windows runners have no GPU, so their numbers measure software rasterizers and only show the backends work.
