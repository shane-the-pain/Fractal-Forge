# Fractal Forge: spec for a modern Fractint

Spec version 2026-12-12. The editable source of truth is the Claude Doc this file was exported from; keep this copy in sync.

## Overview

Fractal Forge (working name) is a cross-platform desktop fractal explorer that keeps what made Fractint great (dozens of fractal types, a formula language, palette cycling, shareable parameter files) and rebuilds it on a GPU renderer with a modern docked GUI. It must open a user's existing Fractint `.frm`, `.par`, `.map`, `.l` and `.ifs` collections without conversion. This spec is written to be handed to an implementing coding agent: every section names concrete choices, and each milestone ends in testable acceptance criteria.

### Principles

- **Inspired by Fractint, not a clone.** Keep what is good (fractal variety, formula language, palette cycling, shareable files), and improve anything that a modern design does better. Internals are new and owe nothing to Fractint's architecture.
- **Old files must still work.** Compatibility is required at the file level: classic `.frm`, `.par`, `.map`, `.l` and `.ifs` files load and look right. Beyond that, behavior and UI may differ where the new way is better.
- **License: GPL-3.0.** The whole project is GPL-3.0-or-later, which allows reuse from Iterated Dynamics and other GPL fractal software.

### Goals

1. Real-time exploration: pan and zoom a 4K Mandelbrot view at 60 fps on a mid-range GPU, refining progressively when the view stops.
2. Deep zoom to at least 1e-300 (and beyond with extended exponents) using perturbation, with no visible glitches.
3. Load classic Fractint files and render them recognizably the same as Fractint 20.x for the supported types.
4. Instant palette cycling, editing and re-coloring without re-iterating, because color is a separate pass.
5. A clean, discoverable GUI: no memorized hotkeys required, but every classic hotkey still works.
6. Runs first and best on macOS 13+ on Apple Silicon MacBooks (Metal backend), which is the primary development and acceptance platform. Windows 10+ and Linux (X11 and Wayland) are secondary targets kept building in CI.

### Non-goals for v1

- Fractint's 3D transform and ray-trace output modes, sound, and the DOS video-mode table.
- Network rendering, cloud sync or accounts.
- A full Ultra Fractal style layer compositor (one coloring layer plus inside/outside modes is enough for v1).
- Binary-exact pixel parity with Fractint's integer math paths; parity is judged by a perceptual tolerance (see Testing).

### Prior art to study

