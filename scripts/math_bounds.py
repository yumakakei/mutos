#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).
"""Derive the bounds of the errors of the elementary functions of signals.

    python3 scripts/math_bounds.py

Each function of mutos-math's root (docs/ALGORITHMS.md §2.9) ends in one rounding of a sum hi + lo, half a unit in the
last place at most. What it errs by beyond that is the error of lo, as hi and what its rounding left are exact. The
script goes through the operations of each function in their order, with the tables and the polynomials as
crates/mutos-math/src/tables.rs has them, and keeps for each number about how large it is and how far it may lie from
what it would be without roundings: half a unit in the last place for each rounding, whatever its direction, times what
the operations after it make of it. The polynomials' own errors are added as mpmath gives them. It does so for every row
of the tables, at 65 places from one end of what a row serves to the other, and in the octaves where a result is near 0
and in some beyond, and prints the largest of all, in units in the last place of the result.

The bounds are those of the portable forms and of the kernels at once: both take the same operations, but for the order
in which they take the polynomials, of which the one that may err by more counts here, and for a quotient's last
operation, in which the kernels round once where the portable forms, which are counted, round twice.
"""

import math
import multiprocessing
import re
import struct
from collections.abc import Callable, Iterable, Iterator
from dataclasses import dataclass
from pathlib import Path

import mpmath
from mpmath import mp, mpf

mp.prec = 200

ROOT = Path(__file__).resolve().parent.parent
TABLES = (ROOT / "crates" / "mutos-math" / "src" / "tables.rs").read_text(encoding="utf-8")
PLACES = [i / 32 for i in range(-32, 33)]
STEPS = 128
LN_2 = float(mp.log(2))
LOG2_E = float(1 / mp.log(2))


def binary64(raw: str) -> float:
    """The binary64 of these bits, in hexadecimal as the Rust writes them."""
    return struct.unpack(">d", struct.pack(">Q", int(raw.replace("_", ""), 16)))[0]


def part_of(name: str, end: str) -> str:
    """The text of a constant or a table."""
    begin = TABLES.index(f" {name}:")
    return TABLES[TABLES.index("= ", begin) : TABLES.index(end, begin)]


def constant(name: str) -> float:
    """A number of tables.rs."""
    return binary64(re.findall(r"0x[0-9A-F_]+", part_of(name, ";\n"))[0])


def polynomial(name: str) -> list[float]:
    """A polynomial's coefficients."""
    return [binary64(raw) for raw in re.findall(r"0x[0-9A-F_]+", part_of(name, "];"))]


def table(name: str) -> list[list[float]]:
    """A table's rows, all numbers as binary64."""
    rows = re.findall(r"\[(0x[^\]]+)\]", part_of(name, "\n];"))
    return [[binary64(raw) for raw in row.split(", ")] for row in rows]


def half_unit(size: float) -> float:
    """The most that a rounding to a number of this size errs by."""
    return math.ulp(size) / 2


@dataclass(frozen=True)
class Number:
    """A computed number: about how large it is, how much more it may be, as for what a rounding left, and how far it
    may lie from what it would be without roundings."""

    value: float
    more: float = 0.0
    error: float = 0.0

    def size(self) -> float:
        """The largest that it can be."""
        return abs(self.value) + self.more + self.error


def fused(a: Number, b: Number, c: Number) -> Number:
    """a b + c, rounded once."""
    value = a.value * b.value + c.value
    more = abs(a.value) * b.more + a.more * (abs(b.value) + b.more) + c.more
    error = a.size() * b.error + a.error * (abs(b.value) + b.more) + c.error
    return Number(value, more, error + half_unit(abs(value) + more + error))


def product(a: Number, b: Number) -> Number:
    """a b, rounded once."""
    return fused(a, b, Number(0.0))


def total(a: Number, b: Number) -> Number:
    """a + b, rounded once."""
    return fused(a, Number(1.0), b)


def left(size: float) -> Number:
    """What the rounding of a number of this size left, rounded once more."""
    return Number(0.0, half_unit(size), half_unit(half_unit(size)))


def horner(coefficients: list[float], x: Number) -> Number:
    """Horner's scheme in fused steps."""
    result = Number(coefficients[-1])
    for c in reversed(coefficients[:-1]):
        result = fused(result, x, Number(c))
    return result


def by_pairs(coefficients: list[float], x: Number, square: Number) -> Number:
    """The polynomial by pairs of its terms, those of an odd number after the first (`parts::by_pairs`)."""
    odd = len(coefficients) % 2
    pairs = [
        fused(Number(high), x, Number(low))
        for low, high in zip(coefficients[odd::2], coefficients[odd + 1 :: 2], strict=True)
    ]
    result = pairs[-1]
    for pair in reversed(pairs[:-1]):
        result = fused(result, square, pair)
    return fused(result, x, Number(coefficients[0])) if odd else result


