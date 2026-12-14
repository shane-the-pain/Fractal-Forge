# Fractal Forge: spec for smooth panning and zooming

Spec version 2026-12-14. Status: proposed, not built. This is an addendum to `SPEC.md` and adds milestone M8 after M7. The same ground rules apply (CLAUDE.md): one pull request per milestone, evidence in `docs/PROGRESS.md`, deviations in `docs/DECISIONS.md`.

## Why

`SPEC.md` ("Scheduling and progressive refinement") already says: *"On pan, the existing image is shifted and only exposed strips are rendered. On zoom, the old image is scaled as a placeholder."* That part was never built. Today:

- Every pan step (drag, two-finger scroll, arrow key) changes the view, so the canvas drops the image in progress and starts a new one from scratch (`canvas.rs`, `CanvasRenderer::prepare` and `start`).
- The image on screen is never moved with the pointer. While the new quarter-size preview is computing, the canvas shows the full layer as it was, at the old position. During a continuous drag a new job starts almost every frame, so the picture looks stuck, then jumps once the pointer pauses.
- At deep zoom each pan step also recomputes the reference orbit on the CPU (`DeepJob::retarget`; a stale orbit is finished first, then the new one starts), there is no preview, and new rows are painted over the old, unshifted picture, which looks torn for 1 to 2 s.

None of this is a lack of GPU speed. A full-HD `f32` frame takes about 5 ms. The fix is to reuse pixels already computed, which costs less work per pan step than today, not more.

## Goals

- While panning, the picture follows the pointer every frame at every depth, with no stall and no tearing.
- Only pixels that were never on screen are computed during a pan.
- While zooming, the old picture is scaled as a stand-in until the new one arrives.
- A pan or zoom never gives a different final image than rendering that view from scratch.

### Non-goals

- Supersampled refinement while idle (separate item in `SPEC.md`).
- Reusing pixels across a zoom. A zoomed view samples different points, so it is recomputed. Only the placeholder is reused.
- Drawn types (L-systems, IFS, attractors). They redraw as today, because their density coloring is scaled to the whole image.

## Design

### 1. Shift the image on pan (M8a)

The canvas keeps a **pan offset in whole pixels** between the image in the render target and the view on screen.

1. **Whole-pixel pans while moving.** Pointer, trackpad and key pans are added up in physical pixels. The document's centre moves only by whole pixels. The fractional rest is carried into the next event, so the image never resamples and pixels stay exact. When the pointer stops, nothing is lost: the total distance is the same.
2. **Shift on the GPU.** A small compute pass copies the record buffer (16 bytes a pixel) into a second buffer of the same capacity, moved by `(dx, dy)`, and then the two swap (ping-pong). A buffer cannot copy onto itself where the regions overlap. The color output is shifted the same way, or recolored from the shifted records, whichever measures faster. 2560×1600 records are 65 MB, and one shifted copy costs well under a millisecond on the M1/M2 GPU.
3. **Render only the exposed strips.** After a shift of `(dx, dy)`, at most two strips are new: a band of `|dy|` rows and a band of `|dx|` columns. They go into the existing batch scheduler (`BatchSizer`, about 8 ms of GPU work a frame), nearest the pointer first. The `Band` type gains a column range next to its row range, because column strips are new. For distance-estimation coloring, each strip is colored together with the one row or column next to it, as bands are colored today.
4. **Jobs are not thrown away.** A pan in the middle of a render shifts the rows already done, along with the record of which rows are done. Work still to do moves with it, and the exposed strips are added. A render is restarted only when something other than the centre changes (magnification, rotation, formula, parameters, size).
5. **Rotated and skewed views** work unchanged. The shift happens in screen pixels, and `LocalFrame::pan` already maps screen pixels to the plane for any frame.

### 2. Scaled placeholder on zoom (M8a)

On a zoom (wheel, pinch, click, box, keys) the last finished image is drawn scaled and moved, so the point under the pointer stays put, until the new preview covers it. This is drawing only: egui paints the old texture with a different UV rectangle. A chain of zooms composes into one transform from the last finished image. Areas the old image does not cover (zooming out) stay black until the preview arrives.

### 3. Overscan: render a margin around the visible image (M8a, Shane's suggestion)

The render target is made larger than the canvas by a margin `m` on every side. The margin is computed after the visible image, so the start of a drag shows pixels that are already there instead of an empty strip.

**Cost.** Extra pixels are `((W + 2m)(H + 2m) − W·H) / (W·H)`. For the MacBook Air's canvas (about 2560×1500 physical pixels):

| Margin each side | Extra pixels | `f32` time added (default view) | Deep time added (1 to 2 s image) |
|---|---|---|---|
| 64 px | about 14% | about 1 ms | 0.15 to 0.3 s |
| 128 px | about 29% | 2 to 3 ms | 0.3 to 0.6 s |
| 10% of each side | about 44% | about 4 ms | 0.45 to 0.9 s |

**Rules that keep it cheap:**

