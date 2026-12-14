+++
title = "Phoenix"
line = "A rule with memory: each new z is z² + p plus q times the value before, and that feedback gives the Phoenix its winged shapes."
kind = "type"
types = ["phoenix", "mandphoenix", "phoenixcplx", "mandphoenixclx"]
related = ["julia", "mandelbrot", "spider-manowar-tetrate", "attractors", "iteration"]
terms = ["orbit", "Julia set", "iteration", "parameter plane"]
keywords = ["Phoenix", "Ushiki", "memory", "previous value", "feedback", "Hénon"]
tries = [
  { title = "The Phoenix", scene = "Phoenix", look = { mode = "smooth", palette = "Forge", density = 0.05 } },
  { title = "The map of p and q", scene = "PhoenixMap", look = { mode = "log", palette = "Forge", density = 0.6 } },
  { title = "Complex Phoenix", scene = "PhoenixComplex", look = { mode = "log", palette = "Ember", density = 0.6 } },
]
links = [
  { title = "S. Ushiki, \"Phoenix\" (1988), IEEE Transactions on Circuits and Systems", url = "https://doi.org/10.1109/31.1825" },
]
+++

## The rule

Most rules here find the next z from the current one alone. The Phoenix also looks one step back: the next value is z² + p + q·y, where y is the value z had one step earlier. Every orbit starts with y = 0.

In **Phoenix**, p and q are fixed numbers and every pixel is a starting value, as in a Julia set. The defaults, p = 0.56667 and q = −0.5, give the classic shape: two wings, folded around the middle.

**Mandel-Phoenix** is the map of the family: every pixel picks p (its real part) and q (its imaginary part). The **Complex** types let p and q both be complex numbers.

### More

A rule with memory is really a rule on pairs: the pair (z, y) moves to (z² + p + q·y, z). Each orbit lives in a space of two complex numbers, four real dimensions, and the picture is one slice of it, the slice where the remembered value starts at 0.

With q = 0 the memory vanishes and Phoenix is just the Julia set of z² + p. Turning q up from 0 feeds more of the past into every step, and the picture tears and folds away from the familiar Julia shapes.

The **Degree** setting swaps z² + p for a higher power: z^d + p·z^(d−1) for d of 2 or more.

### Math

The pair map is F(z, y) = (z² + p + q y, z). Its Jacobian determinant is the constant −q, so for |q| < 1 it shrinks volumes by the same factor everywhere. A map of this form is a complex Hénon map: the Hénon attractor on the Strange attractors page is the same kind of rule in real numbers. For a degree d ≥ 2 the first part becomes z^d + p z^(d−1) + q y, and for d ≤ −3 it becomes z^|d| + p z^(|d|−2) + q y.

## What the parameters do

- **p** and **q** (Phoenix; real numbers): p is added at every step and q scales the remembered value. Moving q toward 0 brings back an ordinary Julia set.
- **p** and **q** (Complex Phoenix; real and imaginary parts each): the same, as complex numbers.
- **Start offset** (the Mandel forms) moves where the orbits start.
- **Degree**: 0 (the default) for z² + p; d of 2 or more for z^d + p·z^(d−1); d of −3 or less for z^|d| + p·z^(|d|−2).
- **Max iterations** and **Bailout** work as for the Mandelbrot set.

## Where it came from

Shigehiro Ushiki introduced the Phoenix in 1988, in a short paper simply called "Phoenix" (*IEEE Transactions on Circuits and Systems* 35, pages 788–789). Fractint added it as a built-in type, with the defaults used here.

## In the real world

Ushiki published it in a journal for circuit engineers, and feedback of this kind is everyday engineering. A filter whose earlier outputs feed back into its input is called recursive: almost all analog electronic filters work that way, and many digital ones, because feedback makes them efficient. The Phoenix is a nonlinear cousin of such a loop: its feedback passes through a square, and without a nonlinear step like that, a feedback loop cannot behave chaotically.
