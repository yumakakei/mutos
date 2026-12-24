#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).
"""Write the tables and the polynomials of the elementary functions of signals.

    python3 scripts/math_tables.py

mutos-math's functions of signals (docs/ALGORITHMS.md §2.9) take a number of a table and a polynomial for what lies
beside it. The script writes both, crates/mutos-math/src/tables.rs, with mpmath, and prints how much each polynomial
errs beside the function that takes it, in u = 2^-53.

The tables:

- 2^(i/128) as H (1 + T), H the binary64 nearest to it, less i 2^45 in its bits, so that the bits of H 2^k come of one
  addition of n 2^45, n = 128 k + i;
- the logarithms: a mantissa z lies in one of 128 intervals from 0.6855 on, each of 2^45 units of binary64; for each
  the inverse c of few bits for which z c - 1 stays smallest, among those for which it is a binary64 exactly, and
  -log2 c in two parts, the first of them whole in units of 2^-42, so that its sum with an exponent is exact;
- sin 2 pi i/128 and its derivative in turns, 2 pi cos 2 pi i/128, each as a double-double, for i from half a turn
  before 0 to three quarters of a turn on, so that the cosine takes the same rows a quarter of a turn on;
- tanh x and ln cosh x for x from 0 on, a row for each interval, which the exponent and the first four bits of the
  mantissa tell, of x + 1/4 for the one and of x for the other: a number c, the function and its derivative there, and
  a polynomial of eight terms for what these leave at c + d, over d^2. Among the numbers near the middle of the
  interval, c is that at which the function and its derivative lie the closest to binary64s, by what this makes of the
  results, some thousandths of a unit in the last place, so that no second parts are needed. Where the functions are
  too flat for that, ln cosh from 8 on and tanh from 18.75 on, c lies beyond the interval, and the polynomial takes up
  what the two numbers leave. These polynomials are the functions' values at the points where the errors of the best
  ones would be 0, if their peaks were all as high: a Chebyshev polynomial, stretched until its first zero is at d = 0,
  tells these.

The other polynomials are nearly the best ones by the largest error, weighted as the function that takes them has it:
by Lawson's method (C. L. Lawson, "Contributions to the theory of linear least maximum approximation", dissertation,
UCLA, 1961), least squares again and again, each time with the weights multiplied by the errors. The coefficients are
rounded to binary64 one after another from the lowest on, and the others fitted again after each.
"""

import multiprocessing
import struct
from collections.abc import Callable
from itertools import pairwise
from pathlib import Path

import mpmath
from mpmath import mp, mpf

mp.prec = 300

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "crates" / "mutos-math" / "src" / "tables.rs"

type Function = Callable[[mpf], mpf]

TWO = mpf(2)
LN_2 = mp.log(2)
TAU = 2 * mp.pi
U = TWO**-53
# The intervals of the exponentials and of the turn.
STEPS = 128
# A little more than the reach of an argument beside its number of a table, whose reduction is rounded.
MARGIN = 1 + TWO**-20
# The first interval of the logarithms: the bits of its first number, by which 1 lies amid an interval, and how many
# units each holds.
FIRST = 0x3FE5_F000_0000_0000
UNITS = 1 << 45
# Beyond the largest |z c - 1| of the logarithms, which the script checks.
WIDEST = mpf("0.0053")


def binary64(x: mpf) -> mpf:
    """x rounded to binary64."""
    return mpf(float(x))


def bits(x: mpf) -> int:
    """The bits of a binary64."""
    return struct.unpack(">Q", struct.pack(">d", float(x)))[0]


def from_bits(raw: int) -> mpf:
    """The binary64 of these bits."""
    return mpf(struct.unpack(">d", struct.pack(">Q", raw))[0])


def literal(raw: int) -> str:
    """64 bits as the Rust writes them."""
    text = f"{raw:016X}"
    return "0x" + "_".join(text[i : i + 4] for i in range(0, 16, 4))


def pair(x: mpf) -> tuple[mpf, mpf]:
    """x as a double-double."""
    high = binary64(x)
    return high, binary64(x - high)


