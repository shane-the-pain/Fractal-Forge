+++
title = "Color"
line = "The fractal is a grid of numbers; the coloring mode and the palette decide what you see, and changing them never computes the fractal again."
kind = "topic"
related = ["mandelbrot", "fractint", "deep-zoom", "complex-numbers"]
terms = ["palette", "smooth coloring", "distance estimate", "escape", "bailout"]
keywords = ["color", "colour", "palette", "smooth", "bands", "distance", "angle", "decomposition", "cycling", "gradient", "density", "Oklab", "colormap"]
tries = [
  { title = "Classic bands, as Fractint drew them", scene = "Seahorses", look = { mode = "classic", palette = "Fractint VGA" } },
  { title = "Smooth", scene = "Seahorses", look = { mode = "smooth", palette = "Forge", density = 0.05 } },
  { title = "Distance to the set", scene = "Seahorses", look = { mode = "distance", palette = "Grayscale", density = 0.3 } },
  { title = "The angle of escape", scene = "Seahorses", look = { mode = "angle", palette = "Spectrum", density = 1.0 } },
]
links = [
  { title = "Plotting algorithms for the Mandelbrot set, Wikipedia", url = "https://en.wikipedia.org/wiki/Plotting_algorithms_for_the_Mandelbrot_set" },
  { title = "Mode 13h, Wikipedia", url = "https://en.wikipedia.org/wiki/Mode_13h" },
  { title = "Oklab color space, Wikipedia", url = "https://en.wikipedia.org/wiki/Oklab_color_space" },
]
+++

## The idea

An escape-time fractal is computed once, as a few numbers for each pixel: how many steps its orbit took to escape, and where it was when it did. Coloring is a separate, much quicker step that turns those numbers into colors with a [[palette]], a looping list of colors. So changing the palette or the coloring mode, or cycling the colors, never computes the fractal again.

The coloring mode decides which number becomes a color:

- **Classic** uses the whole number of steps, one palette entry per step, as Fractint did, so the edges between step counts show as sharp bands.
- **Smooth** adds a fraction for how far past the [[bailout]] the orbit went on its last step, so the bands blend into each other: [[smooth coloring]].
- **Log smooth**, the default, uses the logarithm of the smooth count, so the bands stay a similar width however deep you zoom.
- **Distance estimate** colors by how far each pixel is from the set, which brings out thin filaments: the [[distance estimate]].
- **Angle** colors by the direction of z when it escaped, which shows a hidden pattern of rays and rings.

Points that never escape get the inside color.

### More

**Density** sets how many times the palette repeats over the range of values, and **offset** shifts where it starts. **Color cycling** moves the colors along the palette over time, so the bands seem to flow in or out of the set: a Fractint classic. **Edge shading** darkens pixels close to the set, using the distance estimate.

The Distance coloring is worked out from how quickly the smooth count changes from one pixel to the next: where the count changes fast, the set is close. Fractal Forge also keeps Fractint's other ways of coloring, its inside and outside options, which color by the orbit's last value, its closest approach to 0, the length of the cycle it falls into, and more.

### Math

With bailout B on |z|², degree d and escape after n steps, the smooth count is ν = n + 1 − log_d(ln|zₙ|² / ln B). For zᵈ + c it equals 1 − log_d(2G / ln B), where G = lim ln|zₙ| / dⁿ is the potential, so ν is continuous across the boundaries between step counts and goes up by one each time G is divided by d. Log smooth uses ln ν. The distance to the set is roughly G / |∇G| = 1 / (ln d · |∇ν|), and the Distance coloring estimates |∇ν| from neighboring pixels. The Angle coloring uses arg zₙ / 2π.

## Where it came from

Fractint drew in the 256-color VGA modes of late-1980s PCs. In those modes the 256 colors on screen were a palette held by the display hardware, each chosen from 262,144 possible colors, so changing the palette recolored the whole screen at once without drawing anything: that is how Fractint's color cycling could run smoothly on the PCs of the day. Its Classic mode and the Fractint VGA palette are kept here so that Fractint's files look the way they did.

## In the real world

Turning numbers into colors is everyday science: weather maps, medical scans and heat maps all do it with a palette, which scientists call a colormap. Fractal Forge's own gradients blend their colors in Oklab, a color space Björn Ottosson introduced in 2020 so that equal steps look about equally different, which keeps gradients even and stops hues turning muddy in between. Oklab is now in the drafts of the CSS Color standards for the web.
