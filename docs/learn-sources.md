# Sources for the learning content

The text of the Explain panel (`crates/ff-formats/learn/explain.toml`) and the glossary (`crates/ff-formats/learn/glossary.toml`) is original, written for Fractal Forge. This file lists what its statements were checked against, so a reviewer can check them again, and it is the list of outside links the app may show: a test (`learn::tests::every_link_is_https_and_listed_in_the_sources`) fails if the content links anywhere not listed here, and another (`every_block_id_is_in_the_sources`) fails if a block has no entry below.

Statements about the view on screen (whether `c` is in the set, its period, its bulb, the distance estimate, the depth) are not taken from sources: the app computes them (`ff-core` `explain`), and its tests check them against known points.

## References

| Key | Reference | Link |
| --- | --- | --- |
| Milnor | John Milnor, *Dynamics in One Complex Variable* (introductory lectures, 1990; 3rd ed. Princeton, 2006) | https://arxiv.org/abs/math/9201272 |
| W-M | Wikipedia, "Mandelbrot set" | https://en.wikipedia.org/wiki/Mandelbrot_set |
| W-J | Wikipedia, "Julia set" | https://en.wikipedia.org/wiki/Julia_set |
| W-FJ | Wikipedia, "Filled Julia set" | https://en.wikipedia.org/wiki/Filled_Julia_set |
| W-Q | Wikipedia, "Complex quadratic polynomial" | https://en.wikipedia.org/wiki/Complex_quadratic_map |
| W-Mis | Wikipedia, "Misiurewicz point" | https://en.wikipedia.org/wiki/Misiurewicz_point |
| W-R | Wikipedia, "Douady rabbit" | https://en.wikipedia.org/wiki/Douady_rabbit |
| W-P | Wikipedia, "Plotting algorithms for the Mandelbrot set" | https://en.wikipedia.org/wiki/Plotting_algorithms_for_the_Mandelbrot_set |
| W-Cx | Wikipedia, "Complex number" | https://en.wikipedia.org/wiki/Complex_number |
| W-CD | Wikipedia, "Complex dynamics" | https://en.wikipedia.org/wiki/Complex_dynamics |
| W-O | Wikipedia, "Orbit (dynamics)" | https://en.wikipedia.org/wiki/Orbit_(dynamics) |
| W-Con | Wikipedia, "Connected space" | https://en.wikipedia.org/wiki/Connected_space |
| W-TD | Wikipedia, "Totally disconnected space" | https://en.wikipedia.org/wiki/Totally_disconnected_space |
| W-C | Wikipedia, "Cantor set" | https://en.wikipedia.org/wiki/Cantor_set |
| W-F | Wikipedia, "Fractal" | https://en.wikipedia.org/wiki/Fractal |
| W-FD | Wikipedia, "Fractal dimension" | https://en.wikipedia.org/wiki/Fractal_dimension |
| W-SS | Wikipedia, "Self-similarity" | https://en.wikipedia.org/wiki/Self-similarity |
| W-IEEE | Wikipedia, "IEEE 754" | https://en.wikipedia.org/wiki/IEEE_754 |
| W-AP | Wikipedia, "Arbitrary-precision arithmetic" | https://en.wikipedia.org/wiki/Arbitrary-precision_arithmetic |
| W-NM | Wikipedia, "Newton's method" | https://en.wikipedia.org/wiki/Newton's_method |
| W-NF | Wikipedia, "Newton fractal" | https://en.wikipedia.org/wiki/Newton_fractal |
| W-A | Wikipedia, "Attractor" | https://en.wikipedia.org/wiki/Attractor |
| W-L | Wikipedia, "Lorenz system" | https://en.wikipedia.org/wiki/Lorenz_system |
| W-H | Wikipedia, "Hénon map" | https://en.wikipedia.org/wiki/Henon_attractor |
| W-CT | Wikipedia, "Chaos theory" | https://en.wikipedia.org/wiki/Chaos_theory |
| W-IFS | Wikipedia, "Iterated function system" | https://en.wikipedia.org/wiki/Iterated_function_system |
| W-BF | Wikipedia, "Barnsley fern" | https://en.wikipedia.org/wiki/Barnsley_fern |
| W-Col | Wikipedia, "Collage theorem" | https://en.wikipedia.org/wiki/Collage_theorem |
| W-LS | Wikipedia, "L-system" | https://en.wikipedia.org/wiki/L-system |
| MW-M | Wolfram MathWorld, "Mandelbrot Set" | https://mathworld.wolfram.com/MandelbrotSet.html |
| MW-J | Wolfram MathWorld, "Julia Set" | https://mathworld.wolfram.com/JuliaSet.html |
| MW-D | Wolfram MathWorld, "Dendrite Fractal" | https://mathworld.wolfram.com/DendriteFractal.html |
| Yale | Frame, Mandelbrot and Neger, *Fractal Geometry* (Yale), "Internal angles of the bulbs" | https://gauss.math.yale.edu/fractals/MandelSet/MandelCombinatorics/IntAng/IntAng.html |
| DH | A. Douady and J. H. Hubbard, "Itération des polynômes quadratiques complexes", C. R. Acad. Sci. Paris 294 (1982) | (cited in W-M) |
| Shi | M. Shishikura, "The Hausdorff dimension of the boundary of the Mandelbrot set and Julia sets", Annals of Mathematics 147 (1998) | (cited in W-M) |
| Tan | Tan Lei, "Similarity between the Mandelbrot set and Julia sets", Comm. Math. Phys. 134 (1990) | (cited in W-M, W-Mis) |
| Hut | J. E. Hutchinson, "Fractals and self similarity", Indiana Univ. Math. J. 30 (1981) | (cited in W-IFS) |
| Cay | A. Cayley, "The Newton–Fourier imaginary problem", American Journal of Mathematics 2 (1879) | (cited in W-NF) |

