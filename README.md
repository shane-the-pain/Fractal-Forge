# Fractal Forge

A modern, GPU-powered fractal explorer inspired by Fractint, for macOS first, plus Windows and Linux.

- Real-time zooming on the GPU, deep zoom with perturbation
- Opens classic Fractint `.frm`, `.par`, `.map`, `.l` and `.ifs` files
- Instant palette cycling and a modern docked interface

![Fractal Forge M1: a .par entry with a built-in function type](docs/screenshots/m1-par-entry-fn-type.png)

## Status

Milestone **M1 (formula core)**: Fractint's formula language compiles to one intermediate representation that runs as a generated GPU shader, with a CPU interpreter as the reference. 54 classic types (mandel, julia, lambda, magnet, phoenix, Barnsley, Newton and the fn types) are built in as formulas; `.frm` files and `.par` entries open in the app and render headless. M0 added the window, the live GPU canvas and CI on macOS, Windows and Linux. See [docs/PROGRESS.md](docs/PROGRESS.md) for the acceptance criteria and evidence, [docs/DECISIONS.md](docs/DECISIONS.md) for choices that differ from the spec, [SPEC.md](SPEC.md) for the plan and [CLAUDE.md](CLAUDE.md) for contributor rules. The target look is in the [GUI mockup](docs/gui-mockup.png).

## Build and run

Needs a stable Rust toolchain (1.95 or newer, via [rustup](https://rustup.rs)).

```sh
cargo run -p ff-app --release
```

On macOS this uses Metal; on Windows DX12; on Linux Vulkan. Force a backend with `cargo run -p ff-app --release -- --backend vulkan` (or `metal`, `dx12`, `gl`).

Open Fractint files by dropping `.frm` or `.par` files on the window, or from the command line: `cargo run -p ff-app --release -- my.par MyEntry`. Their entries appear under "Opened files" in the Library; click one to render it. A `.par` entry finds its formula file next to the `.par` file or among the files already open. The Library also lists every built-in type, and the Inspector edits its parameters, functions, bailout and iterations.

### Controls

| Action | Mouse | Trackpad | Keyboard |
| --- | --- | --- | --- |
| Zoom in or out around the pointer | Scroll wheel | Pinch | PgUp / PgDn (around the center) |
| Pan | Drag with any button | Two-finger scroll, or drag | Arrow keys |
| Zoom in 2× at a point | Double-click (right double-click zooms out) | Double-click | |
| Back to the default view | Toolbar "Reset view" | | Home |
| Switch between a Mandelbrot type and its Julia type | Toolbar "⇄" button | | Space |

The Inspector edits max iterations, the location (drag a value to scrub it) and the coloring. "Copy as center-mag" copies the location in Fractint `.par` syntax.

## Headless tools

```sh
cargo run -p ff-cli --release -- render my.par MyEntry -o out.png          # a .par entry
cargo run -p ff-cli --release -- render --type julia --params=-0.8/0.156 -o julia.png
cargo run -p ff-cli --release -- render --center-mag=-0.7436/0.1318/30 -o seahorse.png
cargo run -p ff-cli --release -- check-frm --verbose *.frm  # compile every formula, list errors
cargo run -p ff-cli --release -- types      # the built-in types
cargo run -p ff-cli --release -- bench      # 1920×1080 default view timing
cargo run -p ff-cli --release -- adapters   # GPUs wgpu can see
```

`render --cpu f64` renders with the CPU interpreter instead of the GPU.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
