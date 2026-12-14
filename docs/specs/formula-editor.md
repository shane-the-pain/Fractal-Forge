# Fractal Forge: plan for an in-app formula editor

Spec version 2026-12-14, revision 2 (reuse existing editor parts). Status: proposed, not built. This is an addendum to `SPEC.md` and would add milestone M10. The same ground rules apply (CLAUDE.md): one pull request per milestone part, evidence in `docs/PROGRESS.md`, deviations in `docs/DECISIONS.md`.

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

Revision 2 adds one small dependency per option; see "Reuse first" below.

## Shared by every option

These parts are the same whichever option is chosen, and are counted in each estimate.

1. **My formulas.** A folder `formulas/` in the settings folder, created on first save. Every `.frm` file in it shows in the Library under a new "My formulas" group, above Formula files. Files are plain `.frm`, so they open in Fractint and Iterated Dynamics too.
2. **Opening the editor.** (Option B has no editor tab; it opens the same three ways in the user's editor.) A dock tab "Formula" (View > Formula editor, Cmd+E), and three ways in:
   - *New formula* (Library "+" button, File > New formula): starts from a template.
   - *Edit a copy* (right-click any formula in the Library, built-in types included): copies its text into a new entry in My formulas. Files the user opened from elsewhere are never changed in place.
     Built-in types are written in `builtins.frm` in a small dialect (`bailtest`, `ident`, `recip`, ...) that classic `.frm` does not have. A copy of a built-in is rewritten into classic syntax where it can be; where it cannot (a few function-slot types), the copy keeps the dialect and the editor says the file will not open in Fractint. Which way each built-in goes is decided and tested in M10a.
   - *Edit* on an entry in My formulas: edits it in place.
3. **Live preview.** About 300 ms after the last keystroke, the text is parsed and compiled. If it compiles, the canvas shows it at the current view (parameters p1 to p5 and fn1 to fn4 keep their values where the names still exist). If not, the last good picture stays and the error is shown. A "Pause preview" toggle stops recompiling for slow deep views.
4. **Errors where they happen.** The `FormulaError` position underlines the bad token in red, with the message on hover and in a one-line strip under the editor. Clicking the strip moves the cursor there.
5. **Status line.** Under the editor: "GPU" or "CPU fallback", and a note that formulas from the editor render in `f32`, so they blur past about 10⁻⁶ magnification. Deep zoom covers only the built-in `mandel`, `julia`, `mandel4` and `julia4` today (DECISIONS 2026-12-13); the spec's polynomial check that would give `.frm` formulas deep zoom is a separate, later piece of work and is not part of any option here.
6. **Save** (Cmd+S) writes the file in My formulas. Unsaved changes show a dot on the tab; closing asks. Names follow Fractint's 18-character rule, and a clash with an existing name is flagged before save.
7. **Safety.** A formula can never hang the app: the GPU pass already has the iteration limit, and the CPU interpreter runs on a worker with the same limit. A test types random edits (grammar fuzzer from M1) into the editor model and checks it never panics.

## Reuse first: what exists to build on (revision 2)

The owner asked (2026-12-14) to look for editor parts that already exist instead of writing one from scratch. Checked on 2026-12-14 on crates.io and the projects' repositories:

| Candidate | What it gives | License | Upkeep | Fit |
| --- | --- | --- | --- | --- |
| [`egui_code_editor`](https://crates.io/crates/egui_code_editor) 0.5.1 | A code editor widget for egui: line numbers, keyword-set syntax coloring, an autocomplete popup (Up/Down, Tab, Esc) fed from the language's word list and the user's own words, auto-indent, themes. About 3,700 lines. Returns egui's `TextEditOutput`, so the app can draw error underlines over its text | MIT | Released 2026-12-11 for egui 0.38 (the version this app uses); about 110,000 downloads; one main maintainer | **Good.** Covers line numbers, coloring and autocomplete, which were the costly parts. A `.frm` language is a small `Syntax` table built from the lexer's own function list |
| `egui_extras` syntax highlighting (with `syntect`) | Coloring only, from Sublime/TextMate grammars | MIT or Apache-2.0 (syntect MIT) | egui's own crate, always current | Weaker: no line numbers or autocomplete, and `syntect` adds a large dependency for one small language |
| [`egui_autocomplete`](https://crates.io/crates/egui_autocomplete) 15.0 | An autocomplete popup for single-line text fields | MIT | Updated 2026-09 | Not needed if `egui_code_editor` is used |
| The user's own editor (VS Code, BBEdit, TextEdit, ...) | A full editor the user already knows | n/a | n/a | **Good for power users:** the app opens the file there and live-reloads it on save (see Option B) |
| [`notify`](https://crates.io/crates/notify) 9.0 | Watches files for changes (FSEvents on macOS) | CC0-1.0 | Released 2026-11; very widely used | Needed for Option B's live reload |
| `egui-snarl` 0.13 | A node-graph editor for egui | MIT or Apache-2.0 | Released 2026-11 | Could drive a visual builder, but a node graph is harder for beginners than Option C's cards; not proposed |

**Licenses.** MIT, Apache-2.0 and CC0 are all compatible with GPL-3.0-or-later. Each added crate is listed in `NOTICE.md` with its license, and its license text ships with the app, in a third-party licenses file in the `.dmg` (MIT requires its notice to travel with copies).

**Risk of a small crate.** If `egui_code_editor` stops keeping up with egui, its MIT license lets this project copy it into the repository (`crates/ff-app/src/vendor/`) and maintain it. That is the fallback, not the plan; the cost is a few hours at an egui upgrade.

No existing editor support for Fractint's `.frm` language was found that this project could rely on, in VS Code or elsewhere. The app's own lexer already knows the language, so the `Syntax` table for Option A is generated from it, and Option B can optionally ship a small TextMate grammar (about 100 lines, written for this project) for VS Code users.

## Option A: built-in editor, on `egui_code_editor` (revised)

Replaces the earlier "plain editor" and most of the earlier "rich editor": the crate supplies the editor, and the app adds what only it knows.

- The editor widget is `egui_code_editor`: line numbers, coloring, autocomplete for every function and variable (`z`, `c`, `pixel`, `p1`..`p5`, `fn1`..`fn4`, `whitemask`, `scrnmax`, ...) from the lexer's tables, so the list is always complete.
- Everything under "Shared by every option": My formulas, live preview on the canvas, red underline at the `FormulaError` position (drawn by the app over the editor's text), status line, Save.
- **Hover help** on functions (what it does and its formula, from the function table) and **"Did you mean"** fixes (`sine` → `sin`), written in the app; these were add-ons before and are now part of A.
- Four starter templates (*z² + c family*, *Julia with p1*, *Newton for z³ − 1*, *Blank*) and a collapsible quick reference.
- Not included: find and replace, several files in tabs. Formulas are short; the "Open in your editor" button (Option B) covers long files.

**Good for:** everyone who is willing to type. **Not great for:** someone who has never seen the syntax and wants to be led (Option C).

## Option B: use your own editor, with live reload (cheapest)

No editor in the app at all.

- **Open in your editor** (Library right-click, File > Edit formula file): opens the `.frm` file in the system's default app for text, or an editor named in Settings (`code`, `bbedit`, ...). A built-in formula or a file outside My formulas is copied into My formulas first.
- The app watches My formulas and any `.frm` file it opened (`notify`). On save, it reparses within about 200 ms and, if the formula on the canvas is in that file, re-renders it.
- **Errors in the app:** a strip over the canvas shows the message, the line and the line's text with a caret under the column ("line 3, column 12: unknown function `sine`, did you mean `sin`?"). Clicking it reopens the editor at that line where the editor supports it (VS Code `--goto`, BBEdit `+line`).
- Optional: a VS Code grammar for `.frm` files in `packaging/vscode-frm/` (coloring only), written for this project.

**Good for:** people who already use a code editor; smallest build. **Not great for:** beginners (two windows, and TextEdit, the default on a Mac, has no line numbers), and nothing is underlined in place.

## Option C: a guided formula builder (plus Option A's editor)

For people who have never written a formula. No typing needed. Nothing off the shelf fits this, so it is written for the app.

- A "Build a formula" panel with three steps, each a row of choices:
  1. **Start:** `z = 0`, `z = pixel`, `z = p1`.
  2. **Each step:** pick a shape from cards with a thumbnail (`z² + c`, `zⁿ + c`, `c·sin(z)`, `z² + c + p1·z`, Newton for `zⁿ − 1`, Phoenix-style with the previous `z`), then adjust its numbers with sliders.
  3. **Stop when:** `|z|` grows past a value, or `z` stops moving (for Newton-style formulas).
- The real `.frm` text is shown beside the builder and updates as you click, so the user learns the syntax by watching. "Open in editor" hands it to Option A's editor. The builder only writes text; it never reads it back, so hand edits are never lost or misread.
- Uses the Explain panel and Field guide style (M9): each card has one plain sentence about what it does to the picture. Can become an M9d lesson later ("Make your own fractal").

**Good for:** beginners and the learning features. **Not great for:** experienced users, who skip it.

### Considered and dropped

- **A rich editor written from scratch** (the first draft's Option B, about 2.5 to 3× of a plain editor): `egui_code_editor` gives its main features (autocomplete, line numbers, coloring) for far less.
- **A language server for `.frm`** (errors underlined inside VS Code): large, and only helps VS Code users.

## Effort estimates

Sizes are compared with work already merged in this repository, which is the best guide to cost here. Agent time and usage credits scale roughly with lines written and with how much GPU and UI testing a part needs. The first draft's plain editor (about 2,000 to 2,500 lines, no autocomplete) is the 1× baseline, so the two drafts can be compared.

| Merged reference | Lines added | |
| --- | --- | --- |
| App icon (PR #21) | about 230 | small |
| M8b deep panning (PR #23) | about 2,700 | medium |
| M9b probe and orbit stepper (PR #20) | about 3,900 | medium-large |
| M9c Field guide (PR #22) | about 4,500 | large |

| | A: built-in, on `egui_code_editor` | B: your own editor + live reload | C: guided builder + A |
| --- | --- | --- | --- |
| Lines written (code and tests) | about 1,700 to 2,200 | about 900 to 1,300 | about 3,700 to 4,700 |
| Pull requests | 1 (M10a) | 1 (M10a) | 2 (M10a = A, M10b builder) |
| Comparable to | a bit under M8b | about a third of M9b | M10a plus about one M9b |
| Relative cost (first draft's plain editor = 1×) | **about 0.9×**, with autocomplete, hover help and "Did you mean" included (they were +50% before) | **about 0.5×** | **about 2×** |
| New dependencies | `egui_code_editor` (MIT) | `notify` (CC0) | `egui_code_editor` (MIT) |
| Risk | Low: a small crate with one maintainer (fallback: copy it in) | Low: file watching differs a little per OS; CI covers Windows and Linux builds | Low to medium: card thumbnails need their own small renders |

Adding B's "Open in your editor" and live reload to A costs about +0.25× (the watcher and the error strip are shared with A's code). These are estimates, not measurements. A part can run 30 to 50% over when CI on the macOS runner needs reruns, as M8 did.

## Recommendation

**Build Option A on `egui_code_editor` as M10a (about 0.9×, one pull request).** Reusing the crate makes the editor with autocomplete cheaper than the first draft's editor without it, and it keeps everything in one window, which matters most for someone new to formulas.

- If credits are tight, **Option B alone (about 0.5×)** gives a working loop today for anyone comfortable in VS Code or BBEdit, and A can follow later without throwing B away (B's watcher and error strip are reused).
- **Option C's builder** stays a later M10b, to decide after using A.

## Milestone M10a acceptance (for the recommended plan)

- [ ] New formula from each template compiles and renders (test per template, golden image via `ff-cli`)
- [ ] Edit a copy of every built-in escape-time type and of a sample `.frm` entry; the copy renders the same as the original (golden comparison)
- [ ] Typing an error underlines the right character for every error case in `parse.rs`'s position tests
- [ ] Preview updates within 500 ms of the last keystroke for the templates on the M1 runner (median of 5)
- [ ] `egui_code_editor` and its license are listed in `NOTICE.md`, and its license text ships in the `.dmg`
- [ ] Autocomplete offers every function in the lexer's tables (test)
- [ ] The editor model survives 10,000 random edits from the M1 grammar fuzzer without a panic
- [ ] Saved files in My formulas reload in a fresh start and load in the Library; a `.par` saved from an edited formula round-trips with its `frm:` entry
- [ ] Opened files outside My formulas are never written (test)
- [ ] Hover help covers every function in the IR's function table (test)
- [ ] "Did you mean" suggests the right name for each of a list of common typos (test)
- [ ] Screenshots at 1280×800 and 2560×1600, with the editor docked and undocked
- [ ] Privacy pass: My formulas is in the user's settings folder and nothing from it is written into the repository or its tests

## Owner decisions needed

1. Which option: A on `egui_code_editor` (recommended), B (your own editor, cheapest), A plus B's "Open in your editor", or any of these now and C later.
2. Does the preview drive the main canvas (recommended: you see it full size, and it is one less renderer to build), or a small separate preview window?
3. Name and place of the folder: "My formulas" in the settings folder (recommended), or a folder the user picks (for example inside an existing Fractint folder).

## Non-goals

- Editing `.par`, `.map`, `.l` or `.ifs` files in the app. L-system and IFS editors could follow the same pattern later.
- New formula language features. The editor writes classic `.frm` only, so files stay compatible with Fractint and Iterated Dynamics.
- Sharing formulas online.
