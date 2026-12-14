+++
title = "Newton's method"
line = "Every pixel is a first guess at a solution of zⁿ = 1; Newton's method improves the guess step by step, and the colors show how many steps it took."
kind = "type"
types = ["newton", "newtbasin", "complexnewton", "complexbasin"]
related = ["julia", "iteration", "complex-numbers", "mandelbrot-julia"]
terms = ["Newton's method", "root", "basin of attraction", "Julia set", "attracting", "fractal"]
keywords = ["Newton", "Raphson", "roots", "basins", "Cayley", "solver", "z^3 = 1"]
tries = [
  { title = "Three roots", scene = "Newton3", look = { mode = "log", palette = "Forge", density = 0.6 } },
  { title = "Five roots", scene = "Newton5", look = { mode = "log", palette = "Ice", density = 0.6 } },
  { title = "Where the basins meet", scene = "NewtonBeads", look = { mode = "log", palette = "Forge", density = 0.6 } },
  { title = "A complex power", scene = "NewtonComplex", look = { mode = "log", palette = "Moss", density = 0.6 } },
]
links = [
  { title = "Newton's method, Wikipedia", url = "https://en.wikipedia.org/wiki/Newton's_method" },
  { title = "Newton fractal, Wikipedia", url = "https://en.wikipedia.org/wiki/Newton_fractal" },
]
+++

## The rule

Newton's method is a way to solve an equation by improving a guess. Here the equation is zⁿ = 1, which has n solutions, its [[root|roots]], spaced evenly around a circle. Every pixel is a different first guess. Each step replaces the guess with a better one, found by following the tangent of the curve down to zero, and the steps stop once the guess is very close to a root. The color counts the steps.

Near a root the method is very fast. The interesting places are the borders between guesses that end at different roots: there the guesses bounce around unpredictably before settling, and the picture becomes a [[fractal]].

### More

Each root has a [[basin of attraction]], all the guesses that lead to it. With two roots the basins are simple: the half of the plane nearer each root. With three or more they interleave without end. Every point on the border of one basin is on the border of all of them, so any neighbourhood of a border point, however small, contains guesses that end at every root. Zooming into a border finds the same braided pattern again and again.

**Newton basins** and **Complex Newton basins** are the types Fractint uses to color each basin by its root. In this version of Fractal Forge they color by step count, like the other two.

**Complex Newton** solves z^d = r for any complex power d and complex number r. A power that is not a whole number gives spiral arms instead of straight ones.

### Math

To solve f(z) = 0, Newton's method repeats N(z) = z − f(z)/f′(z). For f(z) = zⁿ − 1 this is N(z) = ((n − 1)zⁿ + 1)/(n zⁿ⁻¹). Each root is a superattracting fixed point of N, where N′ is 0, so near a root the number of correct digits roughly doubles with each step. The boundary of every root's basin is the whole [[Julia set]] of N. The orbit stops when |zⁿ − 1| falls below a small threshold, or when zⁿ⁻¹ is too close to 0 to divide by.

## What the parameters do

- **Degree** (Newton, Newton basins) is n, the number of roots. Values below 2 count as 3.
- **Stripes** (Newton basins, 0 or 1) in Fractint alternates two sets of basin colors on odd and even steps. Fractal Forge reads and saves the setting, but does not draw basin colors yet.
- **Degree** (Complex Newton types, real and imaginary) is the power d, and **Root** (real and imaginary) is r.
- **Max iterations** caps the steps for guesses that never settle.

## Where it came from

The method is Isaac Newton's, written in 1669. Joseph Raphson published a simpler description in 1690, and Thomas Simpson described it in 1740 as a general method for solving equations. Its special case for square roots is far older: it was known in the Old Babylonian period and is often called Heron's method, after Hero of Alexandria.

In 1879 Arthur Cayley asked which root each starting point in the complex plane leads to. He settled it for two roots and noticed the difficulty for three; the answer, these fractal borders, had to wait for the theory of Julia sets and for computers to draw them.

## In the real world

Newton's method is one of the standard tools of computing. Its variants find square roots, compute reciprocals using only multiplication and subtraction, solve equations that have no formula for their answer, and find the lowest or highest point of a function in optimization. The pictures show its one weakness: started from a poor guess, it can wander before it settles, and a tiny change in the guess can change which answer it finds.
