# Fractal Forge

A modern, GPU-powered fractal explorer inspired by Fractint, for macOS first, plus Windows and Linux.

- Real-time zooming on the GPU, deep zoom with perturbation
- Opens classic Fractint `.frm`, `.par`, `.map`, `.l` and `.ifs` files
- Instant palette cycling and a modern docked interface

![Fractal Forge M4: a minibrot 1e-100 deep, rendered by perturbation with 100,000 iterations](docs/screenshots/m4-deep-minibrot.png)

## Status

Milestone **M4 (deep zoom)**: zoom as deep as 1e300. Past what `f32` can show, Fractal Forge switches by itself to perturbation: one reference orbit at full precision on the CPU, every pixel as a small difference from it on the GPU, with bilinear approximation to skip iterations, rebasing, and glitch correction. A minibrot 1e-100 deep at 1920×1080 with 100,000 iterations renders in seconds, and GPU results match full-precision math on 99.9% of pixels. M3 made images save as Fractint `.par` entries that load back exactly (PNG files carry their parameters, and the Library indexes your old Fractint folder), M2 made color its own GPU pass (instant recoloring and cycling, Fractint's classic colors, `.map` palettes, a palette editor), M1 added Fractint's formula language (54 classic types built in), M0 the window, the live GPU canvas and CI on macOS, Windows and Linux. See [docs/PROGRESS.md](docs/PROGRESS.md) for the acceptance criteria and evidence, [docs/DECISIONS.md](docs/DECISIONS.md) for choices that differ from the spec, [SPEC.md](SPEC.md) for the plan and [CLAUDE.md](CLAUDE.md) for contributor rules. The target look is in the [GUI mockup](docs/gui-mockup.png).

## Build and run

Needs a stable Rust toolchain (1.95 or newer, via [rustup](https://rustup.rs)).

```sh
cargo run -p ff-app --release
```

On macOS this uses Metal; on Windows DX12; on Linux Vulkan. Force a backend with `cargo run -p ff-app --release -- --backend vulkan` (or `metal`, `dx12`, `gl`).

Open Fractint files with the toolbar's "Open…" button (Ctrl/Cmd+O), by dropping `.frm`, `.par` or `.map` files on the window, or from the command line: `cargo run -p ff-app --release -- my.par MyEntry`. Their entries appear under "Opened files" in the Library; click one to render it. A `.par` entry finds its formula file next to the `.par` file or among the files already open. A PNG saved by Fractal Forge opens straight into its fractal, and a `.map` file becomes the palette.

On first run Fractal Forge asks where your Fractint (or Iterated Dynamics) folder is. "Library folders" then lists every `.par`, `.frm`, `.map`, `.l` and `.ifs` file in it, sub-folders included; add more folders with "Add folder…" or by dropping a folder on the window, and right-click a folder to index it again or remove it. The search box at the top of the Library finds entries by name across built-in types, opened files and library folders. L-systems and IFS entries are listed now and render from M6.

"Save" in the toolbar saves the parameters as a `.par` entry (Ctrl/Cmd+S) or the canvas as a PNG with the parameters inside (Ctrl/Cmd+Shift+S). Saving an entry you opened updates it in place: settings you did not change are written exactly as they were. Settings live in `settings.toml` in the OS config folder (`~/Library/Application Support/Fractal Forge` on macOS); set `FF_CONFIG_DIR` to use another folder.

The Library also lists every built-in type, and the Inspector edits its parameters, functions, bailout and iterations.

### Deep zoom

Keep zooming: once `f32` runs out of digits (around magnification 1e4), the status bar switches from `f32` to `perturbation`, then to `floatexp` (from about 1e22), and shows how long each image took. Deep images fill in row by row while the window stays responsive. Deep zoom works for the Mandelbrot and Julia sets and their fourth-power versions; other types stay in `f32` and say so on the canvas. Try the entries in `crates/ff-cli/tests/fixtures/m4.par`: a minibrot 1e-100 deep, a view 1e-300 deep and a deep Julia set. `.par` entries keep every digit of a deep centre, and the Inspector shows it in full.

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
| Open a file | Toolbar "Open…", or drop it on the window | | Ctrl/Cmd+O |
| Save parameters (.par) | Toolbar "Save" → "Parameters" | | Ctrl/Cmd+S |
| Save the image (PNG with parameters) | Toolbar "Save" → "Image" | | Ctrl/Cmd+Shift+S |
| Find an entry | Library search box | | |

The Inspector edits max iterations, the location (drag a value to scrub it) and the coloring: the color mode, the palette (built-in gradients, Fractint's VGA palette, random palettes, `.map` files), `inside=` and `outside=`, density and offset, edge shading and cycling. "Edit…" opens the palette editor. "Copy as center-mag" copies the location in Fractint `.par` syntax. A `.par` entry opens in Fractint's classic colors with its own palette; switch the mode to smooth any time.

## Headless tools

```sh
cargo run -p ff-cli --release -- render my.par MyEntry -o out.png          # a .par entry (PNG holds its parameters)
cargo run -p ff-cli --release -- render out.png -o again.png               # render a saved PNG's parameters
cargo run -p ff-cli --release -- par-from-png out.png                      # print a PNG's .par text
cargo run -p ff-cli --release -- check-par *.par                           # do entries survive a write?
cargo run -p ff-cli --release -- render --type julia --params=-0.8/0.156 -o julia.png
cargo run -p ff-cli --release -- render --center-mag=-0.7436/0.1318/30 -o seahorse.png
cargo run -p ff-cli --release -- render --color-mode classic --vga --inside bof60 --outside summ -o bof.png
cargo run -p ff-cli --release -- render --map my.map --color-mode classic -o mapped.png
cargo run -p ff-cli --release -- render --color-mode distance --edges -o de.png
cargo run -p ff-cli --release -- bench-cycle --width 3840 --height 2160   # color cycling cost, 4K
cargo run -p ff-cli --release -- bench-deep crates/ff-cli/tests/fixtures/m4.par MinibrotE100  # 1e-100, 100k iterations
cargo run -p ff-cli --release -- find-minibrot 0/1 --radius 1e-20         # a deep minibrot near a point
cargo run -p ff-cli --release -- render --precision floatexp --center-mag=<x>/<y>/1e50 -o deep.png
cargo run -p ff-cli --release -- check-frm --verbose *.frm  # compile every formula, list errors
cargo run -p ff-cli --release -- types      # the built-in types
cargo run -p ff-cli --release -- bench      # 1920×1080 default view timing
cargo run -p ff-cli --release -- adapters   # GPUs wgpu can see
```

`render --cpu f64` renders with the CPU interpreter instead of the GPU.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