def in_either_order(coefficients: list[float], x: Number, square: Number) -> Number:
    """The polynomial in the order of the kernels or in that of the portable forms, whichever may err by more."""
    return max(horner(coefficients, x), by_pairs(coefficients, x, square), key=lambda number: number.error)


def value_of(coefficients: list[float], x: float) -> mpf:
    """The polynomial's value, of its coefficients as they are."""
    return mpmath.polyval([mpf(c) for c in reversed(coefficients)], mpf(x))


def held(x: mpf) -> Number:
    """A constant as binary64 holds it, whose rounding is an error."""
    return Number(float(x), 0.0, float(abs(x - mpf(float(x)))))


POWERS, LOGARITHMS, TURNS = table("POWERS"), table("LOGARITHMS"), table("TURNS")
FIRST_MANTISSA = int(re.findall(r"0x[0-9A-F_]+", part_of("FIRST_MANTISSA", ";\n"))[0].replace("_", ""), 16)


def power(i: int) -> tuple[float, float]:
    """2^(i/128) as s and t of s (1 + t)."""
    raw = struct.unpack(">Q", struct.pack(">d", POWERS[i][0]))[0] + (i << 45)
    return struct.unpack(">d", struct.pack(">Q", raw))[0], POWERS[i][1]


@dataclass(frozen=True)
class Base:
    """The exponential of a base b: ln b, its polynomials, and the step between its rows, a power of 2 or not."""

    rate: mpf
    tail: str
    tail_less_one: str
    step: mpf
    exact: bool

    def beside(self, tail: list[float]) -> Iterator[tuple[Number, float, float]]:
        """The places r beside a row, r^2 q(r) there, and how far r ln b + r^2 q(r) lies from b^r - 1."""
        for place in PLACES:
            r = float(place * self.step / 2)
            more = mpf(r) ** 2 * value_of(tail, r)
            off = abs(self.rate * r + more - mp.expm1(self.rate * r))
            # What is left of the argument rounds once where the step is no power of 2.
            yield Number(r, 0.0, 0.0 if self.exact else half_unit(r)), float(more), float(off)


BASES = {
    "exp2": Base(mp.log(2), "EXP2_TAIL", "EXP2M1_TAIL", mpf(1) / STEPS, exact=True),
    "exp": Base(mpf(1), "EXP_TAIL", "EXPM1_TAIL", mp.log(2) / STEPS, exact=False),
    "db_to_gain": Base(mp.log(10) / 20, "GAIN_TAIL", "", 20 * mp.log10(2) / STEPS, exact=False),
}


def exponential(name: str) -> float:
    """b^x = s + s p, p = r ln b + (r^2 q(r) + t)."""
    base, worst = BASES[name], 0.0
    tail = polynomial(base.tail)
    for r, _, off in base.beside(tail):
        square = product(r, r)
        for i in range(STEPS):
            s, t = power(i)
            rest = fused(square, in_either_order(tail, r, square), Number(t))
            p = total(r, rest) if base.rate == 1 else fused(r, held(base.rate), rest)
            worst = max(worst, s * (p.error + off) / math.ulp(s * (1 + p.value)))
    return worst


def less_one(name: str, octaves: Iterable[int]) -> Iterator[tuple[float, float]]:
    """b^x - 1 = (s - 1) + s p + s q, p = r ln b rounded: each result, and how far the sum of its two parts, the rounded
    sum of the first two terms and the rest, lies from it."""
    base = BASES[name]
    tail = polynomial(base.tail_less_one)
    for r, more, off in base.beside(tail):
        square = product(r, r)
        for octave in octaves:
            for i in range(STEPS):
                s, t = power(i)
                s = math.ldexp(s, octave)
                if base.exact:
                    # r ln 2 in two parts, exactly but for the rounding of the second.
                    p = r.value * LN_2
                    p_lo = fused(r, held(mp.log(2) - LN_2), left(p))
                else:
                    p, p_lo = r.value, Number(0.0, half_unit(r.value), half_unit(half_unit(r.value)))
                first = s - 1 + s * p
                if first == 0:
                    continue
                q = total(fused(Number(t), Number(p), p_lo), Number(t))
                q = fused(square, in_either_order(tail, r, square), q)
                rest = left(first)
                if base.exact and s < 1:
                    # What the rounding of s - 1 left, exactly.
                    rest = total(rest, Number(0.0, half_unit(1.0)))
                yield first + s * more, fused(Number(s), q, rest).error + s * off


