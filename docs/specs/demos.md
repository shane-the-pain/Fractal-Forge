# Fractal Forge: spec for built-in demos

Spec version 2026-12-13. Status: proposed, not built. This is an addendum to `SPEC.md` and adds milestone M7 after M6. The same ground rules apply (CLAUDE.md): one pull request per milestone, evidence in `docs/PROGRESS.md`, deviations in `docs/DECISIONS.md`, original content only.

## Overview

Fractal Forge gets two built-in "programs" that anyone can pick from the Help menu:

1. **Tour** (the tutorial): an interactive walk through the app. It points at the real controls, asks the user to try each one, notices when they have, and moves on. About 8 minutes.
2. **Showcase**: a hands-free, three-minute show with captions that runs the engine through its best tricks: a deep zoom far past what `f64` can do, instant palette cycling, a Mandelbrot set morphing into Julia sets, L-systems growing, IFS and strange attractors appearing out of noise, a formula typed in and compiled live, and the evolver breeding images.

Both are driven by one **demo player** that reads one small, documented **demo file format**. The two bundled demos are just the first two files in that format, so new demos (by us or by users) need no code.

Fractint had a precedent: its demo "autokey" scripts replayed recorded keystrokes. Keystroke replay is brittle (it breaks when a key or a dialog changes) and cannot wait for a user, so this design scripts *what should happen* (load this view, fly there, cycle colors, wait until the user zooms) rather than *which keys to press*.

### Goals

- A first-time user can learn the core loop (zoom, pan, undo, Julia, color, types, save) inside the real app, without a manual.
- The Showcase makes someone say "wow" in the first 20 seconds and keeps doing it for three minutes, on the reference MacBook, live, rendered by the engine (not a bundled video).
- Demos never trap the user: Esc always leaves, and leaving puts everything back as it was.
- Demos are data, so adding or editing one is a text edit, testable in CI.

### Non-goals

- Sound or music (sound is a non-goal in `SPEC.md`).
- A scripting language with loops, variables or conditions beyond "wait until".
- Localization (the format keeps all text in one place so it can be added later).

## Picking a demo

| Where | What it does |
| --- | --- |
| Help > Demos… (new `Action::Demos`, shortcut Cmd/Ctrl+Shift+D, no classic key) | Opens the **Demo picker** window |
| Welcome window (first run) | Gains a third button, "Take the tour (8 min)", next to the Fractint folder question |
| Help > Take the tour / Help > Play the showcase | Start each bundled demo directly; "Resume the tour" replaces "Take the tour" when a tour was left part way |
| File > Open, or drop a `.ffdemo` file on the window | Opens a user's own demo file in the picker, validated first |
| Command line | `ff-app --demo tour`, `ff-app --demo showcase`, `ff-app --demo path/to/file.ffdemo` |

The **Demo picker** is a modal-free window with one card per demo: a looping thumbnail (rendered on first open, then cached in the config folder), title, kind ("Interactive" or "Hands-free"), length, a one-line description, and Start. Bundled demos come first, then any opened from disk. The Showcase card also has "Save as movie…" (see Showcase, M7c).

The first run never auto-starts a demo. A setting, "Offer the tour on first run", is on by default and only controls the Welcome button.

## The demo player

The player is a state machine in `ff-app` that runs one demo at a time on top of the normal app.

```mermaid
stateDiagram-v2
  [*] --> Ready: demo chosen, file validated
  Ready --> Playing: snapshot app state
  Playing --> Paused: pause / user interacts (showcase)
  Paused --> Playing: resume
  Playing --> Waiting: step has an until condition (tour)
  Waiting --> Playing: condition met / Show me / Next
  Playing --> Finished: last step ends
  Playing --> Exited: Esc / Close
  Paused --> Explore: Explore from here
  Finished --> [*]: restore or keep view
  Exited --> [*]: restore
  Explore --> [*]: keep view, restore panels
```

### Rules

