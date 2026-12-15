# Fractal Forge: Step mode and the rule playground

Spec version 2026-12-15. Status: option B chosen by the owner (2026-12-15); built as M11a, M11b and M11c (see `docs/PROGRESS.md`). This is an addendum to `SPEC.md` and adds milestone M11. The same ground rules apply (CLAUDE.md): one pull request per milestone part, evidence in `docs/PROGRESS.md`, deviations in `docs/DECISIONS.md`.

## Why

Every fractal in the app is a simple rule applied over and over, but the app only ever shows the end result of many iterations. The owner wants to explore how simple rules behave by seeing what each iteration draws: change a rule, then step through its generations one at a time.

Three kinds of rule are already in the app:

| Kind | The rule | One step | Where it lives today |
| --- | --- | --- | --- |
| L-system (`.l`) | Rewrite every symbol by its rule, then a turtle draws the word | One more rewrite (order n to n + 1) | `ff-core/src/lsystem.rs`, drawn as GPU lines (M6) |
| IFS (`.ifs`) | The shape is made of shrunken copies of itself, one per map | Replace every copy of a starting shape by its smaller copies (copies view), or move one point by one random map (points view) | `ff-core/src/ifs.rs`, chaos game on the GPU (M6) |
| Escape-time formula (`.frm`, built-ins) | Iterate z ↦ f(z) per pixel | One more iteration allowed for every pixel | The whole renderer (M0 to M4) |

Today the L-system Order can be changed by hand, but the picture re-frames at every order, so it jumps instead of growing. IFS shows only the finished density. Formulas show only the final iteration limit. Rules can only be written in a text editor outside the app.

## What already exists (and keeps the cost down)

| Piece | Where | Use here |
| --- | --- | --- |
| The probe's stepper: start, back, play/pause, forward, end, speed, counter, growing arrow, Calmer-motion handling, keys `,` `.` `Enter` | `ff-app/src/learn/probe_view.rs` (`Stepper`), `actions.rs` (`ProbeBack`, `ProbeForward`) | Lifted into a shared control; Step mode and the probe both use it |
| L-system turtle with depth-first expansion | `LSystem::draw` | Gains a per-line age; nothing else changes |
| `Segment::_pad` (a spare `u32` per GPU line) | `ff-core/src/lsystem.rs` | Carries the age to the shader without changing the buffer layout |
| GPU line drawing in batches, in drawing order | `ff-render/src/geometry.rs` (`Scene::Lines`) | Draws L-system generations, IFS copy outlines, and the turtle playback (first k lines) |
| GPU chaos game, `Ifs::orbit` on the CPU with a seed | `geometry.rs`, `ifs.rs` | Points view: CPU for the single steps, GPU for the fill |
| `Ifs::bounds`, `IfsMap::stretch` | `ifs.rs` | The starting box; warning for maps that do not shrink |
| `.l` and `.ifs` parsers, `lsys:` and `ifs:` entries embedded in `.par` and PNG | `ff-formats/src/lsys.rs`, `ifs.rs`, `save.rs` | The Rules panel parses what you type; saved views carry the edited rule |
| `egui_code_editor` and the error strip from the formula editor | `ff-app/src/formula/` (M10a) | The L-system text editor |
| My formulas in the settings folder, shown in the Library | M10a | My rules follows the same pattern |
| Document history (Undo/Redo) | `ff-app/src/history.rs` | Rule edits and the generation you leave on are undoable |

## Option chosen: B, the rule playground

Option A (step any iteration, rules edited outside the app, about 0.9× of M9b) and option C (B plus a rewrite strip, copy addresses, Explain text, Try-its in Step mode and a growth movie, about 2.1×) were not chosen. B is about 1.6× of M9b (the point probe).

## The Step bar

- **Opening.** View > Step mode, key `G`, or a "Step" button in the Inspector's Parameters tab. Opening it removes a pinned probe (they share keys). `Esc` or `G` again leaves.
- **The bar** sits under the canvas where the probe's stepper sits, and is the same control: ⏮ start, ⏴ back one, ⏯ play/pause, ⏵ forward one, ⏭ last, a speed setting (steps a second), and a counter.
- **Keys while the bar is open:** `,` back, `.` forward, `Enter` play/pause, `Home` start, `End` last. These are the probe's keys; `Home` returns to Reset view when the bar is closed, as now.
- **Calmer motion** (Settings): play moves a whole step at a time with no in-between animation, and pinning shows the last step at once, as the probe does.
- **Leaving** keeps what is on screen: an L-system keeps the generation as its Order, a formula keeps the iteration count as its Iterations, an IFS keeps its maps. That change is one Undo step.
- **Not saved.** Step mode itself is not written to `.par` or PNG files, like the probe.

### L-systems

