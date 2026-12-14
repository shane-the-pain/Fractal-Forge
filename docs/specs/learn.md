# Fractal Forge: spec for learning features

Spec version 2026-12-14. Status: proposed, not built. This is an addendum to `SPEC.md` and adds milestone M9 after M8 (smoother navigation, specced separately). The same ground rules apply (CLAUDE.md): one pull request per milestone part, evidence in `docs/PROGRESS.md`, deviations in `docs/DECISIONS.md`, original content only.

## Overview

Fractal Forge should teach, not just draw. A curious user looking at a Julia set should be able to ask "what exactly is this?" and get an answer about *this* image: which point it belongs to, why it is in one piece or shattered into dust, what the colors count. Someone browsing the Library should find the story behind each fractal: who found it, what the formula does, where the same idea shows up in the real world.

Static help pages are the weakest way to do that, because they answer questions nobody is asking at that moment. This spec describes seven ideas, rates each by value and effort, and recommends four of them as milestone M9, built mostly on pieces that already exist (the Notes panel's rich text and live values, the demo player, the Orbits overlay, the Julia preview and the CPU formula interpreter).

### Goals

- Every view can explain itself, in plain words first and real math on request.
- Explanations are about the image on screen, computed from it, never generic text that may be wrong for it.
- Learning happens by doing: the user moves a point, steps an orbit, changes a parameter, and sees the result.
- All content is original, fact-checked, and stored as data that can be edited and tested without code.

### Non-goals

- A full mathematics course or textbook.
- Online content, accounts, progress sync or telemetry. Everything ships in the app and works offline; "Further reading" links open in the browser only when clicked.
- Localization (content is kept in files so it can be added later, as in the demo format).

## Audience and voice

The default reader is a curious adult or teenager who knows what a square and a graph are and nothing about complex numbers. Every explanation has up to three depths, switchable per panel and remembered in settings:

| Depth | Reads like | Example (Julia set, c inside the period-3 bulb) |
| --- | --- | --- |
| **Plain** (default) | A museum label | "This shape belongs to one point of the Mandelbrot set. That point sits in a bulb where every orbit settles into a loop of 3, so this Julia set is one connected piece, with three arms meeting at every pinch." |
| **More** | A good popular-science book | Adds: what "orbit" means, how the color counts escape steps, why connectedness is decided by the orbit of 0 |
| **Math** | Lecture notes | Adds: z ↦ z² + c, the critical point, the attracting 3-cycle and its multiplier, the Fatou–Julia dichotomy, the bulb's internal angle p/q |

Rules for writing: short sentences, no unexplained jargon (every technical term is a glossary link), numbers shown with their meaning ("about 10^12, a trillion times"), and no claim the engine cannot back up for the current view (see "Honesty rule").

## The ideas

| # | Idea | What the user gets | Effort | Value | Reuses | Recommended |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | **"What am I looking at?" panel** | A dockable Explain panel that describes the current view and updates as you move: type, formula, what the point or parameters mean, how deep you are, why it looks the way it does | M | Very high | Notes panel rich text, `LiveValues`, key chips | **Yes, M9a** |
| 2 | **Point probe and orbit stepper** | Click any point: see its orbit drawn step by step, its escape count, whether it settles into a cycle, and why it got its color | M | Very high | Orbits overlay, CPU interpreter | **Yes, M9b** |
| 3 | **Field guide** (fractal encyclopedia) | One page per fractal type and family: history, the formula in plain words, what each parameter does, real-world uses, related types, "Try it" buttons that load example views | M to L (mostly writing) | High | Library, `.par` scenes, rich text | **Yes, M9c** |
| 4 | **Lessons** (interactive) | Short hands-on lessons (5 to 10 min) that run on the live app: "Iterating a function", "Mandelbrot and Julia: one family", "Chaos makes ferns" | M (engine small, writing large) | High | Demo player, `until` events, coach marks, Notes | **Yes, M9d** |
| 5 | Math overlays | Toggleable drawing aids: axes with labels, unit circle, escape radius, the main cardioid and labeled bulbs (with their periods), the Julia constant marked on the Mandelbrot set | S to M | Medium | Canvas overlay layer | Fold the cardioid/bulb and axis overlays into M9a and M9b; rest later |
| 6 | Formula explainer | In the formula editor, hover a line for a plain reading ("square z, then add c"); step the formula for one pixel and watch each variable change | M | Medium (for formula writers) | CPU interpreter, `.frm` parser spans | Later (M10 candidate) |
| 7 | Challenges | Small goals checked by the engine: "Find a Julia set that is dust", "Find a period-5 bulb", "Reach 10^20 without leaving the boundary" | S once 1 and 2 exist | Medium, fun | Facts engine (M9a), demo events | Later; a few can appear as the last step of lessons |

Recommendation: build 1 to 4 as M9a to M9d, in that order. Idea 1 creates the "facts engine" that 2, 4 and 7 all need, so it comes first and pays off at once. Ideas 5 to 7 are cheap later because they reuse it.

## M9a: the Explain panel ("What am I looking at?")

A new dockable panel, **Explain**, in the right dock next to the Inspector (toggle: View > Explain, Cmd/Ctrl+Shift+I for "info" (Cmd+Shift+E is already Export), and a toolbar lightbulb button; Fractint had no equivalent, so no classic key is added). It is open by default when the app starts, with a "Don't show this on opening" checkbox (owner decision 2). It has three parts, top to bottom:

1. **This view**: two to five short paragraphs about what is on screen now, at the chosen depth.
2. **Facts**: a compact list of computed values with one-line meanings (see table below), each with a glossary link.
3. **Go further**: links into the Field guide page for this type, a relevant Lesson, and "Probe a point" (M9b).

The text updates when the view settles (the same 400 ms rule History uses), cross-fading like the Notes panel, never on every frame. Hovering the Julia preview or the canvas does not change it; it explains the document, not the cursor (the probe does the cursor).

### The facts engine

A pure, tested module, `ff-core::explain`, computes a `Facts` value from a document's type, parameters and view. The panel text is chosen and filled from those facts. Facts are computed on the CPU in a worker; each has a time budget (50 ms total) and is left out if it cannot be decided in time.

| Fact | Applies to | How it is computed | Example text it enables |
| --- | --- | --- | --- |
| `family`, `form` | all | Built-in type table (`BUILTIN_TYPES`): Mandelbrot form, Julia form, Newton, drawn type | "This is a parameter-plane picture: every pixel is a different c." |
| `formula_plain` | built-ins | From the Field guide entry for the type | "Square z and add c, over and over." |
| `scale` | all | Magnification, view width, and a size analogy table | "The screen is 10^-9 of the full set's width: if the whole set were as wide as the Earth, this view would be about 1 cm across." |
| `precision` | escape-time | Renderer's mode | "Ordinary 64-bit numbers ran out at about 10^15; this view uses perturbation." |
| `c` and `c_in_set` | Julia form of a unicritical type (z^d + c) | Iterate the critical point (0) up to a bound | "c is inside the Mandelbrot set, so this Julia set is connected." or "...outside, so it is a cloud of dust." |
| `c_period`, `c_multiplier` | same, when `c_in_set` | Detect an attracting cycle of the critical orbit; multiplier from the cycle | "Orbits settle into a loop of 3 points." |
| `c_component` | quadratic `julia`/`mandel` | Main cardioid test (closed form), period-2 disk, otherwise "a bulb of period n"; for primary bulbs, the internal angle p/q from the cardioid's fixed-point multiplier | "c sits in the 1/3 bulb, attached to the main cardioid; that is why this Julia set has three arms at every junction." |
| `c_boundary` | same | Distance estimate of c to the set's boundary versus the view; preperiodic critical orbit detection (a Misiurewicz point, such as c = i) | "c is on the edge of the set, where Julia sets become thin, branching trees (dendrites)." |
| `center_in_set`, `center_period` | Mandelbrot form | Same computations at the view center | "The middle of the screen is inside a minibrot of period 37." |
| `roots` | Newton types | Roots of the polynomial from the type's parameters | "Each color is one of the 3 roots of z^3 − 1; the boundaries are where Newton's method can't decide." |
| `drawn` | L-system, IFS, attractor | Rule count, map count and contraction factors, attractor parameters | "Four affine maps; each shrinks the picture by about 0.85, so the fern is made of smaller ferns." |
| `coloring` | all | Inside and outside coloring modes | "Colors count how many steps a point took to escape; black points never escaped within 1,000 steps." |

**Honesty rule.** A fact is only stated where the mathematics behind it holds for the current type. The Mandelbrot/Julia connectedness statement is true for unicritical polynomials (z^d + c), so it is stated for `mandel`, `julia`, `mandel4`, `julia4` and formulas the IR recognizes as that shape, and not for, say, `lambda` or a user formula; those get general text ("this is the Julia-form partner of ..."). Every fact also records how sure it is: decided (a cycle was found), likely (bounded after N steps, said as "appears to be inside"), or unknown (left out). The text never turns "likely" into "is".

### Content format

Explanations live in `crates/ff-formats/learn/explain.toml` (compiled in like the demos). Each block has a condition on facts, a depth, and text in the Notes panel's light markdown, with fact values in braces and glossary links as `[[term]]`:

```toml
[[explain]]
id = "julia-connected-bulb"
when = { form = "julia", unicritical = true, c_in_set = "decided", c_component = "bulb" }
plain = """
This shape belongs to the point c = {c} of the Mandelbrot set.
That point sits in a bulb where every [[orbit]] settles into a loop of {c_period},
so this [[Julia set]] is one connected piece.
"""
more = "..."
math = "..."
```

The panel shows every block whose `when` matches, ordered by a `priority`, at most five. `ff-formats` validates the file like a demo: unknown facts, unknown glossary terms and unknown `{values}` are errors with line and column, and a unit test checks the bundled file.

### Glossary

`crates/ff-formats/learn/glossary.toml`: one entry per term (orbit, iteration, complex number, Julia set, Mandelbrot set, connected, Cantor dust, dendrite, bulb, cardioid, period, minibrot, escape radius, perturbation, self-similarity, fractal dimension, attractor, chaos game, L-system...), each with a one-line definition, a longer one, and optionally a "See it" view. A `[[term]]` link anywhere (Explain, Notes, Field guide, Lessons) shows the short definition on hover and opens the long one on click. The Notes panel and demo text gain the same `[[term]]` syntax, so the Showcase notes can link to it too.

### Overlays added in M9a

- **Where c lives.** When viewing a Julia-form type with a Mandelbrot partner, a small inset (reusing the Julia preview's renderer in reverse: a 192×192 Mandelbrot set) shows the set with c marked. Dragging the marker moves c live; that is the most direct way to see "every point has its own Julia set".
- **Labels for the parts of the set.** An optional overlay on Mandelbrot-form views outlines the main cardioid and the primary bulbs and labels each with its period (computed, not drawn from a picture), fading out once zoomed past 10^3.

### M9a acceptance

- [ ] Facts engine unit tests with known points: c = −1 is in the period-2 disk; c ≈ −0.1226 + 0.7449i is in the period-3 (1/3) bulb; c = i is a Misiurewicz point on the boundary (preperiodic critical orbit); c = 0.3 is outside, so its Julia set is dust; c = −1.7549 (near the real-axis period-3 minibrot) reports period 3; the center of the default view is in the main cardioid
- [ ] The honesty rule is tested: for every built-in type, every block the panel would show has its `when` facts decided for that type (no connectedness claims for non-unicritical types)
- [ ] `explain.toml` and `glossary.toml` validate (`learn::tests::bundled_content_validates`); a broken fixture gives located errors; both files get fuzz targets
- [ ] The panel updates within 500 ms of the view settling and costs the canvas no frames (frame-time test while panning, as M5's UI test)
- [ ] The panel opens on start by default; ticking "Don't show this on opening" keeps it closed on the next start, and the Settings option reopens it (settings round-trip test)
- [ ] Screenshots of the panel at all three depths for a Mandelbrot, Julia, Newton and IFS view (`docs/screenshots/m9-explain-*.png`)
- [ ] Content review: every statement in the bundled blocks is checked against a cited source in `docs/learn-sources.md` (see Content)

## M9b: point probe and orbit stepper

A **Probe** tool joins the zoom tools in the toolbar (shortcut P; the classic `o` Orbits toggle keeps working as now). Clicking a point pins a probe there; the Explain panel gains a "This point" section and the canvas shows the orbit.

- **Orbit stepper.** Under the orbit overlay (already built in M6), a small control: step back, play/pause, step forward, speed, and a step counter "z₇ = 0.31 − 1.02i, |z| = 1.07". Each step draws the next point with a short animated arrow. A faint circle shows the escape radius; when the orbit crosses it, the stepper says "escaped after 23 steps, so this pixel gets color 23 of the palette", and the matching palette entry flashes in the Palette tab (no flashing on the canvas, per the photosensitivity rule).
- **Why this color.** One sentence that follows the coloring mode: iteration count, smooth iteration, distance estimate, or the inside mode (for example, "inside: colored by the orbit's closest approach to 0 (bof60)").
- **Cycles.** If the orbit settles, the stepper highlights the cycle and says its length. In a Julia view, the probe shows the attracting cycle the whole interior falls into.
- **Two planes side by side.** On a Mandelbrot view, the probe offers "Show this point's Julia set": the Julia preview pins to the probe's c and draws the same critical orbit inside the Julia set, which is the clearest picture of why the two sets are linked.
- **Formula types.** For user formulas, the probe runs the CPU interpreter and shows each formula variable per step in a small table (this is the first half of idea 6, at no extra cost).
- **Deep views.** Past `f64` the probe uses the reference-orbit machinery (`ff-core::deep`) to compute the orbit at full precision; the stepper shows magnitudes in floatexp notation.

### M9b acceptance

- [ ] Probe orbits match the CPU interpreter step for step for every built-in escape-time type (unit test), and match the rendered pixel's iteration count within 1 on 99.9% of a 64×64 grid
- [ ] Cycle detection reports period 1, 2 and 3 for points in the cardioid, period-2 disk and 1/3 bulb
- [ ] The stepper works at a 10^30 view (orbit from the deep path, test against the bignum reference)
- [ ] Reachable by mouse and keyboard (M5's rule); screenshot `docs/screenshots/m9-probe.png`

## M9c: the Field guide

A browsable window (Help > Field guide, and an "About this type" link on every Library entry and in the Inspector's type field) with one page per fractal type or family, plus a few topic pages. Each page has a fixed outline so the content is consistent and reviewable:

1. **In one line** (shown as the Library tooltip too).
2. **The rule**: the formula in plain words, then in notation at More/Math depth; for formula-based types the `.frm` source with each line annotated.
3. **What the parameters do**: p1 to p5 and fn1 to fn4, each with a "Try it" scrubber that changes the live view.
4. **Where it came from**: a short, sourced history (who, when, what they were trying to do).
5. **In the real world**: uses and look-alikes, sourced (for example: Newton's method is how calculators and solvers find roots; L-systems model plant growth and are used to generate trees in films and games; iterated function systems underlie fractal image compression; strange attractors came out of weather modelling; fractal antennas use self-similar shapes to receive many frequencies).
6. **See also**: related types and glossary terms.
7. **Try it**: two to four buttons that load original example views (bundled `.par` scenes) into the document, pushed to History.

Planned pages (first release): Mandelbrot and Julia (one family page plus a page each), higher powers (z^4 and friends), Burning Ship, Lambda and the logistic map, Newton and complex basins, Phoenix, Magnet, fn-based types, Barnsley types, Spider, Tetrate, Manowar, user formulas (how `.frm` works), L-systems, IFS and the chaos game, strange attractors (Lorenz, Rössler, Hénon, Pickover, KAM torus, Popcorn), plus topic pages: complex numbers in five minutes, iteration, self-similarity and fractal dimension, deep zoom and why computers run out of digits, color and palettes, Fractint and its history.

Pages are files in `crates/ff-formats/learn/guide/*.md` with a small TOML header (type names covered, related pages, example scenes). Formula types loaded from a user's own `.frm` file get an automatic page built from their source and the formula's comment block, with the annotations the explainer can make.

### M9c acceptance

- [ ] Every built-in type in `BUILTIN_TYPES` and every drawn type links to a Field guide page (test)
- [ ] Every "Try it" scene loads and renders (golden stills via `ff-cli`, like the demo stills)
- [ ] Every history and real-world claim has a source in `docs/learn-sources.md`; content review recorded in PROGRESS.md
- [ ] Search in the Library also finds Field guide pages

## M9d: Lessons

Lessons are demos (`kind = "lesson"`) run by the existing player: coach marks, `until` conditions met by doing, Show me, Next, Esc to leave with everything restored. Three additions make them teach rather than tour:

- **Notes on the side**: lesson steps use the Notes panel (open by default for lessons) for the explanation, and the coach mark for the instruction ("Drag the marker into the big bulb on the left").
- **Fact conditions**: `until` can wait on facts from M9a, for example `until = { fact = "c_in_set", is = false }` ("move c outside the set and watch the Julia set fall apart") or `{ fact = "c_period", is = 3 }`.
- **Check yourself**: an optional step type with a question and two to four answers, where the right answer is checked against facts when possible ("Will this Julia set be connected?" answered before the view reveals it). No scores are stored; it is a nudge, not a test. Questions can be turned off (owner decision 4).

First lessons (each 5 to 10 minutes, original content):

1. **Iterating a function**: one point, one rule, repeat; watching orbits escape or stay (uses the probe).
2. **Mandelbrot and Julia: one family**: the c marker, connected versus dust, bulbs and periods; ends with the challenge "find a Julia set with five arms".
3. **Zooming forever**: self-similarity, minibrots, why numbers run out and how the engine keeps going.
4. **Newton's method**: root finding, basins of attraction, why the boundaries are fractal.
5. **Chaos makes ferns**: the chaos game, building the Barnsley fern map by map.
6. **Rules that grow**: L-systems from one rewriting rule to a plant.

A Help > Learn hub lists lessons with their length and a tick for ones finished (stored in settings only).

### M9d acceptance

- [ ] Every lesson's steps are met by a simulated user action and by Show me (as M7b's tour tests)
- [ ] Fact conditions are unit tested with synthetic views
- [ ] With "Questions in lessons" off, every lesson plays through with its question steps skipped (test per lesson)
- [ ] Every anchor resolves at 1280×800 and 2560×1600 (screenshots)
- [ ] Owner check: someone new to fractals finishes lesson 2 and can explain in one sentence why some Julia sets are connected (hallway test, recorded in PROGRESS.md)

## Content: originality and accuracy

- All text is written for this project. Fractint's help text, Iterated Dynamics' documentation, Wikipedia and other sources may be *read* to check facts but are not copied or closely paraphrased. Example views are original; classic public mathematics (the Barnsley fern's coefficients, the Lorenz equations' standard parameters) is fine and labeled as such.
- `docs/learn-sources.md` lists the sources each history or real-world claim was checked against (books, papers, reputable sites), by page and claim. "Further reading" links in the app come from this list.
- Math claims that the app computes (periods, connectedness, roots) are tested, not just reviewed.
- Each milestone part ends with a content review (by an agent with a fresh context, then the owner), recorded in PROGRESS.md. The same privacy pass as for code applies.

## Architecture

| Piece | Crate | Notes |
| --- | --- | --- |
| Facts engine (`explain`) | `ff-core` | Pure functions of type, parameters and view; CPU only; tested with known points |
| Content readers: explain blocks, glossary, guide pages, lesson additions to the demo format | `ff-formats` (`learn/`) | Validation with located errors; fuzz targets; compiled in with `include_str!` |
| Explain panel, glossary popups, Field guide window, Learn hub | `ff-app` (`learn/` module) | Reuses `demo::rich` for text, key chips and live values; facts computed on a worker thread |
| Probe tool and orbit stepper | `ff-app` and `ff-core` | Extends the M6 orbit overlay; deep orbits from `ff-core::deep` |
| "Where c lives" inset and part labels | `ff-app` | Inset reuses the Julia preview renderer; labels are computed geometry |
| `ff-cli learn --check` | `ff-cli` | Validates all learning content for CI; `ff-cli explain <file.par> <entry>` prints the facts and chosen text, for testing and review |

No new dependencies are needed.

## Relationship to other work

- **Demos (M7)**: Lessons are a third demo kind; the Notes panel and rich text are shared and gain `[[term]]` links. The Showcase notes can link into the Field guide.
- **Smoother panning** (specced in a separate thread): independent; the Explain panel's 400 ms settle rule works with any panning scheme.

## Risks

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Wrong statements about the image | Teaches errors, loses trust | Honesty rule, facts with certainty levels, tested facts, sourced content review |
| Writing volume (about 30 guide pages, 6 lessons, 100+ explain blocks) | Slow to finish | Fixed page outline; ship M9a with the Mandelbrot family complete and others at "Plain" depth first |
| Panel clutter on small screens | Canvas squeezed | Explain is a dock tab the user can close for good ("Don't show this on opening"); overlays like the Notes panel at narrow widths |
| Facts too slow at deep zoom | Panel lags | 50 ms budget per update, worker thread, facts left out rather than late |

## Owner decisions (2026-12-14)

1. Build ideas 1 to 4 as M9a to M9d; ideas 5 to 7 stay for later.
2. The Explain panel is open by default every time the app starts. The panel has a "Don't show this on opening" checkbox at its foot; ticking it stores `explain_on_open = false` in settings, after which the panel starts closed (View > Explain still opens it, and Settings has the same option to turn it back on).
3. Default depth is Plain (the simplest of the three levels), switchable in the panel.
4. "Check yourself" questions in lessons can be turned on and off: a setting, "Questions in lessons" (on by default), and the same toggle on the Learn hub. When off, question steps are skipped and the lesson goes straight to the reveal.
5. Links to outside references where they help (added during M9a): Explain blocks and glossary entries carry "Read more" links to trusted sources (Wikipedia, Wolfram MathWorld, the Yale *Fractal Geometry* pages, papers on arXiv). Links are https only and each must be listed in `docs/learn-sources.md` (a test enforces both); they open in the system browser. The Field guide (M9c) and lessons (M9d) use the same rule.