- **Snapshot and restore.** On start the player snapshots the document, the undo history position, the dock layout, the inspector tab, the theme, quality, tool, crosshair and Julia-preview settings. Leaving with Esc or Close restores all of them exactly. The demo's own view changes are not added to the undo history; restoring is not an undo step.
- **Keep the view.** At the end, and at any pause, "Keep this view" (Tour) or "Explore from here" (Showcase) ends the demo, restores panels and settings, but keeps the current fractal as the document, pushed to History as one entry. The user then has a live, editable fractal, with its `.par` and look, exactly as the demo showed it.
- **Never trap.** Esc leaves from any state. Every tour step has Next and Skip tour. The app stays fully usable during the tour; the player only watches.
- **Input during the Showcase.** Panels are collapsed and the canvas is the stage. Canvas input does not change the view; a click or key shows the control bar instead. Space pauses (it does not toggle Julia here), Left/Right jump to the previous or next scene, N shows or hides the Notes panel, Esc leaves, E is "Explore from here".
- **Resume.** Leaving the tour part way stores the step index in settings (`tour_step`) so Help can offer "Resume the tour".
- **Determinism.** Everything random in a demo (evolver mutations, random palettes) is seeded from the demo file, so a demo looks the same every time and in CI.

### On-screen pieces

| Piece | Used by | Description |
| --- | --- | --- |
| Coach mark | Tour | A callout card (title, text, Show me, Back, Next, step "4 of 12") with an arrow and a soft spotlight ring around an **anchor**: a toolbar button, inspector tab, panel, the canvas or a status-bar field |
| Caption | Showcase | Large lower-third text that fades in and out, with an optional smaller second line |
| Readout | Showcase | A live overlay of a real value: magnification as 10^n, precision mode, iterations, "0 re-renders" counter while cycling |
| Typewriter | Showcase | A code panel that types a formula character by character, then compiles it |
| Control bar | Showcase | Appears on hover: scene dots with names, pause, previous/next, Notes toggle, Explore from here, Exit, a time bar |
| Notes panel | Showcase (any demo with `notes`) | A side panel that explains what is on screen right now; see below |

**Anchors.** Every toolbar button, menu item and inspector tab is already built from the one `ACTIONS` table (`actions.rs`). Each frame, the UI records the screen rectangle of every widget it draws for an `Action`, tab or panel into an `Anchors` map. Coach marks look anchors up by name (`action:CyclePlay`, `tab:Palette`, `panel:Library`, `status:precision`, `canvas`). If an anchor is not visible (its panel is closed or narrow), the player opens the panel first; if it still cannot be found, the card shows centered with no arrow, and a test fails for bundled demos.

**Key chips.** Demo text writes keys as `{key:JuliaToggle}`, never as literal keys. The chip renders the action's current shortcut from `ACTIONS` for this platform ("Space", "⌘Z" or "Ctrl+Z"), so text cannot drift from the keymap.

### Notes panel ("What's happening")

The Showcase is a show, but a curious viewer should be able to ask "what am I looking at?" without stopping it. A Notes panel slides in from the right edge (about 320 points wide, the canvas shrinks rather than being covered) and is toggled with N, a "Notes" button on the control bar, or a checkbox on the Showcase card. The choice is remembered (`demo_notes` in settings); it is off by default so the first viewing is pure picture.

- **Content follows the show.** Each step may have a `notes` field: a few short paragraphs in the same light markdown as tour text, written for a curious non-mathematician (what the image is, what the engine is doing, why it is hard). When a step starts, its notes cross-fade in; the panel scrolls itself back to the top.
- **Live facts.** Notes can embed live values in braces, which update as the show runs: `{mag}` (magnification as 10^n), `{precision}` (f32, perturbation, floatexp), `{iterations}`, `{frame_ms}`, `{rerenders}`, `{type}` (fractal type name), `{param:p1}`, `{julia_c}`. The deep dive's notes, for example, say "Now at {mag}, computed with {precision} arithmetic. Ordinary 64-bit numbers ran out at about 10^15."
- **A "Learn more" line** at the bottom of each note names the Inspector tab or menu where the feature lives, using `{key:...}` chips, so the notes double as a bridge to the Tour.
- **No timing changes.** Opening the panel never pauses or slows the show. At narrow windows (under 1100 points wide) the panel overlays the canvas with a translucent background instead of shrinking it.
- **Saved movies.** "Save as movie…" has a checkbox "Include notes panel", which renders the panel into the frames (off by default).

