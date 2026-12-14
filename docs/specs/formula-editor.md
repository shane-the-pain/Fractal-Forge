# Fractal Forge: plan for an in-app formula editor

Spec version 2026-12-14. Status: proposed, not built. This is an addendum to `SPEC.md` and would add milestone M10. The same ground rules apply (CLAUDE.md): one pull request per milestone part, evidence in `docs/PROGRESS.md`, deviations in `docs/DECISIONS.md`.

This document offers three options, with what each costs to build, and a recommendation. The owner picks one (or a mix) before any code is written.

## Why

Users can already add their own iteration formulas: write a `.frm` file in any text editor, then open it or drop it on the window, and it appears in the Library under Formula files (M1, M3). That works, but the loop is slow and unfriendly:

- Write in another app, save, switch back, reopen the file, find the entry, look at the error, switch back again.
- An error is reported as a message with line and column (`FormulaError`), but you cannot see it next to your text.
- Nothing helps you start. A blank file and Fractint's syntax is a steep first step.
- The Library only has the files you opened, so there is no home for "my formulas".

## What already exists (and keeps the cost down)

| Piece | Where | Why it matters here |
| --- | --- | --- |
| `.frm` parser with exact error positions (line, column, entry, file) | `ff-formula` (`lexer.rs`, `parse.rs`, `lib.rs`) | Errors can be drawn under the right character with no new parsing work |
| `FrmFile::parse` never fails; problems surface per entry at `compile` | `ff-formula/src/lib.rs` | The editor can list every formula in a file even while one is broken |
| IR, WGSL codegen with a shader cache, compile target under 100 ms | `ff-formula`, `ff-render` | Live preview is a normal recompile, already fast enough to run while typing |
| CPU interpreter | `ff-formula/src/interp.rs` | A tiny CPU thumbnail can be drawn even if the GPU shader fails |
| `Document::set_formula(program, file, definition)` | `ff-app/src/document.rs` | The editor loads a formula into the canvas the same way the Library does |
| Saved views and PNGs embed the formula text as `frm:` | `ff-formats/src/save.rs`, `png_meta.rs` | A formula made in the editor travels with every saved image, with no extra work |
| `f32` fallback notice for formulas without deep zoom (DECISIONS 2026-12-13) | `ff-app/src/canvas.rs` | Users already see why a formula stops at about 10⁻⁶; the editor repeats it |
| Rich text, key chips, Field guide pages | `ff-app/src/demo/rich.rs`, `learn/` | Help text and "how this works" links reuse M7 and M9 pieces |
| Settings folder (`FF_CONFIG_DIR` override) | `ff-app/src/settings.rs` | A `formulas/` folder beside settings gives "My formulas" a home |

No new dependencies are needed for options A or C. Option B may want one (see below).

## Shared by every option

These parts are the same whichever option is chosen, and are counted in each estimate.

1. **My formulas.** A folder `formulas/` in the settings folder, created on first save. Every `.frm` file in it shows in the Library under a new "My formulas" group, above Formula files. Files are plain `.frm`, so they open in Fractint and Iterated Dynamics too.
2. **Opening the editor.** A dock tab "Formula" (View > Formula editor, Cmd+E), and three ways in:
   - *New formula* (Library "+" button, File > New formula): starts from a template.
   - *Edit a copy* (right-click any formula in the Library, built-in types included): copies its text into a new entry in My formulas. Files the user opened from elsewhere are never changed in place.
     Built-in types are written in `builtins.frm` in a small dialect (`bailtest`, `ident`, `recip`, ...) that classic `.frm` does not have. A copy of a built-in is rewritten into classic syntax where it can be; where it cannot (a few function-slot types), the copy keeps the dialect and the editor says the file will not open in Fractint. Which way each built-in goes is decided and tested in M10a.
   - *Edit* on an entry in My formulas: edits it in place.
