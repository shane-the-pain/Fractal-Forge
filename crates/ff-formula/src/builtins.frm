; SPDX-License-Identifier: GPL-3.0-or-later
;
; Fractal Forge's built-in fractal types, written as formulas. Written for this
; project from the published definitions of the classic types; the type table
; in builtins.rs supplies each type's defaults and picks the entry to run.
;
; These use the built-in dialect, which user .frm files do not have:
;   bailout      the bailout limit (Fractint's rqlim), from `bailout=` or the type
;   root         set to an attractor index for basin colouring (0 = none)
;   bailtest(z)  1 while z is inside the bailout under the chosen bailout test
;   ident, recip, zero, one   the function choices, callable directly
;
; Counting follows Fractint. The iteration section's last value decides whether
; to go on; a pixel's count is the number of runs when that value was 0.
; Mandelbrot forms start from the first iterate (z = pixel + p1 for a critical
; point at 0), and plain `julia` applies its first step before counting, as
; Fractint's fast Mandelbrot/Julia loop does.

mandel {
  z = pixel + p1, c = pixel:
  z = sqr(z) + c
  bailtest(z)
}

julia {
  z = sqr(pixel) + p1:
  z = sqr(z) + p1
  bailtest(z)
}

mandel4 {
  z = pixel + p1, c = pixel:
  z = sqr(sqr(z)) + c
  bailtest(z)
}

julia4 {
  z = pixel:
  z = sqr(sqr(z)) + p1
  bailtest(z)
}

burningship {
  ; (|x| + i|y|)^2 + c with the imaginary axis flipped, so the ship sails upright
  z = conj(pixel) + p1, c = conj(pixel):
  z = sqr(abs(z)) + c
  bailtest(z)
}

manowar {
  z = pixel + p1, c = pixel, t = pixel:
  w = sqr(z) + t + c
  t = z
  z = w
  bailtest(z)
}

manowarj {
  z = pixel, t = pixel:
  w = sqr(z) + t + p1
  t = z
  z = w
  bailtest(z)
}

barnsleym1 {
  z = pixel + p1, c = pixel:
  if (real(z) >= 0)
    z = (z - 1) * c
  else
    z = (z + 1) * c
  endif
  bailtest(z)
}

barnsleyj1 {
  z = pixel, c = p1:
  if (real(z) >= 0)
    z = (z - 1) * c
  else
    z = (z + 1) * c
  endif
  bailtest(z)
}

barnsleym2 {
  z = pixel + p1, c = pixel:
  if (real(z) * imag(c) + imag(z) * real(c) >= 0)
    z = (z - 1) * c
  else
    z = (z + 1) * c
  endif
  bailtest(z)
}

barnsleyj2 {
  z = pixel, c = p1:
  if (real(z) * imag(c) + imag(z) * real(c) >= 0)
    z = (z - 1) * c
  else
    z = (z + 1) * c
  endif
  bailtest(z)
}

barnsleym3 {
  z = pixel + p1, c = pixel:
  if (real(z) > 0)
    z = sqr(z) - 1
  else
    z = sqr(z) - 1 + c * real(z)
  endif
  bailtest(z)
}

barnsleyj3 {
  z = pixel, c = p1:
  if (real(z) > 0)
    z = sqr(z) - 1
  else
    z = sqr(z) - 1 + c * real(z)
  endif
  bailtest(z)
}

lambda {
  z = pixel:
  z = p1 * (z - sqr(z))
  bailtest(z)
}

mandellambda {
  ; the critical point of c z (1 - z) is 1/2
  z = 0.5 + p1, c = pixel:
  z = c * (z - sqr(z))
  bailtest(z)
}

; The magnet maps written around their attracting fixed point z = 1: with
; w = z - 1, magnet 1 is z = sqr((sqr(z) + c - 1) / (2z + c - 2)), and since the
; numerator is the denominator plus w^2 this is z = sqr(1 + w^2 / t) with
; t = 2w + c. Magnet 2's numerator is its denominator plus w^3, and the
; denominator is 3w(w + c) + c^2. Same values, but in f32 Fractint's literal
; form loses every digit near z = 1 to cancellation (both parts vanish there
; when c = 0), which made the attractor test noise.

magnet1m {
  ; stops at the bailout, or on reaching the attractor at 1
  z = p1, c = pixel:
  w = z - 1, t = w + w + c
  if (|t| < 1.17549435e-38)
    0
  else
    z = sqr(sqr(w) / t + 1)
    bailtest(z) && |z - 1| >= 0.000030517578125
  endif
}

magnet1j {
  z = pixel, c = p1:
  w = z - 1, t = w + w + c
  if (|t| < 1.17549435e-38)
    0
  else
    z = sqr(sqr(w) / t + 1)
    bailtest(z) && |z - 1| >= 0.000030517578125
  endif
}

magnet2m {
  z = p1, c = pixel, cc = sqr(c):
  w = z - 1, t = 3 * w * (w + c) + cc
  if (|t| < 1.17549435e-38)
    0
  else
    z = sqr(w * sqr(w) / t + 1)
    bailtest(z) && |z - 1| >= 0.000030517578125
  endif
}

magnet2j {
  z = pixel, c = p1, cc = sqr(c):
  w = z - 1, t = 3 * w * (w + c) + cc
  if (|t| < 1.17549435e-38)
    0
  else
    z = sqr(w * sqr(w) / t + 1)
    bailtest(z) && |z - 1| >= 0.000030517578125
  endif
}

spider {
  z = pixel + p1, t = pixel:
  z = sqr(z) + t
  t = t / 2 + z
  bailtest(z)
}

tetrate {
  z = pixel + p1, c = pixel:
  z = c ^ z
  bailtest(z)
}

; Phoenix: z' = z^2 + k + m y, y' = z. A degree d >= 2 gives z^d + k z^(d-1),
; and d <= -3 gives z^|d| + k z^(|d|-2), instead of z^2 + k.
phoenix {
  z = pixel, y = 0, k = real(p1), m = imag(p1), d = trunc(real(p2))
  if (d >= 2)
    a = d, b = d - 1
  elseif (d <= -3)
    a = -d, b = -d - 2
  else
    d = 0
  endif
  :
  if (d == 0)
    w = sqr(z) + k + m * y
  else
    w = z ^ a + k * z ^ b + m * y
  endif
  y = z
  z = w
  bailtest(z)
}

mandphoenix {
  z = pixel + p1, y = 0, k = real(pixel), m = imag(pixel), d = trunc(real(p2))
  if (d >= 2)
    a = d, b = d - 1
  elseif (d <= -3)
    a = -d, b = -d - 2
  else
    d = 0
  endif
  :
  if (d == 0)
    w = sqr(z) + k + m * y
  else
    w = z ^ a + k * z ^ b + m * y
  endif
  y = z
  z = w
  bailtest(z)
}

phoenixcplx {
  z = pixel, y = 0, k = p1, m = p2, d = trunc(real(p3))
  if (d >= 2)
    a = d, b = d - 1
  elseif (d <= -3)
    a = -d, b = -d - 2
  else
    d = 0
  endif
  :
  if (d == 0)
    w = sqr(z) + k + m * y
  else
    w = z ^ a + k * z ^ b + m * y
  endif
  y = z
  z = w
  bailtest(z)
}

mandphoenixclx {
  z = pixel + p1, y = 0, k = pixel, m = p2, d = trunc(real(p3))
  if (d >= 2)
    a = d, b = d - 1
  elseif (d <= -3)
    a = -d, b = -d - 2
  else
    d = 0
  endif
  :
  if (d == 0)
    w = sqr(z) + k + m * y
  else
    w = z ^ a + k * z ^ b + m * y
  endif
  y = z
  z = w
  bailtest(z)
}

fn_mul_fn {
  z = pixel:
  z = fn1(z) * fn2(z)
  bailtest(z)
}

fn_plus_fn {
  z = pixel:
  z = p1 * fn1(z) + p2 * fn2(z)
  bailtest(z)
}

fn_z_plus_z {
  z = pixel:
  z = p1 * fn1(z) * z + p2 * z
  bailtest(z)
}

sqr_fn {
  z = pixel:
  z = sqr(fn1(z))
  bailtest(z)
}

sqr_recip_fn {
  z = pixel:
  z = sqr(recip(fn1(z)))
  bailtest(z)
}

fn_zsqr {
  z = pixel:
  z = fn1(sqr(z))
  bailtest(z)
}

fn_plus_fn_pix {
  z = pixel + p1, t = p2 * fn2(pixel):
  z = fn1(z) + t
  bailtest(z)
}

; lambdafn and mandelfn test the orbit before each step, and which test
; depends on fn1: sin, cos (and cosxx for lambdafn) test |imag|, sinh and cosh
; test |real|, exp has its own limits, and the rest test both parts.
lambdafn {
  z = pixel, lim = sqrt(bailout):
  if (abs(real(z)) >= lim || abs(imag(z)) >= lim)
    0
  else
    z = p1 * fn1(z)
    1
  endif
}

lambdafn_trig {
  z = pixel, lim = sqrt(bailout):
  if (abs(imag(z)) >= lim)
    0
  else
    z = p1 * fn1(z)
    1
  endif
}

lambdafn_hyp {
  z = pixel, lim = sqrt(bailout):
  if (abs(real(z)) >= lim)
    0
  else
    z = p1 * fn1(z)
    1
  endif
}

lambdafn_exp {
  z = pixel:
  if (abs(imag(z)) >= 1000 || abs(real(z)) >= 8)
    0
  elseif (real(z) >= bailout && real(cos(imag(z))) >= 0)
    0
  else
    z = p1 * exp(z)
    1
  endif
}

mandelfn {
  z = pixel + p1, c = pixel, lim = sqrt(bailout):
  if (abs(real(z)) >= lim || abs(imag(z)) >= lim)
    0
  else
    z = c * fn1(z)
    1
  endif
}

mandelfn_trig {
  z = pixel + p1, c = pixel, lim = sqrt(bailout):
  if (abs(imag(z)) >= lim)
    0
  else
    z = c * fn1(z)
    1
  endif
}

mandelfn_hyp {
  z = pixel + p1, c = pixel, lim = sqrt(bailout):
  if (abs(real(z)) >= lim)
    0
  else
    z = c * fn1(z)
    1
  endif
}

mandelfn_exp {
  z = pixel + p1, c = pixel:
  if (abs(imag(z)) >= 1000 || abs(real(z)) >= 8)
    0
  elseif (real(z) >= bailout && real(cos(imag(z))) >= 0)
    0
  else
    z = c * exp(z)
    1
  endif
}

manfn_zsqrd {
  z = pixel + p1, c = pixel:
  z = fn1(z) + sqr(z) + c
  bailtest(z)
}

julfn_zsqrd {
  z = pixel:
  z = fn1(z) + sqr(z) + p1
  bailtest(z)
}

manfn_exp {
  z = pixel + p1, c = pixel:
  if (abs(real(z)) >= 640)
    0
  else
    z = fn1(z) + exp(z) + c
    bailtest(z)
  endif
}

julfn_exp {
  z = pixel:
  if (abs(real(z)) >= 640)
    0
  else
    z = fn1(z) + exp(z) + p1
    bailtest(z)
  endif
}

; The (fn||fn) types use fn1 while |z|^2 is below the shift value, else fn2.
lambda_fnorfn {
  z = pixel, shift = real(p2):
  if (|z| < shift)
    z = p1 * fn1(z)
  else
    z = p1 * fn2(z)
  endif
  bailtest(z)
}

manlam_fnorfn {
  z = pixel + p1, c = pixel, shift = real(p2):
  if (|z| < shift)
    z = c * fn1(z)
  else
    z = c * fn2(z)
  endif
  bailtest(z)
}

julia_fnorfn {
  z = pixel, shift = real(p2):
  if (|z| < shift)
    z = fn1(z) + p1
  else
    z = fn2(z) + p1
  endif
  bailtest(z)
}

mandel_fnorfn {
  z = pixel + p1, c = pixel, shift = real(p2):
  if (|z| < shift)
    z = fn1(z) + c
  else
    z = fn2(z) + c
  endif
  bailtest(z)
}

manzpower {
  z = pixel + p1, c = pixel:
  z = z ^ p2 + c
  bailtest(z)
}

julzpower {
  z = pixel:
  z = z ^ p2 + p1
  bailtest(z)
}

manzzpwr {
  z = pixel + p1, c = pixel, n = trunc(real(p2)):
  z = z ^ n + z ^ z + c
  bailtest(z)
}

julzzpwr {
  z = pixel, n = trunc(real(p2)):
  z = z ^ n + z ^ z + p1
  bailtest(z)
}

marksmandel {
  z = pixel + p1, c = pixel, n = trunc(real(p2))
  if (n < 1)
    n = 1
  endif
  k = z ^ (n - 1):
  z = k * sqr(z) + c
  bailtest(z)
}

marksjulia {
  z = pixel, n = trunc(real(p2))
  if (n < 1)
    n = 1
  endif
  k = p1 ^ (n - 1):
  z = k * sqr(z) + p1
  bailtest(z)
}

cmplxmarksmand {
  z = pixel + p1, c = pixel, k = pixel ^ (p2 - 1):
  z = sqr(z) * k + c
  bailtest(z)
}

cmplxmarksjul {
  z = pixel, k = p1 ^ (p2 - 1):
  z = sqr(z) * k + p1
  bailtest(z)
}

sierpinski {
  z = pixel:
  w = z + z
  if (imag(z) > 0.5)
    w = w - (0, 1)
  elseif (real(z) > 0.5)
    w = w - 1
  endif
  z = w
  bailtest(z)
}

; Newton's method for z^n = 1. The orbit stops when it is close to a root,
; or when the derivative is too small to divide by.
newton {
  z = pixel, n = trunc(real(p1))
  if (n < 2)
    n = 3
  endif
  thr = 0.3 * pi / n, d1 = (n - 1) / n, rd = 1 / n:
  t = z ^ (n - 1)
  w = t * z
  if (|w - 1| < thr)
    0
  elseif (|t| < 1.17549435e-38)
    0
  else
    z = (d1 * w + rd) / t
    1
  endif
}

; As newton, and sets root to 1 + the index of the root reached (0 if none);
; with stripes on, alternate iterations use a second set of eight indices.
newtbasin {
  z = pixel, n = trunc(real(p1)), it = 0, stripes = imag(p1) != 0
  if (n < 2)
    n = 3
  endif
  thr = 0.3 * pi / n, d1 = (n - 1) / n, rd = 1 / n:
  it = it + 1
  t = z ^ (n - 1)
  w = t * z
  if (|w - 1| < thr)
    k = round(imag(log(z)) * n / (2 * pi))
    if (k < 0)
      k = k + n
    endif
    if (|z - exp(flip(2 * pi * k / n))| < thr)
      if (stripes)
        root = 1 + k - 8 * floor(k / 8) + 8 * (it - 2 * floor(it / 2))
      else
        root = 1 + k
      endif
    endif
    0
  elseif (|t| < 1.17549435e-38)
    0
  else
    z = (d1 * w + rd) / t
    1
  endif
}

; Newton's method for z^d = r with complex degree d (p1) and root r (p2).
complexnewton {
  z = pixel, d = p1, r = p2
  if (|d| == 0 && |r| == 0)
    d = 3, r = 1
  endif
  d1 = d - 1:
  t = z ^ d1
  w = t * z
  if (|w - r| < 0.001)
    0
  elseif (|t| < 1.17549435e-38)
    0
  else
    z = (d1 * w + r) / (t * d)
    1
  endif
}

; As complexnewton, and sets root to a basin index from the angle reached.
complexbasin {
  z = pixel, d = p1, r = p2
  if (|d| == 0 && |r| == 0)
    d = 3, r = 1
  endif
  d1 = d - 1:
  t = z ^ d1
  w = t * z
  if (|w - r| < 0.001)
    if (abs(imag(z)) < 0.01)
      z = real(z)
    endif
    m = imag(d * log(z)) / (2 * pi)
    k = trunc(m)
    if (abs(m - k) > 0.5)
      if (m < 0)
        k = k - 1
      else
        k = k + 1
      endif
    endif
    k = k + 2
    if (k < 0)
      k = k + 128
    endif
    root = k
    0
  elseif (|t| < 1.17549435e-38)
    0
  else
    z = (d1 * w + r) / (t * d)
    1
  endif
}
