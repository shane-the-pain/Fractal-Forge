+++
title = "Sierpiński triangle"
line = "A triangle with triangles cut out of it forever, drawn the escape-time way: double z, shift it back into place, and see which points never leave."
kind = "type"
types = ["sierpinski"]
related = ["ifs", "self-similarity", "lsystems", "barnsley"]
terms = ["self-similarity", "fractal dimension", "chaos game", "iterated function system", "escape"]
keywords = ["Sierpinski", "Sierpiński", "gasket", "triangle", "Pascal"]
tries = [
  { title = "The triangle", scene = "SierpinskiTriangle", look = { mode = "log", palette = "Forge", density = 0.6 } },
  { title = "One corner, eight times closer", scene = "SierpinskiCorner", look = { mode = "log", palette = "Ice", density = 0.6 } },
]
links = [
  { title = "Sierpiński triangle, Wikipedia", url = "https://en.wikipedia.org/wiki/Sierpi%C5%84ski_triangle" },
]
+++

## The rule

Start with a triangle, cut out the middle quarter, leaving three smaller triangles, and do the same to each of those, forever. What is left is the Sierpiński triangle.

This type draws it with the same counting method as the Mandelbrot set. Every pixel is a starting z. Each step doubles z, then, if z was in the top half of the triangle's square, moves it down by 1, or if it was in the right half, moves it left by 1. Points of the triangle land back in the triangle every time and never leave. Every other point is eventually pushed out, and the color counts the steps.

### More

Doubling and shifting is the triangle's shrinking rule run backwards. The triangle is made of three half-size copies of itself: one at the corner, one shifted right and one shifted up. Doubling a point in one of the copies, and shifting it back, gives the matching point of the whole triangle. A point outside every copy has nowhere to go and moves farther out at each step.

That is why every corner looks like the whole: zoom in by 2, 4 or 8 times on a corner and the same picture comes back. This exact [[self-similarity]] gives the triangle a [[fractal dimension]] of log 3 / log 2, about 1.585: more than a line, less than a filled area.

### Math

The triangle T with corners 0, 1 and i is the attractor of the three maps z/2, z/2 + 1/2 and z/2 + i/2: T is the only nonempty compact set equal to the union of its three images. The escape-time rule inverts them: z ← 2z − i if Im z > 1/2, else 2z − 1 if Re z > 1/2, else 2z. Since T is three copies at scale 1/2, its similarity dimension d solves 3 · (1/2)^d = 1, so d = log 3 / log 2.

## What the parameters do

- **Max iterations** is how many doublings to try. Each doubling reveals one more level of holes, so a few dozen are plenty for the screen.
- **Bailout** is how far a point may go before it counts as out, compared with |z|²; the default is 127.

## Where it came from

The Polish mathematician Wacław Sierpiński described the triangle in 1915. The pattern is much older as decoration: it appears in the Cosmatesque stone mosaics of 13th-century Italian churches.

## In the real world

The triangle turns up in unexpected places. Color the odd numbers in Pascal's triangle and the Sierpiński pattern appears. Play the [[chaos game]], jumping halfway from your position toward a randomly chosen corner of a triangle again and again, and the points you land on fill in the same shape (see Iterated function systems).