## Explain blocks

| Block | Statements checked | Sources |
| --- | --- | --- |
| `mandelbrot-intro` | Definition by the bounded orbit of 0; escape once \|z\| > 2; M in the disk of radius 2; M connected (Douady and Hubbard, 1982); boundary of dimension 2 (Shishikura); points inside give connected Julia sets, outside give dust | W-M, MW-M, DH, Shi, Milnor |
| `multibrot-intro` | 0 is the only critical point of zᵈ + c, so the connected-or-Cantor dichotomy holds; the set is symmetric under turns by 2π/(d − 1) | Milnor, W-M ("Generalizations") |
| `julia-intro` | Filled Julia set and Julia set as its boundary; chaotic dynamics on J, normality on the Fatou set | W-J, W-FJ, MW-J, Milnor |
| `mandelbrot-form-other`, `mandelbrot-form-alone`, `start-offset`, `julia-form-other`, `other-intro`, `formula-intro` | Descriptions of how the app draws these types (no mathematical claims beyond "escape-time") | SPEC.md, `ff-formula` |
| `newton-basins`, `newton-steps`, `newton-complex` | Newton's method; Cayley's 1879 question; with two roots the basins are half-planes; with three or more every basin boundary is the whole Julia set of the Newton map | W-NM, W-NF, Cay, Milnor |
| `lsystem-intro` | Rewriting rules drawn by a turtle | W-LS |
| `ifs-intro` | The attractor as the unique non-empty compact set fixed by the union of the maps (Hutchinson, 1981); the chaos game converges to it; Barnsley's fern (*Fractals Everywhere*, 1988; four maps); the collage theorem | W-IFS, W-BF, W-Col, Hut |
| `ifs-intro-loose` | Hutchinson's theorem needs every map to be a contraction; shown only when the app finds a map that stretches some distance (largest singular value of its linear part at least 1) | W-IFS, Hut |
| `attractor-intro` | Orbit plots; strange attractors | W-A, W-L, W-H |
| `orbits-intro` | Plots of many orbits of one map drawn together (how the app draws the KAM torus and popcorn types) | W-O, `ff-core` `attractor` |
| `julia-c-cardioid` | Main cardioid: attracting fixed point, c = λ/2 − λ²/4; J a quasicircle, K a closed disk; c = 0 gives the unit circle | W-Q, Milnor |
| `julia-c-bulb` | The p/q bulb: an attracting q-cycle with rotation number p/q about α; q basins meeting at α (and its preimages); the basilica (c = −1) and the Douady rabbit | W-Q, W-R, Yale, Milnor |
| `julia-c-component`, `julia-c-inside-higher` | Hyperbolic components; the multiplier map onto the unit disk (Douady and Hubbard) | W-M, Milnor |
| `julia-c-outside` | If the critical orbit escapes, J = K is a Cantor set (Fatou, Julia) | W-J, W-C, Milnor |
| `julia-c-near` | Distance estimate (the app's computation; accurate to within a factor of two by the Koebe quarter theorem) | W-P, Milnor |
| `julia-c-misiurewicz`, `julia-c-misiurewicz-higher`, `julia-c-misiurewicz-likely` | Misiurewicz points: strictly preperiodic critical point landing on a repelling cycle; J a dendrite (for zᵈ + c as for z² + c: a polynomial whose critical points are all strictly preperiodic has a dendrite Julia set); the orbit of 0 for c = i; Tan Lei's similarity theorem (quadratic only, so that block is for d = 2) | W-Mis, MW-D, Tan, Milnor |
| `julia-c-edge-likely` | Parabolic parameters on the boundary of a hyperbolic component (multiplier of modulus 1); a neutral cycle's Julia set is connected but need not be thin (c = 1/4 gives the "cauliflower"), so `centre-edge-likely` claims only one piece | W-M, Milnor |
| `julia-c-inside-likely`, `centre-inside-likely`, `centre-edge-likely` | Descriptions of the app's computation ("stayed bounded for tens of thousands of steps") | `ff-core` `explain` |
| `centre-cardioid`, `centre-bulb`, `centre-component`, `centre-outside`, `centre-edge` | As the matching `julia-c-*` blocks | as above |
| `scale` | The size comparisons: Earth's diameter 12,742 km; a light year 9.46 × 10¹⁵ m; the observable universe about 8.8 × 10²⁶ m across; a proton about 1.7 × 10⁻¹⁵ m; the Planck length 1.6 × 10⁻³⁵ m; everyday sizes rounded | standard reference values |
| `deep` | 64-bit floating point keeps about 16 significant digits; perturbation from a high-precision reference orbit | W-IEEE, W-AP, W-P |
| `coloring` | How the app colors (escape time, smooth coloring, distance estimate, Fractint's inside and outside modes) | SPEC.md, `ff-color` |

## Glossary

| Term | Statements checked | Sources |
| --- | --- | --- |
| iteration, orbit, escape, bailout, max iterations | Escape radius 2 for z² + c; Fractint's bailout compares \|z\|² | W-O, W-P, W-M |
| complex number, complex plane | i² = −1; multiplication multiplies moduli and adds arguments | W-Cx |
| Mandelbrot set | Brooks and Matelski 1978; Mandelbrot's pictures, 1980; connected (Douady and Hubbard, 1982) | W-M, MW-M, DH |
| Julia set, Julia constant, parameter plane, dynamical plane | Julia and Fatou, around 1918; the dichotomy decided by the orbit of 0 | W-J, W-FJ, MW-J, W-CD |
| connected, Cantor dust | Fatou–Julia dichotomy for z² + c; Cantor's middle-thirds set, 1883 | W-Con, W-TD, W-C, Milnor |
| dendrite, Misiurewicz point | Misiurewicz Julia sets are dendrites; the orbit for c = i; Tan Lei 1990 | W-Mis, MW-D, Tan |
| cardioid, bulb, period, cycle, attracting, multiplier, critical point, minibrot | p/q bulbs, periods, the Farey pattern of bulb sizes, the antenna count; multiplier map; density of hyperbolicity is open; small copies throughout the boundary | W-M, W-Q, Yale, Milnor |
| self-similarity, fractal, fractal dimension | "Fractal" coined by Mandelbrot in 1975; Koch snowflake dimension log 4 / log 3 ≈ 1.26; Shishikura's theorem | W-F, W-FD, W-SS, Shi |
| magnification, floating point, perturbation | 64-bit floats keep about 16 digits, 32-bit about 7; the smallest normal 32-bit float is about 1.2 × 10⁻³⁸; perturbation in fractal software from about 2013 | W-IEEE, W-AP, W-P |
| Newton's method, root, basin of attraction | Newton and Raphson, late 1600s; basin boundaries equal the Julia set | W-NM, W-NF, W-A, Milnor |
| iterated function system, chaos game | Hutchinson 1981; Barnsley's ferns in the 1980s | W-IFS, W-BF, Hut |
| attractor, strange attractor, chaos | Lorenz 1963, a convection model; the "butterfly effect" | W-A, W-L, W-H, W-CT |
| L-system | Lindenmayer, 1968, for simple plants and algae | W-LS |
| palette, smooth coloring, distance estimate | Normalized iteration count; the distance estimate \|z\| log\|z\| / \|z′\| is within a factor of two of the true distance (Koebe quarter theorem) | W-P, Milnor |
