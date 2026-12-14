+++
title = "Burning Ship"
line = "The Mandelbrot rule with a fold: make both parts of z positive before squaring, and the set turns angular, with a ship in flames on its left."
kind = "type"
types = ["burningship"]
related = ["mandelbrot", "attractors", "higher-powers"]
terms = ["orbit", "escape", "complex number", "Mandelbrot set"]
keywords = ["ship", "burning", "abs", "Michelitsch", "Rössler", "absolute value"]
tries = [
  { title = "The whole ship", scene = "Ship", look = { mode = "log", palette = "Ember", density = 0.6 } },
  { title = "The ship in flames", scene = "ShipInFlames", look = { mode = "log", palette = "Ember", density = 0.6 } },
  { title = "Along the waterline", scene = "Waterline", look = { mode = "log", palette = "Ice", density = 0.6 } },
]
links = [
  { title = "Burning Ship Fractal, Wolfram MathWorld", url = "https://mathworld.wolfram.com/BurningShipFractal.html" },
]
+++

## The rule

As for the Mandelbrot set, every pixel is a number c and z starts at 0. But before squaring, the rule makes both parts of z positive: x + iy becomes |x| + i|y|. Then it squares and adds c as usual.

That one change folds the plane at every step. The picture loses the Mandelbrot set's round bulbs and grows hard, angular shapes instead: hulls, masts and rigging. The best known is the "burning ship" itself, a small shape on the left whose masts seem to go up in flames.

Fractal Forge draws the set with the imaginary axis flipped, as Burning Ship pictures usually are, so the ship sails upright.

### More

Squaring a complex number doubles its angle. After the fold, z lies in the upper right quarter of the plane, at an angle between 0 and 90 degrees, so its square lies in the upper half, with an imaginary part that is never negative. Every step pushes the orbit the same way, which is why, unlike the Mandelbrot set, the picture is not the same upside down.

The fold also breaks the smoothness that the theory of the Mandelbrot set relies on, so results such as "the set is in one piece" or the link with Julia sets do not carry over.

### Math

With z = x + iy and c = a + ib, one step is x ← x² − y² + a and y ← 2|xy| + b, starting from z = 0. Where xy > 0 the folded square is z², and where xy < 0 it is the square of the conjugate of z, so the map is not complex-analytic. Michelitsch and Rössler called the matching pictures with c fixed "quasi-Julia sets".

## What the parameters do

- **Start offset** (real and imaginary) moves where each orbit starts. 0 gives the classic ship.
- **Max iterations** is how many steps to try before calling a point inside; the masts and flames need a few hundred.
- **Bailout** works as for the Mandelbrot set.

## Where it came from

Michael Michelitsch and Otto E. Rössler described the set in 1992, in "The 'Burning Ship' and Its Quasi-Julia Sets" (*Computers & Graphics* 16, pages 435–438). The name comes from its ship-like look when it is drawn the conventional way up.

Rössler is the same scientist whose 1976 attractor is on the Strange attractors page: he worked in theoretical biochemistry and chaos theory at the University of Tübingen.

## In the real world

The Burning Ship has no known use outside mathematics and art: it is drawn for its looks, which are unlike anything in the Mandelbrot set. Its co-author's other famous rule did find one. The Rössler attractor, first a purely theoretical example of chaos, later proved useful for modelling chemical reactions (see Strange attractors).
