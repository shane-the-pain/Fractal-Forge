+++
title = "Higher powers"
line = "Raise z to a power other than 2: zᵈ + c makes sets with d − 1 arms around the centre, and powers that are not whole numbers leave seams."
kind = "type"
types = ["mandel4", "julia4", "manzpower", "julzpower", "manzzpwr", "julzzpwr", "marksmandel", "marksjulia", "cmplxmarksmand", "cmplxmarksjul"]
related = ["mandelbrot", "julia", "mandelbrot-julia", "complex-numbers", "function-types"]
terms = ["Mandelbrot set", "Julia set", "critical point", "connected", "complex number"]
keywords = ["Multibrot", "z^4", "z^3", "power", "exponent", "Marks", "Pickover", "Peterson"]
tries = [
  { title = "z to the fourth", scene = "Quartic", look = { mode = "log", palette = "Forge", density = 0.6 } },
  { title = "z cubed", scene = "Cubic", look = { mode = "log", palette = "Ice", density = 0.6 } },
  { title = "A power of 2.5, and its seam", scene = "Seam", look = { mode = "log", palette = "Forge", density = 0.6 } },
  { title = "A Julia set of z to the fourth", scene = "QuarticJulia", look = { mode = "log", palette = "Ember", density = 0.6 } },
]
links = [
  { title = "Multibrot set, Wikipedia", url = "https://en.wikipedia.org/wiki/Multibrot_set" },
]
+++

## The rule

These types change the power in the Mandelbrot and Julia rules. **Mandelbrot z^4** squares twice, using z⁴ + c instead of z² + c. **Mandelbrot z^p** lets you set the power p to any number, a fraction or even a complex number. The rest works as before: each pixel is c (or the start, in the Julia forms), and the color counts the steps before z runs away.

The power shows up as symmetry. The set for z³ + c looks the same after half a turn, the set for z⁴ + c after a third of a turn, and in general the set for zᵈ + c after a (d − 1)-th of a turn, with d − 1 arms around its centre. For d = 2 that is a single arm: the Mandelbrot set has no turning symmetry, only a mirror line.

The **z^z + z^n** types add z raised to its own power. The **Marks** types multiply z² by a power of the pixel: with the default exponent 1 they are exactly the Mandelbrot and Julia sets, and larger exponents bend them out of shape.

### More

The symmetry comes from turning. If you turn the picture by a (d − 1)-th of a full turn, every orbit of 0 turns with it and keeps its size, so a point is in the set exactly when its turned partner is. The Math section has the one-line reason.

For powers that are not whole numbers, zᵖ is worked out as e raised to p times the logarithm of z, and the logarithm has to jump somewhere: by convention it jumps where z crosses the negative half of the real line. The rule jumps there too, and the picture shows seams, lines where the pattern does not join up. They belong to the rule as written, not to the drawing.

Every zᵈ + c has 0 as its one [[critical point]], so the link between the set and its Julia sets is the same as for z² + c: c inside the set gives a [[connected]] Julia set, c outside gives dust.

### Math

For a whole number d ≥ 2, the Multibrot set M_d is the set of c for which the orbit of 0 under zᵈ + c stays bounded. Let ω be a (d − 1)-th root of 1. Then ω(zᵈ + c) = (ωz)ᵈ + ωc, because ωᵈ = ω, so turning by ω carries the orbit of 0 for c onto the orbit of 0 for ωc: M_d is unchanged by a turn of 2π/(d − 1). For other p the type uses zᵖ = exp(p Log z) with the principal logarithm, which jumps across the negative real axis.

## What the parameters do

- **Start offset** (Mandelbrot forms) moves where each orbit starts. 0 gives the true set.
- **Parameter** (Julia forms) is the constant c.
- **Exponent** (z^p types, real and imaginary) is the power p. Whole numbers give clean, symmetric sets; fractions add seams; an imaginary part twists the picture.
- **Exponent** (z^z + z^n types) is the whole-number power n of the z^n term.
- **Exponent** (Marks types) is 1 for the plain set; each step up multiplies z² by one more factor of the pixel (in the Mandelbrot form) or of c (in the Julia form). The Complex Marks types take a complex exponent.
- **Max iterations** and **Bailout** work as for the Mandelbrot set.

## Where it came from

Changing the power was one of the first variations people tried once computers could draw the Mandelbrot set, and the sets for zᵈ + c are now called Multibrot sets. Fractint's help files the zᵖ and zᶻ types under "Pickover Mandelbrot/Julia Types", after Clifford Pickover, a researcher at IBM's Thomas J. Watson Research Center and the author of *Computers, Pattern, Chaos and Beauty* (1990). It files the Marks types under "Peterson Variations", after Mark Peterson, one of Fractint's authors and co-author of the 1991 book *Fractal Creations*.

## In the real world

These sets model nothing physical. They are experiments, and useful ones: changing the power and watching the arms change shows which features of the Mandelbrot set come from the squaring in its rule, and which, like the link between the set and its Julia sets, hold for every power.
