+++
title = "Complex numbers"
line = "Numbers with two parts that live on a plane: adding them slides, multiplying them turns and stretches, and the turning is where the swirls come from."
kind = "topic"
related = ["mandelbrot", "julia", "iteration", "higher-powers", "newton"]
terms = ["complex number", "complex plane", "iteration", "orbit"]
keywords = ["imaginary", "square root of minus one", "plane", "Argand", "Euler", "rotation", "angle", "modulus"]
tries = [
  { title = "Squaring alone", scene = "UnitCircle", look = { mode = "log", palette = "Forge", density = 0.6 } },
  { title = "Squaring doubles angles", scene = "UnitCircleAngles", look = { mode = "angle", palette = "Spectrum", density = 1.0 } },
  { title = "Fourth powers: three-fold symmetry", scene = "Quartic", look = { mode = "log", palette = "Ice", density = 0.6 } },
]
links = [
  { title = "Complex number, Wikipedia", url = "https://en.wikipedia.org/wiki/Complex_number" },
  { title = "Complex plane, Wikipedia", url = "https://en.wikipedia.org/wiki/Complex_plane" },
]
+++

## The idea

A [[complex number]] is a point of a plane. Its real part says how far it is to the right of 0, and its imaginary part how far up. The number i is the point one step up.

Adding two complex numbers is like adding arrows: put them end to end. Multiplying them is more interesting: multiply their distances from 0 and add their angles. So multiplying by i turns a point a quarter turn around 0, and i × i turns 1 halfway round, to −1. That is all that "the square root of minus one" means.

Squaring a number squares its distance from 0 and doubles its angle. Square a point again and again and it rushes in toward 0 if it started inside the circle of radius 1, and away to infinity if it started outside, its angle doubling at every step. Add a number c after each squaring and the edge between the two becomes a Julia set, full of swirls made by the turning.

### More

Every escape-time picture in Fractal Forge is a map of the [[complex plane]]. Each pixel is a complex number, and the rule, such as z² + c, is complex arithmetic done at that point.

The Angle coloring shows the doubling directly: it colors each point by the angle of z when it escaped. With c = 0, a point that takes one more step to escape has had its angle doubled once more, so each ring of the picture has twice as many color bands as the ring outside it. (That view uses a bailout of 1000 instead of 4, which spreads the rings out.) Higher powers turn faster: z⁴ multiplies angles by four, and the Mandelbrot set of z⁴ + c has three-fold symmetry.

### Math

z = x + iy with i² = −1, and (x₁ + iy₁)(x₂ + iy₂) = (x₁x₂ − y₁y₂) + i(x₁y₂ + x₂y₁). In polar form z = r(cos θ + i sin θ) = re^(iθ), by Euler's formula, so z₁z₂ = r₁r₂e^(i(θ₁ + θ₂)) and zⁿ = rⁿe^(inθ). In real terms z² + c is x ← x² − y² + a, y ← 2xy + b, for c = a + ib. The modulus is |z| = √(x² + y²); in Fractint's formula language, |z| means x² + y², the squared modulus.

## Where it came from

Square roots of negative numbers first turned up in Gerolamo Cardano's work on cubic equations, around 1545, and Rafael Bombelli worked out how to calculate with them. René Descartes called them "imaginary" in 1637, to stress that they were not real. Leonhard Euler tied them to angles in 1748 with his formula e^(iθ) = cos θ + i sin θ. Seeing them as points of a plane came later, from Caspar Wessel in 1799 and Jean-Robert Argand in 1806, and Carl Friedrich Gauss made the idea widely known in 1831.

## In the real world

Complex numbers are everyday tools of science and engineering. Electrical engineers describe alternating currents and the impedance of circuits with them, signal processing describes waves and sounds with them, and quantum mechanics is written in them.