- **Visible first, margin last.** The margin is scheduled only after the visible image is complete, and as the lowest-priority work. It never delays the first sharp picture. If a pan starts before the margin is done, the done part is used and the rest is rendered as exposed strips.
- **Default margin 128 px** (in physical pixels), about one quick flick of a trackpad. A setting allows 0 (off), 64, 128 or 256. Exports and `ff-cli` never overscan.
- **Deep zoom:** the margin is worth more there, because each new strip is slow. The margin pixels are farther from the reference point, so `deep::max_dc` (and the approximation table's radius) is computed over the margin's corners, not the canvas's. Glitch detection covers margin pixels like any others. On a battery-powered Mac the deep margin can be turned off separately (`overscan_deep`), because it adds 15 to 30% to every deep image.
- **Memory:** the target grows with the margin (about 29% at 128 px), well inside the existing 256-pixel capacity rounding and GPU limits. `fit_size` counts the margin.

**Verdict:** worth doing as part of M8a, but only together with section 1. On its own, overscan just delays the moment the image goes stale by `m` pixels. Combined with shifting, it makes the first part of every drag instant, which is where today's lag is most noticeable.

### 4. Deep zoom: keep the reference orbit while panning (M8b)

Perturbation computes every pixel as a small difference from one reference orbit. The code already supports pixels that are offset from the reference (`PerturbParams::offset`, used for glitch correction). So:

1. **A pan does not compute a new reference.** It moves `params.offset` by the pan (at full precision, as `FeComplex`) and renders the exposed strips against the same reference orbit and table. That removes the CPU step from every pan.
2. **The table radius is kept valid.** The approximation table is built for a radius (`max_dc`). When a pan takes pixels beyond it, the table is rebuilt on the worker thread from the existing orbit (no new orbit). It is cheap compared with the orbit, and was part of the 74 ms "orbit and tables" at 1e-100. Until it arrives, strips render with the old table capped to its valid levels.
3. **Re-centre after the pan.** Once the offset exceeds about one canvas diagonal, or the pointer has been still for 400 ms with the offset beyond half a diagonal, a new reference is computed at the view's centre in the background. The image switches over when it is ready, without a visible change (both results agree within the existing tolerance). Glitch correction runs as today if any pixels are flagged.
4. **A quarter-size deep preview.** A new deep image (after a zoom, or a type change) renders a quarter-size perturbation preview first, like `f32` images do now, so the scaled placeholder (section 2) is replaced within a few frames instead of after 1 to 2 s.

## Acceptance criteria

**M8a: shift, placeholder, overscan**

- [ ] Panning the default view and Seahorse Valley (20,000 iterations) at 2560×1600: the picture moves with the pointer on every frame. Test: a scripted drag via the app harness, 60 frames of 1 to 40 px moves, asserting the drawn image matches the shifted previous image plus new strips on each frame; CI timing on the M1 runner, p95 frame under 16.7 ms.
- [ ] After any sequence of pans, the finished image matches a from-scratch render of the same view pixel for pixel (`f32`), and within the M4 tolerance (perturbation). Test: random pan sequences, including mid-render pans, rotated and skewed frames, and distance-estimation coloring.
- [ ] During a pan only exposed pixels are computed. Test: dispatch counter (`iterate_dispatches` or a new pixel counter) equals the exposed area.
- [ ] With the default 128 px overscan, a drag of up to 128 px right after the image finishes needs no new pixels. The visible image finishes no later than without overscan (CI benchmark: time to visible image unchanged within 5%).
- [ ] Zooming shows the scaled previous image in the frame of the zoom, with no black frame. Test: harness screenshot after a wheel zoom, before the preview lands.
- [ ] Drawn types and exports are unchanged (existing golden tests pass).

**M8b: deep panning**

- [ ] At `MinibrotE100` (1e-100, 1920×1080): a 60-frame scripted drag computes no new reference orbit until it ends, and the picture moves every frame (p95 frame under 16.7 ms on the M1 runner, with strips arriving within 250 ms of being exposed).
- [ ] After the pan and the background re-centre, the image matches a from-scratch render within 1 iteration on 99.9% of pixels, with no remaining glitched pixels.
- [ ] A deep zoom shows a perturbation preview within 100 ms of the zoom on the M1 runner (MinibrotE100).
- [ ] Deep overscan on and off both pass the above. Its cost per image is reported in PROGRESS.md.

## Risks

- **Coloring that depends on the whole image.** Any coloring mode normalized over the image (as drawn types are) would change as strips arrive. Today only drawn types do this, and they are out of scope. A new global mode must opt out of shifting.
- **Color cycling during a pan** works unchanged, because cycling recolors records.
- **Old reference far from new pixels** can cause more glitches. Re-centring (section 4.3) and the existing glitch correction bound it. The acceptance tests measure it.
- **Retina sizes.** All numbers here are in physical pixels; the MacBook's canvas is about 1.8 times 1080p.

## Effort

- M8a: one pull request, medium (shift pass, column bands, job bookkeeping, placeholder drawing, overscan scheduling, harness tests).
- M8b: one pull request, medium, mostly in `canvas.rs` (`DeepJob`) and `ff-core::deep`, plus the deep preview.