- [Iterated Dynamics](https://github.com/LegalizeAdulthood/iterated-dynamics): the maintained C++17 descendant of Fractint, GPL-3.0, about 60 fractal types, Win32 and X11 drivers. Use it as the reference for formats and type math. This project is GPL-3.0 too, so its code, docs and test images may be reused with attribution wherever they are good; anything reused is adapted to this project's IR and crate boundaries rather than carried over with its old structure.
- Kalles Fraktaler and similar deep-zoom tools: reference for perturbation and bilinear approximation.
- XaoS: reference for smooth real-time zooming UX.

## GUI design

The window is one large canvas with three dockable panels around it: a library on the left, an inspector on the right, and a status bar below. The mockup below is a rendered HTML prototype with a real Mandelbrot render; the source file is attached in the project files for the implementing agent.

![GUI mockup](docs/gui-mockup.png)

Mockup at 1600×1000, dark theme, showing a deep Seahorse Valley view mid-render. Source: `docs/gui-mockup.html`.

### Layout

| Region | Contents | Notes |
| --- | --- | --- |
| Top toolbar | Open, Save, Export, Undo/Redo, Zoom tools (box, click, drag-pan), Julia toggle, Orbits, Cycle play/pause, Render quality | Icons with tooltips that show the classic Fractint hotkey |
| Left panel: Library | Fractal type tree (Classic, Formula files, L-systems, IFS, Attractors), search box, loaded `.frm`/`.par` files, Bookmarks and History | Double-click loads; drag a `.par` entry onto the canvas to open it |
| Center: Canvas | The fractal, zoom box overlay, optional orbit trace overlay, optional crosshair | Mouse wheel zooms around the cursor; right-drag pans; Space toggles Mandelbrot/Julia at the cursor |
| Floating mini view | Live Julia preview for the point under the cursor (Mandelbrot-family types) | Toggle with J; 256×256, updates at cursor speed |
| Right panel: Inspector | Tabs: Parameters (type, p1..p5, fn1..fn4, max iter, bailout), Location (center, magnification, rotation, skew), Coloring (inside, outside, smoothing, density, offset), Palette (gradient strip, editor, cycling speed and direction) | Every field is scrubbable by dragging its label |
| Bottom status bar | Cursor coordinates, magnification as 10^n, iterations, precision mode (f32, perturbation, floatexp), render progress, frame time, GPU name | Click precision mode to force a mode |

### Interaction rules

- Every view change pushes onto an undo history; History in the library shows thumbnails.
- Rendering is progressive: a quarter-resolution pass within 16 ms, then full resolution, then supersampled refinement if idle.
- Color edits never trigger re-iteration (see Color system).
- All classic Fractint hotkeys are mapped (for example `t` type, `x` options, `z` parameters, `c` color cycling, `+`/`-` cycle direction, `o` orbits, `Space` Julia toggle, `PgUp`/`PgDn` zoom box) and listed in a Help > Keyboard sheet.
- Light and dark themes; dark is the default because it frames images best.
- HiDPI aware: the canvas renders at physical pixels, with a 0.5× option for speed.

## Feature set

v1 ships the Fractint features people actually use day to day; the rest are tagged for later milestones. Priority: P0 = needed for v1.0, P1 = v1.x, P2 = later or optional.

| Feature | Fractint origin | Priority | Implementation note |
| --- | --- | --- | --- |
| Escape-time classics: mandel, julia, mandel4, manowar, barnsleyj1-3, burning ship, lambda, magnet1/2, phoenix, spider, tetrate, fn-based types (fn\*fn, fn+fn, sqr(fn) and so on) | Type list | P0 | Each is a built-in formula in the same IR as `.frm`, so one GPU path serves all |
| User formulas from `.frm` files | Formula parser | P0 | Parse to IR, compile to WGSL; CPU interpreter fallback |
| Newton / complexnewton / complex basin | Type list | P0 | Root-attractor coloring mode |
| Mandelbrot/Julia toggle and live Julia preview | Space key | P0 | Mini view in the GUI |
| Inside/outside coloring: iter, real, imag, mult, summ, atan, fmod, tdis; inside: zmag, bof60, bof61, epscross, star, period | `x` options | P0 | Computed in the iterate shader into the per-pixel record |
| Smooth (continuous) coloring, distance estimation, potential | Options | P0 | Store smooth iteration and DE in the record |
| Biomorph, decomposition, periodicity checking | Options | P1 |  |
| Palette cycling, palette editor, `.map` load/save | `c` mode | P0 | Color pass only |
| Deep zoom with arbitrary precision | Bignum math | P0 | Perturbation plus BLA (see Rendering) |
| `.par` load/save, including encoded colors | `@` / `b` | P0 | See File compatibility |
| Orbit display | `o` | P1 | Overlay polyline from CPU iteration of the hovered point |
| L-systems from `.l` | lsystem type | P1 | CPU turtle to vector path, GPU line rendering |
| IFS from `.ifs`, 2D | ifs type | P1 | GPU chaos game into a density buffer, log-density coloring |
| Strange attractors: lorenz, rossler, henon, pickover, kam torus, popcorn | Type list | P1 | Same density-buffer path as IFS |
| Lyapunov, cellular automata, diffusion, plasma | Type list | P2 |  |
| Evolver (parameter mutation grid) | `ctrl-E` | P1 | 3×3 to 5×5 grid of thumbnails |
| Random batch / exploration mode |  | P2 |  |
| Built-in demos: interactive Tour and hands-free Showcase | Demo autokey scripts | P1 (M7) | Scripted from `.ffdemo` files; see `docs/specs/demos.md` |
| Image export PNG / 16-bit TIFF / EXR, up to 16K with tiled render | Save GIF | P0 | Parameters embedded in PNG `tEXt` as `.par` text |
| Animation export: zoom movie and palette cycle loop (MP4 via ffmpeg, GIF) |  | P1 | Keyframed location path |
| Learning: Explain panel, point probe and orbit stepper, Field guide, interactive lessons |  | P1 (M9, proposed) | Facts computed from the view; see `docs/specs/learn.md` |
| Fractint GIF import (read the fractal-info extension block) | `r` restore | P2 | Lets old saved GIFs reopen as live fractals |
| 3D transform, ray-trace output, stereograms, sound |  | Not planned |  |

## Architecture and tech stack

Build it in Rust as a Cargo workspace, with wgpu for GPU compute and egui (with egui\_dock) for the interface. One codebase then reaches Vulkan, Metal and DirectX 12, ships as a single native binary per OS, and gives the coding agent strong compile-time checks.

| Layer | Choice | Why |
| --- | --- | --- |
| Language | Rust (stable, 2021 edition) | Memory safety, easy cross-compiling, good numeric crates |
| GPU | wgpu with WGSL compute shaders | Portable across Vulkan, Metal, DX12; WebGPU later for a browser build |
| GUI | egui + eframe + egui\_dock | Immediate-mode, fast to build, dockable panels, themable |
| Arbitrary precision | `rug` (GMP/MPFR) behind a trait, with a pure-Rust fallback such as `dashu` for builds without GMP | Reference orbits for deep zoom |
| Parsing | Hand-written lexer plus recursive-descent parser | Fractint's grammar is small and has quirks a generator fights |
| Images | `image`, `png`, `tiff`, `exr` crates | Export |
| Video | Spawn system `ffmpeg` if present | Avoids bundling codecs |
| Settings | TOML in the OS config dir |  |
| Tests | `cargo test`, `insta` snapshots, headless wgpu for golden images |  |

### Workspace crates

| Crate | Responsibility | Depends on |
| --- | --- | --- |
| `ff-core` | Complex types, view/location model, fractal IR (the instruction set every type compiles to), precision modes | none |
| `ff-formula` | `.frm` lexer, parser, semantic checks, IR emitter, CPU interpreter | ff-core |
| `ff-formats` | `.par`, `.map`, `.l`, `.ifs`, Fractint GIF info block, PNG metadata | ff-core, ff-formula |
| `ff-render` | wgpu device, IR-to-WGSL codegen, iterate pass, perturbation and BLA, tile scheduler, density-buffer renderers | ff-core |
| `ff-color` | Gradients, palette cycling, coloring algorithms, color pass shader | ff-core |
| `ff-app` | egui GUI, document model, undo history, hotkeys, library browser | all of the above |
| `ff-cli` | Headless render of a `.par` entry to PNG, used by tests and batch users | ff-formats, ff-render, ff-color |

The central idea is one intermediate representation. Built-in types, `.frm` formulas and `.par` entries all become the same IR program plus parameters. The renderer only knows how to run IR programs, which keeps the GPU code in one place and lets the CPU interpreter double as the correctness oracle.

```mermaid
flowchart LR
  app["ff-app: egui GUI, document, undo, hotkeys, library"]
  files["Classic files (.frm .par .map .l .ifs)"] --> formula["ff-formula + ff-formats: parse, emit IR"]
  formula -- IR --> render["ff-render: GPU iterate pass, pixel records"]
  render --> color["ff-color: GPU color pass, palette, cycling"]
  color --> out["Screen / PNG / TIFF / EXR / ff-cli"]
  formula --> interp["CPU interpreter (oracle)"]
  refo["Reference orbit (CPU, MPFR)"] --> render
  app --> files & formula & render & color
  core["ff-core: IR, complex math, view + precision model"]
```

Files become IR, the GPU iterates IR into pixel records, and the color pass turns records into pixels. The CPU interpreter and the MPFR reference orbit sit beside the GPU path.

## Rendering engine

Rendering is two GPU passes: an iterate pass that writes one record per pixel, and a cheap color pass that turns records into pixels. The renderer picks the precision mode automatically from the magnification and never asks the user to choose.

### Per-pixel record (iterate pass output)

One storage buffer of structs, 16 bytes per pixel:

| Field | Type | Meaning |
| --- | --- | --- |
| `iter` | f32 | Smooth iteration count (integer part plus fractional escape term); negative means inside |
| `final_angle` | f16 | arg(z) at escape, for atan and decomposition coloring |
| `de` | f16 | Distance estimate, scaled to pixel units |
| `inside_val` | f16 | Inside-mode value (zmag, bof60 and so on), or root index for Newton types |
| `aux` | f16 | Orbit-trap distance or periodicity, mode dependent |
| `flags` | u32 | Escaped, max-iter reached, glitch detected, period found |

### Precision modes

| Mode | Magnification range | How it works |
| --- | --- | --- |
| `f32` direct | up to about 1e5 | Iterate z directly in f32 on the GPU |
| Perturbation, f32 deltas | about 1e5 to 1e30 | CPU computes one reference orbit at high precision; GPU iterates each pixel's small delta from it in f32 |
| Perturbation, floatexp deltas | beyond 1e30 (target 1e-300 and past) | Same, but deltas are stored as f32 mantissa plus i32 exponent so they never underflow |
| CPU bignum | any, fallback | MPFR per pixel on all CPU cores; for formulas the IR cannot perturb, and as test oracle |

f64 is deliberately not required, because Metal and many consumer GPUs lack fast f64. Perturbation with floatexp gives deep zoom on every GPU.

### Deep-zoom details

1. Reference orbit: computed on a background CPU thread with MPFR at about (zoom digits + 32) bits, stored as f32 or floatexp values and uploaded once per view.
2. Bilinear approximation (BLA) table built from the reference orbit lets pixels skip thousands of iterations at once; this replaces old series approximation.
3. Glitch detection with the Pauldelbrot criterion (|z| much smaller than |delta|); glitched pixels get a new reference at their own center and are re-rendered, repeated until none remain or a budget is hit.
4. Rebasing to the start of the reference orbit when |z| < |delta| (Zhuoran's method), which removes most glitches up front.
5. Perturbation is available for formulas whose IR is polynomial in z and c (mandel, mandel4, burning ship with abs-handling, and `.frm` formulas that pass the polynomial check). Other formulas fall back to f32 or CPU bignum and the status bar says so.

### Formula compilation

The IR is a straight-line SSA list of complex ops (add, sub, mul, div, sqr, pow, the Fractint function set sin, cos, sinh, cosh, exp, log, sqrt, abs, conj, flip, ident, recip, zero, one, cabs, floor, ceil, trunc, round, cotan, cotanh, tan, tanh, asin, acos, atan and hyperbolic inverses), comparisons, and structured if/elseif/else. Codegen emits one WGSL compute shader per formula, cached by a hash of the IR. `fn1`..`fn4` choices are compiled in as constants, so changing one recompiles (target under 100 ms).

### Scheduling and progressive refinement

- The canvas is split into 64×64 tiles; tiles nearest the cursor go first.
- Each frame dispatches as many tiles as fit in about 8 ms of GPU time, measured with timestamp queries, so the UI never stutters.
- On pan, the existing image is shifted and only exposed strips are rendered. On zoom, the old image is scaled as a placeholder.
- Max iterations can auto-scale with depth (option on by default).
- Exports above 8K are rendered in tiles to disk to stay inside GPU memory limits.

## Classic file compatibility

All five classic formats load unmodified, and `.par`, `.map` and `.frm` also save in their classic syntax so files round-trip to Fractint and Iterated Dynamics. Readers are lenient (warn and continue), writers are strict. The details below are from memory of Fractint 20.x and must be checked against the Iterated Dynamics source and docs before coding; mismatches are resolved in favor of Iterated Dynamics' behavior only where they change how an old file looks.

### `.frm` formula files

```
MyMandel(XAXIS) { ; comment to end of line
  z = pixel, c = p1 :      ; init section, before the colon
  z = z*z + c              ; iteration section
  |z| <= 4                 ; last statement is the bailout test
}
```

- A file holds many named entries; the name may carry a symmetry tag in parentheses: XAXIS, XAXIS\_NOPARM, XAXIS\_NOREAL, XAXIS\_NOIMAG, YAXIS, YAXIS\_NOPARM, XYAXIS, XYAXIS\_NOPARM, ORIGIN, ORIGIN\_NOPARM, PI\_SYM, PI\_SYM\_NOPARM, NOSYM.
- Statements are separated by commas or newlines. The iteration continues while the last statement is true (non-zero real part).
- Predefined variables: `pixel`, `z`, `c`, `p1`..`p5`, `pi`, `e`, `rand`, `LastSqr`, `maxit`, `scrnmax`, `scrnpix`, `whitesq`, `ismand`, `center`, `magxmag`, `rotskew`.
- Operators: `+ - * / ^`, unary minus, `|x|` (which is the squared modulus, not the modulus, a key quirk), `< <= > >= == !=`, `&& ||`, assignment `=`.
- Functions: the full set listed under Formula compilation, plus `real()`, `imag()`, `conj()`, `flip()`, `srand()`, and user-selectable `fn1`..`fn4`.
- Flow control: `if (...)` / `elseif (...)` / `else` / `endif`.
- Errors must report file, entry, line and column, and show in the GUI with the offending line highlighted.
- Not supported in v1: Fractint's integer-math variants; formulas are always evaluated in floating point.

### `.par` parameter files

```
MyView {  ; comment
  reset=2004 type=formula formulafile=fractint.frm formulaname=MyMandel
  center-mag=-0.743643/0.131825/2500 params=0.3/0 maxiter=1024
  inside=bof60 outside=summ colors=@altern.map
  }
```

- Keys to support in P0: `reset`, `type`, `corners`, `center-mag` (x/y/mag with optional xmagfactor/rotation/skew), `params`, `function`, `formulafile`, `formulaname`, `lfile`, `lname`, `ifsfile`, `ifs`, `maxiter`, `inside`, `outside`, `bailout`, `bailoutest`, `periodicity`, `potential`, `distest`, `decomp`, `biomorph`, `logmap`, `symmetry`, `float`, `colors`, `cyclerange`. Unknown keys are kept verbatim and written back on save.
- Arbitrary-precision `center-mag` and `corners` values are parsed as decimal strings into MPFR, never through f64.
- `colors=@file.map` references a map file. Inline `colors=` uses Fractint's encoding: three characters per color, one per channel, each a 6-bit value from the alphabet `0-9`, `A-Z`, `_`, `` ` ``, `a-z`, with `<n>` meaning n interpolated colors. Values are scaled from 0..63 to 0..255 on load.
- Embedded definitions inside `.par` files (`frm:Name {...}`, `lsys:Name {...}`, `ifs:Name {...}`) are loaded into the library alongside the view entries.
- Saving writes `reset=` with this app's compatibility version, the full-precision location, and inline colors unless the palette came from a `.map` file that is still unchanged.

### `.map` palettes

Plain text, one color per line as `R G B` in 0..255, optional trailing comment, up to 256 lines. Files with fewer lines are stretched by interpolation by default (option: pad with black, as Fractint did). Saving always writes 256 lines.

### `.l` L-system files

Entries like `Koch { Angle 6  Axiom F  F=F+F--F+F }`. Support `Angle n` (360/n degrees), `Axiom`, rules, and the turtle commands `F` `G` `D` `M` `+` `-` `|` `!` `[` `]` `\n` `/n` `@n` `Cn` `<n` `>n`. Iteration depth comes from `params` (order).

### `.ifs` files

Entries hold rows of affine coefficients `a b c d e f p` (2D) or `a b c d e f g h i j k l p` (3D, tag `(3D)`). v1 renders 2D entries and projects 3D ones orthographically.

### Library and sample content

On first run, ask the user where their existing Fractint folder is and index every compatible file in it. Bundled sample content must be original or clearly licensed; do not ship Fractint's own `fractint.frm` or `.map` files unless their license is confirmed to allow it.

## Color system and palette cycling

Color is computed in its own shader pass from the per-pixel records, so cycling, re-coloring and palette edits cost under 1 ms per 4K frame and never re-iterate the fractal.

### Model

- A palette is a gradient of N stops (N up to 4096) stored as an RGBA f16 texture. A classic `.map` is simply 256 stops with no interpolation.
- Color index = `(f(record) × density + offset + cycle_phase) mod N`, where `f` is the selected coloring algorithm: iteration (stepped, as Fractint), smooth iteration, log iteration, distance estimate, angle/decomposition, inside value, or orbit trap.
- Classic mode reproduces Fractint exactly: integer iteration mod 256, color 0 reserved for inside unless `inside=` says otherwise, and `cyclerange=lo/hi` limits cycling to that index band.
- Smooth mode interpolates between stops in OKLab for even gradients.
- Optional per-pixel effects in the color pass: distance-estimate edge shading, slope (pseudo-3D) lighting from DE gradients, and supersample resolve.

### Cycling

| Control | Behavior | Classic hotkey |
| --- | --- | --- |
| Play / pause | Animates `cycle_phase` at a set speed in stops per second, frame-rate independent | `c`, then any key |
| Direction | Forward or reverse | `+` / `-` |
| Speed | 1 to 240 stops per second, with Fractint-like step sizes | Arrow keys in cycle mode |
| Randomize | Generate a new random palette (smooth or banded) | `Enter` in cycle mode |
| Range | Cycle only indices lo..hi | `cyclerange=` |

### Palette editor

A gradient strip with draggable stops, a color picker (HSV and OKLCH), per-range tools (reverse, copy, interpolate, rotate, invert, gamma), and import/export of `.map`, `.ugr` gradients and PNG strips. A 256-cell grid view mimics Fractint's palette editor for people who think in indices.

### Color management

The working space is linear sRGB; output is sRGB for PNG and the screen, and 16-bit or float for TIFF and EXR. Classic `.map` values are treated as already sRGB-encoded so old palettes look the same as in Fractint.

## Milestones

Seven milestones, each a mergeable, demoable build; M0 to M5 make v1.0 and M6 is v1.1. The implementing agent should finish one milestone's acceptance criteria before starting the next, and keep CI green on Windows, macOS and Linux throughout.

```mermaid
flowchart LR
  M0["M0 Skeleton: f32 canvas"] --> M1["M1 Formulas: .frm to IR"] --> M2["M2 Color: cycling"] --> M3["M3 Files: .par, .map"] --> M4["M4 Deep zoom: perturbation"] --> M5["M5 GUI polish + installers"] --> V10{{"ship v1.0"}} --> M6["M6 Extended (v1.1): L-sys, IFS"]
```

### Acceptance criteria

**M0 Skeleton.** Cargo workspace with all seven crates; eframe window with docked empty panels; wgpu f32 Mandelbrot in the canvas with wheel zoom and drag pan; GitHub Actions builds and tests on all three OSes.

- [ ] 1920×1080 Mandelbrot at default view renders in under 16 ms on an M1-class MacBook (reference machine for all timing targets)
- [ ] Same binary runs on Vulkan, Metal and DX12 backends

**M1 Formula core.** IR, `.frm` lexer and parser, WGSL codegen, CPU interpreter, all P0 built-in escape-time types expressed as IR.

- [ ] Parses every entry in a test corpus of at least 500 public `.frm` formulas; failures are reported with line and column, none crash
- [ ] GPU and CPU paths agree within 1 iteration on 99.9% of pixels for every built-in type
- [ ] `ff-cli render file.par entry -o out.png` works headless

**M2 Color.** Per-pixel records, color pass, inside/outside modes, smooth coloring, DE, `.map` load/save, cycling, palette editor.

- [ ] Cycling a 4K image holds 60 fps with zero iterate dispatches
- [ ] Classic mode output matches Iterated Dynamics reference images for the inside/outside test set (perceptual diff under threshold)

**M3 Classic files.** `.par` read/write with embedded `frm:`/`lsys:`/`ifs:` entries, inline color encoding, library browser, PNG metadata.

- [ ] Round-trip: load then save then load gives an identical parameter set for every entry in the test `.par` corpus
- [ ] 50 reference `.par` entries render within perceptual tolerance of Iterated Dynamics output

**M4 Deep zoom.** Reference orbit on CPU with MPFR, perturbation in f32 and floatexp, BLA, rebasing, glitch detection and correction, auto precision switching.

- [ ] A 1e-100 Mandelbrot location at 1920×1080, 100k max iterations, renders in under 10 s on the reference GPU
- [ ] A 1e-300 location renders without glitches (glitch flag count 0 after correction)
- [ ] Perturbation output matches CPU bignum output on a 256×256 crop within 1 iteration on 99.9% of pixels

**M5 GUI polish and v1.0.** Full inspector, history and bookmarks, live Julia preview, classic hotkeys, progressive tiles, export up to 16K, settings, installers (signed and notarized universal macOS .dmg first; MSI, AppImage and Flatpak after).

- [ ] Every action in the Layout table is reachable by mouse and by keyboard
- [ ] UI frame time stays under 16 ms while rendering
- [ ] A first-time user can open a `.par` file from their old Fractint folder in under a minute (hallway test)

**M6 Extended types (v1.1).** L-systems, IFS, attractors, orbit display, evolver, zoom and cycle animation export, Fractint GIF import.

- [ ] Every `.l` and `.ifs` entry in the test corpus renders
- [ ] A 30 s 1080p zoom movie exports to MP4 when ffmpeg is installed

**M7 Demos (v1.2, proposed 2026-12-13).** A guided Tour (interactive tutorial) and a hands-free Showcase, both run by one demo player from `.ffdemo` files. Full spec and acceptance criteria: [`docs/specs/demos.md`](docs/specs/demos.md). Built as four pull requests: M7a player and format, M7b Tour, M7c Showcase (with Notes panel and attract mode), M7d demo recording.

**M8 Smooth navigation (v1.3, proposed 2026-12-14).** Pans shift the image already on screen and render only the exposed strips, zooms show the old image scaled until the new one arrives, a margin around the canvas is rendered ahead of a drag, and deep pans keep their reference orbit. Full spec and acceptance criteria: [`docs/specs/smooth-navigation.md`](docs/specs/smooth-navigation.md). Built as two pull requests: M8a shift, placeholder and overscan; M8b deep panning.

**M9 Learn (v1.4, proposed 2026-12-14).** An Explain panel that describes the current view from computed facts, a point probe with an orbit stepper, a Field guide page for every fractal type, and hands-on lessons run by the demo player. Full spec and acceptance criteria: [`docs/specs/learn.md`](docs/specs/learn.md). Built as four pull requests: M9a Explain panel and facts engine, M9b probe, M9c Field guide, M9d lessons.

**M11 Step mode and the rule playground (v1.6, proposed 2026-12-15).** A Step bar that shows any rule one iteration at a time (L-system generations growing in place with the newest lines lit, IFS as copies of a starting box or as single chaos-game points, escape-time formulas by iteration count), and a Rules panel to edit L-systems and IFS maps, with handles on the canvas, while every generation redraws live. Full spec and acceptance criteria: [`docs/specs/step.md`](docs/specs/step.md). Built as three pull requests: M11a Step bar, L-systems and formulas; M11b IFS steps; M11c Rules panel.

## Testing

The CPU interpreter is the oracle, and Iterated Dynamics output is the compatibility reference.

- Unit tests per crate; parser tests use `insta` snapshots of the IR.
- Golden images: `ff-cli` renders a fixed set of `.par` entries headless (wgpu software or llvmpipe adapter in CI) and compares to stored PNGs with a perceptual metric (for example FLIP or SSIM above 0.98). Reference PNGs from Iterated Dynamics are generated once by hand and committed.
- Differential tests: random formulas from a grammar fuzzer run on GPU and CPU and must agree within tolerance.
- Fuzzing (`cargo fuzz`) on all file readers; no panic on any input.
- Benchmarks tracked in CI for the M0 and M4 timing targets.

## Risks

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Perturbation glitches on unusual formulas | Wrong images at depth | Restrict perturbation to formulas that pass the polynomial check; fall back with a visible status |
| WGSL lacks f64 and some GPUs are slow at f16 | Precision or speed loss | floatexp deltas in f32; f16 only in the stored record, never in iteration |
| Fractint quirks not documented (formula defaults, color encoding edge cases) | Old files look different | Treat Iterated Dynamics as reference; add each found quirk as a golden test |
| Reused Iterated Dynamics code pulls in legacy design | Harder to maintain | Reuse algorithms and math, not structure; every reused piece sits behind the new IR and crate APIs, with attribution |
| egui looks generic | "Nice GUI" goal missed | Custom theme, icon set, and the mockup as the visual target |
| GMP/MPFR build pain on Windows | Slow CI, hard installs | vcpkg or prebuilt; pure-Rust bignum fallback behind a feature flag |

## Open questions

1. Which Iterated Dynamics parts to reuse versus rewrite? Proposal: reuse the fractal-type math, formula-function semantics and reference images; write the parser, renderer and GUI fresh.
2. Final product name.
3. Is a browser build (WebGPU) wanted later? The stack allows it, but it changes file access and threading choices.
4. Which old Fractint collections should be the test corpus? Shane's own files would be ideal if available.
5. Is 3D transform or ray-trace export wanted at all, or permanently out?
