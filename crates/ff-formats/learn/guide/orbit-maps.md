+++
title = "KAM torus and Popcorn"
line = "Two maps drawn as whole orbits: the KAM torus shows order and chaos side by side in a map that keeps areas, and Popcorn traces the path of every pixel."
kind = "type"
types = ["kamtorus", "popcorn"]
related = ["attractors", "iteration", "self-similarity"]
terms = ["orbit", "chaos", "period", "cycle"]
keywords = ["KAM", "Kolmogorov", "Arnold", "Moser", "torus", "Hénon", "Henon", "area-preserving", "islands", "popcorn", "Pickover"]
tries = [
  { title = "Islands in a sea of chaos", scene = "Kam", look = { palette = "Fractint VGA" } },
  { title = "Fractint's angle: a chain of five islands", scene = "KamTurn", look = { palette = "Fractint VGA" } },
  { title = "Popcorn", scene = "Popcorn", look = { palette = "Ember" } },
]
links = [
  { title = "Kolmogorov–Arnold–Moser theorem, Wikipedia", url = "https://en.wikipedia.org/wiki/Kolmogorov%E2%80%93Arnold%E2%80%93Moser_theorem" },
  { title = "Numerical study of quadratic area-preserving mappings (Hénon, 1969)", url = "https://www.ams.org/qam/1969-27-03/S0033-569X-1969-0253513-5/" },
  { title = "Popcorn fractal, Paul Bourke", url = "https://paulbourke.net/fractals/popcorn/" },
]
+++

## The rule

Both types draw orbits whole: every point a starting point visits is plotted.

The KAM torus uses a map that first bends the plane, lowering each point by the square of its x, then turns everything around the center by a fixed angle. Unlike a strange attractor, this map never shrinks areas, so nothing is pulled onto one shape: each orbit keeps to a path of its own. The picture starts a few dozen orbits at points spaced along a diagonal line from the center and gives each orbit its own color. Near the center, orbits trace smooth closed curves. Farther out, chains of islands appear, and between them some orbits scatter over a whole region: order and chaos side by side. An island that none of the starting points falls in stays dark, a hole in the scatter.

Popcorn starts an orbit at every pixel and moves it in small steps: x ← x − h sin(y + tan 3y) and y ← y − h sin(x + tan 3x). Every point an orbit visits is plotted, until it leaves the circle of radius 2. The orbits drift, swirl and pile up where many paths cross, and the brightest colors show where they pile up most.

### More

In the KAM picture, orbits come in three kinds. Near the center, where the map is close to a plain turn, an orbit circles forever on a smooth curve. Where the turn is close to a simple fraction of a full circle, the curves break into a chain of islands, and an orbit hops from island to island; each island has curves of its own and smaller island chains around them. And in the gaps between, orbits wander over a whole region in no pattern at all. Changing the angle moves the island chains, because it changes which orbits turn by a simple fraction.

In Popcorn the tangents do the damage. Near certain lines, tan 3y swings from huge negative to huge positive values, so the sine of it swings back and forth many times across a tiny distance. An orbit that crosses there is kicked in a new direction, which is why smooth swirls and scattered sparks appear side by side.

### Math

The KAM torus map is (x, y) ← (x cos a − (y − x²) sin a, x sin a + (y − x²) cos a): the shear (x, y) → (x, y − x²) followed by a rotation by a. Both steps have Jacobian determinant 1, so the map preserves area, like a slice through the motion of a system without friction. The Kolmogorov–Arnold–Moser theorem says that when an orderly, integrable system is disturbed a little, most of its invariant tori (here, invariant curves around the fixed point at 0) survive, deformed, and their motion stays quasiperiodic; others are destroyed, and as the disturbance grows the smooth curves disintegrate. Orbit k (k = 1, 2, …) starts at (s, s) with s = k · step / 3.

Popcorn is a step of length h along the flow x′ = −sin(y + tan 3y), y′ = −sin(x + tan 3x), started at every pixel.

## What the parameters do

- **Angle** (KAM) is the turn a, in radians. It sets how fast points circle the center, and so where the island chains appear.
- **Step size** (KAM) spaces the starting points of the orbits along the diagonal, and **Stop** sets how far out they go: the picture has Stop ÷ Step orbits, the last starting at Stop ÷ 3 on each axis.
- **Points per orbit** (KAM) is how many steps each orbit is followed.
- **Step size** (Popcorn) is h, how far each step moves, and **Constant** is the 3 in tan 3x and tan 3y.
- **Max iterations** (Popcorn) is the most steps each pixel's orbit is followed.

## Where it came from

The KAM torus map is Michel Hénon's. In 1969 he studied it as the simplest nontrivial quadratic map that preserves area: the kind of map that arises when the motion of a system with two degrees of freedom is sliced by a plane. Its name comes from the Kolmogorov–Arnold–Moser theorem: Andrey Kolmogorov made the original breakthrough in 1954, Jürgen Moser proved and extended it in 1962 for smooth twist maps, and Vladimir Arnold extended it to analytic Hamiltonian systems in 1963. Arnold first hoped it would show that the motions of the Solar System are stable, but his formulation worked only for the three-body problem; Gabriella Pinzari later showed how to get past that limit.

Popcorn is credited to Clifford Pickover; Paul Bourke's notes give its equations with the step 0.05 used here.

## In the real world

Order and chaos also sit side by side in the asteroid belt. Daniel Kirkwood noticed in 1866 that it has gaps where an asteroid's year would be a simple fraction of Jupiter's: one third, for instance. There, resonances with the giant planets make the orbits change chaotically, until within a few million years the asteroids are thrown onto orbits that cross those of the planets.

The popcorn rule lives on in digital art: the fractal flame algorithm of Scott Draves and Erik Reckase, which grew into the Electric Sheep screen saver, has a "popcorn" variation built on the same sin(tan 3y) and sin(tan 3x) terms.
