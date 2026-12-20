#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: GPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# General Public License, version 3 or any later version
# (LICENSES/GPL-3.0-or-later.txt).
"""Derive the constants of the error bounds of the FFT's butterflies.

    python3 scripts/fft_constants.py

Each butterfly of a radix R that mutos-kernels writes out (2, 3, 4 and 5, crates/mutos-kernels/src/fft/mixed.rs) is
written here again as the program that it runs, forward: its real operations on the real and imaginary parts of its
R inputs, each addition, product and fused multiply-add rounded once, and each product by a constant that binary64
holds inexactly erring by the constant's own rounding too, at most u of the product, u = 2^-53. The program is linear,
so each rounding error e_i reaches the outputs through a vector g_i, and is at most u|z_i|, z_i = w_i . x the exact
value that it rounds, or u |c a| for a constant's rounding. The outputs then err by at most

    |sum g_i e_i|_2 <= u |G|_2 |W|_2 |x|_2

to first order, G the matrix of the g_i and W that of the w_i. The butterfly's output has the 2-norm sqrt(R) |x|_2,
so that it errs by c_R u of its own norm, c_R = |G|_2 |W|_2 / sqrt(R), which the script prints rounded up. The inverse
butterflies are the forward ones conjugated, with the same constants.
"""

import mpmath

mpmath.mp.dps = 60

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

    def product(self, c: mpmath.mpf, a: Value, *, inexact: bool) -> Value:
        """c a exactly, carrying the constant's rounding where binary64 does not hold c."""
        zero = Value([mpmath.mpf(0)] * len(a.form), {})
        value = a.combine(zero, c, mpmath.mpf(0))
        return self.source(value, mpmath.mpf(1)) if inexact else value

    def mul(self, c: mpmath.mpf, a: Value, *, inexact: bool = True) -> Value:
        """c a, rounded."""
        return self.rounded(self.product(c, a, inexact=inexact))

    def fma(self, c: mpmath.mpf, a: Value, b: Value, *, inexact: bool = True) -> Value:
        """c a + b, rounded once."""
        return self.rounded(self.product(c, a, inexact=inexact).combine(b, mpmath.mpf(1), mpmath.mpf(1)))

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


def radix_2() -> mpmath.mpf:
    """y0 = v0 + v1, y1 = v0 - v1."""
    p = Program(2)
    v = [p.input(s) for s in range(2)]
    y = [complex_add(p, v[0], v[1]), complex_sub(p, v[0], v[1])]
    return p.constant([part for output in y for part in output])


def radix_4() -> mpmath.mpf:
    """t0 = v0 + v2, t1 = v0 - v2, t2 = v1 + v3, t3 = v1 - v3; y0 = t0 + t2, y2 = t0 - t2, y1 and y3 = t1 +- (-i) t3."""
    p = Program(4)
    v = [p.input(s) for s in range(4)]
    t0, t1 = complex_add(p, v[0], v[2]), complex_sub(p, v[0], v[2])
    t2, t3 = complex_add(p, v[1], v[3]), complex_sub(p, v[1], v[3])
    y0, y2 = complex_add(p, t0, t2), complex_sub(p, t0, t2)
    y1, y3 = plus_minus_i(p, t1, t3)
    return p.constant([part for output in (y0, y1, y2, y3) for part in output])


def radix_3() -> mpmath.mpf:
    """s = v1 + v2, d = v1 - v2, y0 = v0 + s, t = v0 - s/2 (one fused step), u = S d, y1 and y2 = t +- (-i) u."""
    p = Program(3)
    v = [p.input(s) for s in range(3)]
    sine = mpmath.sin(2 * mpmath.pi / 3)
    s12, d12 = complex_add(p, v[1], v[2]), complex_sub(p, v[1], v[2])
    y0 = complex_add(p, v[0], s12)
    half = mpmath.mpf(-1) / 2
    t = (p.fma(half, s12[0], v[0][0], inexact=False), p.fma(half, s12[1], v[0][1], inexact=False))
    u = (p.mul(sine, d12[0]), p.mul(sine, d12[1]))
    y1, y2 = plus_minus_i(p, t, u)
    return p.constant([part for output in (y0, y1, y2) for part in output])


