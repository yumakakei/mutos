#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).
"""Derive the constants of the error bounds of the FFT's butterflies.

    python3 scripts/fft_constants.py

Each butterfly of a radix R of mutos-kernels (2, 4, 8 and the odd primes, crates/mutos-kernels/src/fft/stages.rs) is
taken here to err by at most c_R u of its output's 2-norm, u = 2^-53. Those of the powers of 2 are levels of additions
(powers_of_two). Those of the odd radices are written here again as the programs that they run: their real operations on
the real and imaginary parts of their R inputs, each addition, product and fused multiply-add rounded once, and each
product by a constant erring by the constant's own rounding too, at most u of the product.
A program is linear, so each rounding error e_i reaches the outputs through a vector g_i, and is at most u|z_i|,
z_i = w_i . x the exact value that it rounds, or u |c a| for a constant's rounding. The outputs then err by at most

    |sum g_i e_i|_2 <= u |G|_2 |W|_2 |x|_2

to first order, G the matrix of the g_i and W that of the w_i. The butterfly's output has the 2-norm sqrt(R) |x|_2, so
that c_R = |G|_2 |W|_2 / sqrt(R). The script prints each constant rounded up.
"""

import sys

import mpmath

mpmath.mp.dps = 30

# A value of the program: its exact value as a linear form of the inputs, and its errors as a linear form of the
# error sources.
Form = list[mpmath.mpf]


class Value:
    """A real value of a butterfly: a linear form of the inputs, and one of the error sources."""

    def __init__(self, form: Form, errors: dict[int, mpmath.mpf]) -> None:
        self.form = form
        self.errors = errors

    def combine(self, other: Value, a: mpmath.mpf, b: mpmath.mpf) -> Value:
        """a self + b other, exactly."""
        form = [a * x + b * y for x, y in zip(self.form, other.form, strict=True)]
        errors = {i: a * e for i, e in self.errors.items()}
        for i, e in other.errors.items():
            errors[i] = errors.get(i, mpmath.mpf(0)) + b * e
        return Value(form, errors)


class Program:
    """The roundings of a butterfly program of `radix` complex inputs."""

    def __init__(self, radix: int) -> None:
        self.radix = radix
        self.sources: list[tuple[Form, mpmath.mpf]] = []

    def input(self, s: int) -> tuple[Value, Value]:
        """The real and imaginary parts of input s."""
        width = 2 * self.radix

        def unit(k: int) -> Value:
            return Value([mpmath.mpf(1 if i == k else 0) for i in range(width)], {})

        return unit(2 * s), unit(2 * s + 1)

    def source(self, value: Value, weight: mpmath.mpf) -> Value:
        """`value`, carrying a new error source that is at most weight u times the value's size."""
        self.sources.append((value.form, weight))
        errors = dict(value.errors)
        index = len(self.sources) - 1
        errors[index] = errors.get(index, mpmath.mpf(0)) + 1
        return Value(value.form, errors)

    def rounded(self, value: Value) -> Value:
        """`value`, rounded once."""
        return self.source(value, mpmath.mpf(1))

    def add(self, a: Value, b: Value) -> Value:
        """a + b, rounded."""
        return self.rounded(a.combine(b, mpmath.mpf(1), mpmath.mpf(1)))

    def sub(self, a: Value, b: Value) -> Value:
        """a - b, rounded."""
        return self.rounded(a.combine(b, mpmath.mpf(1), mpmath.mpf(-1)))

    def product(self, c: mpmath.mpf, a: Value) -> Value:
        """c a exactly, carrying the constant's rounding."""
        zero = Value([mpmath.mpf(0)] * len(a.form), {})
        return self.source(a.combine(zero, c, mpmath.mpf(0)), mpmath.mpf(1))

    def mul(self, c: mpmath.mpf, a: Value) -> Value:
        """c a, rounded."""
        return self.rounded(self.product(c, a))

    def fma(self, c: mpmath.mpf, a: Value, b: Value) -> Value:
        """c a + b, rounded once."""
        return self.rounded(self.product(c, a).combine(b, mpmath.mpf(1), mpmath.mpf(1)))

    def constant(self, outputs: list[Value]) -> mpmath.mpf:
        """c_R of the outputs, the real and imaginary parts of each in turn."""
        rows = len(outputs)
        columns = len(self.sources)
        g = mpmath.matrix(rows, columns)
        for k, output in enumerate(outputs):
            for i, e in output.errors.items():
                g[k, i] = e
        w = mpmath.matrix(columns, 2 * self.radix)
        for i, (form, weight) in enumerate(self.sources):
            for j, x in enumerate(form):
                w[i, j] = weight * x
        norm_g = max(mpmath.svd_r(g, compute_uv=False))
        norm_w = max(mpmath.svd_r(w, compute_uv=False))
        return norm_g * norm_w / mpmath.sqrt(self.radix)


def complex_add(p: Program, a: tuple[Value, Value], b: tuple[Value, Value]) -> tuple[Value, Value]:
    """a + b, each part rounded."""
    return p.add(a[0], b[0]), p.add(a[1], b[1])


def complex_sub(p: Program, a: tuple[Value, Value], b: tuple[Value, Value]) -> tuple[Value, Value]:
    """a - b, each part rounded."""
    return p.sub(a[0], b[0]), p.sub(a[1], b[1])


def plus_minus_i(p: Program, a: tuple[Value, Value], b: tuple[Value, Value]) -> list[tuple[Value, Value]]:
    """a + (-i) b and a - (-i) b, each part rounded: (-i) b is (b.im, -b.re), exact."""
    return [
        (p.add(a[0], b[1]), p.sub(a[1], b[0])),
        (p.sub(a[0], b[1]), p.add(a[1], b[0])),
    ]


