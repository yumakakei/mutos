# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).

"""Write the references of the controls and of the fades: what lies between two points.

    python3 scripts/control_references.py

For each way in which a control goes on, between values that music has and values at the ends of binary64, the exact
value at some parts of the way, by mpmath at 400 bits from the exact binary64 numbers. These are a straight line, and
one of the logarithms; the shorter way round for angles; a cubic Bezier curve over the numbers or over their logarithms,
whose parameter is found by halves; a level whose amplitude goes straight or along such a curve; a place along a line,
and round the listener, where the direction turns by the formula sin((1 - u) w) / sin w and sin(u w) / sin w for an
angle w between the two; and the same for quaternions, of which the nearer sign is taken. A fade goes straight from 0 to
1, by a quarter of a sine or along such a curve.

It writes crates/mutos-timeline/tests/data/control.txt: for each a line with the space, the way, the numbers of the two
ends and of the handles, the part of the way as a fraction, and the parts of the value as double-doubles, every binary64
in hexadecimal.
"""

import struct
import sys
from collections.abc import Iterator
from fractions import Fraction
from itertools import pairwise
from pathlib import Path

import mpmath
from mpmath import mp, mpf

mp.prec = 400

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "crates" / "mutos-timeline" / "tests" / "data" / "control.txt"
MASK = (1 << 64) - 1

HEADER = """\
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Written by scripts/control_references.py with mpmath; do not edit.
# space way numbers : part : value (high, low) of each number; a curve's numbers are a x1 y1 x2 y2 b
"""


def splitmix64(state: int) -> Iterator[int]:
    """SplitMix64, as the Rust tests have it."""
    while True:
        state = (state + 0x9E3779B97F4A7C15) & MASK
        z = state
        z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & MASK
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & MASK
        yield z ^ (z >> 31)


DRAWS = splitmix64(20261225)


def draw(low: float, high: float) -> float:
    """A binary64 between two."""
    return low + (high - low) * (next(DRAWS) >> 11) * 2.0**-53


def word(x: float) -> str:
    """One binary64 in hexadecimal."""
    return struct.pack(">d", x).hex()


def words(x: mpf) -> str:
    """The two parts of a double-double in hexadecimal."""
    high = float(x)
    return f"{word(high)} {word(float(x - mpf(high)) if mpmath.isfinite(x) else 0.0)}"


def bezier(values: list[mpf], t: mpf) -> mpf:
    """A cubic Bezier curve, by de Casteljau's algorithm."""
    row = values
    while len(row) > 1:
        row = [a + (b - a) * t for a, b in pairwise(row)]
    return row[0]


def parameter(first: float, second: float, part: mpf) -> mpf:
    """The parameter at which a part of the way has passed."""
    places, low, high = [mpf(0), mpf(first), mpf(second), mpf(1)], mpf(0), mpf(1)
    for _ in range(380):
        middle = (low + high) / 2
        if bezier(places, middle) < part:
            low = middle
        else:
            high = middle
    return high


def turned(a: list[mpf], b: list[mpf], u: mpf) -> list[mpf]:
    """The direction where a part of the smallest turn from one to another has been made."""
    a, b = ([x / mpmath.norm(v) for x in v] for v in (a, b))
    apart, together = (mpmath.norm([x + s * y for x, y in zip(a, b, strict=True)]) for s in (-1, 1))
    angle = 2 * mpmath.atan2(apart, together)
    if angle == 0:
        return a
    return [
        (mpmath.sin((1 - u) * angle) * x + mpmath.sin(u * angle) * y) / mpmath.sin(angle)
        for x, y in zip(a, b, strict=True)
    ]


def fade(way: str, numbers: tuple[float, ...], u: mpf) -> mpf:
    """The factor of a fade at a part of it."""
    if way == "straight":
        return u
    if way == "power":
        return mpmath.sin(mpmath.pi * u / 2)
    return curve("linear", (0.0, *numbers, 1.0), u)


def swell(levels: list[float], t: mpf) -> mpf:
    """The level, in decibels, of the amplitude at a place between those of others, or on a curve of these."""
    top = max(levels)
    amplitudes = [mpf(10) ** ((mpf(level) - top) / 20) if level > -mpmath.inf else mpf(0) for level in levels]
    mixed = bezier(amplitudes, t)
    return top + 20 * mpmath.log10(mixed) if mixed > 0 else -mpmath.inf


def curve(space: str, numbers: tuple[float, ...], u: mpf) -> mpf:
    """The value of a curve at a part of the way."""
    a, x1, y1, x2, y2, b = numbers
    values, t = [mpf(x) for x in (a, y1, y2, b)], parameter(x1, x2, u)
    if space == "logarithmic":
        return mpmath.exp(bezier([mpmath.log(x) for x in values], t))
    return bezier(values, t)