def radix_5() -> mpmath.mpf:
    """a1 = v1 + v4, b1 = v1 - v4, a2 = v2 + v3, b2 = v2 - v3; y0 = (v0 + a1) + a2;
    t1 = c2 a2 + (c1 a1 + v0) and t2 = c1 a2 + (c2 a1 + v0), each a fused step;
    u1 = s2 b2 + s1 b1 and u2 = -s1 b2 + s2 b1, the products by s1 and s2 rounded first;
    y1 and y4 = t1 +- (-i) u1, y2 and y3 = t2 +- (-i) u2."""
    p = Program(5)
    v = [p.input(s) for s in range(5)]
    c1, s1 = mpmath.cos(2 * mpmath.pi / 5), mpmath.sin(2 * mpmath.pi / 5)
    c2, s2 = mpmath.cos(4 * mpmath.pi / 5), mpmath.sin(4 * mpmath.pi / 5)
    a1, b1 = complex_add(p, v[1], v[4]), complex_sub(p, v[1], v[4])
    a2, b2 = complex_add(p, v[2], v[3]), complex_sub(p, v[2], v[3])
    y0 = complex_add(p, complex_add(p, v[0], a1), a2)
    t1 = tuple(p.fma(c2, a2[k], p.fma(c1, a1[k], v[0][k])) for k in range(2))
    t2 = tuple(p.fma(c1, a2[k], p.fma(c2, a1[k], v[0][k])) for k in range(2))
    u1 = tuple(p.fma(s2, b2[k], p.mul(s1, b1[k])) for k in range(2))
    u2 = tuple(p.fma(-s1, b2[k], p.mul(s2, b1[k])) for k in range(2))
    y1, y4 = plus_minus_i(p, t1, u1)
    y2, y3 = plus_minus_i(p, t2, u2)
    return p.constant([part for output in (y0, y1, y2, y3, y4) for part in output])


def generic(radix: int) -> mpmath.mpf:
    """y_r = v0 + the sum over s >= 1 of w^(r s) v_s, each term two fused steps a part, as the plain sum runs it."""
    p = Program(radix)
    v = [p.input(s) for s in range(radix)]
    outputs = []
    for r in range(radix):
        re, im = v[0]
        for s in range(1, radix):
            angle = -2 * mpmath.pi * ((r * s) % radix) / radix
            c, d = mpmath.cos(angle), mpmath.sin(angle)
            re = p.fma(-d, v[s][1], p.fma(c, v[s][0], re))
            im = p.fma(d, v[s][0], p.fma(c, v[s][1], im))
        outputs += [re, im]
    return p.constant(outputs)


def generic_bound(radix: int) -> mpmath.mpf:
    """The bound that the plans take for the plain sum of a prime p, in units of u: 2 sqrt((p - 1)(3p - 1)).

    Each of the 2p parts of the outputs takes 4(p - 1) error sources, its roundings and its constants', each reaching it
    alone, so that |G|_2 = 2 sqrt(p - 1). The values rounded are the partial sums, whose squares the outputs' sum to at
    most p (p - 1) |v|^2 by Parseval's identity, the values after the first fused step of each term, at most twice that
    and p |v|^2 more, and the products by the constants, p |v|^2 in all: |W|_2 <= sqrt(p (3p - 1)).
    """
    return 2 * mpmath.sqrt((radix - 1) * (3 * radix - 1))


def main() -> None:
    """Print c_R for each written-out radix, and the generic butterfly's constant beside its bound."""
    for name, value in [("2", radix_2()), ("3", radix_3()), ("4", radix_4()), ("5", radix_5())]:
        print(f"radix {name}: c = {mpmath.nstr(value, 12)}, taken as {mpmath.ceil(value * 10**6) / 10**6}")
    for radix in [3, 5, 7, 11, 13]:
        print(f"generic {radix}: c = {mpmath.nstr(generic(radix), 12)}, bound {mpmath.nstr(generic_bound(radix), 12)}")


if __name__ == "__main__":
    main()