def solve(rows: list[list[mpf]], targets: list[mpf], sweeps: int = 25) -> list[mpf]:
    """The coefficients of the rows' columns whose largest error is nearly the least."""
    count = len(rows[0])
    shares = [mpf(1) / len(rows)] * len(rows)
    best, least = [], mp.inf
    for _ in range(sweeps):
        system, right = mpmath.matrix(count, count), mpmath.matrix(count, 1)
        for share, row, target in zip(shares, rows, targets, strict=True):
            for i in range(count):
                right[i] += share * row[i] * target
                for j in range(count):
                    system[i, j] += share * row[i] * row[j]
        answer = mpmath.lu_solve(system, right)
        errors = [abs(mpmath.fdot(answer, row) - target) for row, target in zip(rows, targets, strict=True)]
        if max(errors) < least:
            best, least = list(answer), max(errors)
        shares = [share * error for share, error in zip(shares, errors, strict=True)]
        total = sum(shares)
        if total == 0:
            break
        shares = [share / total for share in shares]
    return best


def fit(function: Function, terms: int, low: mpf, high: mpf, weight: Function) -> tuple[list[mpf], mpf]:
    """The polynomial of so many terms beside a function on an interval, its coefficients rounded to binary64, and the
    largest error, weighted."""
    count = 12 * terms
    points = [(low + high) / 2 - (high - low) / 2 * mp.cos(mp.pi * (2 * i + 1) / (2 * count)) for i in range(count)]
    points += [low, high]
    weights = [weight(x) for x in points]
    values = [function(x) for x in points]
    made: list[mpf] = []
    for first in range(terms):
        rows = [[w * x**k for k in range(first, terms)] for x, w in zip(points, weights, strict=True)]
        targets = [
            w * (y - mpmath.polyval(made[::-1], x) if made else y)
            for x, w, y in zip(points, weights, values, strict=True)
        ]
        made.append(binary64(solve(rows, targets)[0]))
    grid = [low + (high - low) * i / 3000 for i in range(3001)]
    return made, max(abs(weight(x) * (mpmath.polyval(made[::-1], x) - function(x))) for x in grid)


# The bases b of the exponentials, by ln b, and the steps log_b 2^(1/128) between their numbers of the table.
BASES = {
    "EXP2": (LN_2, 1 / mpf(STEPS)),
    "EXP": (mpf(1), LN_2 / STEPS),
    "GAIN": (mp.log(10) / 20, 20 * mp.log10(2) / STEPS),
}


def exponential(name: str, terms: int, weight: Function) -> tuple[list[mpf], mpf]:
    """(b^r - 1 - r ln b)/r^2 within half a step."""
    rate, step = BASES[name]
    half = step / 2 * MARGIN
    return fit(lambda r: (mp.expm1(rate * r) - rate * r) / r**2 if r != 0 else rate**2 / 2, terms, -half, half, weight)


def polynomial(name: str) -> tuple[list[mpf], mpf]:
    """The polynomials, and their largest errors beside the functions that take them, relatively."""
    reach = (mpf(1) / (2 * STEPS)) ** 2
    if name == "EXP2M1_TAIL":
        # Beside 2^r - 1 itself, about r ln 2.
        made, error = exponential("EXP2", 5, abs)
        return made, error / LN_2
    if name in {f"{base}_TAIL" for base in BASES}:
        return exponential(name.removesuffix("_TAIL"), 4, lambda r: r**2)
    if name == "LOG2_TAIL":
        # (log2(1 + r) - r log2 e)/r^2, beside r log2 e.
        made, error = fit(
            lambda r: (mp.log1p(r) - r) / (LN_2 * r**2) if r != 0 else -1 / (2 * LN_2), 7, -WIDEST, WIDEST, abs
        )
        return made, error * LN_2
    if name == "SINE_TAIL":
        # (sin(2 pi t)/(2 pi t) - 1)/t^2 in s = t^2.
        return fit(
            lambda s: (mp.sin(TAU * mp.sqrt(s)) / (TAU * mp.sqrt(s)) - 1) / s if s > 0 else -(TAU**2) / 6,
            3,
            mpf(0),
            reach,
            lambda s: s,
        )
    if name == "COSINE_TAIL":
        # (cos(2 pi t) - 1)/t^2 in s = t^2.
        return fit(
            lambda s: (mp.cos(TAU * mp.sqrt(s)) - 1) / s if s > 0 else -(TAU**2) / 2,
            3,
            mpf(0),
            reach,
            lambda s: s,
        )
    message = f"no polynomial {name}"
    raise ValueError(message)


