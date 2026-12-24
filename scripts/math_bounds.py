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
last place at most. What it errs by beyond that comes of two things, which the script adds, for every row of the tables,
at 65 places from one end of what a row serves to the other, and in the octaves where a result is near 0 and in some
beyond:

- what the function's formula is off by if nothing is rounded but the numbers of the tables, the coefficients and the
  other constants, as crates/mutos-math/src/tables.rs has them: mpmath takes the formula, with whatever it leaves out,
  and the function itself;
- the roundings: the script goes through the operations in their order, and keeps for each number about how large it is
  and how far it may lie from what it would be without roundings, half a unit in the last place for each, whatever its
  direction, times what the operations after it make of it.

It prints the largest sums, in units in the last place of the result, beside the bounds that the crate promises
(crates/mutos-math/src/lib.rs), and fails where one of these is not its sum rounded up to three digits.

The bounds are those of the portable forms and of the kernels at once: both take the same operations, but for the order
in which they take most polynomials, of which the one that may err by more counts here, and for a quotient's last
operation, in which the kernels round once where the portable forms, which are counted, round twice.
"""

import math
import multiprocessing
import re
import struct
import sys
from collections.abc import Callable, Iterable, Iterator
from dataclasses import dataclass
from pathlib import Path

import mpmath
from mpmath import mp, mpf

mp.prec = 200

ROOT = Path(__file__).resolve().parent.parent
SOURCES = ROOT / "crates" / "mutos-math" / "src"
TABLES = (SOURCES / "tables.rs").read_text(encoding="utf-8")
PROMISES = (SOURCES / "lib.rs").read_text(encoding="utf-8")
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
    return [[binary64(raw) for raw in re.findall(r"0x[0-9A-F_]+", row)] for row in rows]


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


def off(formula: mpf, value: mpf) -> float:
    """How far a formula without roundings lies from what it stands for."""
    return float(abs(formula - value))


POWERS, LOGARITHMS, TURNS = table("POWERS"), table("LOGARITHMS"), table("TURNS")
FIRST_MANTISSA = int(re.findall(r"0x[0-9A-F_]+", part_of("FIRST_MANTISSA", ";\n"))[0].replace("_", ""), 16)


def power(i: int) -> tuple[float, float]:
    """2^(i/128) as s and t of s (1 + t)."""
    raw = struct.unpack(">Q", struct.pack(">d", POWERS[i][0]))[0] + (i << 45)
    return struct.unpack(">d", struct.pack(">Q", raw))[0], POWERS[i][1]


# The bases b of the exponentials: ln b, the polynomial, the step between the rows, and whether it is a power of 2.
BASES = {
    "exp2": (mp.log(2), "EXP2_TAIL", mpf(1) / STEPS, True),
    "exp": (mpf(1), "EXP_TAIL", mp.log(2) / STEPS, False),
    "db_to_gain": (mp.log(10) / 20, "GAIN_TAIL", 20 * mp.log10(2) / STEPS, False),
}


def grown_less_one(i: int, s: float, rate: mpf, r: float) -> mpf:
    """2^(i/128) b^r / s - 1, for the s of a row, which the exponentials have to find."""
    return mpf(2) ** (mpf(i) / STEPS) * mp.exp(rate * r) / s - 1


def exponential(name: str) -> float:
    """b^x = s + s p, p = r ln b + (r^2 q(r) + t)."""
    exact_rate, tail_name, step, exact = BASES[name]
    rate, tail, worst = float(exact_rate), polynomial(tail_name), 0.0
    for place in PLACES:
        # What is left of the argument rounds once where the step is no power of 2.
        r = float(place * step / 2)
        x = Number(r, 0.0, 0.0 if exact else half_unit(r))
        square, more = product(x, x), mpf(r) ** 2 * value_of(tail, r) + mpf(rate) * r
        for i in range(STEPS):
            s, t = power(i)
            rest = fused(square, in_either_order(tail, x, square), Number(t))
            p = total(x, rest) if rate == 1 else fused(x, Number(rate), rest)
            missing = off(more + mpf(t), grown_less_one(i, s, exact_rate, r))
            worst = max(worst, s * (p.error + missing) / math.ulp(s * (1 + p.value)))
    return worst


def exp2m1() -> float:
    """2^x - 1 = (s - 1) + s p + s q, p = r ln 2 rounded, and q the rest, with what the rounding of p left and t p."""
    tail, ln_2_lo, worst = polynomial("EXP2M1_TAIL"), float(mp.log(2) - LN_2), 0.0
    for place in PLACES:
        r = place / (2 * STEPS)
        x, p = Number(r), r * LN_2
        square, more = product(x, x), mpf(r) ** 2 * value_of(tail, r) + mpf(r) * (mpf(LN_2) + mpf(ln_2_lo))
        for i in range(STEPS):
            row, t = power(i)
            missing = off(more + mpf(t) * (1 + mpf(r) * LN_2), grown_less_one(i, row, mp.log(2), r))
            for octave in (*range(-60, -3, 8), *range(-3, 4), *range(4, 61, 8), 1022):
                s = math.ldexp(row, octave)
                first = s - 1 + s * p
                if first == 0:
                    continue
                q = total(fused(Number(t), Number(p), fused(x, Number(ln_2_lo), left(p))), Number(t))
                q = fused(square, in_either_order(tail, x, square), q)
                rest = left(first)
                if s < 1 or s > 2**53:
                    # What the rounding of s - 1 left, exactly.
                    rest = total(rest, Number(0.0, half_unit(max(s, 1.0))))
                error = fused(Number(s), q, rest).error + s * missing
                worst = max(worst, error / math.ulp(first + s * float(more - mpf(r) * LN_2)))
    return worst


def mantissas(i: int) -> tuple[float, float]:
    """The ends of an interval of the logarithms' table."""
    low, high = (binary64(f"{FIRST_MANTISSA + (j << 45):x}") for j in (i, i + 1))
    return low, high


