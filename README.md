# Fractal Forge

A modern, GPU-powered fractal explorer inspired by Fractint, for macOS first, plus Windows and Linux.

- Real-time zooming on the GPU, deep zoom with perturbation
- Opens classic Fractint `.frm`, `.par`, `.map`, `.l` and `.ifs` files
- Instant palette cycling and a modern docked interface
- L-systems, IFS fractals and strange attractors drawn on the GPU
- Zoom and color-cycling movies (MP4 or GIF with ffmpeg, or PNG frames), and an evolver
- A guided Tour of the app, a three-minute hands-free Showcase that also plays when the app sits idle, and demos of your own, recorded as you explore

![Fractal Forge: Seahorse Valley with the live Julia preview and the History](docs/screenshots/m5-julia-preview-history.png)

## Status

Milestone **M7 (demos)**: Help > "Take the tour" teaches the app in twelve steps on the live canvas, and Help > "Play the showcase" plays three minutes of what the engine does, from a dive to 10^40 to a formula typed in live, with a Notes panel (N) that explains each scene. File > Record demo… (Cmd+Shift+R) turns what you do into a demo of your own. M6 (extended types, v1.1): Fractint's L-systems (`.l`) and IFS fractals (`.ifs`, 2D and 3D) and its strange attractors (Lorenz, Rössler, Hénon, Pickover, the KAM torus and Popcorn) are drawn on the GPU, and `.par` entries that use them open and save. "Export movie…" turns a flight from the whole fractal down to the current view, or a full turn of color cycling, into an MP4, a GIF or numbered PNG frames, and the evolver (Ctrl/Cmd+E, as in Fractint) breeds a grid of variations of the current image. M5 (GUI polish, v1.0) put every command in the menus, the toolbar and on the keyboard, with Fractint's classic keys too (Help > Keyboard, F1, lists them all). Images render progressively, a quarter-size preview first, in batches sized to keep the window at 60 frames per second. Undo and redo walk a History with thumbnails, Bookmarks keep favourite views, a live Julia preview follows the cursor (J), and Export renders any view at up to 16K as PNG, 16-bit TIFF or OpenEXR. Zoom with a box (drag), by clicking, or with Fractint's keyboard zoom box (PgUp/PgDn). M4 added deep zoom to 1e300 by perturbation, M3 `.par` saving, PNG files that carry their parameters and a Library of your old Fractint folder, M2 color as its own GPU pass (instant recoloring and cycling, Fractint's classic colors, `.map` palettes, a palette editor), M1 Fractint's formula language (54 classic types built in), M0 the window, the live GPU canvas and CI on macOS, Windows and Linux. See [docs/PROGRESS.md](docs/PROGRESS.md) for the acceptance criteria and evidence, [docs/DECISIONS.md](docs/DECISIONS.md) for choices that differ from the spec, [SPEC.md](SPEC.md) for the plan and [CLAUDE.md](CLAUDE.md) for contributor rules. The target look is in the [GUI mockup](docs/gui-mockup.png).

## Build and run

