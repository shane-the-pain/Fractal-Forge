+++
title = "Self-similarity and dimension"
line = "Shapes made of smaller copies of themselves, and the dimensions between 1 and 2 that measure how crinkled they are."
kind = "topic"
related = ["sierpinski", "lsystems", "ifs", "mandelbrot", "deep-zoom"]
terms = ["self-similarity", "fractal", "fractal dimension", "minibrot"]
keywords = ["dimension", "Hausdorff", "box counting", "coastline", "Koch", "Richardson", "scale", "copies"]
tries = [
  { title = "Exact copies: the Koch snowflake", scene = "Snowflake", look = { palette = "Ice" } },
  { title = "Exact copies: Barnsley's fern", scene = "Fern", look = { palette = "Moss" } },
  { title = "Near copies: a minibrot", scene = "Minibrot", look = { mode = "log", palette = "Forge", density = 1.5, auto_max_iter = true } },
]
links = [
  { title = "Self-similarity, Wikipedia", url = "https://en.wikipedia.org/wiki/Self-similarity" },
  { title = "Fractal dimension, Wikipedia", url = "https://en.wikipedia.org/wiki/Fractal_dimension" },
  { title = "Coastline paradox, Wikipedia", url = "https://en.wikipedia.org/wiki/Coastline_paradox" },
]
+++

## The idea

A shape is self-similar when a part of it, enlarged, looks like the whole. Some fractals are exactly self-similar: each corner of the Sierpiński triangle is the whole triangle at half the size, and each side of the Koch snowflake is made of four copies of itself at a third of the size. Others are only nearly so: the Mandelbrot set holds endless small copies of itself, the [[minibrot|minibrots]], but each is slightly distorted and wrapped in different filaments. Natural shapes such as coastlines, clouds and ferns are self-similar in a statistical sense: a close-up shows the same kind of roughness as the whole.

Self-similar shapes have dimensions that are not whole numbers. Halve a line and you get 2 copies of it; halve a square in both directions and you get 4 = 2² copies; a cube gives 8 = 2³. The power is the dimension. Halving the Sierpiński triangle gives 3 copies, so its dimension d solves 2ᵈ = 3: d ≈ 1.585, more than a line and less than an area.

### More

The Koch curve is 4 copies at a third of the size, so 3ᵈ = 4 and d = log 4 / log 3 ≈ 1.26. Shapes that are not made of exact copies are measured by box counting: cover the shape with a grid of boxes and count the boxes it touches. Halve the boxes' size and the count doubles for a line and quadruples for an area; for a fractal it grows by 2ᵈ, which gives its [[fractal dimension]].

The edge of the Mandelbrot set is as crinkled as a curve can be: Mitsuhiro Shishikura proved in 1998 that its dimension is 2.

### Math

A set made of N copies of itself scaled by r has similarity dimension d = log N / log(1/r); with different ratios rᵢ, d solves r₁ᵈ + … + r_Nᵈ = 1. The box-counting dimension is the limit of log N(s) / log(1/s) as s → 0, where N(s) is the number of boxes of side s that meet the set. The Hausdorff dimension, which Felix Hausdorff defined in 1918, is the most general; for a self-similar set whose copies overlap only at their edges, all three agree.

## Where it came from

Helge von Koch described his curve in 1904 and Wacław Sierpiński his triangle in 1915, and in 1918 Felix Hausdorff extended the idea of dimension to numbers that are not whole. Lewis Fry Richardson, measuring coastlines and borders, found that the measured length keeps growing as the ruler gets shorter. Benoit Mandelbrot built on his data in the 1967 paper "How Long Is the Coast of Britain? Statistical Self-Similarity and Fractional Dimension", which gave the west coast of Britain a dimension of about 1.25, and in 1975 he coined the word fractal, from the Latin fractus, "broken".

## In the real world

Statistical self-similarity is all around: coastlines, clouds, river networks, mountain ranges, lightning, trees, blood vessels and neurons show similar structure over a range of scales, though never at every scale as a mathematical fractal does. Engineers use it too: Nathan Cohen began building fractal antennas in 1988, and their self-similar shapes let one small antenna work well at several frequencies at once, which makes them useful in mobile phones.