def logarithm(octaves: Iterable[int], *, one_more: bool, scale: mpf | None = None) -> float:
    """log2 x, or log2(1 + x), = K + r log2 e + (r^2 q(r) + ...), the first two terms as a rounded sum and what that
    left; times a scale in two parts where one is given."""
    tail, exact_rate, worst = polynomial("LOG2_TAIL"), 1 / mp.log(2), 0.0
    rate_lo = float(exact_rate - LOG2_E)
    times, times_lo = (float(scale), float(scale - mpf(float(scale)))) if scale is not None else (1.0, 0.0)
    for i, (log, log_lo, c, _) in enumerate(LOGARITHMS):
        low, high = mantissas(i)
        for place in PLACES:
            r = (low + (high - low) * (place + 1) / 2) * c - 1
            if r == 0:
                continue
            x, more = Number(r), mpf(r) ** 2 * value_of(tail, r)
            square = product(x, x)
            exact_lo = more + mpf(log_lo) + mpf(r) * rate_lo
            missing = off(mpf(log) + mpf(r) * LOG2_E + exact_lo, mp.log1p(r) * exact_rate - mp.log(mpf(c), 2))
            r_lo = left(r)
            if one_more:
                # What is left of r counts as if the slope of the logarithm were that at 1.
                missing += r_lo.size() * (abs(r) / (1 - abs(r)) * LOG2_E + abs(rate_lo))
            for octave in octaves:
                hi = octave + log + r * LOG2_E
                rest = total(left(hi), Number(log_lo))
                if one_more:
                    rest = fused(r_lo, Number(LOG2_E), rest)
                rest = fused(x, Number(rate_lo), rest)
                lo = fused(square, in_either_order(tail, x, square), rest)
                result = hi + float(more)
                if scale is None:
                    worst = max(worst, (lo.error + missing) / math.ulp(result))
                    continue
                last = fused(lo, Number(times), fused(Number(hi), Number(times_lo), left(hi * times)))
                # The second parts' product is not taken.
                beyond = times * missing + lo.size() * abs(times_lo)
                beyond += abs(result) * float(abs(scale - mpf(times) - mpf(times_lo)))
                worst = max(worst, (last.error + beyond) / math.ulp(result * times))
    return worst