POLYNOMIALS = {
    "EXP2_TAIL": "The terms of `2^r - 1 - r ln 2` from `r^2` on, over `r^2`, for `r` within 1/256.",
    "EXP_TAIL": "The same of `e^r - 1 - r` within `ln 2/256`.",
    "GAIN_TAIL": "The same of `10^(r/20) - 1 - r ln 10/20` within `20 log10 2/256`.",
    "EXP2M1_TAIL": "`EXP2_TAIL` with a term more, for a result that lies near 0.",
    "LOG2_TAIL": "The terms of `log2(1 + r) - r log2 e` from `r^2` on, over `r^2`, for `r` within 0.0053.",
    "SINE_TAIL": "The terms of `sin(2 pi t)/(2 pi t) - 1` in `t^2`, over `t^2`, for `t` within 1/256.",
    "COSINE_TAIL": "The terms of `cos(2 pi t) - 1` in `t^2`, over `t^2`, for `t` within 1/256.",
}


def powers() -> list[list[int]]:
    """2^(i/128) as H (1 + T), H's bits less i 2^45."""
    rows = []
    for i in range(STEPS):
        exact = TWO ** (mpf(i) / STEPS)
        high = binary64(exact)
        rows.append([bits(high) - (i << 45), bits(exact / high - 1)])
    return rows


