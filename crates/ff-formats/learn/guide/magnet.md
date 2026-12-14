+++
title = "Magnet"
line = "Rules from the physics of magnets: every orbit either settles at 1 or runs off to infinity, standing for a model magnet's two phases, and the border between them is fractal."
kind = "type"
types = ["magnet1m", "magnet1j", "magnet2m", "magnet2j"]
related = ["mandelbrot", "julia", "newton", "iteration"]
terms = ["attracting", "basin of attraction", "Julia set", "orbit", "fractal", "self-similarity"]
keywords = ["magnet", "magnetism", "phase transition", "renormalization", "Potts", "Peitgen", "Richter", "Yang", "Lee", "temperature"]
tries = [
  { title = "Magnet 1", scene = "Magnet1", look = { mode = "log", palette = "Forge", density = 0.6 } },
  { title = "Along the real axis", scene = "Magnet1Edge", look = { mode = "log", palette = "Ice", density = 0.6 } },
  { title = "A Magnet 1 Julia set", scene = "Magnet1Julia", look = { mode = "log", palette = "Ember", density = 0.6 } },
  { title = "Magnet 2", scene = "Magnet2", look = { mode = "log", palette = "Forge", density = 0.6 } },
]
links = [
  { title = "Derrida, De Seze and Itzykson, \"Fractal structure of zeros in hierarchical models\" (1983)", url = "https://doi.org/10.1007/BF01018834" },
  { title = "Lee–Yang theorem, Wikipedia", url = "https://en.wikipedia.org/wiki/Lee%E2%80%93Yang_theorem" },
  { title = "Curie temperature, Wikipedia", url = "https://en.wikipedia.org/wiki/Curie_temperature" },
]
+++

## The rule

**Magnet 1** repeats z → ((z² + c − 1) / (2z + c − 2))². **Magnet 2** is a longer rule of the same kind, built from cubes. In the Mandelbrot forms every pixel is c and every orbit starts at 0; in the Julia forms c is fixed and every pixel is a starting value.

Unlike z² + c, these rules give an orbit two ways to end. It can run off to infinity, or it can settle at z = 1, a point that pulls in the orbits near it whatever c is. Fractal Forge stops an orbit either way and colors it by the steps it took. The dark parts are orbits that did neither within the step limit.

The two endings are the two phases of a model magnet, magnetized and not, and the fractal border between them marks where the magnet can change phase.

### More

The rules come from renormalization, a way to study a material made of very many tiny interacting magnets. Each step replaces a cluster of little magnets with a single larger one that behaves the same, so repeating the rule is like stepping back to look at the material on larger and larger scales. z describes how strongly neighbours are coupled, which depends on the temperature, and c stands for the number of states each little magnet can be in.

Stepping back far enough, z either settles at 1 or runs off to infinity, and each ending is one of the two phases: at large scales the material looks completely disordered in one and completely ordered in the other. Where it can go either way is a phase transition. With ordinary temperatures that happens at a single temperature, but if temperature is allowed to be a complex number, the zeros of the model's partition function, which mark where it can change phase, lie on the fractal border of the Julia-form pictures.

### Math

Magnet 1 is the renormalization map R(z) = ((z² + q − 1)/(2z + q − 2))² of the q-state Potts model on the diamond hierarchical lattice, with c in place of q. z = 1 is a fixed point for every c except 0, and it is superattracting: R′(1) = 0. Derrida, De Seze and Itzykson showed in 1983 that the zeros of the model's partition function in the complex temperature plane lie on the Julia set of R. The Mandelbrot forms follow the orbit of 0. Fractal Forge stops an orbit when |z|² passes the bailout (100) or when |z − 1|² falls below 2⁻¹⁵, and computes the rules in a rearranged form that keeps its precision near z = 1.

## What the parameters do

- **Start offset** (Magnet Mandelbrot forms) moves the start away from 0. 0 gives the classic pictures.
- **Parameter** (Magnet Julia forms) is c. Real values (whole numbers, for a real model) are the physical ones.
- **Max iterations** caps the steps for orbits that neither settle nor escape.
- **Bailout** is how far an orbit may go before it counts as escaped; the default is 100.

## Where it came from

The rules come from statistical physics. In 1952 T. D. Lee and C. N. Yang showed that phase transitions can be studied by letting a physical quantity, an outside magnetic field, take complex values and looking at where the model's partition function becomes zero. Bernard Derrida, Luc De Seze and Claude Itzykson applied the idea to model magnets on hierarchical lattices in 1983 and found the zeros on fractal Julia sets.

Heinz-Otto Peitgen and Peter Richter brought these rules to a wide audience in *The Beauty of Fractals* (1986), with a chapter "Magnetism and Complex Boundaries" and special sections "Yang-Lee Zeros" and "Renormalization". Fractint added the two rules as the Magnet types.

## In the real world

Phase transitions are everywhere: water boils, and a magnet loses its magnetism when it is heated past its Curie temperature, 770 °C for iron. The Magnet pictures come from a simplified model of that second change. Physicists use complex values of temperature and field, as in these pictures, as a tool for locating and understanding real phase transitions.
