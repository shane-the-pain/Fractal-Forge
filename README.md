# Fractal Forge

A modern, GPU-powered fractal explorer inspired by Fractint, for macOS first, plus Windows and Linux.

- Real-time zooming on the GPU, deep zoom with perturbation
- Opens classic Fractint `.frm`, `.par`, `.map`, `.l` and `.ifs` files
- Instant palette cycling and a modern docked interface

![Fractal Forge M2: a .par entry in Fractint's classic colors (inside=bof60, outside=summ)](docs/screenshots/m2-classic-inside-outside.png)

## Status

Milestone **M2 (color)**: color is its own GPU pass, so recoloring, palette edits and color cycling never re-iterate the fractal (a 4K frame cycles with zero iterate passes). Classic mode reproduces Fractint's colors, including every `inside=` and `outside=` mode, its default VGA palette and `cyclerange=`; smooth, log-smooth, distance-estimate and angle modes use gradients of up to 4096 colors blended in OKLab. `.map` palettes load and save, `.par` entries bring their own colors, and a palette editor offers gradient stops, Fractint's 16 × 16 grid and range tools. M1 added Fractint's formula language (54 classic types built in, `.frm` and `.par` files), M0 the window, the live GPU canvas and CI on macOS, Windows and Linux. See [docs/PROGRESS.md](docs/PROGRESS.md) for the acceptance criteria and evidence, [docs/DECISIONS.md](docs/DECISIONS.md) for choices that differ from the spec, [SPEC.md](SPEC.md) for the plan and [CLAUDE.md](CLAUDE.md) for contributor rules. The target look is in the [GUI mockup](docs/gui-mockup.png).

## Build and run

Needs a stable Rust toolchain (1.95 or newer, via [rustup](https://rustup.rs)).

```sh
cargo run -p ff-app --release
```

On macOS this uses Metal; on Windows DX12; on Linux Vulkan. Force a backend with `cargo run -p ff-app --release -- --backend vulkan` (or `metal`, `dx12`, `gl`).

Open Fractint files with the toolbar's "Open…" button (Ctrl/Cmd+O), by dropping `.frm` or `.par` files on the window, or from the command line: `cargo run -p ff-app --release -- my.par MyEntry`. Their entries appear under "Opened files" in the Library; click one to render it. A `.par` entry finds its formula file next to the `.par` file or among the files already open. The Library also lists every built-in type, and the Inspector edits its parameters, functions, bailout and iterations.

### Controls

| Action | Mouse | Trackpad | Keyboard |
| --- | --- | --- | --- |
| Zoom in or out around the pointer | Scroll wheel | Pinch | PgUp / PgDn (around the center) |
| Pan | Drag with any button | Two-finger scroll, or drag | Arrow keys |
| Zoom in 2× at a point | Double-click (right double-click zooms out) | Double-click | |
| Back to the default view | Toolbar "Reset view" | | Home |
| Switch between a Mandelbrot type and its Julia type | Toolbar "⇄" button | | Space |
| Start or stop color cycling | Inspector "▶ Cycle" | | C (Esc also stops) |
| Cycling direction | Inspector "→" button | | + / - while cycling |
| Cycling speed | Inspector speed slider | | ↑ / ↓ (or → / ←) while cycling |
| Random palette | Palette menu | | Enter while cycling (Shift+Enter: banded) |
| Open a file | Toolbar "Open…" | | Ctrl/Cmd+O |

The Inspector edits max iterations, the location (drag a value to scrub it) and the coloring: the color mode, the palette (built-in gradients, Fractint's VGA palette, random palettes, `.map` files), `inside=` and `outside=`, density and offset, edge shading and cycling. "Edit…" opens the palette editor. "Copy as center-mag" copies the location in Fractint `.par` syntax. A `.par` entry opens in Fractint's classic colors with its own palette; switch the mode to smooth any time.

## Headless tools

```sh
cargo run -p ff-cli --release -- render my.par MyEntry -o out.png          # a .par entry
cargo run -p ff-cli --release -- render --type julia --params=-0.8/0.156 -o julia.png
cargo run -p ff-cli --release -- render --center-mag=-0.7436/0.1318/30 -o seahorse.png
cargo run -p ff-cli --release -- render --color-mode classic --vga --inside bof60 --outside summ -o bof.png
cargo run -p ff-cli --release -- render --map my.map --color-mode classic -o mapped.png
cargo run -p ff-cli --release -- render --color-mode distance --edges -o de.png
cargo run -p ff-cli --release -- bench-cycle --width 3840 --height 2160   # color cycling cost, 4K
cargo run -p ff-cli --release -- check-frm --verbose *.frm  # compile every formula, list errors
cargo run -p ff-cli --release -- types      # the built-in types
cargo run -p ff-cli --release -- bench      # 1920×1080 default view timing
cargo run -p ff-cli --release -- adapters   # GPUs wgpu can see
```

`render --cpu f64` renders with the CPU interpreter instead of the GPU.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