3. **Live preview.** About 300 ms after the last keystroke, the text is parsed and compiled. If it compiles, the canvas shows it at the current view (parameters p1 to p5 and fn1 to fn4 keep their values where the names still exist). If not, the last good picture stays and the error is shown. A "Pause preview" toggle stops recompiling for slow deep views.
4. **Errors where they happen.** The `FormulaError` position underlines the bad token in red, with the message on hover and in a one-line strip under the editor. Clicking the strip moves the cursor there.
5. **Status line.** Under the editor: "GPU" or "CPU fallback", and a note that formulas from the editor render in `f32`, so they blur past about 10⁻⁶ magnification. Deep zoom covers only the built-in `mandel`, `julia`, `mandel4` and `julia4` today (DECISIONS 2026-12-13); the spec's polynomial check that would give `.frm` formulas deep zoom is a separate, later piece of work and is not part of any option here.
6. **Save** (Cmd+S) writes the file in My formulas. Unsaved changes show a dot on the tab; closing asks. Names follow Fractint's 18-character rule, and a clash with an existing name is flagged before save.
7. **Safety.** A formula can never hang the app: the GPU pass already has the iteration limit, and the CPU interpreter runs on a worker with the same limit. A test types random edits (grammar fuzzer from M1) into the editor model and checks it never panics.

## Option A: a plain text editor with live preview

The smallest version that removes the slow loop.

