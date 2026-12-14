+++
title = "Lambda and the logistic map"
line = "The rule λz(1 − z), a population model run with complex numbers: the same family as z² + c in disguise, so its map holds two Mandelbrot sets."
kind = "type"
types = ["lambda", "mandellambda"]
related = ["mandelbrot", "julia", "mandelbrot-julia", "iteration", "function-types"]
terms = ["Julia set", "Mandelbrot set", "multiplier", "cycle", "period", "chaos", "critical point"]
keywords = ["logistic map", "lambda", "population", "May", "Verhulst", "Feigenbaum", "bifurcation"]
tries = [
  { title = "Two Mandelbrot sets", scene = "TwoSets", look = { mode = "log", palette = "Forge", density = 0.6 } },
  { title = "λ = 3.2: a population that seesaws", scene = "Seesaw", look = { mode = "log", palette = "Moss", density = 0.6 } },
  { title = "The rabbit in disguise", scene = "LambdaRabbit", look = { mode = "log", palette = "Forge", density = 0.6 } },
]
links = [
  { title = "Logistic map, Wikipedia", url = "https://en.wikipedia.org/wiki/Logistic_map" },
  { title = "Logistic Map, Wolfram MathWorld", url = "https://mathworld.wolfram.com/LogisticMap.html" },
  { title = "The logistic map and the Mandelbrot set, Yale Fractal Geometry", url = "https://gauss.math.yale.edu/fractals/MandelSet/MandelDef/LogisticMand/LogisticMand.html" },
]
+++

## The rule

Pick a number λ (lambda) and apply the rule λz(1 − z) over and over. With ordinary numbers between 0 and 1 this is the logistic map, a famous model of a population that grows while it is small and is held back by crowding as it gets large: z is the population as a fraction of the most the place can hold, and λ is how fast it breeds.

**Lambda** keeps λ fixed and lets every pixel be a starting value, like a Julia set. **Mandel-Lambda** lets every pixel be λ and always starts at z = 1/2, like the Mandelbrot set.

### More

The two families are one in disguise. Write z = 1/2 − w/λ, and the rule λz(1 − z) becomes w² + c with c = λ/2 − λ²/4. So every Lambda picture is a Julia set of z² + c, moved and resized: the "rabbit in disguise" view is Douady's rabbit. The start z = 1/2 is the rule's [[critical point]], where its slope is zero, so it plays the part that 0 plays for z² + c.

Since λ and 2 − λ give the same c, the Mandel-Lambda picture holds the Mandelbrot set twice, back to back: one copy around λ = 0 and a mirror copy around λ = 2, joined at λ = 1. The round disk of each copy matches the main cardioid. In the left one the population dies out; in the right one it settles on a steady level.

Real λ is the population model itself. Between 3 and about 3.449 the population settles into a [[cycle]] of two values, a high year then a low year, and the period doubles again and again until, past about 3.5699, it can wander without ever repeating. That is [[chaos]], broken by windows of order such as the cycle of three that starts at about 3.828. Each of those stages is a bulb or a small copy along the real axis of the Mandel-Lambda picture.

### Math

With φ(z) = λ(1/2 − z), conjugating f_λ(z) = λz(1 − z) by φ gives q_c(w) = w² + c, c = λ/2 − λ²/4 = λ(2 − λ)/4. The map λ ↦ c is two-to-one, symmetric about λ = 1, so the λ-plane picture is the preimage of M, two copies joined at λ = 1, where c = 1/4. The fixed point 0 of f_λ has [[multiplier]] λ, so the disk |λ| < 1 maps onto the main cardioid, c = λ/2 − λ²/4: the same formula as on the Mandelbrot page. On the real line, λ from 1 to 4 maps onto c from 1/4 to −2.

## What the parameters do

- **Parameter** (Lambda, real and imaginary) is λ. Real values from 1 to 4 are the classic population model; other values have no population meaning but give the family's full range of shapes. The default is 0.85 + 0.6i.
- **Start offset** (Mandel-Lambda) moves the start away from z = 1/2. 0 gives the true picture.
- **Max iterations** and **Bailout** work as for the Mandelbrot set.

## Where it came from

The rule descends from the logistic equation for population growth, written down by the mathematician Pierre François Verhulst in the 19th century. The biologist Robert May made the step-by-step version famous in 1976 with a paper in *Nature*, "Simple mathematical models with very complicated dynamics", which showed how wildly so simple a rule can behave.

One of Benoit Mandelbrot's first papers on the set named after him used this form of the rule: "Fractal aspects of the iteration of z → λz(1 − z) for complex λ and z" (*Annals of the New York Academy of Sciences* 357, 1980).

## In the real world

The logistic map is a simple model of a population with limited food, and the classic example of chaos coming out of a simple rule. Its lesson reaches well beyond biology: a rule with nothing random in it, whose next value depends only on the last, can still produce a sequence that never repeats and looks random. Edward Lorenz used the same map in the 1960s to show how such irregular behaviour arises.