### Attract mode

When the app has been idle for a while, it can play the Showcase on its own, like a kiosk or screensaver.

- Setting "Play the showcase when idle", **on by default**, with an idle time (default 5 minutes, 1 to 60).
- Idle means: no mouse, keyboard or trackpad input in the window, no render, export, movie or evolver job running, no modal window or unsaved dialog open, and the window visible and not minimized. On battery power (macOS reports it) attract mode does not start, so an unattended laptop does not drain its battery on the GPU.
- It plays the Showcase in a loop with the Notes panel hidden and no end card (the end card is replaced by a crossfade back to the cold open).
- **Any input ends it** at once and restores the user's document and panels exactly, as Esc does. The input that ended it is swallowed, so a stray click cannot zoom the user's own view.
- The first time attract mode starts, a small caption says "Showcase playing because the app was idle. Turn this off in Settings." for 5 seconds.

### Photosensitivity

Palette cycling and crossfades can flash. The Showcase must stay under the WCAG 2.3.1 general flash threshold: no more than three flashes in any one-second period, where a flash is a change of at least 10% in mean relative luminance over at least a quarter of the frame. The player caps cycling speed in demos so the classic 256-entry palettes cannot strobe, and the Showcase card says "Contains moving, colorful imagery". Settings gets "Calmer demos", which halves camera speeds and cycling speeds and replaces cuts with slow crossfades. On macOS, "Reduce motion" in System Settings turns it on by default.

## The Tour (tutorial)

Twelve steps on the user's real window. Each step has a coach mark, an `until` condition that is met by *doing* the thing, and a **Show me** button that does it for the user (animated, so they see what happened). Timings are estimates for a new user.

| # | Step | Points at | Advances when | Show me does |
| --- | --- | --- | --- | --- |
| 1 | **Welcome.** "This is the Mandelbrot set, drawn live on your GPU. Everything here is real; nothing is a video." Loads the default view | canvas | Next | n/a |
| 2 | **Zoom.** "Scroll or pinch to zoom where the pointer is." | canvas (near the Seahorse valley, marked with a pulsing ring) | magnification grew 4× from the step's start | Smooth 8× zoom into the ring |
| 3 | **Zoom box.** "Drag a box around anything that looks interesting." | `action:ToolBox` then canvas | a zoom box was applied | Draws a box and applies it |
| 4 | **Pan.** "Right-drag, or two-finger scroll on a trackpad, to move around." | canvas | the center moved by 20% of the view width | Pans left and back |
| 5 | **Undo and History.** "Lost? {key:Undo} goes back. History keeps a thumbnail of every view." | `action:Undo`, then the History list | Undo was used, or a History entry was clicked | Undoes once, then highlights the entry |
| 6 | **Julia sets.** "Every point of the Mandelbrot set has a Julia set. Hover to preview it ({key:JuliaPreview}), press {key:JuliaToggle} to jump in." | `action:JuliaPreview`, then canvas | toggled to a Julia set | Turns the preview on, moves to a nice point, toggles |
| 7 | **Back again.** "Press {key:JuliaToggle} again to return to the Mandelbrot set where you were." | canvas | toggled back | Toggles back |
| 8 | **Parameters.** "Every number in the Inspector can be dragged. Drag Max iterations to the right and watch detail appear." | `tab:Parameters`, Max iterations label | max iterations changed | Scrubs it from 250 to 2000 |
| 9 | **Color.** "Color is a separate pass, so changing it is instant. Pick a palette, then press {key:CyclePlay} to cycle it." | `tab:Palette`, then `action:CyclePlay` | palette changed and cycling started | Picks "Ice", starts cycling |
| 10 | **Other fractals.** "Fractal Forge has more than 50 types plus L-systems, IFS and attractors. Open one from the Library or with {key:ChooseType}." | `panel:Library` | the fractal type changed | Opens the Tour's Newton basin entry |
| 11 | **Keep it.** "Bookmark a view with {key:Bookmark}, save its parameters with {key:SavePar}, or export a large image with {key:Export}." | `action:Bookmark` | a bookmark was made, or Next | Makes a bookmark (removable in one click on the card) |
| 12 | **Where next.** Short list with buttons: Evolver, Export movie, Keyboard sheet, Play the showcase. "Keep this view" or "Back to where I was" | none (centered card) | user picks | n/a |