- **One step** = one more rewrite. The counter reads "Generation 4 of 9 · 1,365 lines".
- **Last generation**: the highest order that stays within `MAX_SEGMENTS` (1,048,576 lines), at most 30. When the next one would pass the limit, ⏵ is disabled and its tooltip says why.
- **Framing.** By default the frame is fitted to the generation the picture showed when Step mode opened and stays put, so a plant grows in place up to the size you were looking at; stepping past that generation widens the frame to fit. A "Fit each generation" checkbox on the bar re-frames every step instead (better for curves like the Koch snowflake that stay the same size). (Built in M11a: fitting the last generation left Sapling's early generations a few pixels tall; see DECISIONS.md.)
- **Newest growth.** Each line carries an age: 0 if it was drawn from a symbol that was not a drawing command one generation ago (a bud), otherwise its parent's age + 1. Age 0 lines are drawn bright, older lines darker, in steps, like tree rings. A checkbox "Color by age" turns this off and uses the rule's own colors (`C`, `<`, `>`).
- **Ghost.** The previous generation is drawn faintly under the current one (in a dark shade of the palette), in the same frame. A checkbox turns it off. For rules that rewrite every line (Koch, the dragon), everything has age 0, and the ghost is what shows the change.
- **Turtle playback.** A second play button, "Trace", draws the current generation line by line in drawing order, at a speed in lines a second that scales so a trace takes about 5 s at most. The first k lines of the existing GPU line pass are drawn; nothing new is computed.

### IFS: copies view (default)

- **Starting shape**: the attractor's outline box (`Ifs::bounds`, padded as the frame is), worked out when Step mode opens. Owner decision 2026-12-15. It stays fixed while you step and while you edit maps, so the picture does not swim; a "Refit box" button on the bar recomputes it.
- **One step** = every box is replaced by one transformed copy per map. Generation k has nᵏ boxes, each a parallelogram drawn as four GPU lines. The counter reads "Generation 5 · 1,024 copies".
- **Colors**: by map (the map that made the copy's last step), the newest generation bright and the previous one as a ghost, as for L-systems. Filled boxes are not part of v1; outlines only.
- **Last generation**: the largest k with nᵏ ≤ 262,144 boxes (k = 9 for 4 maps, 11 for 3, 18 for 2), or the first generation in which every box is smaller than one pixel, whichever comes first.
- **3D IFS** step the same way and are drawn from the front, as today.

### IFS: points view

A toggle on the bar switches between Copies and Points.

- **One step** = one chaos-game move. The point is drawn with an arrow from where it was, the map that was picked is named ("Map 2 of 4, picked 85% of the time") and the map's copy outline is highlighted.
- **Start point**: the origin by default; clicking the canvas while the bar is open drops a new start point anywhere, so you can watch a far-away point being pulled onto the shape within a few steps.
- **Faster**: after 20 single steps, play speeds up by ×10 every 3 s (10, 100, 1,000 points a step); after 10,000 points it hands over to the existing GPU fill, and the counter reads "10,000 points, then the full picture".
- **Back steps** replay the same seed (`Ifs::orbit` with a fixed seed is deterministic), so back is exact.

### Escape-time formulas

- **One step** = the iteration limit goes up by one, from 1. The view, coloring and precision mode stay as they are. The counter reads "Iteration 3 of 250"; the last step is the document's own Iterations.
- Points still inside after k iterations get the inside color, so the Mandelbrot set is a disk at 1, an egg at 2, a pear at 3, closing in on the set.
- Past 50, each ⏵ moves about 8% further (54, 59, 64, ...), shown in the counter, so the end is a few dozen presses away; to land on an exact count, type it in Iterations. (Built in M11a in place of "5% of the remaining count" and Shift+`.`; see DECISIONS.md.)
- Each step is a normal render. At deep zooms a step can take as long as a render takes, and the bar shows the usual progress.

## The Rules panel

A dock tab "Rules" (View > Rules, Cmd+Shift+Y), opened beside the canvas when Step mode opens on an L-system or IFS. Formulas keep using the formula editor (M10a); the Rules panel does not cover them.

### Where rules come from

- **Edit a copy**: a button in the panel, and right-click on any L-system or IFS in the Library or Field guide Try-it. The copy goes to My rules; files opened from elsewhere are never changed in place (same rule as M10a).
- **New rule**: from a blank L-system (`Axiom F`, `Angle 4`, `F=F+F-F-F+F`) or a blank IFS (the three Sierpinski maps).
- **My rules**: `rules/` in the settings folder, one `.l` or `.ifs` file per rule, named after the rule. Shown in the Library under "My rules", above the opened files. Plain classic files, so they open in Fractint and Iterated Dynamics.

### L-system editing

- The whole `.l` entry (name, `Angle`, `Axiom` and the rules, one per line, `X=...`) in one `egui_code_editor` (built in M11c as one text rather than separate fields; see DECISIONS.md), with a small syntax table for the turtle commands (`F G D M + - | \ / ! @ [ ] C < >`) and hover help for each.
- Every change re-parses and redraws the generation on screen about 300 ms after the last keystroke, keeping the frame (unless "Fit each generation" is on). A parse problem underlines the place in red and keeps the last good drawing, as the formula editor does.

### IFS editing

- **Map table**: one row per map with `a b c d e f` and the weight, plus add, delete and duplicate. A map whose largest stretch (`IfsMap::stretch`) is 1 or more is marked: "Map 2 does not shrink: the picture will spread out instead of settling".
- **Handles on the canvas** (copies view, generation 1 shown while dragging): each map's copy of the starting box gets handles (built in M11c on the selected map's copy; a click selects).
  - Drag inside the box: move it (changes `e`, `f`).
  - Drag a corner: turn and resize it around its centre, keeping its shape.
  - Drag an edge's middle: stretch or squash it along that edge.
  - Buttons on the selected map: flip horizontally, flip vertically.
- While dragging, the generation shown on the bar redraws live (at most generation 6 during the drag, the full generation on release), so you see how moving one copy changes every level.
- Weights only change the points view and the final density, never the copies; the panel says so beside the weight column.
- **3D IFS**: the table edits all 13 numbers; handles act on the front view and leave the third row and column unchanged.

### Saving and history

- Cmd+S in the panel writes the rule to My rules. Unsaved changes show a dot on the tab; closing asks.
- Each edit that settles (300 ms after typing, or a handle released) is one Undo step.
- A view saved as `.par` or PNG embeds the edited rule as `lsys:` or `ifs:`, as it does today, so a saved picture always carries its rule.

## Build plan

Three pull requests, in order:

1. **M11a: the Step bar, L-systems and formulas.** Lift `Stepper` into a shared control; Step mode for L-systems (age, ghost, fixed frame, Trace) and for formulas.
2. **M11b: IFS steps.** Copies view (boxes as GPU lines), points view (CPU steps with arrows, hand-over to the GPU fill).
3. **M11c: the Rules panel.** L-system text editing, IFS map table and handles, My rules, Undo.

Estimate: about 1.6× of M9b in total (M11a about 0.45×, M11b about 0.45×, M11c about 0.7×). These are estimates, not measurements.

## Acceptance criteria

**M11a**
- [ ] Stepping Sapling from generation 0 to 5 matches `LSystem::draw` at each order (test), and back steps match forward steps
- [ ] Line ages: in Sapling every line from a new bud has age 0 and stems keep aging (unit test on a hand-worked generation 2); in the Koch snowflake every line has age 0
- [ ] With the default framing the frame does not change between generations (test)
- [ ] The last generation stops at `MAX_SEGMENTS`, with ⏵ disabled and its tooltip (test with a fast-growing rule)
- [ ] Golden images via `ff-cli`: Sapling at generation 3 with age colors and ghost; Dragon at generation 6; Mandelbrot at iterations 1, 2, 3 and 10
- [ ] Trace draws the first k lines in drawing order (GPU test, 64×64)
- [ ] Leaving Step mode keeps the generation as Order and the iteration count as Iterations, and one Undo restores the old value
- [ ] The probe still passes all its tests with the shared stepper
- [ ] Calmer motion: play jumps a whole step and pinning shows the last step (test)

**M11b**
- [ ] Copies generation k of the Sierpinski triangle has 3ᵏ boxes, each inside the starting box (test), and generation 8 of the fern covers the same pixels as the chaos-game density within a small tolerance at 256×256 (test)
- [ ] The box cap holds for 2, 3 and 4 maps (test)
- [ ] Points view: steps 1 to 20 match `Ifs::orbit` with the same seed, back steps are exact, a start point clicked far outside lands within one pixel of the shape in under 30 steps for the fern (test)
- [ ] Hand-over to the GPU fill gives the same picture as opening the IFS normally (golden comparison)
- [ ] Golden images: fern copies at generations 2, 4 and 8; Triangle copies at generation 5; fern points at 20 steps

**M11c**
- [ ] Edit a copy of every L-system and IFS in the Field guide's Try-its; the copy renders the same as the original (golden comparison)
- [ ] Typing an L-system error underlines the right place and keeps the last good drawing (test per error case in `lsys.rs`)
- [ ] Each handle changes only the numbers it should (move: `e`, `f`; corner: the 2×2 part as a rotation and uniform scale; edge: one direction), tested on the triangle's maps
- [ ] The "does not shrink" warning appears exactly when `stretch() >= 1` (test)
- [ ] Saved rules in My rules reload after a restart, show in the Library, and round-trip through a saved `.par`
- [ ] Files opened from outside My rules are never written (test)
- [ ] The panel's editor survives 10,000 random edits (fuzzer over the `.l` and `.ifs` grammars) without a panic
- [ ] Screenshots at 1280×800 and 2560×1600 of Sapling stepping, fern copies with handles, and fern points
- [ ] Privacy pass: My rules lives in the user's settings folder and nothing from it is written into the repository or its tests

## Owner decisions (2026-12-15)

1. **Option B**: Step mode for L-systems, IFS and formulas, plus the Rules panel.
2. **No new kinds of rules** (for example cellular automata) in M11.
3. **IFS copies start from the shape's outline box.**

## Non-goals

- New rule kinds (cellular automata, Life, rule 30), per the owner.
- Option C's extras: the rewrite strip showing the L-system's word, copy addresses on hover, Explain panel text for the current generation, Field guide Try-its that open in Step mode, a growth movie export. Each can be a later, separate change.
- Stepping attractors (Lorenz and the others): they are flows, not rewriting or copy rules.
- Filled IFS boxes; outlines only in v1.
- Editing formulas in the Rules panel; that is the formula editor's job.
