# Fractal Forge

A modern, GPU-powered fractal explorer inspired by Fractint, for macOS first, plus Windows and Linux.

- Real-time zooming on the GPU, deep zoom with perturbation
- Opens classic Fractint `.frm`, `.par`, `.map`, `.l` and `.ifs` files
- Instant palette cycling and a modern docked interface

![Fractal Forge M0: the default Mandelbrot view in the docked window](docs/screenshots/m0-default-view.png)

## Status

Milestone **M0 (skeleton)**: a window with a live f32 Mandelbrot you can zoom and pan, docked Library and Inspector panels, a headless CLI, and CI on macOS, Windows and Linux. See [docs/PROGRESS.md](docs/PROGRESS.md) for the acceptance criteria and evidence, [SPEC.md](SPEC.md) for the plan and [CLAUDE.md](CLAUDE.md) for contributor rules. The target look is in the [GUI mockup](docs/gui-mockup.png).

## Build and run

Needs a stable Rust toolchain (1.95 or newer, via [rustup](https://rustup.rs)).

```sh
cargo run -p ff-app --release
```

On macOS this uses Metal; on Windows DX12; on Linux Vulkan. Force a backend with `cargo run -p ff-app --release -- --backend vulkan` (or `metal`, `dx12`, `gl`).

### Controls

| Action | Mouse | Trackpad | Keyboard |
| --- | --- | --- | --- |
| Zoom in or out around the pointer | Scroll wheel | Pinch | PgUp / PgDn (around the center) |
| Pan | Drag with any button | Two-finger scroll, or drag | Arrow keys |
| Zoom in 2× at a point | Double-click (right double-click zooms out) | Double-click | |
| Back to the default view | Toolbar "Reset view" | | Home |

The Inspector edits max iterations, the location (drag a value to scrub it) and the coloring. "Copy as center-mag" copies the location in Fractint `.par` syntax.

## Headless tools

```sh
cargo run -p ff-cli --release -- render --center-mag=-0.7436/0.1318/30 -o seahorse.png
cargo run -p ff-cli --release -- bench      # 1920×1080 default view timing
cargo run -p ff-cli --release -- adapters   # GPUs wgpu can see
```

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