Design notes:

- The tour never writes files on its own. Step 11's Show me makes a bookmark (which lives in the config folder) and offers to delete it; Save and Export are pointed at, not run.
- Conditions are measured relative to the step's start, so a user who wandered off still completes the step by doing it.
- If the user does a later step's action early (say, cycles colors during step 2), nothing breaks: that step will simply be met as soon as it is reached.

## The Showcase

Hands-free, about 3:10 at normal speed, every frame rendered live by the engine. The player collapses the panels, keeps a thin status bar visible in Acts 2 and 3 (because the precision mode switching is part of the show), and plays these scenes:

| Time | Scene | What happens | Engine feature shown |
| --- | --- | --- | --- |
| 0:00 to 0:12 | **Cold open** | Black, then the full Mandelbrot set fades in at quarter resolution and sharpens progressively in front of the viewer. Caption: "Fractal Forge" | Progressive GPU rendering |
| 0:12 to 0:30 | **Into the valley** | A smooth 60 fps glide and zoom into the Seahorse valley, palette Forge, smooth coloring. Caption: "Rendered live on your GPU, 60 frames a second" | f32 real-time zoom |
| 0:30 to 1:20 | **The deep dive** | One continuous zoom from 10^2 to at least 10^40 on an original location ending on a minibrot surrounded by spirals. A magnification readout counts up; the status bar visibly switches f32 → perturbation → floatexp. Captions at 10^8 ("Past the limit of ordinary computer numbers"), 10^16 ("...past double precision"), 10^30, and at arrival a size comparison for the depth reached (for example, at 10^40 the whole screen is to the full set roughly as a proton is to a distance of two billion light years) | Perturbation, BLA, floatexp, glitch correction |
| 1:20 to 1:40 | **Color is free** | Holding the deep view: palette cycling starts, then the palette crossfades Forge → Ember → Ice, density and offset breathe, the coloring switches to distance estimate with edge shading. A readout shows "Re-renders: 0" | Separate color pass, OKLab gradients |
| 1:40 to 2:05 | **Two sets, one family** | Split screen: left, the Mandelbrot set with a glowing point gliding along the main cardioid's edge; right, that point's Julia set morphing live (dendrites, rabbits, dust). Ends by sliding the Julia set to full screen | Live Julia rendering at 60 fps, the Mandelbrot/Julia link |
| 2:05 to 2:20 | **Growing rules** | An original L-system plant grows order by order (1 to 6), each order cross-fading into the next, palette by map. Caption: "L-systems: a few rewriting rules" | L-systems |
| 2:20 to 2:40 | **Chaos makes shape** | A Barnsley fern (its public coefficients) assembles out of scattered points as the density buffer fills, then a Lorenz attractor fills in and its palette cycles. Captions: "Iterated function systems", "Strange attractors" | IFS and attractor density rendering |
| 2:40 to 2:55 | **Write your own** | The Typewriter types an original, short formula (for example `z = z*z*z + c*fn1(z)`); the image renders the instant the last line lands; then `fn1` steps through sin, cosh, tan, each recompiling in under 100 ms | `.frm` compiler, WGSL codegen |
| 2:55 to 3:05 | **Let it evolve** | A 4×4 evolver grid appears, picks a cell, breeds a generation, picks again (seeded) | Evolver |
| 3:05 to 3:10 | **End card** | Zoom back out to the whole set, slow cycling, "Fractal Forge" with three buttons: Explore from here, Take the tour, Replay | |

