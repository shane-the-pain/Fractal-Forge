+++
title = "Iterated function systems"
line = "A picture made of smaller copies of itself: a few maps, each shrinking the whole picture into one part of it, picked at random millions of times."
kind = "type"
types = ["ifs", "ifs3d"]
related = ["self-similarity", "sierpinski", "lsystems", "barnsley"]
terms = ["iterated function system", "chaos game", "attractor", "self-similarity", "fractal dimension"]
keywords = ["IFS", "fern", "Barnsley", "chaos game", "affine", "Hutchinson", "collage", "compression", ".ifs", "3D"]
tries = [
  { title = "Barnsley's fern", scene = "Fern", look = { palette = "Moss" } },
  { title = "A triangle from random jumps", scene = "IfsTriangle", look = { palette = "Ice" } },
  { title = "A spiral of spirals", scene = "IfsSpiral", look = { palette = "Ember" } },
]
links = [
  { title = "Iterated function system, Wikipedia", url = "https://en.wikipedia.org/wiki/Iterated_function_system" },
  { title = "Barnsley fern, Wikipedia", url = "https://en.wikipedia.org/wiki/Barnsley_fern" },
  { title = "Fractal compression, Wikipedia", url = "https://en.wikipedia.org/wiki/Fractal_compression" },
]
+++

## The rule

An [[iterated function system]] is a short list of maps. Each map takes the whole picture and shrinks it into one part of itself, and may also turn, flip or skew it on the way. The picture the list describes is the one shape that is made exactly of its own shrunken copies: its [[attractor]].

To draw it, play the [[chaos game]]. Start with a point on the shape, pick one of the maps at random, move the point where that map sends it, and plot it. Repeat millions of times. Every point lands on the shape, and in time the points fill all of it.

The fern needs only four maps. One makes the stem. One copies the whole fern a little smaller, tilted, and higher up the stem. The last two copy it, much smaller, as the lowest leaf on each side. So every leaf is a small fern, and so is every leaf of a leaf.

### More

Each map has a weight: how often it is picked. The weights do not change the shape, only how quickly each part fills in, and so the colors, which show how often points land in each pixel. Barnsley picks the fern's maps 1, 85, 7 and 7 times in a hundred, so that the big copy higher up, which covers most of the fern, gets most of the points.

Why do the points stay on the shape? Every map shrinks distances, so two points that receive the same maps grow closer at every step. A point on the shape stays on it, and a point anywhere else soon comes within a pixel of it. Fractal Forge plays many chaos games at once on the graphics card, each starting on the shape.

A 3D system (type ifs3d) works the same way in space, with maps that shrink and turn in three dimensions; Fractal Forge shows it from the front.

### Math

An IFS is a finite set of contractions w₁, …, wₙ of the plane, here affine maps w(x, y) = (a x + b y + e, c x + d y + f). There is exactly one nonempty compact set A with A = w₁(A) ∪ … ∪ wₙ(A), and applying W(S) = w₁(S) ∪ … ∪ wₙ(S) over and over to any nonempty compact set S converges to A in the Hausdorff metric. With weights pᵢ, the chaos game's points are spread according to the unique measure μ with μ = Σ pᵢ μ ∘ wᵢ⁻¹; the density coloring shows μ, and changing the weights changes μ but not A. When the maps are similarities with ratios rᵢ and the copies overlap only at their edges, the dimension d of A solves r₁ᵈ + … + rₙᵈ = 1, as on the Sierpiński triangle page.

## What the parameters do

- **Maps** are read from the system's `.ifs` file. Each row is one map, six numbers a, b, c, d, e and f, which send (x, y) to (a x + b y + e, c x + d y + f), and its weight. A 3D row has thirteen numbers.
- **Color by map** gives each map's points a color of its own, so you can see which copy is which. Otherwise the color shows how often points land in each pixel.

## Where it came from

John Hutchinson set out the mathematics of iterated function systems in their present form in 1981. Michael Barnsley and his co-workers at the Georgia Institute of Technology made them a way to draw pictures, and Barnsley's book *Fractals Everywhere* (1988) made them popular. The fern is from that book: Barnsley made it to resemble a real fern, the black spleenwort, *Asplenium adiantum-nigrum*, and changing its numbers a little grows other, "mutant" ferns.

## In the real world

Iterated function systems give simple models of some plants, leaves and ferns. They also led to fractal image compression, which Barnsley led from 1985 at Georgia Tech: it stores a picture as maps that copy parts of the picture onto other parts, because parts of an image often resemble other parts. Barnsley and Alan Sloan founded Iterated Systems in 1987 to sell it, Barnsley's student Arnaud Jacquin wrote the first program that found the maps automatically in 1992, and its best-known use was in Microsoft's Encarta encyclopedia.
