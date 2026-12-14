+++
title = "Barnsley's types"
line = "Rules with two branches: a test on z picks one simple step or another at every turn, and the switching builds tiled, spiralling patterns."
kind = "type"
types = ["barnsleym1", "barnsleyj1", "barnsleym2", "barnsleyj2", "barnsleym3", "barnsleyj3"]
related = ["ifs", "julia", "mandelbrot", "sierpinski"]
terms = ["Julia set", "Mandelbrot set", "orbit", "iterated function system"]
keywords = ["Barnsley", "Fractals Everywhere", "M1", "J1", "piecewise"]
tries = [
  { title = "Barnsley M1, the map", scene = "BarnsleyM1", look = { mode = "log", palette = "Forge", density = 0.6 } },
  { title = "Barnsley J1", scene = "BarnsleyJ1", look = { mode = "log", palette = "Ice", density = 0.6 } },
  { title = "Barnsley J3", scene = "BarnsleyJ3", look = { mode = "log", palette = "Ember", density = 0.6 } },
]
links = [
  { title = "Iterated Dynamics manual: Barnsley Mandelbrot/Julia Sets", url = "https://legalizeadulthood.github.io/iterated-dynamics/" },
]
+++

## The rule

Each of these rules has two branches and a test that picks one at every step.

- **Barnsley 1**: if z is in the right half of the plane, subtract 1 and multiply by c; otherwise add 1 and multiply by c.
- **Barnsley 2**: the same two branches, but the line that decides between them passes through 0 at an angle set by c.
- **Barnsley 3**: if z is in the right half, square it and subtract 1; otherwise square it, subtract 1 and add c times the real part of z.

As with the Mandelbrot and Julia sets, the M types let every pixel be c, and the J types fix c and let every pixel be a start. The color counts the steps before z runs away.

### More

In Barnsley 1 and 2 each branch is as simple as a step can be: shift z by 1, then turn it and stretch it by multiplying by c. On its own, either branch would just spiral every point in or out. The pattern comes from the switching: points near the dividing line are sent one way or the other, and the pieces of spiral fit together into tiles. That is why the J1 and J2 pictures look like mosaics of spirals rather than like Julia sets.

Barnsley 3 mixes a square, like z² + c, with a branch that adds c times only the real part of z, so its pictures look more like Julia sets with a fold down the middle.

### Math

Barnsley 1: z ← (z − 1)c if Re z ≥ 0, else z ← (z + 1)c. Barnsley 2 uses the same maps and tests the sign of Re(z) Im(c) + Im(z) Re(c) = Im(zc): the dividing line is the line through 0 at angle −arg c. Barnsley 3: z ← z² − 1 if Re z > 0, else z ← z² − 1 + c Re(z). Each branch of the first two is a similarity with ratio |c|, so for |c| < 1 both branches shrink distances and only the switching can drive points apart.

## What the parameters do

- **Parameter** (J types) is c. The defaults are 0.6 + 1.1i for J1 and J2 and 0.1 + 0.36i for J3. In J1 and J2, |c| sets how fast each branch stretches and the angle of c how far it turns.
- **Start offset** (M types) moves where each orbit starts.
- **Max iterations** and **Bailout** work as for the Mandelbrot set.

## Where it came from

The rules are from Michael Barnsley's book *Fractals Everywhere* (1988), the same book that introduced the Barnsley fern. Fractint built them in as Barnsley M1 to M3 and J1 to J3.

## In the real world

Barnsley is best known for [[iterated function system|iterated function systems]], in which a picture is built from a few shrinking copies of itself, and for turning them into a business: with Alan Sloan he founded Iterated Systems in 1987 to compress images with fractals. See Iterated function systems for the fern and the story of fractal compression.