### Making it run live (pacing and performance)

The rules below come from measured numbers (M4, M6): f32 views re-render in milliseconds; deep perturbation frames take about 1 to 2 s at 1080p on the M1 runner; attractor and IFS density images take seconds to fill.

- **Shallow motion is truly live.** Scenes 1, 2, 5 and the end card render every frame (f32 Mandelbrot and Julia sets are well under 16 ms at 1080p).
- **The deep dive uses a render-ahead zoom ladder.** A background worker renders the dive's path ahead of playback as a ladder of images, one per 2× of magnification, each 1.5× the window size so it can be scaled. Playback shows each rung scaled and crossfaded into the next, the way zoom videos and XaoS work. Because the dive ends on one point, the reference orbit computed for the deepest rung serves every rung, so it is computed once, at the very start of the Showcase, while the cold open plays. The worker starts at time 0 and needs about 40 s of head start at the default depth; that head start is what scenes 1 and 2 are for. Rungs are rendered at preview quality (half resolution) by default; the "Save as movie" path renders full quality.
- **Never stall visibly.** If the ladder falls behind, the dive slows smoothly (the camera eases to the furthest ready rung) instead of freezing or showing an unfinished image. The default depth is 10^40, tunable per demo; the acceptance tests check it on the reference machine.
- **Drawn types animate colors and reveal, not parameters.** IFS and attractor scenes start the density render at the scene's first frame and present its progressive fill-in as the effect; once full, only colors move. The L-system scene pre-builds all six orders during the preceding scene (paths are cheap on the CPU) and crossfades between them.
- **Prefetch.** At each scene start, the player loads and compiles the next scene's program and palette so scene changes never hitch on shader compilation.

### Save as movie

The same timeline renders offline through the existing movie pipeline (`ff_core::movie`, `ffmpeg` if installed, otherwise numbered PNGs) at full quality and a fixed frame rate, in the app (Showcase card, "Save as movie…") and headless with `ff-cli demo showcase -o showcase.mp4 --size 1920x1080 --fps 60`. Here frames are rendered one by one, so the dive can go as deep as the demo file says, with no ladder needed. This makes a shareable video for the README or a website.

## Authoring: the demo file format

Demos are TOML files with the extension `.ffdemo` (TOML is already used for settings, and a hand-written demo is readable). A demo has a header, a scene library, and an ordered list of steps.

**Views come from `.par` text.** A demo does not invent its own way to describe a fractal. Each scene is a classic `.par` entry (with `frm:`, `lsys:` and `ifs:` blocks for its own definitions) plus an optional Fractal Forge look, exactly as saved in PNG metadata. So any view the app can save can become a demo scene by copy and paste, and demos use the same resolver, with the same tests, as the rest of the app.

### Example

```toml
# showcase.ffdemo (abridged)
[demo]
id = "showcase"
title = "Showcase"
kind = "showcase"           # "tour" or "showcase"
summary = "Three minutes of what Fractal Forge can do."
seed = 20261213             # every random choice is derived from this
par = "showcase.par"        # scene library, relative to this file
format = 1                  # format version

[[step]]
name = "Cold open"
load = "WholeSet"           # an entry in showcase.par
look = { mode = "smooth", density = 1.0 }
duration = 12.0
transition = { kind = "fade-from-black", seconds = 2.0 }
caption = { text = "Fractal Forge", at = 4.0, hold = 6.0 }

[[step]]
name = "Into the valley"
duration = 18.0
camera = { to = "Seahorse", ease = 0.15 }   # flies with ff_core::movie
caption = { text = "Rendered live on your GPU, 60 frames a second", at = 3.0 }

[[step]]
name = "The deep dive"
duration = 50.0
camera = { to = "DeepMinibrot", ladder = true }
readout = ["magnification", "precision"]
captions = [
  { text = "Past the limit of ordinary computer numbers", at_mag = 1e8 },
  { text = "Past double precision", at_mag = 1e16 },
]

[[step]]
name = "Color is free"
duration = 20.0
cycle = { speed = 24.0 }
animate = [
  { target = "palette", to = ["Ember", "Ice"], every = 6.0, blend = 1.5 },
  { target = "colors.density", from = 1.0, to = 2.5, curve = "sine", period = 8.0 },
]
readout = ["rerenders"]
```

