+++
title = "Strange attractors"
line = "Follow one point under a simple rule of motion: it never settles and never repeats, yet it stays on one intricate shape, a strange attractor."
kind = "type"
types = ["lorenz", "rossler3d", "henon", "pickover"]
related = ["orbit-maps", "iteration", "ifs", "self-similarity"]
terms = ["strange attractor", "attractor", "chaos", "orbit", "fractal dimension"]
keywords = ["Lorenz", "Rössler", "Rossler", "Hénon", "Henon", "Pickover", "butterfly", "butterfly effect", "weather", "chaos"]
tries = [
  { title = "Lorenz's butterfly", scene = "LorenzClassic", look = { palette = "Ember" } },
  { title = "Rössler's folded band", scene = "Rossler", look = { palette = "Ice" } },
  { title = "Hénon's attractor", scene = "Henon", look = { palette = "Forge" } },
  { title = "Pickover's attractor", scene = "Pickover", look = { palette = "Spectrum" } },
]
links = [
  { title = "Lorenz system, Wikipedia", url = "https://en.wikipedia.org/wiki/Lorenz_system" },
  { title = "Rössler attractor, Wikipedia", url = "https://en.wikipedia.org/wiki/R%C3%B6ssler_attractor" },
  { title = "Hénon map, Wikipedia", url = "https://en.wikipedia.org/wiki/Henon_attractor" },
  { title = "Butterfly effect, Wikipedia", url = "https://en.wikipedia.org/wiki/Butterfly_effect" },
]
+++

## The rule

These pictures are not computed pixel by pixel. Each is the path of a moving point. A rule says where the point goes next from where it is now, and the point follows it, step after step. For the Lorenz and Rössler types the rule is three equations for how a point moves through space, followed in small time steps. For the Hénon and Pickover types it is a map that jumps the point from one place to the next.

Wherever it starts, the point is soon drawn onto the same shape, the [[attractor]], and stays on it for good. But it never settles down and never retraces its path, and two points that start almost together soon go entirely different ways: that is [[chaos]]. Fractal Forge follows many points at once and colors each pixel by how often they pass through it, so the bright parts are where the motion spends most of its time.

### More

A [[strange attractor]] is strange because it is a [[fractal]]. The motion stretches nearby paths apart, which is what makes it unpredictable, and folds them back so that they stay in a bounded region. Stretching and folding again and again layer the shape like pastry dough: zoom in on a strand of the Hénon attractor and it splits into several thinner strands, and those split again.

The Lorenz point loops around one wing, then the other, switching sides in a pattern that never repeats; it is drawn from the side, x across and z up. The Rössler point spirals outward around one center, then rises, twists and falls back near the middle, so its band folds over itself; it is drawn from above. The Pickover map moves its point in three dimensions too and is drawn from above.

### Math

Lorenz: x′ = σ(y − x), y′ = x(ρ − z) − y, z′ = xy − βz, with σ = 10, ρ = 28 and β = 8/3 in his paper. Like Fractint, Fractal Forge follows it with simple steps of length dt: (x, y, z) ← (x, y, z) + dt · (x′, y′, z′), and its a, b and c are σ, ρ and β.

Rössler: x′ = −y − z, y′ = x + ay, z′ = b + z(x − c), with Rössler's a = b = 0.2 and c = 5.7, followed the same way.

Hénon: (x, y) ← (1 + y − ax², bx), with a = 1.4 and b = 0.3. Each step multiplies areas by b = 0.3 (the map's Jacobian determinant is −b), so the points are squeezed onto a set of zero area: smooth along its strands and a Cantor set across them, with a box-counting dimension of about 1.26.

Pickover: (x, y, z) ← (sin(ay) − z cos(bx), z sin(cx) − cos(dy), sin x).

## What the parameters do

- **Time step** (Lorenz and Rössler) is how far the point moves in one step. Smaller steps follow the equations more faithfully and draw smoother curves; very large steps throw the point off the attractor.
- **a, b and c** (Lorenz and Rössler) are the constants in the equations. Small changes can turn the chaos into a simple loop, or into a point the motion settles on.
- **a and b** (Hénon): a sets how strongly each step folds, and b how much it shrinks.
- **a, b, c and d** (Pickover) set how fast its sines and cosines swing.

## Where it came from

The meteorologist Edward Lorenz found his attractor in 1963, in three equations for convection in the atmosphere that he reduced from a larger system studied by Barry Saltzman. His computer weather model had already shown him that restarting a run from a rounded number, 0.506 instead of 0.506127, gave completely different weather. In 1976 Otto Rössler designed a system that behaves like Lorenz's but is easier to understand, with a single spiral, and the French astronomer and mathematician Michel Hénon published his map as a simplified model of a slice through the Lorenz flow. Whether the Lorenz attractor really is a strange attractor, and not an artifact of computer arithmetic, was the 14th of Stephen Smale's problems for mathematicians; Warwick Tucker proved that it is in 2002, with computer-checked interval arithmetic. The fourth type is named after Clifford Pickover, who worked for many years at IBM's Thomas J. Watson Research Center and wrote widely on fractals, chaos and computer art.

## In the real world

Lorenz's discovery gave the world the "butterfly effect". He had no title for a talk in 1972, and Philip Merilees supplied one: "Does the flap of a butterfly's wings in Brazil set off a tornado in Texas?" Sensitivity to tiny differences is why weather forecasts cannot see far ahead, however good the computers. Equations like Lorenz's also turn up in models of lasers, dynamos, electric circuits and some chemical reactions, and Rössler's equations, written as pure mathematics, were later found useful for modeling equilibrium in chemical reactions.
