+++
title = "The Mandelbrot set"
line = "Every pixel is a number c, and the dark shape is every c for which the rule z² + c, started at 0 and repeated forever, never runs away."
kind = "type"
types = ["mandel"]
related = ["mandelbrot-julia", "julia", "higher-powers", "deep-zoom", "lambda"]
terms = ["Mandelbrot set", "orbit", "escape", "cardioid", "bulb", "minibrot"]
keywords = ["M-set", "Mandelbrot", "z^2 + c"]
tries = [
  { title = "The whole set", scene = "Mandelbrot", look = { mode = "log", palette = "Forge", density = 1.25, offset = 0.15 } },
  { title = "Seahorse valley", scene = "Seahorses", look = { mode = "log", palette = "Ice", density = 1.0 } },
  { title = "A small copy", scene = "Minibrot", look = { mode = "log", palette = "Forge", density = 1.5, auto_max_iter = true } },
]
links = [
  { title = "Mandelbrot set, Wikipedia", url = "https://en.wikipedia.org/wiki/Mandelbrot_set" },
  { title = "Mandelbrot set, Wolfram MathWorld", url = "https://mathworld.wolfram.com/MandelbrotSet.html" },
]
+++

## The rule

Every pixel stands for a number c. Start with z = 0 and apply one rule over and over: square z, then add c. For some values of c, z stays small forever. Those values make up the [[Mandelbrot set]], drawn in the inside color. For every other c, z sooner or later grows past 2, and from then on it runs off to infinity. The color counts how many steps that took.

The numbers are [[complex number|complex numbers]]: points of a plane, where left and right is the ordinary number line and up and down is a second, "imaginary" direction. That is why one rule makes a picture rather than a line.

### More

The values z takes (0, then c, then c² + c, and so on) are the [[orbit]] of 0. Two facts make the picture possible. Once z is farther than 2 from 0, it will [[escape]] for certain, so counting can stop there. And no c farther than 2 from 0 is in the set, so the whole set fits inside a circle of radius 2.

The large heart shape is the main [[cardioid]]: for c in it, the orbit settles down on a single point. Each round [[bulb]] attached to it holds the values of c whose orbits settle into a loop of one length, the bulb's [[period]]. On the edge, zooming in finds [[minibrot|small copies]] of the whole set, each with bulbs of its own.

### Math

M is the set of c for which the orbit of 0 under z ↦ z² + c stays bounded. If |z| > 2 and |z| ≥ |c|, then |z² + c| ≥ |z|² − |z| = |z|(|z| − 1) > |z|, so the orbit grows without bound: that is why 2 works as the [[bailout]] radius. M is closed and [[connected]] (Douady and Hubbard, 1982), and its boundary has [[fractal dimension|Hausdorff dimension]] 2 (Shishikura, 1998). The main cardioid is the set of c = λ/2 − λ²/4 with |λ| < 1, where λ is the [[multiplier]] of the attracting fixed point.

## What the parameters do

- **Start offset** (real and imaginary) moves where every orbit starts. With 0, the default, the picture is the true Mandelbrot set. Other values bend and tear it, because the orbit no longer starts at 0, the one point whose fate decides whether the matching [[Julia set]] is in one piece.
- **Max iterations** is how many steps to try before calling a point inside. Too few, and the edge looks fat and smooth; deep zooms need more.
- **Bailout** is how far z may go before it counts as escaped. It is compared with |z|², so the default 4 is a radius of 2, enough to decide the set. Larger values mostly change the colors outside, and make [[smooth coloring]] smoother.

## Where it came from

Robert Brooks and Peter Matelski defined the set and drew the first picture of it in 1978, as part of a study of Kleinian groups. Benoit Mandelbrot, at IBM's Thomas J. Watson Research Center, made his first pictures of it on 1 March 1980. Adrien Douady and John Hubbard then worked out many of its properties, proved that it is connected, and named it after Mandelbrot. The cover article of the August 1985 *Scientific American* brought the set, and the short program that draws it, to the public.

The questions behind it are older: Pierre Fatou and Gaston Julia studied rules like z² + c around 1918, without any way to draw the answers.

## In the real world

The set is pure mathematics, but its horizontal axis is not. Along the real line from −2 to 1/4, it matches the [[iteration|iterated]] logistic map, a simple model of a population that grows and runs out of food. The row of ever smaller bulbs along that line is the period-doubling route to [[chaos]]: each bulb is smaller than the one before by a ratio that tends to Feigenbaum's constant, about 4.669, the same for every rule with one quadratic hump.
