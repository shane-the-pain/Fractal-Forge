+++
title = "Function types"
line = "Templates with slots for functions such as sin, cos and exp: pick the functions and the same template makes very different fractals."
kind = "type"
types = ["fn*fn", "fn+fn", "fn*z+z", "sqr(fn)", "sqr(1/fn)", "fn(z*z)", "fn(z)+fn(pix)", "lambdafn", "mandelfn", "manfn+zsqrd", "julfn+zsqrd", "manfn+exp", "julfn+exp", "lambda(fn||fn)", "manlam(fn||fn)", "julia(fn||fn)", "mandel(fn||fn)"]
related = ["formulas", "lambda", "higher-powers", "complex-numbers", "spider-manowar-tetrate"]
terms = ["complex number", "escape", "bailout", "Julia set", "Mandelbrot set"]
keywords = ["fn", "function", "sin", "cos", "exp", "sinh", "cosh", "trig", "Taylor", "Skinner", "Pickover", "lambda sine"]
tries = [
  { title = "λ times sin z", scene = "LambdaSine", look = { mode = "log", palette = "Forge", density = 0.6 } },
  { title = "c times sin z", scene = "MandelSine", look = { mode = "log", palette = "Ember", density = 0.6 } },
  { title = "sin z + z² + c", scene = "SineSquared", look = { mode = "log", palette = "Ice", density = 0.6 } },
]
links = [
  { title = "Iterated Dynamics manual (Fractint's successor)", url = "https://legalizeadulthood.github.io/iterated-dynamics/" },
]
+++

## The rule

These types are templates. Each has one or two slots, fn1 and fn2, that you fill with a function from a list: sin, cos, tan, their hyperbolic cousins sinh, cosh and tanh, exp, log, sqr (square), recip (1/z), and more. The name of a type spells out its rule. `fn*fn` is fn1(z) times fn2(z); `fn+fn` adds them; `sqr(fn)` squares fn1(z). **Lambda fn** is λ times fn1(z), and with sin in the slot it draws the classic λ·sin z pictures; **Mandelbrot fn** is the matching map, c times fn1(z).

Changing a function changes the picture completely, which is the point: one template, many fractals. Most of the types come in pairs, a Julia form where every pixel is a start and a Mandelbrot form where every pixel is c.

### More

The functions behave very differently from z² + c far from 0. The sine and cosine of a complex number grow very fast in the up-and-down direction but stay small along the real line; exp grows very fast to the right and shrinks to the left. A plain "is z far from 0?" test would stop orbits too early or too late, so **Lambda fn** and **Mandelbrot fn** test whichever part of z matters for the function chosen: the imaginary part for sin and cos, the real part for sinh and cosh, as Fractint did.

The **(fn||fn)** types switch functions as they go: they use fn1 while z is near 0, and fn2 once it has moved past a set distance, the **Shift value**.

### Math

For z = x + iy, sin z = sin x cosh y + i cos x sinh y, so |sin z| grows like e^|y|/2 as |y| grows, and the λ sin z family is periodic: shifting z by 2π changes nothing. The Julia sets of λ sin z and λ eᶻ are studied in transcendental dynamics: unlike polynomials, these functions have an essential singularity at infinity, so the tools built for z² + c have to be rebuilt for them. The (fn||fn) types use fn1 while |z|² is below the Shift value and fn2 otherwise.

## What the parameters do

- **fn1**, **fn2**: the functions in the slots.
- **Parameter** (Julia forms) is the constant: λ in Lambda fn and Lambda (fn||fn), c in the others.
- **Start offset** (Mandelbrot forms) moves where each orbit starts.
- **fn1 factor**, **fn2 factor**, **z factor** (`fn+fn`, `fn*z+z`): numbers that multiply each term.
- **Shift value** (the (fn||fn) types): where the rule changes from fn1 to fn2, compared with |z|².
- **Max iterations** and **Bailout**: most of the function types use a larger bailout than the Mandelbrot set, 64 by default.

## Where it came from

The function slots come from Fractint: rather than one built-in rule per choice of function, a type takes its functions as parameters. Fractint's help credits several of these templates to two of its contributors, Scott Taylor and Lee Skinner (under "Scott Taylor / Lee Skinner Variations"), and files the fn + z² and fn + exp types among the "Pickover Mandelbrot/Julia Types", after the IBM researcher Clifford Pickover.

## In the real world

These are experiments rather than models of anything. Their value is in what they show: trigonometric and exponential functions iterated in the complex plane give pictures quite unlike the Mandelbrot set, periodic strips and branching filaments, and studying them is its own branch of mathematics. For writing a rule of your own, see Formulas.