def shorter(a: float, b: float) -> mpf:
    """The way from one angle to another, the shorter way round."""
    apart, half = (Fraction(b) - Fraction(a)) % 360, 180
    apart = apart - 360 if apart > half else apart
    return mpf(apart.numerator) / apart.denominator


def value(space: str, way: str, numbers: tuple[float, ...], u: mpf) -> list[mpf]:
    """The exact value at a part of the way."""
    half = len(numbers) // 2
    a, b = ([mpf(x) for x in part] for part in (numbers[:half], numbers[half:]))
    if space == "fade":
        result = [fade(way, numbers, u)]
    elif way == "swell":
        a, *handles, b = numbers
        x1, y1, x2, y2 = handles or (0.0, a, 0.0, b)
        result = [swell([a, y1, y2, b], parameter(x1, x2, u)) if handles else swell([a, b], u)]
    elif way == "curve":
        result = [curve(space, numbers, u)]
    elif space == "logarithmic":
        result = [a[0] * (b[0] / a[0]) ** u]
    elif space == "angle":
        result = [a[0] + u * shorter(*numbers)]
    elif way == "around":
        size = mpmath.norm(a) * (1 - u) + mpmath.norm(b) * u
        result = [x * size for x in turned(a, b, u)]
    elif space == "orientation":
        product = mpmath.fsum(x * y for x, y in zip(a, b, strict=True))
        result = turned(a, [-x for x in b] if product < 0 else b, u)
    else:
        result = [x + (y - x) * u for x, y in zip(a, b, strict=True)]
    return result


LARGEST, LEAST, SILENCE = sys.float_info.max, 5e-324, float("-inf")


def extremes() -> Iterator[tuple[str, str, tuple[float, ...]]]:
    """Numbers at the ends of binary64."""
    yield from (("linear", "straight", ends) for ends in ((LARGEST, -LARGEST), (LARGEST, LARGEST), (LEAST, 1e-320)))
    yield ("linear", "curve", (LARGEST, 0.3, LARGEST, 0.6, -LARGEST, LARGEST))
    yield ("linear", "curve", (LEAST, 0.3, 1e-323, 0.6, -1e-322, 1e-310))
    yield from (("logarithmic", "straight", ends) for ends in ((LEAST, LARGEST), (LEAST, 1.5e-323), (LARGEST, 1e308)))
    yield from (("logarithmic", "straight", (scale * 4e-308, scale * 1.3e-308)) for scale in (1.0, 0.7, 0.4, 0.1))
    yield ("logarithmic", "curve", (LARGEST, 0.3, LARGEST, 0.6, LEAST, LARGEST))
    yield ("fade", "curve", (0.3, LARGEST, 0.6, -LARGEST))
    levels = ((LARGEST, -LARGEST), (-LARGEST, LARGEST), (SILENCE, LARGEST), (LEAST, SILENCE), (-LARGEST, SILENCE))
    yield from (("decibels", "swell", ends) for ends in (*levels, (-3e4, 0.0), (SILENCE, SILENCE)))
    yield ("decibels", "swell", (SILENCE, 0.3, -LARGEST, 0.6, LARGEST, SILENCE))
    yield ("decibels", "swell", (LARGEST, 0.3, SILENCE, 0.6, SILENCE, 1e308))
    angles = ((1e300, 5.0), (LARGEST, -LARGEST), (LEAST, 359.0), (0.0, -180.0), (-180.0, 180.0), (LEAST, 1.5e-323))
    yield from (("angle", "straight", ends) for ends in angles)
    for numbers in (
        (1e308, 1e308, 1e308, -1e308, 1e308, 0.0),
        (1e-310, 0.0, LEAST, 0.0, -1e-310, 0.0),
        (LEAST, 0.0, 0.0, 0.0, LARGEST, 0.0),
        (0.0, 0.0, LARGEST, LEAST, 0.0, 0.0),
    ):
        yield ("position", "straight", numbers)
        yield ("position", "around", numbers)
    yield ("orientation", "straight", (1e-310, 0.0, 0.0, LEAST, LARGEST, LARGEST, -LARGEST, LARGEST))


