# Progress

Tick each acceptance criterion from SPEC.md as it passes, with evidence.

## Rollback points

Each milestone is one squash commit on `main`, so any of them can be checked out or restored on its own.

| Milestone | Commit on `main` | Pull request |
| --- | --- | --- |
| M0 Skeleton | `0b19630` | [#1](https://github.com/shane-the-pain/Fractal-Forge/pull/1) |
| M1 Formula core | `4ca7bfe` | [#2](https://github.com/shane-the-pain/Fractal-Forge/pull/2) |
| M2 Color | `05127ac` | [#3](https://github.com/shane-the-pain/Fractal-Forge/pull/3) |
| M3 Classic files | `957de57` | [#4](https://github.com/shane-the-pain/Fractal-Forge/pull/4) |
| M4 Deep zoom | `989b01f` | [#5](https://github.com/shane-the-pain/Fractal-Forge/pull/5) |
| M5 GUI polish and v1.0 | `cd1ef24` | [#6](https://github.com/shane-the-pain/Fractal-Forge/pull/6) |
| M6 Extended types (v1.1) | `e2660e4` | [#7](https://github.com/shane-the-pain/Fractal-Forge/pull/7) |

To go back to one: `git checkout <commit>` to look, or `git revert` the later milestones' commits on `main`. Tags (`m0` to `m6`) can be added by the owner; this repository's automation cannot push tags.

## Left for the owner

Every milestone is merged. These need a person, a machine or an account that automation does not have:

- **M2 and M3: compare with Iterated Dynamics.** Two acceptance boxes ask for perceptual diffs against Iterated Dynamics renders, which have to be made by hand (CI uploads Fractal Forge's renders of the corpus, with their parameters inside, to compare against).
- **M5: the hallway test.** Watch someone new open a `.par` file from an old Fractint folder.
- **M5: a signed and notarized `.dmg`.** Needs an Apple Developer ID; see `packaging/macos/build-dmg.sh`.
- **M6: Fractint GIF import** (a P2 item) was deferred; see DECISIONS.md.
- **Movies need ffmpeg** for MP4 and GIF (`brew install ffmpeg`); without it the app saves PNG frames.

## M0 Skeleton

Scope (SPEC.md): Cargo workspace with all seven crates; eframe window with docked empty panels; wgpu f32 Mandelbrot in the canvas with wheel zoom and drag pan; GitHub Actions builds and tests on all three OSes.

| Scope item | Evidence |
| --- | --- |
| Workspace with all seven crates | `crates/ff-core`, `ff-formula`, `ff-formats`, `ff-render`, `ff-color`, `ff-app`, `ff-cli`; each has unit tests. `ff-formula` and `ff-formats` are placeholders until M1 to M3 |
| eframe window with docked panels | `docs/screenshots/m0-default-view.png` (Library, Canvas, Inspector in egui_dock; toolbar and status bar) |
| wgpu f32 Mandelbrot with wheel zoom and drag pan | `docs/screenshots/m0-wheel-zoom.png` (14 wheel notches from the default view); drag pan, keyboard and Home reset checked by driving the app under Xvfb; mapping logic in `ff-app` `document::tests::wheel_zooms_trackpad_pans` and `ff-core` `view::tests::*` |
| GPU output is correct | `ff-render/tests/gpu_oracle.rs` (replaced in M1 by `formula_gpu.rs`; GPU records vs CPU reference: 0 disagreements on stable pixels on lavapipe); `ff-cli/tests/golden.rs` (3 golden images, also checked against an f64 CPU render). Both pass on Metal, DX12 and Vulkan in CI run [49060777972](https://github.com/shane-the-pain/Fractal-Forge/actions/runs/49060777972) |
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

## M1 Formula core

Scope (SPEC.md): IR, `.frm` lexer and parser, WGSL codegen, CPU interpreter, all P0 built-in escape-time types expressed as IR.

| Scope item | Evidence |
| --- | --- |
| IR | `ff-core` `ir.rs`: straight-line SSA ops, structured `if`/`elseif`/`else`, `fn1`..`fn4` slots bound at compile time, a textual form used by the `insta` snapshots in `ff-formula/tests/ir_snapshots.rs` |
| `.frm` lexer and parser | `ff-formula` `lexer.rs`, `parse.rs`, `source.rs`: Fractint's grammar and quirks (see DECISIONS.md), errors with file, entry, line and column; 56 unit tests |
| WGSL codegen | `ff-render` `codegen.rs`: one compute shader per program and option set, cached by IR fingerprint; every built-in type, function and bailout test validates with naga (`codegen::tests::*`), and so does every formula the compiler accepts (`tests/codegen_fuzz.rs`: 400 random formulas and 2,000 mutated files) |
| CPU interpreter | `ff-formula` `interp.rs`, generic over `f32` and `f64`; the `f32` path mirrors the shader operation for operation (own transcendental kernels in `fmath.rs`, shared with the WGSL prelude) |
| All P0 built-in escape-time types as IR | `ff-formula/src/builtins.frm` and `builtins.rs`: 54 types in 62 variants (mandel, julia, mandel4, julia4, burning ship, manowar, Barnsley 1 to 3, lambda, mandellambda, magnet 1 and 2, spider, tetrate, phoenix and its complex and Mandelbrot forms, z^p and z^z types, Marks, Sierpinski, the fn types, Newton and complex Newton with basins); `ff-cli types` lists them |
| App | Library lists the types and opened files (drop `.frm`/`.par` files or pass them on the command line); Inspector edits p1..p5, fn1..fn4, bailout, bailout test and iterations; Space or the toolbar switches between a Mandelbrot type and its Julia type. Formula errors show the offending line with a caret. Screenshots: `docs/screenshots/m1-par-entry-fn-type.png`, `docs/screenshots/m1-embedded-formula.png` |
| Golden images | `ff-cli/tests/golden.rs`: 11 cases (3 Mandelbrot views, julia, newtbasin, magnet1m, phoenix, barnsleym3, and 3 entries of the original fixture `ff-cli/tests/fixtures/m1.par`: a rotated, skewed and stretched view, an embedded `frm:` formula, and a fn type with continuation lines), each also checked against an `f64` CPU render |
| Fuzzing | `fuzz/` (`cargo fuzz run frm`, `cargo fuzz run par`), 60 s each in CI; stable mutation tests `ff-formula/tests/no_panic.rs` and `ff-formats/tests/no_panic.rs` |

- [x] Parses every entry in a test corpus of at least 500 public `.frm` formulas; failures are reported with line and column, none crash
  - Evidence: `ff-formula/tests/corpus.rs` over the formula files of Ubuntu's `xfractint` 20.4.10 package (CI job ".frm corpus"): 11 files, **691 entries, 684 compiled, 7 failed**, no panics. Each failure has a located message, and all 7 are genuine errors that Fractint rejects too (an implicit multiply `2z`, `=` used as a comparison, two empty `!_Press_F2_!` help entries, a `|` with no operator before it, two `:` in one formula). `ff-cli check-frm --verbose *.frm` prints the same report.
- [x] GPU and CPU paths agree within 1 iteration on 99.9% of pixels for every built-in type
  - Evidence: `ff-render/tests/formula_gpu.rs` `every_builtin_type_matches_the_cpu`, 128×96 at each type's default view, 150 iterations, all 62 variants, with the criterion as defined in DECISIONS.md (unexcused ≤ 0.1%, raw < 5%). On lavapipe 51 variants agree on every pixel; the others (raw / unexcused): burning ship 1.880% / 0.049%, julia4 1.009% / 0.065%, barnsleyj3 0.537% / 0.008%, magnet1m 0.472% / 0%, barnsleym3 0.260% / 0.016%, magnet2m 0.228% / 0%, mandel 0.098% / 0%, mandel4 0.065% / 0%, mandel(fn‖fn) 0.049% / 0%, julfn+zsqrd 0.041% / 0%, phoenix 0.033% / 0%, julia 0.016% / 0%, spider 0.016% / 0%. The test runs with `FF_REQUIRE_GPU=1` on Metal, DX12 and Vulkan in CI.
  - Differential test from SPEC.md "Testing": `random_formulas_match_the_cpu` runs 60 random formulas from a grammar (`ff_formula::testgen`) on both paths: 0.016% raw, 0.001% unexcused on lavapipe.
- [x] `ff-cli render file.par entry -o out.png` works headless
  - Evidence: `ff-cli/tests/cli.rs` `renders_a_par_entry_headless` (GPU) and `renders_an_embedded_formula_on_the_cpu`; CI renders the three fixture entries on each backend (`render-*` artifacts) and benchmarks a formula entry.

## M2 Color

Scope (SPEC.md): Per-pixel records, color pass, inside/outside modes, smooth coloring, DE, `.map` load/save, cycling, palette editor.

| Scope item | Evidence |
| --- | --- |
| Per-pixel records | `ff-core` `record.rs`: 16 bytes, `iter`, mode data, flags with the count and Newton root (layout change in DECISIONS.md). The iterate pass tracks what each inside/outside mode needs (`ff-core` `coloring.rs` `InsideTrack`/`OutsideTrack`), on the GPU and in the CPU interpreter alike: `ff-render/tests/formula_gpu.rs` `orbit_tracks_match_the_cpu` |
| Color pass | `ff-color` `shaders/color.wgsl` with its CPU mirror `ColorSettings::shade_pixel`; `ff-cli/tests/color_pass.rs` colors the same GPU records both ways for 23 settings (every mode, inside and outside mode, cycling): 0 pixels differ by more than 2/255 on lavapipe |
| Inside/outside modes | All of Fractint's: inside color, `maxiter`, `zmag`, `bof60`, `bof61`, `epscross`, `startrail`, `period`, `fmod`, `atan`; outside `iter`, `real`, `imag`, `mult`, `summ`, `atan`, `fmod`, `tdis` and a fixed color (`ff-core` `coloring::classic_index`, unit tests from `calcfrac.c`'s rules), plus `proximity=` and `cyclerange=` |
| Smooth coloring and DE | Smooth, log-smooth, distance-estimate and angle (decomposition) modes; edge shading from the distance estimate. Golden images `distance_edges_160x120`, `angle_160x120` |
| Palettes | `ff-color` `palette.rs`: Fractint's default VGA palette (spot-checked entry by entry), gradients of up to 4096 colors blended in OKLab (`oklab.rs`, checked against published values) or sRGB, six built-in gradients, random palettes |
| `.map` load/save | `ff-formats` `map.rs` (lenient reader, strict 256-line writer, stretching), inline `colors=` decoding and lossless encoding in `colors.rs`; `.par` entries load their `@file.map`. Fuzz target `fuzz/fuzz_targets/map.rs` (CI, 60 s) checks no panic and write/read round trips |
| Cycling | App: C starts and stops, + and - set the direction, the arrow keys the speed (1 to 240 entries per second), Enter a random palette (`ff-app` `colors.rs`, unit tests drive the hotkeys through egui). Classic mode cycles only the `cyclerange=` band (`classic_cycle_range_cycled` golden image). Cycling and palette edits never change the iterate parameters (`document::tests::coloring_modes_decide_what_is_iterated`) |
| Palette editor | Gradient strip with draggable stops, HSV picker and OKLCH sliders per stop, OKLab/sRGB blend, range tools (reverse, invert, rotate, interpolate, gamma), Fractint's 16 × 16 grid with per-entry editing, `.map` load and save. Screenshots `docs/screenshots/m2-gradient-editor.png` and `m2-palette-editor-grid.png` |
| Classic look in the app | `docs/screenshots/m2-classic-inside-outside.png`: entry `Bof60Summ` of `ff-cli/tests/fixtures/m2.par` |

- [x] Cycling a 4K image holds 60 fps with zero iterate dispatches
  - Evidence: `ff-cli bench-cycle --width 3840 --height 2160` iterates once, then re-runs only the color pass per frame and fails if the iterate pass ran again (`FormulaPass::dispatch_count`). CI runs it on every backend and enforces a 16.6 ms median on Metal. M2 pull request (#3), macOS job on GitHub's M1 runner (Apple Paravirtual device, Metal): 120 cycled 3840×2160 frames, **0 iterate dispatches, median 6.00 ms (167 fps), p95 7.32 ms**. On lavapipe (software, CPU) a cycled 4K frame takes 35 ms with 0 iterate dispatches.
- [ ] Classic mode output matches Iterated Dynamics reference images for the inside/outside test set (perceptual diff under threshold)
  - Not done here: the reference images must be made by hand in Iterated Dynamics (DECISIONS.md). Ready for it: the test set `ff-cli/tests/fixtures/m2.par` (21 entries covering every inside and outside mode, a `.map` palette, inline colors and `cyclerange=`), its 21 golden renders in `ff-cli/tests/golden/classic_*.png` (each checked against the CPU oracle in `f64`), and `ff-cli compare reference.png render.png --min-ssim 0.9` to score them. To finish: render each entry at 160×120 in Iterated Dynamics, save the PNGs as `ff-cli/tests/reference/<golden name>.png`, and compare.

## M3 Classic files

Scope (SPEC.md): `.par` read/write with embedded `frm:`/`lsys:`/`ifs:` entries, inline color encoding, library browser, PNG metadata.

| Scope item | Evidence |
| --- | --- |
| `.par` writing | `ff-formats` `par.rs`: `ParEntry::to_text`, `ParFile::to_text` (Fractint's layout, `\` continuation lines) and `ParView::to_args` (unchanged settings written as read, unknown arguments kept); `save.rs`: `SaveState`, `ParView::updated`, `save_into` (adds or replaces an entry and its `frm:` formula, keeps the rest of the file byte for byte, CRLF files included). Fuzz target `fuzz/fuzz_targets/par.rs` now also checks that writing then reading any input gives the same entries and settings (about 237,000 runs locally, no failure) |
| Embedded `frm:`/`lsys:`/`ifs:` | `ParFile::embedded` keeps each definition as written and writes it back; `frm:` entries compile as before; the Library lists all three (`lsys:` and `ifs:` greyed until M6). Fixture `ff-cli/tests/fixtures/m3.par` |
| Inline color encoding | M2's encoder (`colors.rs`); saving writes inline colors unless the palette is a `.map` file that is still unchanged (`colors=@name`) |
| Library browser | `ff-app` `library.rs`: library folders indexed in the background (`disk::index_folder`), entries listed per file, `.map` files apply as the palette, a search box across built-in types, opened files and folders; first-run "where is your Fractint folder" prompt; folders kept in `settings.toml` (`settings.rs`). Tests `folders_index_in_the_background_and_entries_open`, `settings_round_trip_and_tolerate_bad_files`. Screenshots `docs/screenshots/m3-first-run.png`, `m3-library-folders.png` |
| Saving from the app | "Save → Parameters" (Ctrl/Cmd+S) with entry name, comments, file and a preview (`docs/screenshots/m3-save-parameters.png`); "Save → Image" (Ctrl/Cmd+Shift+S). Test `saving_adds_then_replaces_and_reloads_the_same_image` |
| PNG metadata | `ff-formats` `png_meta.rs` (`fractal-forge.par` text chunk, plus `fractal-forge.map` when the entry names a map). `ff-cli render` embeds it, `ff-cli render image.png` and the app open it. `ff-cli/tests/png_metadata.rs`: four entries (rotated and skewed, embedded formula, `.map` palette, stretched) render pixel-identical from their own PNG; CI repeats this on every backend |

- [x] Round-trip: load then save then load gives an identical parameter set for every entry in the test `.par` corpus
  - Evidence: `ff-formats/tests/round_trip.rs`, run in CI over the three fixtures and the 12 `.par` files of Ubuntu's `xfractint` package: 240 entries and 4 embedded definitions round-trip as text and as settings, and the 124 entries Fractal Forge can render also give the same image settings after being saved through the app's save path (three levels, see DECISIONS.md). `ff-cli check-par` runs the settings check on any file.
- [ ] 50 reference `.par` entries render within perceptual tolerance of Iterated Dynamics output
  - Not done here: Iterated Dynamics cannot run in these sessions (DECISIONS.md). Ready for it: `ff-cli/tests/corpus_render.rs` renders the first 50 renderable entries of the CI corpus and checks each against the f64 CPU reference (mean SSIM 0.972, every entry above 0.5, on lavapipe); CI uploads the 50 PNGs as the `corpus-renders` artifact. To finish: render the same entries in Iterated Dynamics at 128×96 and compare with `ff-cli compare`.


## M4 Deep zoom

Scope (SPEC.md): reference orbit on the CPU at full precision, perturbation in `f32` and floatexp, BLA, rebasing, glitch detection and correction, automatic precision switching.

| Scope item | Evidence |
| --- | --- |
| Reference orbits at full precision | `ff-core` `bigfix.rs`: fixed-point `BigFix`/`BigComplex` in pure Rust instead of MPFR (DECISIONS.md), precision chosen from the pixel size and the digits of the centre as written. `deep.rs` `reference_orbit`: the reference point's orbit plus the orbit from 0 that rebasing returns to. Unit tests in `bigfix.rs`, `floatexp.rs`, `deep.rs` |
| Perturbation in `f32` and floatexp | `ff-render` `perturb.rs` with `shaders/perturb_*.wgsl`: one loop compiled with `f32` deltas or floatexp deltas (`f32` mantissa, `i32` exponent), dispatched in bands of 64 rows. `deep::perturb_pixel` is its CPU mirror. Types: `mandel`, `julia`, `mandel4`, `julia4` |
| BLA | `deep::build_bla`: single-step and merged bilinear approximations per reference segment, validity radius from ε = 2⁻²⁴, looked up by level on the GPU. `deep::tests::approximations_skip_most_iterations`: at 1e100 the loop takes more than 5 times fewer rounds |
| Rebasing | Back to the orbit from 0 whenever `\|z\| < \|δz\|` or the reference ends (Zhuoran's method), on by default |
| Glitch detection and correction | Pauldelbrot's test `\|z\| < 2⁻¹⁰·\|Z\|` flags pixels; up to 16 rounds put a new reference at the glitched pixel nearest the glitches' centre and redo only the glitched pixels. `deep_zoom.rs` `glitches_are_detected_and_corrected`: with rebasing off, 69 pixels glitch, all are corrected, and every one then matches full precision (6 are wrong without detection) |
| Automatic precision switching | `PrecisionMode::for_map`: `f32` while it resolves pixels, then perturbation with `f32` deltas, then floatexp below 1e-25 per pixel; `ff-cli --precision` forces a mode. `perturbation_is_right_at_shallow_depths_too`: both delta formats match full precision on 99.9% of pixels where plain `f32` misses 1.2% |
| Deep zoom in the app | The document keeps the centre at full precision; wheel, pinch, drag and keys move a view centred on 0 and add the move to it, so they work at any depth (magnification up to 1e300). Reference orbits run on a worker thread and rows arrive in batches per frame, so the window stays live; the status bar shows `perturbation` or `floatexp` with the render time. The Inspector shows deep centres as full-precision text, and saved `.par` entries keep every digit. `document::tests::deep_centres_survive_loading_panning_and_saving`; screenshot `docs/screenshots/m4-deep-minibrot.png` (entry `MinibrotE100`, 2.4 s on lavapipe) |
| Deep locations and tools | `ff-cli find-minibrot` (period by ball arithmetic, Newton's method for the nucleus with precision raised until it resolves the minibrot), `ff-cli bench-deep`, centres with any number of digits; fixture `ff-cli/tests/fixtures/m4.par` (a period-135 minibrot 1e-100 deep, a view 1e-300 deep next to the point i, a Julia set 1e-30 deep) |

- [x] A 1e-100 Mandelbrot location at 1920×1080, 100k max iterations, renders in under 10 s on the reference GPU
  - Evidence: `ff-cli bench-deep crates/ff-cli/tests/fixtures/m4.par MinibrotE100` (1920×1080, 100,000 iterations; the time covers the reference orbit, the tables, every band and the colors), run by CI on every backend with the 10 s limit enforced on Metal. M4 pull request (#5), macOS job on GitHub's M1 runner (Apple Paravirtual device, Metal): **median 1.00 s over 3 runs** (reference orbit and tables 74 ms), 1 reference, 0 glitched pixels. The 1e-300 entry at 1920×1080: 187 ms. Lavapipe (software rendering on 4 CPU cores): 4.4 s.
- [x] A 1e-300 location renders without glitches (glitch flag count 0 after correction)
  - Evidence: `deep_zoom.rs` `a_view_1e300_deep_renders_without_glitches` (no glitch flag in any record; sampled pixels match full precision) and `deep_par_entries_render`, both passing on Metal, DX12 and Vulkan in CI; CI also runs `ff-cli bench-deep m4.par MisiurewiczE300 --no-glitches` at 1920×1080.
- [x] Perturbation output matches CPU bignum output on a 256×256 crop within 1 iteration on 99.9% of pixels
  - Evidence: `deep_zoom.rs` compares every pixel of a 256×256 image with Fractint's loop run on `BigComplex` numbers: `f32` deltas at 1e20, 0 of 65,536 pixels differ by more than 1 iteration; floatexp at 1e40, 1 of 65,536. Both pass on Metal (M1 runner), DX12 (WARP) and Vulkan (lavapipe) in CI. Also `deep_julia_matches_full_precision` (0 of 4,096 for the Julia entry).
  - Limit: in views full of detail finer than a pixel at high iteration counts, `f32` deltas round differently from full precision on a few percent of pixels (9% in Seahorse Valley at 1e8 with 5,000 iterations), as plain `f32` does at shallow depths (DECISIONS.md). The pictures look the same.

## M5 GUI polish and v1.0

Scope (SPEC.md): full inspector, history and bookmarks, live Julia preview, classic hotkeys, progressive tiles, export up to 16K, settings, installers (signed and notarized universal macOS .dmg first; MSI, AppImage and Flatpak after).

| Scope item | Evidence |
| --- | --- |
| Commands, menus, toolbar and keys | `ff-app` `actions.rs`: one table of commands (label, help, menu, toolbar group, modern shortcut, Fractint key) drives the menu bar, the toolbar, keyboard handling and Help > Keyboard (`docs/screenshots/m5-keyboard-sheet.png`). Tests `every_action_has_a_key_and_a_menu_entry`, `keys_are_unique`, `the_layout_tables_toolbar_is_complete`, `classic_hotkeys_are_mapped` |
| Full inspector | Parameters, Location (centre, magnification, rotation, skew, stretch, "Copy as center-mag", "Straighten"), Coloring and Palette tabs, each with a key (Fractint's `z`, `l`, `x`, `e`); every number scrubs by dragging its label (`scrub.rs`, test `scrubbing_stays_in_range`). Test `every_inspector_tab_has_a_key` |
| Zoom tools | Box (default), click and pan tools (`1`, `2`, `3`), Option/Alt-drag zooms out, Fractint's keyboard zoom box (PgUp/PgDn, arrows, Enter, Cmd/Ctrl+Enter, Esc), all rotation-aware (`navigate.rs`; tests `boxes_zoom_in_and_out`, `the_keyboard_box_shrinks_grows_and_goes_away`, `zooming_keeps_the_point_under_the_pointer`, `panning_moves_the_point_under_the_pointer_with_it`) |
| History and bookmarks | Every change that settles for 400 ms becomes a History entry with a GPU thumbnail; undo/redo walk it and clicking an entry jumps there (`history.rs`; tests `settled_changes_become_entries_and_undo_redo_walk_them`, `undo_keeps_an_unsettled_change_for_redo`, `a_new_change_drops_the_redo_entries_and_the_limit_holds`, `labels_say_what_changed`). Bookmarks are PNGs with parameters in the config folder, listed with thumbnails and found by search (`bookmarks.rs`, test `bookmarks_are_saved_listed_and_deleted`). Screenshot `docs/screenshots/m5-julia-preview-history.png` |
| Live Julia preview | A 256×256 Julia set for the point under the cursor, re-rendered when the cursor moves, `J` to toggle, Space opens it (`preview.rs`, test `julia_docs_exist_for_mandelbrot_types_only`) |
| Orbits and crosshair | `O` traces the orbit of the point under the cursor (up to 2,000 points, `Interpreter::orbit`, test `orbits_follow_the_iteration_until_escape`); `K` draws a crosshair |
| Progressive rendering | A quarter-size preview first, then the full image, both in bands of rows sized by `BatchSizer` to about 8 ms of GPU work a frame (the full image in at least 16 bands, since rows through the set cost far more than rows outside it); each band is colored as it lands (from the row above it, for distance shading's seam) instead of recoloring the whole image every frame. Tests `batches_settle_at_the_target_time`, `rows_come_in_whole_workgroups`, `full_images_come_in_at_least_sixteen_batches`, `bands_and_tiles_match_the_whole_image`, `banded_coloring_matches_one_pass` |
| Export up to 16K | `export.rs`: PNG (8-bit, parameters and Forge coloring in text chunks), 16-bit TIFF (parameters in `ImageDescription`) and OpenEXR (linear light, half float, parameters in `comments`, up to 64 megapixels), rendered on a worker thread in strips of at most 8 megapixels, each strip of a deep image with its own reference orbit; PNG and TIFF stream to disk strip by strip. Tests `strips_make_the_same_image_as_one_pass`, `deep_strips_each_get_a_reference`, `tiff_and_exr_hold_the_same_image_as_png`, `tiff_strips_add_up_to_the_image`, `exr_holds_the_pixels_and_the_parameters`, `row_writer_streams_the_same_png` |
| Settings | Theme (dark default, light), render quality (full or half resolution), mouse tool, crosshair, Julia preview, history length, library folders; saved in `settings.toml` (test `settings_round_trip_and_tolerate_bad_files`) |
| macOS installer | `packaging/macos/build-dmg.sh`: universal (arm64 + x86_64) `Fractal Forge.app` with an icon rendered by `ff-cli`, ad-hoc signed, in a `.dmg`; signing with the hardened runtime and notarization switch on from environment variables (names only in the script). CI job "macOS package (universal .dmg)" builds it on every change and uploads it |

- [x] Every action in the Layout table is reachable by mouse and by keyboard
  - Evidence: the Layout table's toolbar (Open, Save, Export, Undo/Redo, the three zoom tools, Julia toggle, Orbits, Cycle play/pause, Render quality), inspector tabs, status bar precision menu, Library search and Bookmarks all come from the command table, which gives every command a menu entry and a key; `the_layout_tables_toolbar_is_complete` checks the toolbar holds every Layout-table command, `every_action_has_a_key_and_a_menu_entry` that each has a key and a menu, `keys_are_unique` that no key does two things, `classic_hotkeys_are_mapped` that Fractint's keys from SPEC.md (`t`, `x`, `z`, `c`, `+`/`-`, `o`, Space, PgUp/PgDn) work. Checked by hand in the app on Linux (Xvfb): menus, toolbar, F1 sheet, `/` search with ↑/↓/Enter, box zoom, `J`, Esc.
- [x] UI frame time stays under 16 ms while rendering
  - Evidence: the canvas gives the GPU one batch a frame; `ff-cli bench-progressive` replays the canvas's batches (preview then full image, band plus its colors, submit to done). CI runs it on every backend and enforces a 95th percentile under 16 ms on the M1 runner, for the default view and for Seahorse Valley with 20,000 iterations, both at 1920×1080. M1 runner (Apple Paravirtual device, Metal; CI run of commit 430a520), 1920×1080, 16 batches per image, 3 timed renders: default view p95 2.9 ms, max 5.4 ms, 0 of 48 batches over 16 ms, full image after 27 ms; Seahorse Valley with 20,000 iterations p95 5.7 ms, max 6.6 ms, 0 of 48 over 16 ms, full image after 60 ms. The first CI run on the M1 failed this check for Seahorse Valley (p95 20.0 ms, 2 of 15 batches over 16 ms, the slowest 31 ms): the sizer had grown batches to a quarter of the image on cheap rows and the next one landed on the set. Batches now grow at most 1.5× and the full image comes in at least 16 of them. Lavapipe (software rendering on 4 CPU cores), 1920×1080, 3 timed renders: default view p95 7.2 ms, max 7.3 ms, 0 of 48 batches over 16 ms; Seahorse Valley with 20,000 iterations p95 11.2 ms, max 14.4 ms, 0 of 129 over 16 ms. The app's status bar shows the UI's own frame time (about 1 ms of CPU) next to the GPU time.
- [ ] A first-time user can open a `.par` file from their old Fractint folder in under a minute (hallway test)
  - Needs a person: the first-run prompt asks for the Fractint folder, the Library lists its files, and a click (or the search box) opens an entry. Left for the owner to try with someone new to the app.

Left for the owner (in M5's scope, not an acceptance box): a signed and notarized `.dmg`. The universal `.dmg` is built and ad-hoc signed in CI; signing and notarization need an Apple Developer ID (a paid account) and secrets that only the owner can set up (see `packaging/macos/build-dmg.sh`). MSI, AppImage and Flatpak come after, as the spec says.

## M6 Extended types (v1.1)

Scope (SPEC.md): L-systems, IFS, attractors, orbit display, evolver, zoom and cycle animation export, Fractint GIF import.

| Scope item | Evidence |
| --- | --- |
| L-systems from `.l` | `ff-formats` `lsys.rs` reads `.l` files leniently (warnings, never a panic) and writes them back; `ff-core` `lsystem.rs` expands the rules and walks Fractint's turtle (`F`, `G`, `D`, `M`, `+`, `-`, `\|`, `!`, `\nn`, `/nn`, `@nn` with `q`/`i`, `C`, `<`, `>`, `[`, `]`), with limits on steps, nesting and segments so no file can exhaust memory. The segments are drawn on the GPU (`ff-render` `geometry.rs`, `shaders/geometry.wgsl`) in batches. Tests in `lsystem.rs` and `lsys.rs` (including `systems_write_back_as_the_same_system`); golden images `lsys_snowflake`, `lsys_bush`, `lsys_odds` in `ff-cli/tests/drawn.rs` |
| IFS from `.ifs` | `ifs.rs` (formats) reads 2D maps (7 numbers) and 3D maps (13 numbers) and writes them back; the chaos game runs on the GPU into a density buffer, colored by log density, or by map with Fractint's palette (the inspector's "By map"). Golden images `ifs_triangle`, `ifs_spiral_by_map`, `ifs_corners_3d` |
| Strange attractors | Lorenz, Rössler, Hénon, Pickover, KAM torus and Popcorn (`ff-core` `attractor.rs`), thousands of orbits at once on the GPU into the same density buffer. A golden image for each; `bars_hold_for_a_different_sampling` checks that the bars still hold when the batches and the parameters change slightly |
| In the app | `.l` and `.ifs` files open from the Library, from Open, by drag and drop or from the command line; attractors are listed in the Library and in the type chooser (`T`). The inspector edits an L-system's order (and shows its angle), how an IFS is colored, or an attractor's coefficients; the canvas draws progressively in GPU batches; exports draw them in one piece. `.par` entries of these types load (definitions from files beside the `.par` or embedded `lsys:`/`ifs:` blocks) and save back with the definition embedded. Tests `drawn_types_open_framed_and_save_back`, `l_and_ifs_files_open_and_their_entries_draw`, `drawn_types_export_in_one_piece`, `par_entries_load_render_and_save_back`, `new_entries_name_their_definition`. Screenshots `docs/screenshots/m6-lsystem-bush.png`, `docs/screenshots/m6-lorenz-attractor.png` (original fixture `m6.l` and the Lorenz attractor) |
| Orbit display | From M5: `O` traces the orbit of the point under the cursor |
| Evolver | Cmd/Ctrl+E (and Fractint's Ctrl+E): a 3×3, 4×4 or 5×5 grid of variations on the image, rendered as thumbnails on a thread of their own. Parameters, functions, location and colors can each be varied, with a strength slider; clicking a variation takes it and the next generation grows from it, and the first cell keeps the image they came from (`evolve.rs`; tests `variations_are_repeatable_and_differ`, `only_the_chosen_genes_change`, `small_changes_stay_close`, `functions_and_attractor_coefficients_vary`, `a_generation_renders_as_thumbnails`). Screenshot `docs/screenshots/m6-evolver.png` |
| Zoom and cycle animation export | `ff_core::movie`: a keyframed path (steady zoom rate, the next keyframe gliding steadily to the middle, centres at full precision, an eased start and stop, time shared by how far apart keyframes look). `ff_formats::video`: frames piped to the system's `ffmpeg` as raw RGBA, H.264 MP4 (libx264, else VideoToolbox, OpenH264 or MPEG-4) or a looping GIF with its own palette, or numbered PNG frames without `ffmpeg`. `ff-cli movie` (zoom from the type's whole view, `--from`, `--via`, `--cycle-loop`, `--cycle-speed`, `--verify` with ffprobe) and the app's File > Export movie… (Cmd/Ctrl+Shift+M: a list of views, a color cycling loop, 720p to 4K, 24 to 60 fps, progress and cancel). A view that holds still is only recolored, so a cycling loop iterates once. Tests `ff-core` `movie::tests::*`, `ff-formats` `video::tests::*` (MP4 and GIF read back by ffprobe), `ff-cli/tests/movie.rs` (first and last frames match still images, a zoom deep enough for perturbation, a loop that comes back to its first frame), `ff-app` `movie::tests::*`. Screenshot `docs/screenshots/m6-export-movie.png` |
| Fuzz targets for the new readers | `fuzz/fuzz_targets/lsys.rs` and `ifs.rs`: parse, draw, write back and read again; CI runs each for 60 s. Locally 651,037 and 209,831 runs clean, after fixing what the fuzzer found: unbounded `[` nesting, a direction table of 170 million entries for a huge angle count, and an overflow when turning |
| Fractint GIF import (P2) | Not done; see DECISIONS.md |

- [x] Every `.l` and `.ifs` entry in the test corpus renders
  - Evidence: CI's "Fractint corpus" job fetches Fractint's own `.l` and `.ifs` files from Ubuntu's `xfractint` package (they are not ours to commit) and runs `drawn.rs` `every_corpus_entry_renders`: every entry must parse, draw something and be written out (the PNGs are uploaded as the `drawn-renders` artifact). CI run [49103778491](https://github.com/shane-the-pain/Fractal-Forge/actions/runs/49103778491) and lavapipe locally (in 1.3 s) both print "drawn corpus: 92 L-systems and 20 IFS rendered, 0 failed, 0 warnings"; contact sheets checked by eye. The repository's own fixtures (`m6.l`, `m6.ifs`, `m6.par`) have golden images.
- [x] A 30 s 1080p zoom movie exports to MP4 when ffmpeg is installed
  - Evidence: CI's macOS job installs ffmpeg and runs `ff-cli movie --center-mag=-0.743643887037151/0.131825904205330/1e10 --seconds 30 --fps 30 --width 1920 --height 1080 -o out/zoom-30s-1080p.mp4 --verify`: 900 frames from the whole Mandelbrot set down to 1e10, crossing from `f32` into perturbation on the way, checked afterwards with ffprobe (codec, size, frame count, length). On the Apple M1 runner in CI run [49103778491](https://github.com/shane-the-pain/Fractal-Forge/actions/runs/49103778491) (job "macOS arm64 (Metal)"): 900 frames of 1920×1080 encoded with libx264 in 624.2 s, 694 ms a frame on average (about 80 ms a frame while `f32` lasts, 1 to 2 s a frame once perturbation takes over past 1e4); ffprobe read back "h264, 1920×1080, 900 frames, 30.00 s". The movie is in that job's `render-metal` artifact. The Linux job makes a short MP4 and a looping GIF on lavapipe, and the Windows job, which has no ffmpeg, numbered PNG frames.

## M7a Demos: player and format

Scope (`docs/specs/demos.md`): demo format reader and validation, timeline evaluation, player state machine with snapshot/restore, picker, Help menu and Welcome entries, captions, coach marks with anchors, key chips, control bar, `--demo` and `ff-cli demo --check`; a short sample demo (three steps) to prove it end to end.

| Scope item | Evidence |
| --- | --- |
| Demo format reader and validation | `ff-formats` `demo` module: TOML `.ffdemo` files (`[demo]` header, `[[step]]` tables) read with spans, so unknown fields, commands, anchors, events, presets, targets and scene names are errors with file, line and column; fields from a newer `format` only warn. Light markdown with `{key:...}` chips and live values (`demo/text.rs`); a writer that round-trips every field (`demo/write.rs`, for M7d's recorder). Tests `ff-formats` `demo::tests::*` (bundled demos load, round trips, located mistakes, newer formats warn, scene checks, timelines) and `demo::text::tests::*` |
| Timeline evaluation | `ff-app` `demo/timeline.rs`: each step starts where the last ended, with its `load` and `look` on top; the document at any time is computed from the step and the time into it (camera path from the movie exporter, tracks, capped cycling, captions that wait for a magnification), never accumulated, so seeking and replaying show the same frame. Tests `the_sample_flies_into_its_valley`, `frames_are_computed_not_accumulated`, `tracks_cycling_and_captions_follow_the_clock` |
| Player, snapshot and restore | `ff-app` `demo/mod.rs`: playing, paused, finished; the snapshot covers the document, the whole undo history, the dock layout, the Inspector tab, the settings, tool, quality, crosshair, orbits, zoom box, cycling and the Julia preview. A Showcase owns the window (the canvas is a stage, keys and clicks go to the player, History skips its views); a Tour runs on the live app and only an Esc nothing else used leaves it. Tests `esc_at_any_step_restores_everything`, `keeping_the_view_adds_one_history_entry`, `a_showcase_plays_to_its_end_card_without_touching_history`, `showcase_keys_pause_change_scenes_and_go_no_further`, `a_tour_steps_with_next_and_back_and_its_buttons_end_it` |
| Picker, Help menu, `--demo` | Help > Demos… (new command `Demos`, Cmd/Ctrl+Shift+D) opens the picker: a card per bundled demo, then files opened with File > Open, by drag and drop or from the picker. `fractal-forge --demo sample` (or a `.ffdemo` path) plays at start. Screenshot `docs/screenshots/m7a-picker-errors.png`. The Welcome window's "Take the tour" button comes with the Tour (M7b); see DECISIONS.md |
| Captions, coach marks, anchors, key chips, control bar | `demo/overlay.rs`, `demo/anchors.rs`, `demo/rich.rs`. Toolbar buttons, menu titles, Inspector tabs and fields, panels, status-bar fields and the canvas record where they are each frame; a coach mark finds its anchor there (a command without a toolbar button points at its menu), places its card beside it with an arrow and a pulsing ring, or in the middle when it is not on screen. Tests `cards_go_beside_small_anchors_and_inside_large_ones`, `live_values_read_the_document`. Screenshots `docs/screenshots/m7a-sample-caption.png` (stage and caption), `m7a-sample-paused.png` (magnification readout, control bar with scene dots and time bar), `m7a-sample-coach-mark.png` (coach mark on the Julia toggle with the panels back) |
| `ff-cli demo --check` | `ff-cli demo <id or file> --check` prints the demo's title, kind, length, steps and scenes, or its errors with file, line and column, and fails |
| Sample demo | `crates/ff-formats/demos/sample.ffdemo` and `sample.par`, original: "A first look", 0:23, a fade in on the whole set with a caption, a glide into Seahorse Valley with a magnification readout, then the panels come back and a coach mark points at the Julia toggle. Played in the app on Linux (Xvfb, lavapipe): the screenshots above; Space, Left, Right and Esc driven with xdotool |

- [x] Every bundled demo validates (`demo::tests::bundled_demos_validate`); a broken demo shows located errors in the picker and does not start
  - Evidence: `ff-app` `demo::tests::bundled_demos_validate` (each bundled demo loads with no warnings, its timeline builds, its anchors are names the app records, its key chips name commands that have keys), on top of `ff-formats` `demo::tests::bundled_demos_read_cleanly_and_their_scenes_resolve`. `demo::picker::tests::bundled_demos_offer_start_and_broken_files_list_their_errors`: the bundled cards offer Start, and `crates/ff-cli/tests/fixtures/broken.ffdemo` gets a card listing `broken.ffdemo:10:8: ...` and no Start. In the app, `--demo` with that file opens the picker on its errors instead of playing (`docs/screenshots/m7a-picker-errors.png`).
- [x] Leaving a demo with Esc at any step restores the document, history position, dock layout and settings exactly (test compares snapshots before and after)
  - Evidence: `demo::tests::esc_at_any_step_restores_everything`: for every bundled demo and a small tour, at every step, the player runs for 2.5 s, then the document, history (a new entry), dock layout, Inspector tab, settings, tool, quality, crosshair, orbits, zoom box, cycling and Julia preview are all changed; an Esc key press through egui's input leaves the demo, and a fingerprint of all of them (the whole document and every History entry, its position and pending change) equals the one taken before the demo started. By hand in the app: Esc during the sample's glide goes back to the view it started from, History unchanged.
- [x] Key chips show the platform's real shortcut for every `{key:...}` used in bundled demos (test against `ACTIONS`)
  - Evidence: `demo::tests::key_chips_show_this_platforms_keys` sets egui's OS to macOS, Windows and Linux and checks every chip in the bundled demos against the command's key from `ACTIONS` as that platform writes it, the same text as its menu entry ("Cmd+Z" on macOS with the app's fonts, "Ctrl+Z" elsewhere, "Space" for the Julia toggle); `actions::tests::demo_files_name_exactly_these_commands` keeps the demo format's command list equal to the command table.
- [x] The `demo` fuzz target runs in CI with no panics
  - Evidence: `fuzz/fuzz_targets/demo.rs` parses, writes back and parses again; CI's fuzz job runs it for 60 s, seeded with the bundled demos and the test fixtures. `ff-formats/tests/no_panic.rs` `mutated_demo_files_never_panic` runs 4,000 mutations of the bundled demos on every test run.
- [x] `ff-cli demo <file> --check` passes for bundled demos and fails with a located message for a broken fixture
  - Evidence: `ff-cli/tests/cli.rs` `demo_check_passes_bundled_demos_and_locates_mistakes`: `ff-cli demo sample --check` succeeds; the broken fixture fails with `broken.ffdemo:10:` (`no command `Fly``) and `broken.ffdemo:11:10: unknown anchor `tab:Colours``.
