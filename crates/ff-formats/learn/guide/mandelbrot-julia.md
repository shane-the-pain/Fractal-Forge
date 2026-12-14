+++
title = "The Mandelbrot set and Julia sets"
line = "One rule, z² + c, makes both: a Julia set fixes c and varies the start, and the Mandelbrot set is a map of which Julia sets hold together."
kind = "topic"
related = ["mandelbrot", "julia", "complex-numbers", "iteration", "lambda"]
terms = ["Mandelbrot set", "Julia set", "Julia constant", "parameter plane", "dynamical plane", "connected", "Cantor dust", "critical point"]
keywords = ["M-set", "Julia", "Fatou", "map of Julia sets", "parameter space"]
tries = [
  { title = "The map", scene = "Mandelbrot", look = { mode = "log", palette = "Forge", density = 0.6, offset = 0.15 } },
  { title = "On the edge: the cauliflower", scene = "Cauliflower", look = { mode = "log", palette = "Forge", density = 0.6 } },
  { title = "Just past the edge: dust", scene = "CauliflowerDust", look = { mode = "log", palette = "Forge", density = 0.6 } },
]
links = [
  { title = "Julia set, Wikipedia", url = "https://en.wikipedia.org/wiki/Julia_set" },
  { title = "Complex dynamics, Wikipedia", url = "https://en.wikipedia.org/wiki/Complex_dynamics" },
]
+++

## The idea

Both pictures come from the same rule: square z, then add c. What changes is what each pixel stands for.

In a [[Julia set]] picture, c is fixed (the [[Julia constant]]) and every pixel is a different starting value of z. The dark shape is every start that never runs away.

In the [[Mandelbrot set]] picture, every pixel is a different c, and z always starts at 0. The dark shape is every c for which 0 never runs away.

So every point of the Mandelbrot picture has a Julia set of its own, and the Mandelbrot set works as a map of them. Pick c inside the dark shape and its Julia set is all in one piece. Pick c outside and its Julia set falls apart into [[Cantor dust|dust]]. The "Try it" views show both sides of the edge: c = 1/4, a point on the edge, and c = 0.26, a hair outside.

### More

Starting the Mandelbrot orbits at 0 is not an arbitrary choice. The slope of z² + c is 2z, which is zero only at z = 0: it is the rule's one [[critical point]], where the rule folds the plane in two. Pierre Fatou and Gaston Julia found that the fate of the critical point decides the shape of the whole Julia set. If its orbit stays bounded, the Julia set is [[connected]]; if it escapes, the Julia set is a Cantor set, infinitely many separate points.

The two pictures live in different places. The Mandelbrot picture is the [[parameter plane]], with one point for every rule. A Julia picture is the [[dynamical plane]] of a single rule, with one point for every starting value. Near the edge of the Mandelbrot set the two often look alike: zoom into the Mandelbrot set near some c, and into the Julia set of that same c, and the patterns can match more and more closely the deeper you go. Tan Lei proved this in 1990 for [[Misiurewicz point|Misiurewicz points]].

### Math

Write f_c(z) = z² + c, K_c for the filled Julia set (the starts whose orbits stay bounded) and J_c = ∂K_c for the Julia set. Then M = {{c : 0 ∈ K_c}} = {{c : K_c is connected}}, and for c outside M, K_c = J_c is a Cantor set. The same holds for zᵈ + c, whose only critical point in the plane is 0. Rules with more critical points, such as general cubics, need more than one picture to map them, because each critical point can escape or stay on its own.

## Where it came from

Fatou and Julia developed the theory of repeating rules like z² + c in France around 1918. Julia's long memoir on the subject appeared in 1918, and Fatou published from 1917 on. They proved their results without being able to see the sets.

Computers made the pictures possible around 1980. Adrien Douady and John Hubbard proved in 1982 that the Mandelbrot set is connected, worked out many of its properties, and named it after Benoit Mandelbrot.

## In the real world

The Mandelbrot set is a map of how one rule behaves for every value of its setting c. Along its real axis it matches a map of a real-world model: the bifurcation diagram of the logistic map, a simple model of population growth (see Lambda and the logistic map). The dark disks and small copies along that axis line up with the diagram's windows of regular behaviour, and the length of the cycle in each window can be read from either picture.