def powers_of_two() -> dict[int, mpmath.mpf]:
    """The constants of radices 2, 4 and 8, whose butterflies are levels of additions.

    A level takes pairs of numbers (a, b) to a + b and a - b, or to a - ib and a + ib, sqrt(2) times a unitary map, and
    rounds each part of each output once, which errs by at most u of the level's output. The errors of the levels add
    up to first order: radix 2 is one level, and radix 4 two. The third of radix 8 takes half of its pairs, (e1, o1) and
    (e3, o3), to e + wo and e - wo, w an odd power of e^(-i pi/4): h (o.re + o.im), h = sqrt(1/2), and the other part
    likewise, the sum rounded and then multiplied by the binary64 of h and added to e in one fused step. The rounding of
    the sums and that of h, d u of h, err by (1 + d) u |o| in each of the two outputs, whose norm is at least
    sqrt(2) |o|, and the last step by u of the outputs: the level errs by (2 + d) u of its output.
    """
    h = mpmath.sqrt(mpmath.mpf(1) / 2)
    d = abs(mpmath.mpf(float(h)) / h - 1) * mpmath.mpf(2) ** 53
    return {2: mpmath.mpf(1), 4: mpmath.mpf(2), 8: 4 + d}


def paired(radix: int) -> mpmath.mpf:
    """The butterfly of an odd radix p.

    With h = (p - 1)/2: a_k = v_k + v_(p-k) and b_k = v_k - v_(p-k), k = 1..h; y0 = ((v0 + a_1) + a_2) + ...;
    t_j = v0 + the sum of cos(2 pi jk/p) a_k over k from 1 up, each a fused step; u_j = the sum of sin(2 pi jk/p) b_k,
    the first product rounded and each other a fused step; and y_j and y_(p-j) = t_j +- (-i) u_j.
    """
    p = Program(radix)
    v = [p.input(s) for s in range(radix)]
    half = (radix - 1) // 2
    a = {k: complex_add(p, v[k], v[radix - k]) for k in range(1, half + 1)}
    b = {k: complex_sub(p, v[k], v[radix - k]) for k in range(1, half + 1)}
    y = {0: v[0]}
    for k in range(1, half + 1):
        y[0] = complex_add(p, y[0], a[k])
    for j in range(1, half + 1):
        t = v[0]
        for k in range(1, half + 1):
            cosine = mpmath.cos(2 * mpmath.pi * j * k / radix)
            t = (p.fma(cosine, a[k][0], t[0]), p.fma(cosine, a[k][1], t[1]))
        sine = mpmath.sin(2 * mpmath.pi * j / radix)
        u = (p.mul(sine, b[1][0]), p.mul(sine, b[1][1]))
        for k in range(2, half + 1):
            sine = mpmath.sin(2 * mpmath.pi * j * k / radix)
            u = (p.fma(sine, b[k][0], u[0]), p.fma(sine, b[k][1], u[1]))
        y[j], y[radix - j] = plus_minus_i(p, t, u)
    return p.constant([part for r in range(radix) for part in y[r]])


def paired_bound(radix: int) -> mpmath.mpf:
    """The bound that the plans take for the butterfly of a prime p above 7, |G|_2 |W|_2 / sqrt(p) with these bounds.

    An error in a part of a_k reaches the outputs by cos(2 pi rk/p), r = 0..p-1, and one of b_k by the sines: these
    vectors are orthogonal, each of squared norm p/2. Each of t_j and u_j takes 2h = p - 1 errors, its roundings and its
    constants', which reach y_j and y_(p-j) alike or opposite: 2(p - 1) on each of these orthogonal directions. The
    last additions add 1. So |G|_2^2 <= p/2 + 2(p - 1) + 1 = 5p/2 - 1; y0's additions reach it alone, h of them, with
    p/2 of the a_k, less than that.

    The values that are rounded: the a_k and the b_k give 2; the partial sums of y0 give at most twice the squared norm
    of the triangle of ones of size h + 1, 1/(4 sin^2(pi/(4(h + 1) + 2))), as a_k is sqrt(2) times a unit form; those of
    t_j over all j, truncated transforms of the even part of v, at most p/2 for each of the h lengths by Parseval's
    identity, and as many of u_j of the odd part, which is orthogonal to it; the products by the constants p/2; and the
    outputs p, by Parseval's identity. So |W|_2^2 <= 2 + 1/(2 sin^2(pi/(2p + 4))) + p(p - 1)/4 + 3p/2.
    """
    p = mpmath.mpf(radix)
    g = 5 * p / 2 - 1
    w = 2 + 1 / (2 * mpmath.sin(mpmath.pi / (2 * p + 4)) ** 2) + p * (p - 1) / 4 + 3 * p / 2
    return mpmath.sqrt(g * w / p)


def main() -> None:
    """Print c_R for each radix that the plans know it for, and the bound of a greater prime beside its own c_R."""
    odd = {radix: paired(radix) for radix in (3, 5, 7, 11, 13)}
    for radix, value in sorted((powers_of_two() | {radix: odd[radix] for radix in (3, 5, 7)}).items()):
        print(f"radix {radix}: c = {mpmath.nstr(value, 12)}, taken as {mpmath.ceil(value * 10**6) / 10**6}")
    for radix, value in odd.items():
        bound = paired_bound(radix)
        if value > bound:
            sys.exit(f"error: the constant of radix {radix}, {value}, is above its bound, {bound}")
        print(f"prime {radix}: c = {mpmath.nstr(value, 12)}, bound {mpmath.nstr(bound, 12)}")


if __name__ == "__main__":
    main()