def logarithms() -> list[list[int]]:
    """For each interval of mantissas -log2 c in two parts, c, and 0.

    z c - 1 is exact where it is at most 2^(e - b) in size, c of b bits after the point and 2^(e - 53) the unit of z."""
    rows, widest = [], mpf(0)
    for i in range(STEPS):
        low, high = (from_bits(FIRST + j * UNITS) for j in (i, i + 1))
        exponent = 1 if from_bits(FIRST + i * UNITS + UNITS // 2) >= 1 else 0
        reach = {mpf(1): max(abs(low - 1), abs(high - 1))} if low < 1 < high else {}
        for b in range(7, 12) if not reach else ():
            for n in range(int(TWO**b / high) - 1, int(TWO**b / low) + 3):
                c = n / TWO**b
                off = max(abs(low * c - 1), abs(high * c - 1))
                if off <= TWO ** (exponent - b):
                    reach[c] = off
        c = min(reach, key=reach.__getitem__)
        widest = max(widest, reach[c])
        first = mp.nint(-mp.log(c, 2) * TWO**42) / TWO**42
        rows.append([bits(first), bits(-mp.log(c, 2) - first), bits(c), 0])
    print(f"the largest |z c - 1| of the logarithms: {mp.nstr(widest, 6)}")
    if widest * MARGIN > WIDEST:
        message = "the logarithms' polynomial does not reach as far"
        raise ValueError(message)
    return rows


def turns() -> list[list[int]]:
    """sin 2 pi i/128 and 2 pi cos 2 pi i/128 as double-doubles, i from half a turn before 0 to 3/4 on."""
    rows = []
    for i in range(-STEPS // 2, 3 * STEPS // 4 + 1):
        turn = 2 * mpf(i) / STEPS
        rows.append([bits(part) for value in (mp.sinpi(turn), TAU * mp.cospi(turn)) for part in pair(value)])
    return rows


# The hyperbolic functions: how many terms a row's polynomial has, and how many numbers are tried for c.
TERMS = 8
TRIED = 1 << 14
type Interval = tuple[str, mpf, mpf]


def tanh_and_slope(x: mpf) -> tuple[mpf, mpf]:
    """tanh x and its derivative."""
    value = mp.tanh(x)
    return value, 1 - value**2


def ln_cosh_and_slope(x: mpf) -> tuple[mpf, mpf]:
    """ln cosh x and its derivative."""
    grown = mp.exp(x)
    cosh = (grown + 1 / grown) / 2
    return mp.log(cosh), (grown - 1 / grown) / (2 * cosh)


HYPERBOLIC: dict[str, Callable[[mpf], tuple[mpf, mpf]]] = {"TANH": tanh_and_slope, "LN_COSH": ln_cosh_and_slope}


def unit(x: mpf) -> mpf:
    """The unit in the last place of a binary64 of this size."""
    return TWO ** (int(mpmath.frexp(abs(x))[1]) - 53)


def stretched(degree: int) -> list[mpf]:
    """The zeros but the one at 0 of the polynomial of this degree that has one there and, of all with the same first
    coefficient, the least peaks on [0, 1]."""
    zeros = sorted(mp.cos(mp.pi * (2 * k + 1) / (2 * degree)) for k in range(degree))
    return [(zero - zeros[0]) / (1 - zeros[0]) for zero in zeros[1:]]


def through(points: list[mpf], function: Function) -> list[mpf]:
    """The coefficients of the polynomial that meets a function at these points."""
    newton = [function(x) for x in points]
    for j in range(1, len(points)):
        for i in range(len(points) - 1, j - 1, -1):
            newton[i] = (newton[i] - newton[i - 1]) / (points[i] - points[i - j])
    made = [mpf(0)] * len(points)
    for x, c in zip(reversed(points), reversed(newton), strict=True):
        made = [c - x * made[0], *(below - x * here for below, here in pairwise(made))]
    return made


def centre(name: str, low: mpf, high: mpf) -> mpf | None:
    """The number near the middle of an interval at which the function and its derivative lie the closest to binary64s,
    as far as this counts at the ends of the interval; none where they do not come close."""
    half, last = (high - low) / 2, unit(HYPERBOLIC[name](low)[0])
    best, least = mpf(0), mp.inf
    # Close to the middle first, where the polynomial has the least to do.
    for width in (8, 5, 2):
        for k in range(-TRIED // 2, TRIED // 2):
            c = binary64((low + high) / 2 + half * k * TWO ** (1 - width) / TRIED)
            value, slope = HYPERBOLIC[name](c)
            off = abs(value - binary64(value)) + abs(slope - binary64(slope)) * half
            if off < least:
                best, least = c, off
        if least < last / 1024:
            break
    return best if least < last / 128 else None


def hyperbolic(interval: Interval) -> list[int]:
    """The row of a function for an interval: c; 1/2 in the row of ln cosh about 0, whose first term is x^2/2, and 0 in
    all others; the value and the slope at c; and the coefficients of even powers of d and those of odd ones."""
    name, low, high = interval
    mp.prec = 160
    of = HYPERBOLIC[name]
    half, c = mpf(0), mpf(0)
    if low == 0:
        value, slope = mpf(0), mpf(1) if name == "TANH" else mpf(0)
        if name == "TANH":
            made = through([high * s for s in stretched(TERMS + 1)], lambda d: (of(d)[0] - d) / d**2)
        else:
            half = mpf(1) / 2
            made = [mpf(0), *through([high * s for s in stretched(TERMS)], lambda d: (of(d)[0] - d**2 / 2) / d**3)]
    else:
        near = centre(name, low, high) if low < 8 or name == "TANH" else None
        if near is None:
            # Half as far beyond the interval as it is wide, so that d stays away from 0, where the polynomial could not
            # take up what the two numbers leave.
            c = high + (high - low) / 2
            value, slope = (binary64(x) for x in of(c))
            points = [
                (low + high) / 2 - c + (high - low) / 2 * mp.cos(mp.pi * (2 * k + 1) / (2 * TERMS))
                for k in range(TERMS)
            ]
            made = through(points, lambda d: (of(c + d)[0] - value - slope * d) / d**2)
        else:
            c = near
            value, slope = of(c)
            reach = max(c - low, high - c)
            points = [side * reach * mp.sqrt(s) for s in stretched(TERMS // 2 + 1) for side in (1, -1)]
            made = through(points, lambda d: (of(c + d)[0] - value - slope * d) / d**2)
    return [bits(x) for x in (c, half, value, slope, *made[0::2], *made[1::2])]


def intervals(name: str) -> list[Interval]:
    """The intervals of a function's rows: 16 in each octave of x + 1/4 up to 20.25 for tanh; for ln cosh, one up to
    1/32, and 16 in each octave of x from there up to 34."""
    shift, first, last = (mpf(1) / 4, mpf(1) / 4, mpf(20.25)) if name == "TANH" else (mpf(0), mpf(1) / 32, mpf(34))
    ends = [from_bits(raw << 48) - shift for raw in range(bits(first) >> 48, (bits(last) >> 48) + 1)]
    if name == "TANH":
        ends.append(from_bits(((bits(last) >> 48) + 1) << 48) - shift)
    else:
        ends.insert(0, mpf(0))
    return [(name, low, high) for low, high in pairwise(ends)]


HEADER = """\
// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Written by scripts/math_tables.py with mpmath; do not edit.

//! The tables and the polynomials of the functions of signals, by `scripts/math_tables.py`, which tells how each is
//! made. The tables hold the bits of binary64, a row for each number that an argument lies beside. The functions and
//! the kernels take them from where `numbers` lays them out.
"""


def table(name: str, columns: int, documentation: str, rows: list[list[int]]) -> list[str]:
    """A table of the Rust module, at most four numbers a line."""
    lines = [f"/// {line}" for line in documentation.splitlines()]
    lines.append("#[rustfmt::skip] // Not a number a line.")
    lines.append(f"pub const {name}: [[u64; {columns}]; {len(rows)}] = [")
    for row in rows:
        parts = [", ".join(literal(raw) for raw in row[i : i + 4]) for i in range(0, columns, 4)]
        lines.append(f"    [{(',' + chr(10) + '     ').join(parts)}],")
    return [*lines, "];", ""]


def constant(name: str, documentation: str, value: mpf) -> list[str]:
    """A number of the Rust module."""
    return [f"/// {documentation}", f"pub const {name}: f64 = f64::from_bits({literal(bits(value))});", ""]


def main() -> None:
    """Write the module."""
    with multiprocessing.get_context("fork").Pool() as pool:
        rows = {name: pool.map_async(hyperbolic, intervals(name), chunksize=1) for name in HYPERBOLIC}
        fitted = dict(zip(POLYNOMIALS, pool.map(polynomial, POLYNOMIALS, chunksize=1), strict=True))
        tanh, ln_cosh = (rows[name].get() for name in ("TANH", "LN_COSH"))
    out = [HEADER]
    out += table(
        "POWERS",
        2,
        "`2^(i/128)` as `H (1 + T)`: the bits of `H` less `i 2^45`, and those of `T`.",
        powers(),
    )
    for name, (_, step) in BASES.items():
        if name == "EXP2":
            continue
        what = {"EXP": "ln 2/128", "GAIN": "20 log10 2/128, in dB"}[name]
        high, low = pair(step)
        out += constant(f"{name}_STEP", f"The step of `POWERS` in the argument, {what}.", high)
        out += constant(f"{name}_STEP_LO", f"What `{name}_STEP` leaves of it.", low)
        out += constant(f"{name}_PER", "How many steps an argument of 1 is.", binary64(1 / step))
    out += constant("GAIN_RATE", "`ln 10/20`, how much a dB makes a gain grow relatively.", binary64(BASES["GAIN"][0]))
    out += table(
        "LOGARITHMS",
        4,
        "For each interval of mantissas, `2^45` units of binary64 from [`FIRST_MANTISSA`] on, an inverse `c` of few\n"
        "bits of the numbers in it: `-log2 c` in two parts, the first whole in units of `2^-42`; `c`; and 0.",
        logarithms(),
    )
    out += [
        "/// The bits of the first mantissa of [`LOGARITHMS`], about 0.6855.",
        f"pub const FIRST_MANTISSA: u64 = {literal(FIRST)};",
        "",
    ]
    high, low = pair(20 * mp.log10(2))
    out += constant("DECIBELS", "`20 log10 2`, the dB of a factor of 2.", high)
    out += constant("DECIBELS_LO", "What `DECIBELS` leaves of it.", low)
    out += table(
        "TURNS",
        4,
        "`sin(2 pi i/128)` and `2 pi cos(2 pi i/128)`, each as a double-double, for `i` from -64 to 96.",
        turns(),
    )
    # From 34 on, ln cosh x is x - ln 2 as binary64 has it but for some 0.003 units in the last place.
    ln_cosh.append([bits(x) for x in (mpf(0), mpf(0), -LN_2, mpf(1), *[mpf(0)] * 8)])
    out += table(
        "TANH",
        4,
        "For `tanh x`, `x` from 0 to 20 and beyond, a row for each 16th of an octave of `x + 1/4`: a number `c`, 0,\n"
        "and the value and the derivative there.",
        [row[:4] for row in tanh],
    )
    out += table(
        "TANH_TERMS",
        8,
        "What these leave, in `d = x - c`: the coefficients of `d^2`, `d^4`, `d^6` and `d^8`, and those of `d^3` to\n"
        "`d^9`.",
        [row[4:] for row in tanh],
    )
    out += table(
        "LN_COSH",
        4,
        "The same for `ln cosh x`, a row for each 16th of an octave of `x` from 1/32 to 34, one before these for all\n"
        "numbers below, and one after them for those beyond. In the first the derivative is `d/2`, which the second\n"
        "number tells, 1/2.",
        [row[:4] for row in ln_cosh],
    )
    out += table("LN_COSH_TERMS", 8, "What these leave, as in `TANH_TERMS`.", [row[4:] for row in ln_cosh])
    for name, documentation in POLYNOMIALS.items():
        coefficients, error = fitted[name]
        print(f"{name}: errs by at most {mp.nstr(error / U, 3)} u")
        out.append(f"/// {documentation}")
        out.append(f"pub const {name}: [f64; {len(coefficients)}] = [")
        out += [f"    f64::from_bits({literal(bits(c))})," for c in coefficients]
        out += ["];", ""]
    OUTPUT.write_text("\n".join(out), encoding="utf-8")
    print(f"written: {OUTPUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
