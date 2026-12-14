+++
title = "Fractint"
line = "The freeware fractal program for PCs, first released in 1988, and the ideas from it that Fractal Forge keeps."
kind = "topic"
related = ["color", "formulas", "mandelbrot", "deep-zoom"]
terms = ["palette", "floating point", "max iterations"]
keywords = ["Fractint", "FRACT386", "Stone Soup", "Iterated Dynamics", "DOS", "VGA", ".par", ".frm", ".map", "history", "Bert Tyler", "integer"]
tries = [
  { title = "As Fractint drew it", scene = "Mandelbrot", look = { mode = "classic", palette = "Fractint VGA" } },
  { title = "As Fractal Forge draws it", scene = "Mandelbrot", look = { mode = "log", palette = "Forge", density = 1.25, offset = 0.15 } },
]
links = [
  { title = "Fractint, Wikipedia", url = "https://en.wikipedia.org/wiki/Fractint" },
  { title = "Iterated Dynamics manual", url = "https://legalizeadulthood.github.io/iterated-dynamics/" },
]
+++

## The idea

Fractint is a freeware fractal program for PCs, first released in 1988, and Fractal Forge is inspired by it. Fractal Forge reads Fractint's files: `.par` files of saved pictures, `.frm` formulas, `.map` palettes, `.l` L-systems and `.ifs` systems. So pictures made with Fractint open here and look the way they did.

Fractint was fast on the PCs of its day because it calculated with whole numbers. Its first versions used only integer arithmetic, which drew much faster on computers without a math coprocessor, where [[floating point]] arithmetic was slow. That is where its name comes from: fractal plus integer.

### More

Fractal Forge keeps much of what made Fractint good: its fractal types, its files, its formula language, its coloring options and color cycling. Underneath, almost everything is new. Pictures are computed on the graphics card; deep zooms use perturbation; coloring is a separate pass, so palettes change instantly; and the Classic coloring mode with the Fractint VGA palette draws as Fractint did, for the files that expect it.

## Where it came from

Bert Tyler wrote the first versions, released in 1988 as FRACT386, basing it on a Mandelbrot generator for a TI processor; in February 1989 the program was renamed Fractint. It was freeware, written by a group of volunteers who called themselves the Stone Soup Group, after the folk tale in which a village makes a meal by everyone adding something to the pot. It was ported to other computers, the Atari ST among them, and Iterated Dynamics, an open-source program under the GPL, continues it as a fork of Fractint 20.04.

## In the real world

Fractint saved a picture as a few lines in a `.par` file: every setting needed to compute it again, in very little disk space compared with the image itself. Fractal Forge keeps the idea: its pictures save as the same kind of text, and its PNG images carry their parameters inside them, so opening one brings back the fractal, not just the picture.
