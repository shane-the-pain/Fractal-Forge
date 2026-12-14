+++
title = "Formulas"
line = "Write your own rule in Fractint's formula language: a setup part, a colon, and a step that repeats until its last line comes out false."
kind = "type"
types = ["formula"]
related = ["function-types", "mandelbrot", "iteration", "fractint"]
terms = ["iteration", "bailout", "orbit", "complex number"]
keywords = ["frm", ".frm", "formula", "parser", "write your own", "Peterson", "pixel", "p1", "fn1"]
tries = [
  { title = "The Mandelbrot set, as a formula", scene = "FormulaSquare", look = { mode = "log", palette = "Forge", density = 0.6 } },
  { title = "Two rules taking turns", scene = "FormulaTurns", look = { mode = "log", palette = "Ice", density = 0.6 } },
  { title = "A function slot, with sin in it", scene = "FormulaSlot", look = { mode = "log", palette = "Ember", density = 0.6 } },
]
links = [
  { title = "Iterated Dynamics manual: Formula", url = "https://legalizeadulthood.github.io/iterated-dynamics/" },
]
+++

## The rule

A formula is a rule you write yourself, in the small language Fractint introduced for its `.frm` files. A formula has a name and a pair of braces holding two parts, separated by a colon. The first part runs once for each pixel, to set things up. The second part is the step: it repeats, and the value of its last line decides whether to go on (anything but zero) or stop (zero). For example, the Mandelbrot set is

`SquareAddC { z = 0, c = pixel: z = z*z + c, |z| <= 4 }`

Here `pixel` is the point the pixel stands for, and `|z|` is the square of z's distance from 0, so `|z| <= 4` means "keep going while z is within 2 of the centre". The color counts the steps, as for the built-in types.

When a formula from a file is on screen, the top of this window's list shows it: its source line by line, with a note on what each line does, and scrubbers for the parameters it uses.

### More

Every value is a [[complex number]]. The language has the usual arithmetic (`+`, `-`, `*`, `/` and `^` for powers), comparisons and logic (`<`, `==`, `&&`, `||`), and functions such as `sqr`, `sin`, `cos`, `exp`, `log`, `sqrt`, `abs`, `conj`, `real` and `imag`. Longer rules can use `if`, `elseif`, `else` and `endif` blocks.

Some names are filled in for you. Besides `pixel` there are `p1` to `p5`, numbers you can change in the Inspector without editing the file; `fn1` to `fn4`, functions you can swap the same way; and `pi`, `e`, `rand`, `maxit` (the iteration limit) and `LastSqr`. Anything else you name becomes a variable of your own, kept from step to step.

### Math

A formula defines a map z ← F(z, pixel, p1, ...), with any number of extra variables carried along, and a stopping test. Fractint's `|z|` is the squared modulus x² + y², not the modulus, which is why the Mandelbrot bailout is written `|z| <= 4`. Statements are separated by commas or new lines.

## What the parameters do

The parameters are whatever the formula uses:

- **p1** to **p5**: complex numbers the formula reads. Only the ones it uses are shown.
- **fn1** to **fn4**: the functions in its slots.
- **Max iterations**: the most steps before a pixel counts as inside.

## Where it came from

The formula type and its `.frm` files come from Fractint. Its interpreter was written by Mark Peterson, one of Fractint's authors: the header of Fractint's own formula file says the formulas at its start are his, "who built this fractal interpreter feature". Fractal Forge reads the same files, so formulas written for Fractint decades ago still run.

## In the real world

The formula language is a tiny programming language built for one job, what programmers call a domain-specific language. Fractal Forge runs each formula on the graphics card: a short program, written once, that runs for every pixel of the picture at the same time.
