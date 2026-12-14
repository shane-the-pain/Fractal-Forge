# Sources for the learning content

The text of the Explain panel (`crates/ff-formats/learn/explain.toml`), the glossary (`crates/ff-formats/learn/glossary.toml`) and the Field guide (`crates/ff-formats/learn/guide/*.md`) is original, written for Fractal Forge. This file lists what its statements were checked against, so a reviewer can check them again, and it is the list of outside links the app may show: a test (`learn::tests::every_link_is_https_and_listed_in_the_sources`) fails if the content links anywhere not given as a whole Link cell of the References table, `every_block_id_is_in_the_sources` fails if a block has no entry below, and `every_page_has_the_outline_and_its_sources` fails if a Field guide page has none.

Statements about the view on screen (whether `c` is in the set, its period, its bulb, the distance estimate, the depth) are not taken from sources: the app computes them (`ff-core` `explain`), and its tests check them against known points.

The Field guide's "Try it" views (`crates/ff-formats/learn/guide.par`) are original: views chosen for Fractal Forge of its built-in types, and formulas, L-systems and IFS written out for it from textbook mathematics (the Barnsley fern's four maps as published in *Fractals Everywhere*, the Koch snowflake and dragon curve rules, the Sierpiński triangle's three halvings). None is copied from Fractint's collections.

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
| W-IF | Wikipedia, "Iterated function" | https://en.wikipedia.org/wiki/Iterated_function |
| W-FP | Wikipedia, "Fixed point (mathematics)" | https://en.wikipedia.org/wiki/Fixed_point_(mathematics) |
| W-CP | Wikipedia, "Complex plane" | https://en.wikipedia.org/wiki/Complex_plane |
| W-LM | Wikipedia, "Logistic map" | https://en.wikipedia.org/wiki/Logistic_map |
| MW-LM | Wolfram MathWorld, "Logistic Map" | https://mathworld.wolfram.com/LogisticMap.html |
| Yale-LM | Frame, Mandelbrot and Neger, *Fractal Geometry* (Yale), "The logistic map and the Mandelbrot set" | https://gauss.math.yale.edu/fractals/MandelSet/MandelDef/LogisticMand/LogisticMand.html |
| W-Feig | Wikipedia, "Feigenbaum constants" | https://en.wikipedia.org/wiki/Feigenbaum_constants |
| W-MB | Wikipedia, "Multibrot set" | https://en.wikipedia.org/wiki/Multibrot_set |
| MW-BS | Wolfram MathWorld, "Burning Ship Fractal" | https://mathworld.wolfram.com/BurningShipFractal.html |
| W-OR | Wikipedia, "Otto Rössler" | https://en.wikipedia.org/wiki/Otto_R%C3%B6ssler |
| W-RA | Wikipedia, "Rössler attractor" | https://en.wikipedia.org/wiki/R%C3%B6ssler_attractor |
| W-BE | Wikipedia, "Butterfly effect" | https://en.wikipedia.org/wiki/Butterfly_effect |
| W-MH | Wikipedia, "Michel Hénon" | https://en.wikipedia.org/wiki/Michel_H%C3%A9non |
| W-Pick | Wikipedia, "Clifford A. Pickover" | https://en.wikipedia.org/wiki/Clifford_A._Pickover |
| W-KAM | Wikipedia, "Kolmogorov–Arnold–Moser theorem" | https://en.wikipedia.org/wiki/Kolmogorov%E2%80%93Arnold%E2%80%93Moser_theorem |
| He69 | M. Hénon, "Numerical study of quadratic area-preserving mappings", Quarterly of Applied Mathematics 27 (1969), 291–312 | https://www.ams.org/qam/1969-27-03/S0033-569X-1969-0253513-5/ |
| Drexel | Drexel University, PHYS 305 course notes on the Hénon map (the KAM torus map's equations; Froeschlé 1968, Hénon 1969) | https://www.physics.drexel.edu/~valliere/PHYS305/Henon_Map/Henon_Map_story |
| W-KG | Wikipedia, "Kirkwood gap" | https://en.wikipedia.org/wiki/Kirkwood_gap |
| Bourke | Paul Bourke, "Popcorn fractal" | https://paulbourke.net/fractals/popcorn/ |
| Flame | S. Draves and E. Reckase, "The Fractal Flame Algorithm" (2003, revised 2008) | https://flam3.com/flame_draves.pdf |
| Ush | S. Ushiki, "Phoenix", IEEE Transactions on Circuits and Systems 35 (1988), 788–789 | https://doi.org/10.1109/31.1825 |
| W-IIR | Wikipedia, "Infinite impulse response" | https://en.wikipedia.org/wiki/Infinite_impulse_response |
| DSI | B. Derrida, L. De Seze and C. Itzykson, "Fractal structure of zeros in hierarchical models", Journal of Statistical Physics 33 (1983) | https://doi.org/10.1007/BF01018834 |
| W-LY | Wikipedia, "Lee–Yang theorem" | https://en.wikipedia.org/wiki/Lee%E2%80%93Yang_theorem |
| W-Cu | Wikipedia, "Curie temperature" | https://en.wikipedia.org/wiki/Curie_temperature |
| BoF | H.-O. Peitgen and P. H. Richter, *The Beauty of Fractals* (Springer, 1986), table of contents | https://doi.org/10.1007/978-3-642-61717-1 |
| W-ABP | Wikipedia, "The Algorithmic Beauty of Plants" | https://en.wikipedia.org/wiki/The_Algorithmic_Beauty_of_Plants |
| W-K | Wikipedia, "Koch snowflake" | https://en.wikipedia.org/wiki/Koch_snowflake |
| W-ST | Wikipedia, "Sierpiński triangle" | https://en.wikipedia.org/wiki/Sierpi%C5%84ski_triangle |
| W-Tet | Wikipedia, "Tetration" | https://en.wikipedia.org/wiki/Tetration |
| W-FC | Wikipedia, "Fractal compression" | https://en.wikipedia.org/wiki/Fractal_compression |
| W-CL | Wikipedia, "Coastline paradox" | https://en.wikipedia.org/wiki/Coastline_paradox |
| W-FA | Wikipedia, "Fractal antenna" | https://en.wikipedia.org/wiki/Fractal_antenna |
| W-Shi | Wikipedia, "Mitsuhiro Shishikura" | https://en.wikipedia.org/wiki/Mitsuhiro_Shishikura |
| W-13h | Wikipedia, "Mode 13h" | https://en.wikipedia.org/wiki/Mode_13h |
| W-Ok | Wikipedia, "Oklab color space" | https://en.wikipedia.org/wiki/Oklab_color_space |
| W-FI | Wikipedia, "Fractint" | https://en.wikipedia.org/wiki/Fractint |
| ID | Iterated Dynamics (Fractint's open-source successor), manual | https://legalizeadulthood.github.io/iterated-dynamics/ |
| FRM | Fractint's formula file `fractint.frm`, its opening comment (in Fractint's and Iterated Dynamics' distributions; not bundled here) | (file) |
| FCr | T. Wegner and M. Peterson, *Fractal Creations* (Waite Group Press, 1991) | (book) |
| M80 | B. B. Mandelbrot, "Fractal aspects of the iteration of z → λz(1 − z) for complex λ and z", Annals of the New York Academy of Sciences 357 (1980), 249–259 | (cited in W-M) |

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

## Field guide pages

The rule and parameter sections describe the rules the app runs (`ff-formula`, `ff-core`); the rows list their mathematical facts beyond the rule itself, and every history and real-world statement.

| Page | Statements checked | Sources |
| --- | --- | --- |
| `guide/mandelbrot-julia.md` | Fatou and Julia around 1918 (Julia's memoir 1918, Fatou from 1917), without pictures; computer pictures around 1980; Douady and Hubbard proved M connected (1982) and named it; near a Misiurewicz point a Julia set looks like M there (Tan Lei, 1990); along the real axis M lines up with the logistic map's bifurcation diagram, its windows and their cycle lengths | W-M, W-J, DH, Tan, W-LM, Yale-LM, Milnor |
| `guide/mandelbrot.md` | Escape once \|z\| > 2 (the inequality given); M in the disk of radius 2; connected (Douady and Hubbard, 1982), boundary of Hausdorff dimension 2 (Shishikura, 1998); the cardioid c = λ/2 − λ²/4; Brooks and Matelski 1978 (Kleinian groups); Mandelbrot's first pictures at IBM's Watson center, 1 March 1980; *Scientific American*, August 1985; the real axis from −2 to 1/4 and the logistic map; bulb sizes shrink by ratios tending to Feigenbaum's δ ≈ 4.669, the same for every map with one quadratic maximum | W-M, MW-M, DH, Shi, W-Q, W-LM, W-Feig, Milnor |
| `guide/julia.md` | Filled Julia set and its boundary; connected or dust, decided by the orbit of 0; Julia's 1918 memoir "Mémoire sur l'itération des fonctions rationnelles" and Fatou's papers from 1917; computer pictures around 1980; Douady's rabbit named after Adrien Douady, who studied these sets with John Hubbard; the basins of Newton's method meet on the Julia set of its rule | W-J, W-FJ, MW-J, W-R, W-NF, Milnor |
| `guide/higher-powers.md` | zᵈ + c has one critical point, so the connected-or-dust rule holds; (d − 1)-fold symmetry; the name Multibrot; Fractint's help files the zᵖ and zᶻ types under "Pickover Mandelbrot/Julia Types" and the Marks types under "Peterson Variations"; Pickover at IBM's Watson center, *Computers, Pattern, Chaos and Beauty* (1990); Mark Peterson, a Fractint author, co-wrote *Fractal Creations* (1991) | W-MB, W-M, Milnor, ID, W-Pick, FCr, W-FI |
| `guide/burning-ship.md` | Absolute values of the real and imaginary parts before squaring; Michelitsch and Rössler, "The 'Burning Ship' and Its Quasi-Julia Sets", *Computers & Graphics* 16 (1992), 435–438; the name from its look; Rössler's work in theoretical biochemistry and chaos theory at the University of Tübingen; his attractor later used to model chemical reactions | MW-BS, W-OR, W-RA |
| `guide/lambda.md` | Verhulst's logistic equation (19th century); May's 1976 *Nature* paper "Simple mathematical models with very complicated dynamics"; Mandelbrot's 1980 paper on z → λz(1 − z) (*Annals of the New York Academy of Sciences* 357); period 2 from 3 to about 3.449, doubling to chaos past about 3.5699, the period-3 window from about 3.828; Lorenz's use of the map in the 1960s; the λ-plane's two copies of the Mandelbrot set | W-LM, MW-LM, Yale-LM, W-M, M80 |
| `guide/newton.md` | Newton (1669), Raphson (1690), Simpson (1740); the square-root case known in the Old Babylonian period and called Heron's method; Cayley's question (1879), settled for two roots; basin boundaries are the Julia set of the Newton map; uses: square roots, reciprocals with only multiplication and subtraction, equations with no formula for their answer, optimization; sensitivity to the first guess | W-NM, W-NF, Cay, Milnor |
| `guide/phoenix.md` | The rule with its remembered value; the defaults p = 0.56667, q = −0.5; the degree option (zᵈ + p zᵈ⁻¹ + q y, and its form for d ≤ −3); Ushiki, "Phoenix", *IEEE Transactions on Circuits and Systems* 35 (1988), 788–789; recursive filters: most analog electronic filters and many digital ones; a linear feedback loop cannot be chaotic | Ush, ID, W-IIR, W-CT |
| `guide/magnet.md` | Lee and Yang (1952): zeros of the partition function at complex field values; Derrida, De Seze and Itzykson (1983): the zeros lie on the Julia set of the renormalization map; Peitgen and Richter's *The Beauty of Fractals* (1986), its chapter "Magnetism and Complex Boundaries" and special sections "Yang-Lee Zeros" and "Renormalization"; the partition function's zeros, which mark where the model can change phase, lie on the Julia set; physical values of c are whole numbers; Fractint's Magnet types; the stop tests (bailout 100, \|z − 1\|² below 2⁻¹⁵) are the app's; Curie temperature of iron 770 °C; complex temperature and field as a physicist's tool | W-LY, DSI, BoF, ID, W-Cu, `ff-formula` |
| `guide/function-types.md` | Functions as parameters (Fractint); Fractint's help credits the templates to Scott Taylor and Lee Skinner ("Scott Taylor / Lee Skinner Variations") and files fn + z² and fn + exp under "Pickover Mandelbrot/Julia Types"; iterated trigonometric and exponential functions as a branch of complex dynamics | ID, W-Pick, W-CD |
| `guide/barnsley.md` | The rules switch on a sign and are similarities with ratio \|c\|; from Barnsley's *Fractals Everywhere* (1988); Fractint's Barnsley M1 to M3 and J1 to J3; Iterated Systems founded with Alan Sloan in 1987 | ID, W-BF, W-IFS, W-FC |
| `guide/spider-manowar-tetrate.md` | Fractint types credited to Scott Taylor and Lee Skinner; "tetration" coined by Reuben Goodstein in 1947 from tetra- and iteration; the infinite tower converges for real c from e^−e to e^(1/e); Knuth's up-arrow notation | ID, W-Tet |
| `guide/sierpinski.md` | Sierpiński 1915; Cosmatesque mosaics of the 13th century; dimension log 3 / log 2 ≈ 1.585; the odd entries of Pascal's triangle; the chaos game; Fractint's type and its default bailout 127 | W-ST, W-FD, ID |
| `guide/formulas.md` | Fractint's formula type and `.frm` files; its interpreter by Mark Peterson ("who built this fractal interpreter feature", from `fractint.frm`'s opening comment); a domain-specific language; the app compiles each formula to run on the GPU | FRM, ID, `ff-formula` |
| `guide/lsystems.md` | Lindenmayer, a Hungarian theoretical biologist and botanist, 1968, Utrecht, plant cells and algae; *The Algorithmic Beauty of Plants* (Prusinkiewicz and Lindenmayer, Springer-Verlag, 1990), the first comprehensive book on the subject; turtle graphics in Fractint; Koch 1904; the Koch curve's length grows by 4/3 an order, dimension log 4 / log 3; plant modelling, computer graphics, architecture and city modelling | W-LS, W-ABP, W-K, ID |
| `guide/ifs.md` | The attractor as the one nonempty compact set the maps fix, reached in the Hausdorff metric (Hutchinson 1981); its dimension from r₁ᵈ + … + rₙᵈ = 1; Barnsley and co-workers at Georgia Tech; *Fractals Everywhere* (1988); the fern made to resemble the black spleenwort, and mutant ferns; models of plants; fractal compression from 1985, Iterated Systems 1987 with Sloan, Jacquin 1992, Encarta | W-IFS, Hut, W-BF, W-FC, ID |
| `guide/attractors.md` | Lorenz 1963, reduced from Saltzman's convection equations; 0.506 for 0.506127; Rössler 1976, one spiral, easier to analyze; Hénon's map (1976), a model of a Poincaré section of the Lorenz flow, Jacobian −b, box dimension about 1.26; Smale's 14th problem, Tucker 2002; Pickover at IBM's Watson center; Merilees's title for the 1972 talk; Lorenz-like equations in lasers, dynamos, circuits and chemical reactions; Rössler's in chemical equilibrium | W-L, W-BE, W-RA, W-H, W-MH, W-Pick, W-CT |
| `guide/orbit-maps.md` | The KAM torus map's equations (bend, then turn); Hénon 1969, the quadratic area-preserving map; the KAM theorem: Kolmogorov 1954, Moser 1962 (smooth twist maps), Arnold 1963 (analytic Hamiltonian systems), the Solar System hope, the three-body problem and Pinzari's later way past that limit; an island no orbit starts in stays dark (how the app draws the map); popcorn credited to Pickover, its equations with the step 0.05; Kirkwood gaps (1866), the 3:1 resonance, chaotic orbits, planet crossing within a few million years; the fractal flame's popcorn variation and Electric Sheep | He69, Drexel, W-KAM, Bourke, W-KG, Flame |
| `guide/complex-numbers.md` | i² = −1; multiplying multiplies lengths and adds angles, so squaring doubles angles; z⁴ + c's set has three-fold symmetry; Cardano about 1545, Bombelli, Descartes 1637, Euler 1748, Wessel 1799, Argand 1806, Gauss 1831; uses in AC circuits and impedance, signal processing and quantum mechanics | W-Cx, W-CP, W-MB |
| `guide/iteration.md` | Fixed points and their multipliers; the cosine's fixed point 0.7390851… and multiplier ≈ −0.67; the Banach fixed-point theorem; the Babylonian square-root step and Heron; Newton 1669, Raphson 1690; Fatou and Julia 1917 to 1918; Brooks and Matelski 1978; feedback (a population, compound interest, a microphone's howl) | W-IF, W-FP, W-NM, W-J, W-M |
| `guide/self-similarity.md` | Similarity, box-counting and Hausdorff dimensions; the Sierpiński triangle's 1.585; Koch 1904, Sierpiński 1915, Hausdorff 1918; Richardson's measurements; Mandelbrot's 1967 *Science* paper, its title, the west coast of Britain about 1.25; "fractal" coined in 1975 from *fractus*; Shishikura 1998; natural examples over a range of scales; Cohen's fractal antennas from 1988, used in mobile phones | W-F, W-FD, W-SS, W-CL, W-Shi, Shi, W-FA |
| `guide/deep-zoom.md` | 64-bit floats keep about 16 digits, 32-bit about 7; perturbation from one high-precision reference orbit with a series approximation (K. I. Martin's SuperFractalThing); rebasing and bilinear approximation as later refinements; deeper views need more iterations; arbitrary precision in cryptography (hundreds of digits) and for π | W-IEEE, W-AP, W-P |
| `guide/color.md` | The app's coloring modes (Classic, smooth, log, distance, angle); VGA's 256-color modes with a hardware palette, each color one of 262,144; color cycling by changing the palette; colormaps in science; Oklab (Ottosson, 2020) and the CSS Color drafts | W-P, W-13h, W-Ok, ID, `ff-color` |
| `guide/fractint.md` | Freeware for PCs, first released in 1988 as FRACT386 by Bert Tyler from a Mandelbrot generator for a TI processor; renamed Fractint in February 1989; the Stone Soup Group and the folk tale; integer arithmetic for PCs without a math coprocessor; ports such as the Atari ST; Iterated Dynamics, a GPL fork of Fractint 20.04; `.par` files take very little disk space | W-FI, ID |