def sines(rows: Iterable[int]) -> Iterator[tuple[float, float, float]]:
    """The sines in the rows and beside them, S + D t + t^2 (S C(t^2) + D t P(t^2)), all rows at one place after the
    other: each, how far the sum of its two parts lies from it, and how large the second part may be."""
    cosine, sine = polynomial("COSINE_TAIL"), polynomial("SINE_TAIL")
    for place in PLACES:
        t = Number(place / (2 * STEPS))
        t2 = product(t, t)
        s2 = mpf(t.value) ** 2
        cosine_more = s2 * mpmath.polyval([mpf(c) for c in reversed(cosine)], s2)
        sine_more = s2 * mpmath.polyval([mpf(c) for c in reversed(sine)], s2)
        for i in rows:
            s, s_lo, d, d_lo = TURNS[i + STEPS // 2]
            formula = mpf(s) * (1 + cosine_more) + mpf(s_lo) + mpf(t.value) * (mpf(d) * (1 + sine_more) + mpf(d_lo))
            missing = off(formula, mp.sinpi(2 * (mpf(i) / STEPS + mpf(t.value))))
            hi = s + d * t.value
            first = Number(-d * t.value, 0.0, half_unit(hi))
            minus_p = horner(sine, t2)
            minus_p = Number(-minus_p.value, 0.0, minus_p.error)
            second = fused(first, minus_p, product(Number(s), horner(cosine, t2)))
            lo = total(left(hi), fused(second, t2, fused(Number(d_lo), t, Number(s_lo))))
            yield hi + second.value * t2.value, lo.error + missing, lo.size()


def sine(rows: Iterable[int]) -> float:
    """The two parts summed. A sine of 0 is exact."""
    return max(error / math.ulp(result) for result, error, _ in sines(rows) if result)


UNIT = 2.0**-53


def tangent() -> float:
    """The quotient of the sine and the cosine in the same place, whose relative errors add up. The second part of the
    dividend is no rounding's rest but some thousandths of it: it is added to the remainder, which is exact, and that,
    less the quotient times the divisor's second part, multiplied by the inverse, which errs by u: 4 roundings of it.
    And it is divided by the divisor's first part alone, of which the second is another u at most."""
    # The rows for half of an x from -1 to 1, a whole turn.
    rows = range(-STEPS // 2, STEPS // 2 + 1)
    worst = 0.0
    for (sine, sine_error, more), (cosine, cosine_error, _) in zip(
        sines(rows), sines([i + STEPS // 4 for i in rows]), strict=True
    ):
        if sine and cosine:
            error = sine_error / abs(sine) + cosine_error / abs(cosine) + 5 * UNIT * (more / abs(sine) + 2 * UNIT)
            worst = max(worst, abs(sine / cosine) * error / math.ulp(sine / cosine))
    return worst


def eight(even: list[float], odd: list[float], d: Number, square: Number) -> Number:
    """The polynomial of a row of the hyperbolic functions, of eight terms: d joins them in pairs, and its square these,
    or the other way round, as in the kernels on vectors of 512 bits, whichever may err by more."""

    def pairs(low: list[float], high: list[float], x: Number) -> list[Number]:
        return [fused(Number(b), x, Number(a)) for a, b in zip(low, high, strict=True)]

    by_d = pairs(even, odd, d)
    by_square = pairs([*even[::2], *odd[::2]], [*even[1::2], *odd[1::2]], square)
    halves = (
        (fused(by_d[1], square, by_d[0]), fused(by_d[3], square, by_d[2])),
        (fused(by_square[2], d, by_square[0]), fused(by_square[3], d, by_square[1])),
    )
    sums = (fused(product(square, square), high, low) for low, high in halves)
    return max(sums, key=lambda number: number.error)


def hyperbolic(name: str) -> float:
    """f(c) + f'(c) d + d^2 q(d) by a row: the first two terms as a rounded sum and what that left, exactly, and the
    rest beside it."""
    function = mp.tanh if name == "TANH" else lambda x: mp.log(mp.cosh(x))
    shift, first = (0.25, 0.25) if name == "TANH" else (0.0, 1 / 32)
    begin = struct.unpack(">Q", struct.pack(">d", first))[0] >> 48
    ends = [binary64(f"{raw << 48:x}") - shift for raw in range(begin, begin + 170)]
    rows = [first + terms for first, terms in zip(table(name), table(f"{name}_TERMS"), strict=True)]
    worst = 0.0
    if name == "LN_COSH":
        ends.insert(0, 0.0)
        # The last row is x - ln 2 as binary64 has it, rounded once.
        rows = rows[:-1]
        worst = float(abs(mpf(LN_2) - mp.log(2)) + mp.exp(-68)) / math.ulp(34 - LN_2)
    for low, high, (c, half, value, slope, *numbers) in zip(ends, ends[1:], rows, strict=False):
        even, odd = numbers[:4], numbers[4:]
        for place in PLACES:
            x = low + (high - low) * (place + 1) / 2
            result = function(mpf(x))
            if x == 0 or x > (20 if name == "TANH" else 34):
                continue
            d = Number(x - c)
            by = slope + half * d.value
            square = product(d, d)
            rest = fused(square, eight(even, odd, d, square), left(value + by * d.value))
            exact = [c for pair in zip(even, odd, strict=True) for c in pair]
            formula = mpf(value) + mpf(by) * d.value + mpf(d.value) ** 2 * value_of(exact, d.value)
            worst = max(worst, (rest.error + off(formula, result)) / math.ulp(float(result)))
    return worst


OCTAVES = [0, -1, 1, -2, 2, 3, 10, -10, 100, 1023, -1074]
BOUNDS: dict[str, Callable[[], float]] = {
    # And cos2pi and sin_cos_2pi, from the same rows and those a quarter of a turn on.
    "sin2pi": lambda: sine(range(-STEPS // 2, 3 * STEPS // 4 + 1)),
    "tanpi": tangent,
    "exp2": lambda: exponential("exp2"),
    "exp": lambda: exponential("exp"),
    "db_to_gain": lambda: exponential("db_to_gain"),
    "exp2m1": exp2m1,
    "log2": lambda: logarithm(OCTAVES, one_more=False),
    "gain_to_db": lambda: logarithm(OCTAVES, one_more=False, scale=20 * mp.log10(2)),
    "log2p1": lambda: logarithm([0, -1, 1, -2, 2, 3, 10, -10, 52, -53], one_more=True),
    "tanh": lambda: hyperbolic("TANH"),
    "ln_cosh": lambda: hyperbolic("LN_COSH"),
}


def bound(name: str) -> float:
    """The bound of a function."""
    return 0.5 + BOUNDS[name]()


def promise(name: str) -> float:
    """The bound that the crate's documentation gives for a function."""
    return float(re.findall(rf"^//! \| \[`{name}`\].* \| ([0-9.]+) \|$", PROMISES, re.MULTILINE)[0])


def main() -> None:
    """Print the bounds, and hold the crate's promises to them."""
    wrong = []
    with multiprocessing.get_context("fork").Pool() as pool:
        for name, value in zip(BOUNDS, pool.imap(bound, BOUNDS), strict=True):
            print(f"{name}: {value:.4f}, promised {promise(name)}")
            if not value <= promise(name) < value + 0.001:
                wrong.append(name)
    if wrong:
        sys.exit(f"not the bound rounded up: {', '.join(wrong)}")


if __name__ == "__main__":
    main()
