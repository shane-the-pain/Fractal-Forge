+++
title = "Spider, Man-o'-war and Tetrate"
line = "Three twists on the Mandelbrot rule: Spider lets c change as it goes, Man-o'-war adds the previous z, and Tetrate raises c to the power z."
kind = "type"
types = ["spider", "manowar", "manowarj", "tetrate"]
related = ["mandelbrot", "phoenix", "function-types", "higher-powers"]
terms = ["Mandelbrot set", "orbit", "Julia set", "cycle"]
keywords = ["spider", "man-o-war", "manowar", "tetration", "power tower", "Taylor", "Skinner"]
tries = [
  { title = "Spider", scene = "Spider", look = { mode = "log", palette = "Forge", density = 0.6 } },
  { title = "Man-o'-war", scene = "ManOWar", look = { mode = "log", palette = "Ice", density = 0.6 } },
  { title = "Tetrate", scene = "Tetrate", look = { mode = "log", palette = "Ember", density = 0.6 } },
]
links = [
  { title = "Tetration, Wikipedia", url = "https://en.wikipedia.org/wiki/Tetration" },
]
+++

## The rule

All three start from the Mandelbrot set's recipe, where every pixel is c, and change one thing.

- **Spider**: the number added at each step changes as the orbit goes. It starts as c; after each step it is halved, and the new z is added to it. So z² + t, where t remembers a fading trace of where the orbit has been.
- **Man-o'-war**: each step adds both c and the previous value of z: z² + (z one step back) + c.
- **Tetrate**: each step raises c to the power z, so the orbit is c, then c^c, then c^(c^c), and so on: a tower of powers.

### More

Spider and Man-o'-war are rules with memory, like the Phoenix: the next value depends on more than the current z. In Spider the extra term halves at every step, so old values fade quickly. Man-o'-war remembers exactly one step back.

Tetrate's orbit is the power tower c, c^c, c^(c^c), ... For real c between about 0.066 and 1.44 (from e^−e to e^(1/e)), the tower settles on a single value; outside that range it does not. With complex c it can settle, cycle, or grow without limit, and the picture shows where each happens. Powers of complex numbers are computed with the logarithm, so, as with fractional powers on the Higher powers page, the picture can have seams where the logarithm jumps.

### Math

Spider: z₀ = t₀ = c; z ← z² + t, then t ← t/2 + z (with the new z). Man-o'-war: z ← z² + y + c, y ← (the old z), starting from z = y = c. Tetrate: z ← c^z = exp(z Log c), starting from z = c. Euler showed that the infinite tower x^x^x^... converges for real x in [e^−e, e^(1/e)].

## What the parameters do

- **Start offset** (Spider, Man-o'-war, Tetrate) moves where each orbit starts. 0 gives the standard pictures.
- **Parameter** (Man-o'-war Julia) fixes c and lets every pixel be a start.
- **Max iterations** and **Bailout** work as for the Mandelbrot set.

## Where it came from

All three are Fractint types. Its help credits them, with several of the function types, to Scott Taylor and Lee Skinner, two of its contributors. The word tetration, for repeated powers, was coined by Reuben Goodstein in 1947, from tetra-, four, and iteration: after addition, multiplication and powers, it is the fourth operation in the line.

## In the real world

Tetration is the language of numbers too big for ordinary powers. Knuth's up-arrow notation writes a tower of n copies of a as a↑↑n, and it is used to describe enormous numbers in mathematics and computer science. Spider and Man-o'-war model nothing physical; they are experiments in giving the Mandelbrot rule a memory.