- A monospace text area (egui `TextEdit`) with line numbers.
- Simple coloring done in the app (keywords, functions, numbers, comments, the `:` init separator), using egui's layouter hook. About 150 lines, no new dependency.
- Everything under "Shared by every option".
- Four starter templates: *z² + c family* (Mandelbrot style), *Julia with p1*, *Newton's method for z³ − 1*, *Blank*. Each is a few commented lines, written for this project.
- A collapsible "Quick reference" under the editor: the syntax in ten lines and the list of functions (generated from the IR's function table, so it is always complete).

**Good for:** anyone who already writes formulas, or is happy to learn from a template. **Not great for:** someone who has never seen the syntax and wants to be led.

## Option B: a richer code editor

Option A plus the comforts of a programmer's editor.

- **Autocomplete** for functions, variables (`z`, `c`, `pixel`, `p1`..`p5`, `fn1`..`fn4`, `whitemask`, `scrnmax`, ...) and names already used in the formula, in a popup as you type.
- **Hover help** on any function: what it does, its formula, and a link to the Field guide's Formulas page.
- **"Did you mean"** fixes for unknown names (`sine` → `sin`), applied with one click.
- **Bracket and brace matching**, auto-indent, comment toggle (Cmd+/), find and replace.
- **Several formulas side by side** (tabs within the editor) and an outline of the entries in a file.
- **Check against the CPU:** a button that renders a 64×64 patch on both GPU and CPU and reports if they differ (the M1 oracle, made visible). Useful for formulas near the edge of what `f32` can do.

egui's `TextEdit` has no popup or multi-cursor support, so autocomplete and find and replace are custom work on top of it. The alternative is a third-party egui code-editor crate; any candidate would need a license check (GPL-compatible), a maintenance check and a look at how well it handles IME and accessibility. The estimate below assumes custom work, which is slower but carries no dependency risk.

**Good for:** people writing many or long formulas. **Not great for:** cost. Most users write a handful of short formulas, and these features matter most for files of hundreds of lines.

## Option C: a guided formula builder (plus Option A's editor)

For people who have never written a formula. No typing needed.

- A "Build a formula" panel with three steps, each a row of choices:
  1. **Start:** `z = 0`, `z = pixel`, `z = p1`.
  2. **Each step:** pick a shape from cards with a thumbnail (`z² + c`, `zⁿ + c`, `c·sin(z)`, `z² + c + p1·z`, Newton for `zⁿ − 1`, Phoenix-style with the previous `z`), then adjust its numbers with sliders.
  3. **Stop when:** `|z|` grows past a value, or `z` stops moving (for Newton-style formulas).
- The real `.frm` text is shown beside the builder and updates as you click, so the user learns the syntax by watching. "Open in editor" hands it to the text editor (Option A) to go further. The builder only writes text; it never reads it back, so hand edits are never lost or misread.
- Uses the Explain panel and Field guide style (M9): each card has one plain sentence about what it does to the picture.
- Can become an M9d lesson later ("Make your own fractal").

**Good for:** beginners and the learning features. **Not great for:** experienced users, who skip it, and it only reaches the shapes on the cards.

## Effort estimates

Sizes are compared with work already merged in this repository, which is the best guide to cost here. Agent time and usage credits scale roughly with lines written and with how much GPU and UI testing a part needs.

| Merged reference | Lines added | |
| --- | --- | --- |
| App icon (PR #21) | about 230 | small |
| M8b deep panning (PR #23) | about 2,700 | medium |
| M9b probe and orbit stepper (PR #20) | about 3,900 | medium-large |
| M9c Field guide (PR #22) | about 4,500 | large |

| | Option A: plain editor | Option B: rich editor | Option C: guided builder + A |
| --- | --- | --- | --- |
| Lines (code and tests) | about 2,000 to 2,500 | about 5,000 to 6,500 | about 4,000 to 5,000 |
| Pull requests | 1 (M10a) | 2 to 3 (M10a = A, then M10b, M10c) | 2 (M10a = A, M10b builder) |
| Comparable to | between M8b and M9b | M10a plus about one and a half M9c | M10a plus about one M9b |
| Relative cost (A = 1×) | **1×** | **about 2.5 to 3×** | **about 2 to 2.5×** |
| Risk | Low: mostly reuses M1 and the Library | Medium: custom popups on egui `TextEdit`, keyboard focus fights with canvas shortcuts | Low to medium: card thumbnails need their own small renders |
| New dependency | none | maybe one (license and upkeep check) | none |

These are estimates, not measurements. A part can run 30 to 50% over when CI on the macOS runner needs reruns, as M8 did.

### Cheap add-ons from Option B

Some of Option B's features are much cheaper than the rest and could ride along with Option A:

| Add-on | Extra lines | Extra cost |
| --- | --- | --- |
| Hover help on functions (text from the function table) | about 250 | about +10% |
| "Did you mean" for unknown names (edit distance over known names) | about 150 | about +5% |
| Bracket matching and comment toggle | about 200 | about +10% |
| Autocomplete popup | about 800 | about +35% |

## Recommendation

**Build Option A as M10a, with hover help and "Did you mean" added (about 1.15× of A, one pull request).** It removes the slow write-switch-reload loop, which is the real problem, and reuses almost everything M1 and M3 already built. Hover help and "Did you mean" give most of the help that beginners need for little extra.

Then decide on the rest after using it:

- If the owner or the family wants a no-typing path, add **Option C's builder as M10b**. It fits naturally with the learning features and could later become a lesson.
- Leave the rest of Option B (autocomplete, find and replace, several tabs) unless formulas start getting long. Its cost is the highest for the least everyday gain.

## Milestone M10a acceptance (for the recommended plan)

- [ ] New formula from each template compiles and renders (test per template, golden image via `ff-cli`)
- [ ] Edit a copy of every built-in escape-time type and of a sample `.frm` entry; the copy renders the same as the original (golden comparison)
- [ ] Typing an error underlines the right character for every error case in `parse.rs`'s position tests
- [ ] Preview updates within 500 ms of the last keystroke for the templates on the M1 runner (median of 5)
- [ ] The editor model survives 10,000 random edits from the M1 grammar fuzzer without a panic
- [ ] Saved files in My formulas reload in a fresh start and load in the Library; a `.par` saved from an edited formula round-trips with its `frm:` entry
- [ ] Opened files outside My formulas are never written (test)
- [ ] Hover help covers every function in the IR's function table (test)
- [ ] "Did you mean" suggests the right name for each of a list of common typos (test)
- [ ] Screenshots at 1280×800 and 2560×1600, with the editor docked and undocked
- [ ] Privacy pass: My formulas is in the user's settings folder and nothing from it is written into the repository or its tests

## Owner decisions needed

1. Which option: A (recommended, with the two add-ons), B, C, or A now and C later.
2. Does the preview drive the main canvas (recommended: you see it full size, and it is one less renderer to build), or a small separate preview window?
3. Name and place of the folder: "My formulas" in the settings folder (recommended), or a folder the user picks (for example inside an existing Fractint folder).

## Non-goals

- Editing `.par`, `.map`, `.l` or `.ifs` files in the app. L-system and IFS editors could follow the same pattern later.
- New formula language features. The editor writes classic `.frm` only, so files stay compatible with Fractint and Iterated Dynamics.
- Sharing formulas online.