def exp2m1() -> float:
    """2^x - 1, the two parts summed."""
    octaves = (*range(-60, -3, 8), *range(-3, 4), *range(4, 53, 8))
    return max(error / math.ulp(result) for result, error in less_one("exp2", octaves))


def logarithm_off(tail: list[float]) -> float:
    """How far r log2 e + r^2 q(r) lies from log2(1 + r), beside r log2 e."""
    reach = max(abs(c * edge - 1) for i, (_, _, c, _) in enumerate(LOGARITHMS) for edge in mantissas(i))
    places = [mpf(reach) * i / 500 for i in range(-500, 501) if i]
    return float(max(abs((r + (mp.log(2) * r**2) * mpmath.polyval(tail[::-1], r)) / mp.log1p(r) - 1) for r in places))


def mantissas(i: int) -> tuple[float, float]:
    """The ends of an interval of the logarithms' table."""
    low, high = (binary64(f"{FIRST_MANTISSA + (j << 45):x}") for j in (i, i + 1))
    return low, high


def logarithm(octaves: Iterable[int], *, one_more: bool, scale: mpf | None = None) -> float:
    """log2 x, or log2(1 + x), = K + r log2 e + (r^2 q(r) + ...), the first two terms as a rounded sum and what that
    left; times a scale in two parts where one is given."""
    tail = polynomial("LOG2_TAIL")
    rate, off_beside, worst = held(1 / mp.log(2)), logarithm_off(tail), 0.0
    for i, (log, log_lo, c, _) in enumerate(LOGARITHMS):
        low, high = mantissas(i)
        for place in PLACES:
            r = Number((low + (high - low) * (place + 1) / 2) * c - 1)
            if r.value == 0:
                continue
            square = product(r, r)
            more = r.value**2 * horner(tail, r).value
            off = off_beside * abs(r.value) * LOG2_E
            for octave in octaves:
                hi = octave + log + r.value * LOG2_E
                rest = total(left(hi), Number(log_lo, 0.0, half_unit(log_lo)))
                missing = off
                if one_more:
                    # What is left of r, in the units of its last place; its product with r is not taken.
                    r_lo = left(r.value)
                    rest = fused(r_lo, Number(LOG2_E, 0.0, rate.error), rest)
                    missing += r_lo.size() * abs(r.value) * LOG2_E
                rest = fused(r, held(1 / mp.log(2) - LOG2_E), rest)
                lo = fused(square, in_either_order(tail, r, square), rest)
                result = hi + more
                if scale is None:
                    worst = max(worst, (lo.error + missing) / math.ulp(result))
                    continue
                times = float(scale)
                last = fused(Number(hi), held(scale - times), left(hi * times))
                last = fused(lo, Number(times), last)
                worst = max(worst, (last.error + times * missing) / math.ulp(result * times))
    return worst


