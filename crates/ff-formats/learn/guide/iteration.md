+++
title = "Iteration"
line = "Do the same thing again to the result, over and over: the one idea behind every picture in Fractal Forge."
kind = "topic"
related = ["complex-numbers", "mandelbrot-julia", "newton", "attractors", "lambda"]
terms = ["iteration", "orbit", "escape", "attracting", "cycle", "multiplier", "chaos"]
keywords = ["repeat", "feedback", "fixed point", "cycle", "loop", "converge", "diverge", "calculator"]
tries = [
  { title = "Settling into a cycle", scene = "Basilica", look = { mode = "log", palette = "Ice", density = 0.6 } },
  { title = "Iteration that solves an equation", scene = "Newton3", look = { mode = "log", palette = "Forge", density = 0.6 } },
  { title = "Never settling", scene = "LorenzClassic", look = { palette = "Ember" } },
]
links = [
  { title = "Iterated function, Wikipedia", url = "https://en.wikipedia.org/wiki/Iterated_function" },
  { title = "Fixed point (mathematics), Wikipedia", url = "https://en.wikipedia.org/wiki/Fixed_point_(mathematics)" },
]
+++

## The idea

[[Iteration]] means applying a rule to its own answer, again and again. Start with a number, apply the rule, apply it again to the result, and so on. The numbers you get make up the [[orbit]].

Try it on a calculator. Press cos over and over, in radians, and the display settles on 0.7390851…, the one number whose cosine is itself. Press x² over and over instead, and the number runs off to infinity if you start above 1, and shrinks toward 0 if you start between 0 and 1.

Those are the things an orbit can do: run away, settle down onto a point or onto a cycle that repeats forever, or wander forever without settling, which is [[chaos]]. Every picture in Fractal Forge maps one of them. Escape-time pictures color each starting point by how quickly its orbit runs away, Newton's method by how quickly it settles, and the attractors show where a wandering orbit goes.

### More

A point that an orbit settles on is a fixed point of the rule, and a [[cycle]] is a set of points the orbit visits in turn. Each one pulls nearby orbits in or pushes them away: it is [[attracting]] when a small error shrinks on each pass, and repelling when it grows. The [[multiplier]] measures this: it is what a small error is multiplied by on one trip around. The cosine's fixed point has multiplier −sin 0.739… ≈ −0.67, so each press makes the error about two thirds as big and flips its sign.

Inside the basilica, the Julia set of z² − 1, every orbit settles onto the cycle 0, −1, 0, −1, …: square 0 and subtract 1 to get −1, square −1 and subtract 1 to get 0 again.

### Math

For a map f, the orbit of x₀ is x₀, f(x₀), f(f(x₀)), …. A fixed point x* = f(x*) attracts if |f′(x*)| < 1 and repels if |f′(x*)| > 1. A cycle of period p is a fixed point of fᵖ, and its multiplier is the product of f′ at the points of the cycle. Newton's method, x ← x − g(x)/g′(x), is an iteration whose fixed points are the roots of g; at a simple root f′ = 0, so the root is superattracting and the number of correct digits roughly doubles at each step. If f shrinks all distances by at least a fixed factor below 1 (a contraction), it has exactly one fixed point and every orbit converges to it, by the Banach fixed-point theorem: that is why the cosine and an iterated function system settle.

## Where it came from

Iteration is as old as calculation. The Babylonians, and later Heron of Alexandria, found square roots by repeating one step: average a guess x with a/x. Isaac Newton described his method for solving equations in 1669, and Joseph Raphson published a simpler form of it in 1690. Iterating complex functions became a field of its own with Pierre Fatou and Gaston Julia in 1917 and 1918, but its pictures had to wait for computers: the Mandelbrot set was first drawn in 1978, by Robert Brooks and Peter Matelski.

## In the real world

Computers solve most equations by iteration: square roots, reciprocals and the best settings of a design are found by improving a guess until it stops changing. Feedback is iteration too: a population, a savings account earning compound interest, and the howl of a microphone held near its own speaker each feed their output back in as the next input.
