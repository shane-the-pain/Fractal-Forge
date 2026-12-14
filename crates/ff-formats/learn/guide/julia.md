+++
title = "Julia sets"
line = "Keep one number c fixed and let every pixel be a starting point: the dark shape is every start whose orbit under z² + c never runs away."
kind = "type"
types = ["julia"]
related = ["mandelbrot-julia", "mandelbrot", "lambda", "newton", "higher-powers"]
terms = ["Julia set", "Julia constant", "connected", "Cantor dust", "dendrite", "Misiurewicz point", "orbit", "bulb"]
keywords = ["Julia", "filled Julia set", "Douady rabbit", "basilica", "Fatou"]
tries = [
  { title = "Douady's rabbit", scene = "Rabbit", look = { mode = "log", palette = "Forge", density = 0.6 } },
  { title = "The basilica", scene = "Basilica", look = { mode = "log", palette = "Ice", density = 0.6 } },
  { title = "A dendrite", scene = "Dendrite", look = { mode = "log", palette = "Ember", density = 0.6 } },
  { title = "Dust", scene = "SpiralDust", look = { mode = "log", palette = "Forge", density = 0.6 } },
]
links = [
  { title = "Julia set, Wikipedia", url = "https://en.wikipedia.org/wiki/Julia_set" },
  { title = "Julia Set, Wolfram MathWorld", url = "https://mathworld.wolfram.com/JuliaSet.html" },
  { title = "Douady rabbit, Wikipedia", url = "https://en.wikipedia.org/wiki/Douady_rabbit" },
]
+++

## The rule

Pick one number c and keep it. Every pixel is a different starting value of z. Apply the rule, square z and add c, over and over. The starts whose values stay small forever make up the filled [[Julia set]], drawn in the inside color. From every other start the values grow without limit, and the color counts how many steps it took them to get away.

Every c gives a different picture. The "Try it" views show four of the best known.

### More

The edge of the dark shape is the Julia set itself. On the edge the rule is [[chaos|chaotic]]: two starts as close together as you like soon end up far apart. Away from the edge, nearby starts behave alike. They all run away, or they all settle into the same pattern.

Whether the shape is in one piece depends on c alone, through the question the [[Mandelbrot set]] asks: does the orbit of 0 stay bounded? For c inside the Mandelbrot set the Julia set is [[connected]]; for c outside it is [[Cantor dust]]. Inside, the shape follows the part of the Mandelbrot set that c lies in. A c in the main cardioid gives a bent circle. The period-2 [[bulb]] gives the basilica, a chain of blobs (c = −1 is its centre). The bulb with period 3 at the top gives Douady's rabbit, whose blobs meet three at a time. At a [[Misiurewicz point]] such as c = i there is no inside at all: the set is a [[dendrite]], a tree of branches.

### Math

For f(z) = z² + c the filled Julia set is K_c = {{z : fⁿ(z) stays bounded}} and the Julia set is J_c = ∂K_c. J_c is the closure of the repelling periodic points of f, and it is completely invariant: f(J_c) = J_c = f⁻¹(J_c). Since f(−z) = f(z), K_c is symmetric under z ↦ −z, which is why every picture here looks the same after a half turn.

## What the parameters do

- **Parameter** (real and imaginary) is the [[Julia constant]] c. Changing it changes the whole picture, and small changes matter most near the edge of the Mandelbrot set.
- **Max iterations** is how many steps to try before calling a start inside. Pictures for c near the edge of the Mandelbrot set need more, because orbits there take longer to decide.
- **Bailout** is compared with |z|². The default 4, a radius of 2, decides every start correctly whenever |c| ≤ 2.

## Where it came from

The French mathematicians Gaston Julia and Pierre Fatou built the theory of repeating rules like z² + c around 1918. Julia set it out in a long memoir of 1918, "Mémoire sur l'itération des fonctions rationnelles", and Fatou in papers from 1917 on. They had no way to draw the sets they described.

The first computer pictures came around 1980, and some of the shapes got names. Douady's rabbit is named after the French mathematician Adrien Douady, who studied these sets with John Hubbard.

## In the real world

A Julia set is a boundary between starting points with different fates, and the same kind of boundary appears wherever a process can end in more than one way. The best-known example is [[Newton's method]], which solvers use to find roots of equations: started from different first guesses it reaches different roots, and the border between the guesses that reach each root is the Julia set of Newton's rule (see Newton's method).