def cases() -> Iterator[tuple[str, str, tuple[float, ...]]]:
    """The spaces, the ways and the numbers."""
    yield from extremes()
    yield from (("fade", way, ()) for way in ("straight", "power"))
    yield from (
        ("fade", "curve", handles) for handles in ((0.42, 0.0, 0.58, 1.0), (0.0, 1.5, 0.2, -0.5), (1.0, 0.0, 0.0, 1.0))
    )
    yield from (("linear", "straight", ends) for ends in ((0.0, 1.0), (-3.5, 1e-3), (0.1, 0.1), (1e300, -1e-300)))
    yield from (("decibels", "straight", ends) for ends in ((-60.0, 6.0), (-0.1, -120.25)))
    yield from (
        ("logarithmic", "straight", ends) for ends in ((0.1, 384000.0), (440.0, 439.0), (1e-310, 1e300), (3.0, 3.0))
    )
    angles = ((350.0, 10.0), (10.0, 350.0), (0.0, 180.0), (180.0, 0.0), (-90.0, 725.5), (0.1, 180.2), (1e6, -1e6))
    yield from (("angle", "straight", ends) for ends in angles)
    yield ("linear", "curve", (0.0, 0.42, 0.0, 0.58, 1.0, 1.0))
    yield ("linear", "curve", (-1.0, 1.0, 5.0, 0.0, -7.0, 2.0))
    yield ("decibels", "curve", (-30.0, 0.0, -30.0, 1.0, 0.0, 0.0))
    levels = ((SILENCE, 0.0), (0.0, SILENCE), (-60.0, 6.0), (3.0, -0.1), (-12.5, -12.5))
    yield from (("decibels", "swell", ends) for ends in levels)
    yield ("decibels", "swell", (SILENCE, 0.42, SILENCE, 0.58, 0.0, 0.0))
    yield ("decibels", "swell", (-6.0, 0.0, 6.0, 1.0, SILENCE, -90.0))
    yield ("angle", "curve", (350.0, 0.3, 400.0, 0.6, 300.0, 370.0))
    yield ("logarithmic", "curve", (100.0, 0.25, 3000.0, 0.3, 50.0, 8000.0))
    yield ("logarithmic", "curve", (1e-300, 0.5, 1e300, 0.5, 1.0, 1e-3))
    for _ in range(12):
        ends = sorted((draw(0, 1), draw(0, 1)))
        numbers = (draw(-9, 9), ends[0], draw(-9, 9), ends[1], draw(-9, 9), draw(-9, 9))
        yield ("linear", "curve", numbers)
        a, x1, y1, x2, y2, b = numbers
        yield ("logarithmic", "curve", (2.0**a, x1, 2.0**y1, x2, 2.0**y2, 2.0**b))
        yield ("decibels", "swell", (8 * a - 60, x1, 8 * y1 - 60, x2, 8 * y2 - 60, 8 * b - 60))
    places = ((1.0, 0.0, 0.0, 0.0, 2.0, 0.0), (0.0, 1.0, 0.0, 0.0, 3.0, 0.0), (1.0, 2.0, 3.0, -1.0, -2.0, -2.9))
    near = (
        (1.0, 0.0, 0.0, -1.0, 1e-9, 0.0),
        (1e-200, 0.0, 0.0, 0.0, 0.0, 1e200),
        (0.0, 0.0, 1e200, 1e-200, 0.0, 0.0),
        (0.0, 40.0, 0.0, 1e-9, 0.0, 0.0),
        (0.3, 0.4, -0.5, 0.3, 0.4, -0.5000001),
    )
    for numbers in (*places, *near, *(tuple(draw(-5, 5) for _ in range(6)) for _ in range(6))):
        yield ("position", "straight", numbers)
        yield ("position", "around", numbers)
    turns = (
        (1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0),
        (1.0, 0.0, 0.0, 0.0, -1.0, 0.1, 0.0, 0.0),
        (2.0, 0.0, 0.0, 0.0, 5.0, 0.0, 0.0, 0.0),
    )
    for numbers in (*turns, *(tuple(draw(-1, 1) for _ in range(8)) for _ in range(8))):
        yield ("orientation", "straight", numbers)


def main() -> None:
    """Write the file."""
    lines = [HEADER]
    beside = [Fraction(1, 1 << 30), Fraction(1, 1 << 59)]
    parts = [Fraction(1, 3), Fraction(1, 2), *beside, *(1 - part for part in beside)]
    for space, way, numbers in cases():
        for part in [*parts, Fraction(1 + next(DRAWS) % 1000, 1001), Fraction(1 + next(DRAWS) % 99999, 100000)]:
            exact = value(space, way, numbers, mpf(part.numerator) / part.denominator)
            told = " ".join([space, way, *(word(x) for x in numbers)])
            lines.append(f"{told} : {part} : {' '.join(words(x) for x in exact)}\n")
    OUTPUT.write_text("".join(lines), encoding="utf-8")


if __name__ == "__main__":
    main()
