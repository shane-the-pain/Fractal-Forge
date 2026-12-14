+++
title = "Deep zoom"
line = "How Fractal Forge zooms far past the limits of ordinary computer numbers: one orbit worked out with as many digits as it takes, and every pixel as a tiny difference from it."
kind = "topic"
related = ["mandelbrot", "self-similarity", "color", "fractint"]
terms = ["magnification", "floating point", "perturbation", "minibrot", "max iterations"]
keywords = ["deep", "zoom", "precision", "digits", "perturbation", "floatexp", "reference orbit", "glitch", "bignum"]
tries = [
  { title = "Ten trillion times closer", scene = "Deep13", look = { mode = "log", palette = "Forge", density = 1.25 } },
  { title = "10 to the 30th", scene = "Deep30", look = { mode = "log", palette = "Ice", density = 1.25 } },
  { title = "A minibrot at 2 × 10 to the 40th", scene = "Deep40", look = { mode = "log", palette = "Forge", density = 1.25 } },
]
links = [
  { title = "Plotting algorithms for the Mandelbrot set, Wikipedia", url = "https://en.wikipedia.org/wiki/Plotting_algorithms_for_the_Mandelbrot_set" },
  { title = "IEEE 754, Wikipedia", url = "https://en.wikipedia.org/wiki/IEEE_754" },
  { title = "Arbitrary-precision arithmetic, Wikipedia", url = "https://en.wikipedia.org/wiki/Arbitrary-precision_arithmetic" },
]
+++

## The idea

Zooming in makes the view narrower. At a [[magnification]] of 10¹³ the screen shows a piece of the plane ten trillion times narrower than the view of the whole set, and neighboring pixels differ only in about the sixteenth digit. To draw it, the computer must tell those numbers apart, and follow each pixel's orbit for thousands of steps without the tiny differences between them being lost to rounding.

Graphics cards are fastest with 32-bit [[floating point]] numbers, which keep about 7 significant digits: enough up to a magnification of about ten thousand. Past that, Fractal Forge switches to [[perturbation]]. It works out one reference orbit, at the center of the view, on the CPU, with as many digits as the depth needs. The graphics card then follows every pixel as a small difference from that reference. The differences are tiny, but they need only a few digits; past about 10²², where they would become too small even for the exponents of 32-bit numbers, the app gives each one an exponent of its own (floatexp). The status bar shows which arithmetic is in use.

### More

Deep views also need more steps. Near the set, orbits take longer to show whether they escape, so the deeper the view, the higher [[max iterations]] has to be; the views here use up to 12,000. The **Scale with depth** option raises it as you zoom.

Two refinements make perturbation fast and reliable. Bilinear approximation skips hundreds of steps at once while a pixel's difference is small enough to follow a simple linear rule. Rebasing switches a pixel to the reference orbit that starts at 0 whenever the pixel's own orbit passes closer to 0 than to the reference: that is where perturbation used to go wrong, with glitches, patches of wrong, flat color. Any pixel that still goes wrong is found and computed again with a reference of its own.

### Math

With the reference orbit Zₙ at c₀ and a pixel at c = c₀ + δc, write zₙ = Zₙ + δzₙ. For z² + c, δzₙ₊₁ = 2Zₙδzₙ + δzₙ² + δc, exactly. Only the reference needs many digits while it is computed; stored with the GPU's 7 digits, Zₙ still gives each δzₙ to about 7 digits of its own size, which is all a pixel needs. While δzₙ is small, the steps are nearly linear, δzₙ₊ₗ ≈ Aₗδzₙ + Bₗδc, with Aₗ and Bₗ worked out once per stretch of the reference orbit: that is the bilinear approximation. Rounding hurts when |zₙ| becomes much smaller than |Zₙ|; rebasing replaces Zₙ by the orbit of 0 and δzₙ by zₙ before that can happen.

## Where it came from

Fractal programs used to zoom deep by computing every pixel with arbitrary precision, which gets slower the deeper you go. Perturbation changed that: K. I. Martin's program SuperFractalThing showed that one high-precision reference orbit, with fast hardware arithmetic for every pixel's difference from it and a series approximation to skip the first steps, is enough. Fractal programs have refined the method since; rebasing and bilinear approximation, which Fractal Forge uses, are two of those refinements.

## In the real world

Limited digits are a problem wherever computers calculate. Most computers store real numbers in the IEEE 754 floating-point format, in which a 64-bit number keeps about 16 significant digits. When that is not enough, programs use arbitrary-precision arithmetic, with as many digits as memory allows: public-key cryptography works with whole numbers hundreds of digits long, and mathematicians use it to compute constants such as π to millions of digits and more.