def sines(rows: Iterable[int]) -> Iterator[tuple[float, float, float]]:
    """The sines in the rows and beside them, S + D t + t^2 (S C(t^2) + D t P(t^2)), all rows at one place after the
    other: each, how far the sum of its two parts lies from it, and how large the second part may be."""
    cosine, sine = polynomial("COSINE_TAIL"), polynomial("SINE_TAIL")
    for place in PLACES:
        t = Number(place / (2 * STEPS))
        s2 = mpf(t.value) ** 2
        cosine_off = float(abs(1 + s2 * value_of(cosine, float(s2)) - mp.cospi(2 * t.value)))
        turned = mp.sinpi(2 * t.value) / (2 * mp.pi)
        sine_off = float(abs(mpf(t.value) * (1 + s2 * value_of(sine, float(s2))) - turned))
        t2 = product(t, t)
        for i in rows:
            s, s_lo, d, d_lo = TURNS[i + STEPS // 2]
            hi = s + d * t.value
            first = Number(-d * t.value, 0.0, half_unit(hi))
            minus_p = horner(sine, t2)
            minus_p = Number(-minus_p.value, 0.0, minus_p.error)
            second = fused(first, minus_p, product(Number(s), horner(cosine, t2)))
            rest = fused(Number(d_lo, 0.0, half_unit(d_lo)), t, Number(s_lo, 0.0, half_unit(s_lo)))
            lo = total(left(hi), fused(second, t2, rest))
            result = hi + second.value * t2.value
            yield result, lo.error + abs(s) * cosine_off + abs(d) * sine_off, lo.size()


def sine(rows: Iterable[int]) -> float:
    """The two parts summed. A sine of 0 is exact."""
    return max(error / math.ulp(result) for result, error, _ in sines(rows) if result)


# What a quotient of double-doubles, or what is made of one by a few more operations on both parts, errs by itself,
# relatively: tens of u^2, far below the last digit that the script prints.
SECOND_ORDER = 40 * 2.0**-106
UNIT = 2.0**-53


def tangent() -> float:
    """The quotient of the sine and the cosine in the same place, whose relative errors add up. The second part of the
    dividend is no rounding's rest but some thousandths of it: it is added to the remainder, which is exact, and that,
    less the quotient times the divisor's second part, multiplied by the inverse, which errs by u: 4 roundings of it."""
    # The rows for half of an x from -1 to 1, a whole turn.
    rows = range(-STEPS // 2, STEPS // 2 + 1)
    worst = 0.0
    for (sine, sine_error, more), (cosine, cosine_error, _) in zip(
        sines(rows), sines([i + STEPS // 4 for i in rows]), strict=True
    ):
        if sine and cosine:
            error = sine_error / abs(sine) + cosine_error / abs(cosine) + 4 * UNIT * more / abs(sine) + SECOND_ORDER
            worst = max(worst, abs(sine / cosine) * error / math.ulp(sine / cosine))
    return worst


def tanh() -> float:
    """n/(n + 2), n = e^(2a) - 1 within its relative error: the quotient's is 2/(n + 2) times as large."""
    worst = max(error / abs(result) * 2 / (result + 2) for result, error in less_one("exp", range(64)) if result > 0)
    return (worst + SECOND_ORDER) / UNIT


def ln_cosh() -> float:
    """ln(1 + c), c = n^2/(2(n + 1)) with n = e^a - 1, whose error the square and the divisor make (n + 2)/(n + 1) times
    as large; then the logarithm's own, with what is left of c times r in it, and the products with ln 2."""
    tail = polynomial("LOG2_TAIL")
    off_beside, worst = logarithm_off(tail), 0.0
    for n, error in less_one("exp", range(32)):
        if n <= 0:
            continue
        c = n * n / (2 * (n + 1))
        c_error = c * (error / n * (n + 2) / (n + 1) + SECOND_ORDER)
        raw = struct.unpack(">Q", struct.pack(">d", 1 + c))[0] - FIRST_MANTISSA
        log, log_lo, inverse, _ = LOGARITHMS[raw >> 45 & 127]
        octave = raw >> 52
        r = (1 + c) * math.ldexp(inverse, -octave) - 1
        # c comes as two parts, the second up to 4 units of u beside the first.
        r_lo = Number(0.0, half_unit(r) + 4 * UNIT * c * math.ldexp(inverse, -octave), 0.0)
        r_lo = Number(0.0, r_lo.more, 3 * half_unit(r_lo.more) + half_unit(half_unit(r)))
        at = Number(r)
        hi = octave + log + r * LOG2_E
        if hi <= 0:
            continue
        rest = total(left(hi), Number(log_lo, 0.0, half_unit(log_lo)))
        rest = fused(r_lo, held(1 / mp.log(2)), rest)
        rest = fused(at, held(1 / mp.log(2) - LOG2_E), rest)
        square = product(at, at)
        lo = fused(square, in_either_order(tail, at, square), rest)
        last = fused(Number(hi), held(mp.log(2) - LN_2), left(hi * LN_2))
        last = fused(lo, Number(LN_2), last)
        result = math.log1p(c)
        worst = max(worst, (last.error + off_beside * abs(r) + c_error / (1 + c)) / math.ulp(result))
    return worst


OCTAVES = [0, -1, 1, -2, 2, 3, 10, -10, 100, 1023, -1074]
BOUNDS: dict[str, Callable[[], float]] = {
    "sin2pi and cos2pi": lambda: sine(range(-STEPS // 2, 3 * STEPS // 4 + 1)),
    "tanpi": tangent,
    "exp2": lambda: exponential("exp2"),
    "exp": lambda: exponential("exp"),
    "db_to_gain": lambda: exponential("db_to_gain"),
    "exp2m1": exp2m1,
    "log2": lambda: logarithm(OCTAVES, one_more=False),
    "gain_to_db": lambda: logarithm(OCTAVES, one_more=False, scale=20 * mp.log10(2)),
    "log2p1": lambda: logarithm([0, -1, 1, -2, 2, 3, 10, -10, 52, -53], one_more=True),
    "tanh": tanh,
    "ln_cosh": ln_cosh,
}


def bound(name: str) -> float:
    """The bound of a function."""
    return 0.5 + BOUNDS[name]()


def main() -> None:
    """Print the bounds."""
    with multiprocessing.get_context("fork").Pool() as pool:
        for name, value in zip(BOUNDS, pool.imap(bound, BOUNDS), strict=True):
            print(f"{name}: {value:.4f}")


if __name__ == "__main__":
    main()