Needs a stable Rust toolchain (1.95 or newer, via [rustup](https://rustup.rs)).

```sh
cargo run -p ff-app --release
```

On macOS this uses Metal; on Windows DX12; on Linux Vulkan. Force a backend with `cargo run -p ff-app --release -- --backend vulkan` (or `metal`, `dx12`, `gl`).

To make a Mac app, run `packaging/macos/build-dmg.sh` on a Mac: it builds `dist/Fractal Forge.app` for Apple Silicon and Intel and packs it into a `.dmg` (CI builds the same `.dmg` as an artifact). It is not signed by a developer certificate yet, so the first time you open it, right-click it and choose Open. The script's header lists the settings for signing and notarizing once a Developer ID is set up.

Open Fractint files with the toolbar's "Open…" button (Ctrl/Cmd+O), by dropping `.frm`, `.par`, `.map`, `.l` or `.ifs` files on the window, or from the command line: `cargo run -p ff-app --release -- my.par MyEntry`. Their entries appear under "Opened files" in the Library; click one to render it. A `.par` entry finds its formula file next to the `.par` file or among the files already open. A PNG saved by Fractal Forge opens straight into its fractal, and a `.map` file becomes the palette.

On first run Fractal Forge asks where your Fractint (or Iterated Dynamics) folder is. "Library folders" then lists every `.par`, `.frm`, `.map`, `.l` and `.ifs` file in it, sub-folders included; add more folders with "Add folder…" or by dropping a folder on the window, and right-click a folder to index it again or remove it. The search box at the top of the Library finds entries by name across built-in types, opened files and library folders. Click an L-system or IFS entry to draw it; the Inspector changes an L-system's order, an attractor's parameters and how an IFS is colored.

"Save" in the toolbar saves the parameters as a `.par` entry (Ctrl/Cmd+S) or the canvas as a PNG with the parameters inside (Ctrl/Cmd+Shift+S). Saving an entry you opened updates it in place: settings you did not change are written exactly as they were. Settings live in `settings.toml` in the OS config folder (`~/Library/Application Support/Fractal Forge` on macOS); set `FF_CONFIG_DIR` to use another folder.

The Library also lists every built-in type, and the Inspector edits its parameters, functions, bailout and iterations.

### Demos

Help > Demos… (Cmd+Shift+D) lists the demos: the Tour (interactive, about eight minutes), the Showcase (hands free, 3:10) and a short sample, each with a looping thumbnail. The Tour runs on your own window: each card asks you to do one thing, "Show me" does it for you, and you can leave and resume it later. In the Showcase, Space pauses, ← and → jump between scenes, N shows or hides the Notes panel, E ("Explore from here") ends the show and keeps the image on screen as your own document, and Esc leaves with everything as it was. The Showcase card's "Save as movie…" writes the whole show as an MP4 (with ffmpeg) or as PNG frames.

When the app sits idle for 5 minutes on mains power, the Showcase plays by itself, without the Notes panel, until any key, click or pointer movement ends it; that input is not passed on, so it cannot change your view. Settings > Demos sets the idle time or turns this off, and has "Calmer demos" (half speed, crossfades instead of cuts), which is on by default when macOS's Reduce motion is.

#### Record your own

File > Record demo… (Cmd+Shift+R) starts recording: a red dot, the time and the number of steps show in the status bar. Explore as usual. Each view you settle on (the same short pause History waits for) becomes a step: a zoom or a pan becomes a flight there, taking about as long as you took; a new type, a Julia set or new parameters become a new scene; palette, coloring and color cycling changes are kept too. Mark (Cmd+Shift+K, or the status bar's Mark button) starts a new step where nothing changed. Only the views and settings are recorded, never the mouse or the keys, so the demo plays the same on any screen.

Press Cmd+Shift+R again (or Stop) to finish. The "Your demo" window lists the steps: rename them, type a caption and notes, change how long each lasts, move or delete steps, and choose Showcase (it plays by itself) or Tour (each step waits for Next). Save writes two files wherever you choose, `name.ffdemo` and its scenes in `name.par`, with any formula, L-system or IFS written into the `.par` file, so you can share the pair and it plays on any machine. The demo opens in the Demo picker straight away, and later with "Open a demo file…" there.

Demos are TOML files (`.ffdemo`) next to a `.par` file of scenes, described in [docs/specs/demos.md](docs/specs/demos.md). `cargo run -p ff-app --release -- --demo my.ffdemo` plays one, `--demo-step N` starts at step N, and `ff-cli demo my.ffdemo --check` checks one without a window.

### Deep zoom

Keep zooming: once `f32` runs out of digits (around magnification 1e4), the status bar switches from `f32` to `perturbation`, then to `floatexp` (from about 1e22), and shows how long each image took. Deep images fill in row by row while the window stays responsive. Deep zoom works for the Mandelbrot and Julia sets and their fourth-power versions; other types stay in `f32` and say so on the canvas. Try the entries in `crates/ff-cli/tests/fixtures/m4.par`: a minibrot 1e-100 deep, a view 1e-300 deep and a deep Julia set. `.par` entries keep every digit of a deep centre, and the Inspector shows it in full.

### Controls

Everything below is also in the menus; Help > Keyboard (F1 or ?) lists every key. Cmd on macOS is Ctrl elsewhere.

| Action | Mouse | Trackpad | Keyboard |
| --- | --- | --- | --- |
| Zoom into a box | Drag (box tool, the default) | Drag | PgUp shrinks Fractint's zoom box, arrows move it, Enter zooms |
| Zoom around the pointer | Scroll wheel | Pinch | Cmd+= / Cmd+- (around the centre) |
| Zoom in 2× at a point | Double-click, or click with the click tool (2) | Double-click | |
| Zoom out | Option/Alt-drag a box, right double-click | | Cmd+Enter in the zoom box |
| Pan | Right-drag, or drag with the pan tool (3) | Two-finger scroll | Arrow keys |
| Undo, redo | Toolbar ⟲ ⟳, or click a History entry | | Cmd+Z, Cmd+Shift+Z (Fractint: \\) |
| Back to the type's default view | Toolbar 🏠 | | Home |
| Mandelbrot ⇄ Julia at the cursor | Toolbar "⇄ Julia" | | Space |
| Live Julia preview | Toolbar 🗗 | | J |
| Orbit of the point under the cursor | Toolbar 〰 | | O |
| Choose a type | Library | | T |
| Inspector tabs | Click a tab | | Z parameters, L location, X coloring, E palette |
| Color cycling | Palette tab "▶ Cycle" | | C; + / - direction, arrows speed, Enter random palette, Esc stops |
| Half-resolution rendering | Toolbar ½ | | V |
| Force a precision | Status bar precision menu | | F |
| Open a file | Toolbar "Open", or drop it on the window | | Cmd+O (Fractint: R) |
| Save parameters (.par) | Toolbar "Save" → "Parameters" | | Cmd+S (Fractint: B) |
| Save the image (PNG with parameters) | Toolbar "Save" → "Image" | | Cmd+Shift+S (Fractint: S) |
| Export at up to 16K (PNG, 16-bit TIFF, OpenEXR) | Toolbar 📤 | | Cmd+Shift+E |
| Bookmark this view | Toolbar ⭐ | | Cmd+D |
| Find an entry, type or bookmark | Library search box | | Cmd+F or /, then ↑/↓ and Enter |
| Export a zoom or color-cycling movie | File > Export movie… | | Cmd+Shift+M |
| Evolver: a grid of variations to pick from | Fractal > Evolver… | | Cmd+E (Fractint: Ctrl+E) |
| Demos: the Tour, the Showcase, demo files | Help > Demos… | | Cmd+Shift+D |
| Record a demo (again to stop and edit the steps) | File > Record demo…, or the status bar's Stop | | Cmd+Shift+R |
| Start a new demo step while recording | File > Mark a demo step, or the status bar's Mark | | Cmd+Shift+K |
| Settings (theme, quality, mouse tool, folders, history length, demos) | File > Settings | | Cmd+, |

Inspector fields scrub: drag a field's label sideways to change it (Shift for fine steps). Drag a Library entry onto the canvas to open it.

The Inspector edits max iterations, the location (drag a value to scrub it) and the coloring: the color mode, the palette (built-in gradients, Fractint's VGA palette, random palettes, `.map` files), `inside=` and `outside=`, density and offset, edge shading and cycling. "Edit…" opens the palette editor. "Copy as center-mag" copies the location in Fractint `.par` syntax. A `.par` entry opens in Fractint's classic colors with its own palette; switch the mode to smooth any time.

### Movies and the evolver

File > Export movie… makes a zoom from the whole fractal down to the view in the window, or through a list of views you collect with "Add this view", easing in and out and optionally cycling colors as it goes, or a seamless loop of one or more full turns of color cycling, at up to 4K and 60 frames per second. MP4 and GIF need [ffmpeg](https://ffmpeg.org): `brew install ffmpeg` on macOS, `winget install ffmpeg` on Windows, or your package manager on Linux. Fractal Forge looks for it on the `PATH` and in Homebrew's folders; set `FF_FFMPEG` to the program's path to use another copy. Without ffmpeg it saves numbered PNG frames.

The evolver (Fractal > Evolver…, Cmd+E) shows the current image in the top-left corner of a grid, followed by variations with its parameters, functions, location or colors changed a little. Click a variation to take it and breed a new grid around it; "Change" sets how far they stray.

## Headless tools

```sh
cargo run -p ff-cli --release -- render my.par MyEntry -o out.png          # a .par entry (PNG holds its parameters)
cargo run -p ff-cli --release -- render out.png -o again.png               # render a saved PNG's parameters
cargo run -p ff-cli --release -- par-from-png out.png                      # print a PNG's .par text
cargo run -p ff-cli --release -- check-par *.par                           # do entries survive a write?
cargo run -p ff-cli --release -- render --type julia --params=-0.8/0.156 -o julia.png
cargo run -p ff-cli --release -- render --center-mag=-0.7436/0.1318/30 -o seahorse.png
cargo run -p ff-cli --release -- render crates/ff-cli/tests/fixtures/m6.l Bush -o bush.png    # an L-system (.ifs files too)
cargo run -p ff-cli --release -- render --type lorenz -o lorenz.png       # a strange attractor
cargo run -p ff-cli --release -- movie --center-mag=-0.7436/0.1318/1e10 --seconds 30 -o zoom.mp4   # a zoom movie (needs ffmpeg)
cargo run -p ff-cli --release -- movie my.par MyEntry --cycle-loop 1 --seconds 4 -o cycle.gif     # a color-cycling loop
cargo run -p ff-cli --release -- movie --center-mag=-0.7436/0.1318/1e4 --seconds 2 --fps 10 -o frames  # no extension: PNG frames
cargo run -p ff-cli --release -- render --color-mode classic --vga --inside bof60 --outside summ -o bof.png
cargo run -p ff-cli --release -- render --map my.map --color-mode classic -o mapped.png
cargo run -p ff-cli --release -- render --color-mode distance --edges -o de.png
cargo run -p ff-cli --release -- bench-cycle --width 3840 --height 2160   # color cycling cost, 4K
cargo run -p ff-cli --release -- bench-progressive                        # the canvas's per-frame GPU batches
cargo run -p ff-cli --release -- bench-deep crates/ff-cli/tests/fixtures/m4.par MinibrotE100  # 1e-100, 100k iterations
cargo run -p ff-cli --release -- find-minibrot 0/1 --radius 1e-20         # a deep minibrot near a point
cargo run -p ff-cli --release -- render --precision floatexp --center-mag=<x>/<y>/1e50 -o deep.png
cargo run -p ff-cli --release -- check-frm --verbose *.frm  # compile every formula, list errors
cargo run -p ff-cli --release -- demo showcase --check                  # check a demo file (or a bundled one by id)
cargo run -p ff-cli --release -- demo showcase --scenes -o stills       # a still at the start of every scene
cargo run -p ff-cli --release -- demo showcase --size 1920x1080 --fps 60 -o showcase.mp4   # the whole show as a movie
cargo run -p ff-cli --release -- types      # the built-in types
cargo run -p ff-cli --release -- bench      # 1920×1080 default view timing
cargo run -p ff-cli --release -- adapters   # GPUs wgpu can see
```

`render --cpu f64` renders with the CPU interpreter instead of the GPU.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
