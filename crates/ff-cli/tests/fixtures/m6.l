; L-systems written for Fractal Forge's tests (GPL-3.0-or-later).

Snowflake {         ; three Koch curves
  Angle 6
  Axiom F++F++F
  F=F-F++F-F
}

Bush {              ; brackets, colors and a quarter turn to stand it up
  Angle 16
  Axiom C10++++F
  F=FF-[C2-F+F+F]+[C12+F-F-F]
}

Odds {              ; the rarer commands: step scaling, half turns,
  Angle 8           ; reversal, free angles, moves without drawing
  Axiom FX
  X=+F@.7F|F!+F\30D/60G>2M<3DX
}