```toml
# tour.ffdemo (one step)
[[step]]
name = "Zoom"
title = "Zoom"
text = "Scroll or pinch to zoom where the pointer is."
anchor = "canvas"
mark = { at = [-0.7435, 0.1314] }          # a pulsing ring at this point
until = { event = "zoomed", factor = 4.0 }
show_me = [{ camera = { zoom = 8.0, at = [-0.7435, 0.1314], seconds = 2.0 } }]
```

### Step fields

| Field | Kind | Meaning |
| --- | --- | --- |
| `name` | string | Scene name for the control bar and error messages |
| `load` | entry name | Replace the document with this scene (resolved like a Library pick) |
| `look` | table | Fractal Forge coloring on top: `mode`, `density`, `offset`, `inside_color`, `edge_shading`, `palette` (a preset or a `.map` in the demo folder) |
| `duration` | seconds | Auto-advance after this long (Showcase) |
| `until` | condition | Wait for the user (Tour); see Events |
| `title`, `text` | string | Coach-mark content; `text` allows `**bold**`, `*italic*` and `{key:Action}` chips |
| `anchor` | anchor name | What the coach mark points at; a list means "in turn" |
| `show_me` | list of actions | What Show me performs |
| `camera` | table | `to` an entry (fly there), or `zoom`/`at`/`pan`; `ease`; `ladder = true` for render-ahead deep zooms |
| `animate` | list of tracks | Each track moves one `target` over the step: `params.p1` to `p5` (complex), `julia.c` along `path = [[x, y], ...]`, `colors.density`, `colors.offset`, `palette` (blend between presets), `fn1` to `fn4` (step through a list), `drawn.order`; with `from`/`to`, `curve` (`linear`, `ease`, `sine`), `period` |
| `cycle` | table | Start, stop or change palette cycling (`speed`, `direction`); capped as Photosensitivity says |
| `caption`, `captions` | table(s) | Text with `at` (seconds into the step) or `at_mag` (magnification reached), `hold`, optional `sub` line |
| `readout` | list | Live overlays: `magnification`, `precision`, `iterations`, `rerenders` |
| `typewriter` | table | `formula` (an entry in the scene library's `frm:` blocks), `chars_per_second`; the formula compiles when typing ends |
| `split` | table | `left` and `right` scenes side by side, sharing the step's tracks (the Julia scene) |
| `evolver` | table | `grid`, `generations`, `interval`; picks are seeded |
| `transition` | table | `cut`, `crossfade`, `fade-from-black`, with `seconds` |
| `ui` | table | `panels = "hidden" | "shown"`, `status_bar`, `theme` |
| `notes` | string | Notes panel text for this step, with `{key:...}` chips and live values such as `{mag}` (see Notes panel) |

### Events for `until`

Events come from what the app already does, never from raw keys, so the tour works whether the user clicks, types a modern shortcut or a Fractint one:

- `action` with `name = "<Action>"`: any command from `ACTIONS` ran (menu, toolbar or key).
- `zoomed` (`factor`), `panned` (`fraction` of the view width), `zoom_box_applied`.
- `julia_toggled` (`to = "julia" | "mandelbrot"`), `type_changed`, `palette_changed`, `cycling` (`on = true`), `param_changed` (`name`), `history_used` (undo, redo or a History click), `bookmarked`.
- `all = [...]`, `any = [...]` to combine them.

### Validation and errors

`ff-formats` parses and checks a demo: unknown fields, unknown entries, actions, anchors, events, presets and targets are errors with file, line and column, like `.frm` errors, and the picker shows them instead of starting. Bundled demos are validated in a unit test. The reader is lenient where the rest of the app is (unknown fields in a *newer* `format` warn and continue), and gets a fuzz target like every file reader.

### Authoring help

- `ff-app --demo my.ffdemo --watch` reloads the file when it changes and restarts at the current step.
- With `--watch`, the control bar has "Copy view as scene", which copies the current view as a `.par` entry plus `look`, ready to paste into the scene library.
- `ff-cli demo my.ffdemo --check` validates without a window (for CI); `ff-cli demo my.ffdemo --frames 0,12.5,40 -o dir/` renders stills at given times.

### Where the files live

```
crates/ff-app/demos/
  tour.ffdemo       tour.par
  showcase.ffdemo   showcase.par    # includes frm:, lsys:, ifs: blocks
```

They are compiled in with `include_str!`, so the app needs no installed data folder. All locations, formulas, L-systems and palettes are original and written for this project; the Barnsley fern uses its published coefficients (mathematics, not a Fractint file). No Fractint `.par`, `.frm`, `.l`, `.ifs` or `.map` file is copied.

## Architecture

| Piece | Crate | Notes |
| --- | --- | --- |
| Demo file reader, validation, the step and track model | `ff-formats` (`demo.rs`) | Pure data, no GUI; fuzz target `demo` |
| Timeline evaluation: given a demo and a time, the scene, camera, tracks and colors | `ff-formats` or `ff-core` | Shared by the app and `ff-cli`, so the app and "Save as movie" show the same frames |
| Zoom ladder worker | `ff-render` | Renders rungs ahead on its own queue, reusing the deep-zoom reference orbit |
| Player state machine, snapshot/restore, events, anchors, coach marks, captions, control bar, picker | `ff-app` (`demo/` module) | Events are emitted where actions and document changes already happen; anchors are recorded where `ACTIONS` widgets are drawn |
| Recorder and step editor (M7d) | `ff-app` (`demo/record.rs`) | Listens to the same events the Tour uses and writes `.ffdemo` plus `.par` through the existing `.par` writer |
| `demo` subcommand | `ff-cli` | `--check`, `--frames`, movie output |

No new dependencies are needed: TOML and serde are already in the workspace.

## Milestone M7: Demos

M7 is split into four pull requests, in order. Each is mergeable and leaves the app working.

### M7a Player and format

Demo format reader and validation, timeline evaluation, player state machine with snapshot/restore, picker, Help menu and Welcome entries, captions, coach marks with anchors, key chips, control bar, `--demo` and `ff-cli demo --check`. Ships with a short sample demo (three steps) to prove it end to end.

- [ ] Every bundled demo validates (`demo::tests::bundled_demos_validate`); a broken demo shows located errors in the picker and does not start
- [ ] Leaving a demo with Esc at any step restores the document, history position, dock layout and settings exactly (test compares snapshots before and after)
- [ ] Key chips show the platform's real shortcut for every `{key:...}` used in bundled demos (test against `ACTIONS`)
- [ ] The `demo` fuzz target runs in CI with no panics
- [ ] `ff-cli demo <file> --check` passes for bundled demos and fails with a located message for a broken fixture

### M7b Tour

The twelve-step tutorial above, with events, Show me for each step, resume, and the bookmark clean-up.

- [ ] Each step's `until` condition is met by a simulated user action and by its Show me (unit test per step, driving the player with synthetic events)
- [ ] Every anchor in the tour resolves to a visible widget at window sizes 1280×800 and 2560×1600 (screenshots in `docs/screenshots/m7-tour-*.png`)
- [ ] The app stays fully usable during the tour, and Skip/Esc work at every step
- [ ] Owner check: a new user finishes the tour in under 10 minutes without help (hallway test, recorded in PROGRESS.md)

### M7c Showcase

The scripted show above, the zoom ladder, split screen, typewriter, evolver scene, Notes panel, attract mode, Calmer demos setting, and Save as movie.

- [ ] On the reference MacBook (or the macOS M1 CI runner, noted as such) at the default window size, the Showcase plays in 3:10 ± 10 s with no presented-frame gap over 250 ms, measured by a frame log (`FF_DEMO_LOG=path`); the deep dive reaches at least 10^40
- [ ] `ff-cli demo showcase --frames` renders golden stills at the start of every scene, checked with the existing SSIM bars (drawn types at their lower bars)
- [ ] Two runs give the same frame at the same timestamp (seeded evolver, scheduled tracks), checked headless
- [ ] Automated flash check over a rendered 30 fps pass: no window of one second has more than three flashes (definition under Photosensitivity), with and without Calmer demos
- [ ] "Explore from here" works in every scene and leaves an editable document that saves and reloads as the same image
- [ ] "Save as movie" writes a 1080p60 MP4 of the whole Showcase when `ffmpeg` is installed, PNG frames otherwise
- [ ] A content review confirms every bundled scene, formula, L-system and palette is original or public mathematics
- [ ] The Notes panel toggles with N and the control bar, shows each scene's notes as the scene starts, keeps live values current (unit test of the brace substitution; screenshot `docs/screenshots/m7-notes-panel.png`), and does not change the show's timing (frame log with and without it)
- [ ] Attract mode starts after the idle time only when every idle rule holds (unit tests per rule with a fake clock), loops, and any input ends it with the document and panels restored exactly and that input swallowed

### M7d Record a demo

File > Record demo… turns what the user does into a `.ffdemo` file and its `.par` scene library.

- While recording, a red dot and timer show in the status bar. Each settled view change (the same 400 ms rule History uses) becomes a step: a `load` for the first view, then `camera` moves between views with the time the user took (capped and eased), plus color changes as `look` and `animate` tracks, cycling as `cycle`, and type changes as new scenes.
- Pressing Cmd/Ctrl+Shift+M (Mark) adds a step boundary; afterwards a simple editor lists the steps, where the user can rename them, type captions and notes, change durations, reorder or delete steps, and pick Tour (each step waits for Next) or Showcase (timed).
- Recording stores intent, not raw input: no mouse paths or key presses are saved, only the resulting views and settings, so a recording plays back the same on any screen size.
- The file saves wherever the user chooses and opens in the Demo picker; it can be shared like a `.par` file.

- [ ] A recorded session of zooms, a Julia toggle, a palette change and cycling plays back with each view matching the recorded one (document equality at each step's end) at two window sizes
- [ ] Recorded files pass `ff-cli demo --check`, and editing a caption or duration in the editor round-trips through save and reload
- [ ] Nothing outside the chosen file is written, and the file contains no local paths (test: recorded `.par` scenes embed their definitions instead of naming the user's folders)

## Risks

| Risk | Impact | Mitigation |
| --- | --- | --- |
| The deep dive outruns the ladder on slower Macs | Stutter, the worst moment to have one | Render-ahead from time 0, ease toward the furthest ready rung, depth tunable per demo; measured in M7c's first criterion |
| Coach marks point at the wrong place after a GUI change | A confusing tour | Anchors come from `ACTIONS`, and a test fails if an anchor is missing at two window sizes |
| Tour steps get stuck (event never fires) | User gives up | Next is always available; Show me always meets the condition (tested) |
| Flashing imagery | Harm to photosensitive viewers | Cycling caps, automated flash check, Calmer demos, macOS Reduce motion |
| Density images (IFS, attractors) vary by GPU | Golden stills flaky | Use the attractor SSIM bars already in DECISIONS.md |

## Owner decisions (2026-12-13)

1. The Showcase stays about three minutes.
2. Attract mode is wanted: the Showcase plays when the app is idle (on by default, see Attract mode).
3. Recording a demo is wanted: M7d.
4. A toggleable side panel explains what is happening during the Showcase: the Notes panel.
