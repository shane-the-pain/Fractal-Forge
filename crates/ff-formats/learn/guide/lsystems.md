+++
title = "L-systems"
line = "Grow a picture from a word: rewrite every letter by its rule, again and again, then let a turtle draw the result."
kind = "type"
types = ["lsystem"]
related = ["self-similarity", "ifs", "sierpinski", "formulas"]
terms = ["L-system", "self-similarity", "fractal dimension", "fractal"]
keywords = ["Lindenmayer", "turtle", "Koch", "snowflake", "dragon", "plant", "grammar", ".l"]
tries = [
  { title = "The Koch snowflake", scene = "Snowflake", look = { palette = "Ice" } },
  { title = "The dragon curve", scene = "Dragon", look = { palette = "Ember" } },
  { title = "A branching plant", scene = "Sapling", look = { palette = "Moss" } },
]
links = [
  { title = "L-system, Wikipedia", url = "https://en.wikipedia.org/wiki/L-system" },
  { title = "The Algorithmic Beauty of Plants, Wikipedia", url = "https://en.wikipedia.org/wiki/The_Algorithmic_Beauty_of_Plants" },
  { title = "Koch snowflake, Wikipedia", url = "https://en.wikipedia.org/wiki/Koch_snowflake" },
]
+++

## The rule

An [[L-system]] grows a picture from a word. Start with a short string of symbols, the axiom, and rewrite every symbol at once by its rule. Do it again to the result, and again: each round is one order. Then a turtle reads the final string as drawing instructions. `F` means draw a line forward, `+` and `-` mean turn left or right by a set angle, and `[` and `]` mean remember where you are and go back there, which is how branches are made.

The Koch snowflake shows the idea. Start with a triangle, `F--F--F` with 60° turns, and replace every `F` by `F+F--F+F`: a line with a triangular bump in its middle. Each order puts a bump on every line, and the outline crinkles without end.

### More

Letters that are not drawing commands, such as X and Y, carry growth instructions: they are rewritten like the others, and the turtle skips them. The dragon curve uses two of them to fold its line in on itself, and the plant uses one as a bud that sprouts new branches each order.

Unlike most types here, an L-system is not a set of points that pass a test. It is the path of a turtle following instructions, so each order is a finished drawing, and the fractal is what the drawings approach as the order grows. Each order of the snowflake has four times as many lines as the one before, each a third as long.

### Math

A deterministic, context-free L-system (a D0L-system) has an alphabet, an axiom ω and one production per symbol, all applied in parallel. For the Koch rule `F` → `F+F--F+F` the length of the curve grows by 4/3 each order, so the limit has infinite length while the snowflake encloses a finite area, and the curve's similarity dimension is log 4 / log 3 ≈ 1.26.

## What the parameters do

- **Order** is how many rounds of rewriting to do before drawing. Each order multiplies the length of the string, so high orders take longer to draw and fill the screen with detail.

## Where it came from

The Hungarian theoretical biologist and botanist Aristid Lindenmayer introduced L-systems in 1968 at the University of Utrecht, to describe how plant cells divide and how simple organisms such as algae develop. With Przemysław Prusinkiewicz he wrote *The Algorithmic Beauty of Plants* (Springer-Verlag, 1990), the first comprehensive book on simulating plant development by computer with L-systems. Fractint draws L-systems with turtle graphics, treating each symbol as a command to the turtle. The Koch curve itself is older: Helge von Koch described it in 1904.

## In the real world

L-systems remain a standard way to model how plants grow, from the order of branches to the arrangement of leaves, and to generate plants for computer graphics. They have also been used in architectural design and city modelling, and they draw many classic fractals, such as the curves here, in a few lines of rules.
