# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).

"""Write the references of the elementary functions, those that the plans take and those of signals.

    python3 scripts/elementary_references.py

For exp2, exp2m1, log2, log2p1, sin2pi and cos2pi of mutos_math::elementary, which are functions of signals too, and for
the other functions of signals, exp, db_to_gain, gain_to_db, tanpi, tanh and ln_cosh, at special points (the ends of
each function's range, the edges of binary64's normal and subnormal numbers, the points where a function's reduction
changes its form) and at points that SplitMix64 draws over each function's domain and over the binades of its small and
large arguments, the exact value by mpmath at 300 bits from the exact binary64 argument: 2^x and the other powers, 2^x -
1 through expm1 of x ln 2, the logarithms, log2(1 + x) through log1p, sin 2 pi x, cos 2 pi x and tan pi x through sinpi
and cospi, which reduce the exact argument, and tanh x and ln cosh x through expm1. It writes
crates/mutos-math/tests/data/elementary.txt: for each a line with the function's name, the
argument, the value as a double-double (the binary64 nearest to it and the one nearest to the rest; the value itself
where it is infinite or NaN), and a flag, 1 where the value lies within 2^-90 of itself of a midpoint between two
binary64, where the binary64 that a double-double rounds to may be either; every binary64 in hexadecimal.
"""

import math
import struct
from collections.abc import Callable, Iterator
from pathlib import Path

import mpmath

mpmath.mp.prec = 300

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "crates" / "mutos-math" / "tests" / "data" / "elementary.txt"
MASK = (1 << 64) - 1
TINY = 2.0**-1074
NEAR = mpmath.mpf(2) ** -90

# The head of the file written, which names its copyright holder and license as every file of the repository does.
HEADER = """\
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Written by scripts/elementary_references.py with mpmath; do not edit.
# function, x, value (high, low), flag: binary64 bits in hexadecimal; the flag 1 where the value lies within 2^-90
# of itself of a midpoint between two binary64.
"""


def splitmix64(state: int) -> Iterator[int]:
    """SplitMix64, as the Rust tests have it."""
    while True:
        state = (state + 0x9E3779B97F4A7C15) & MASK
        z = state
        z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & MASK
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & MASK
        yield z ^ (z >> 31)


def bits(x: float) -> str:
    """The 16 hexadecimal digits of a binary64's bits."""
    return f"{struct.unpack('<Q', struct.pack('<d', x))[0]:016x}"


def uniform(randoms: Iterator[int], low: float, high: float) -> float:
    """A binary64 drawn from [low, high) by 53 random bits."""
    return low + (high - low) * ((next(randoms) >> 11) * 2.0**-53)


def binades(randoms: Iterator[int], low: int, high: int) -> float:
    """A binary64 of either sign whose exponent is drawn from [low, high] and whose mantissa is random."""
    exponent = low + next(randoms) % (high - low + 1)
    mantissa = 1.0 + (next(randoms) >> 12) * 2.0**-52
    sign = -1.0 if next(randoms) & 1 else 1.0
    return sign * math.ldexp(mantissa, exponent)


def rounded(value: mpmath.mpf) -> float:
    """The binary64 nearest to value, ties to even. mpmath's own conversion rounds a subnormal value twice, to 53
    bits and then to the subnormal numbers, so that one is rounded here as an integer count of 2^-1074."""
    if abs(value) >= mpmath.mpf(2) ** -1022:
        return float(value)
    scaled = value * mpmath.mpf(2) ** 1074
    whole = int(mpmath.floor(scaled))
    rest = scaled - whole
    if rest > 0.5 or (rest == 0.5 and whole % 2 == 1):
        whole += 1
    return math.ldexp(float(whole), -1074)


def nearest(value: mpmath.mpf) -> tuple[float, float, int]:
    """value as hi + lo, hi the binary64 nearest to it and lo the one nearest to the rest, +0 for 0, and whether it
    lies within 2^-90 of itself of a midpoint between two binary64; a value beyond binary64's largest rounds to an
    infinity, with no rest."""
    if value == 0:
        return 0.0, 0.0, 0
    try:
        hi = rounded(value)
    except OverflowError:
        hi = math.copysign(math.inf, value)
    if math.isinf(hi):
        return hi, 0.0, 0
    lo = rounded(value - mpmath.mpf(hi))
    exponent = int(mpmath.floor(mpmath.log(abs(value), 2)))
    half_ulp = mpmath.mpf(2) ** max(exponent - 53, -1075)
    near = abs(abs(value - mpmath.mpf(hi)) - half_ulp) <= abs(value) * NEAR
    return hi + 0.0, lo + 0.0, int(near)


def exp2(x: float) -> mpmath.mpf:
    """2^x."""
    return mpmath.power(2, mpmath.mpf(x))


def exp2m1(x: float) -> mpmath.mpf:
    """2^x - 1, through expm1 of x ln 2, exact in its relative accuracy near 0."""
    return mpmath.expm1(mpmath.mpf(x) * mpmath.log(2))


def log2(x: float) -> mpmath.mpf:
    """log2 x."""
    return mpmath.log(mpmath.mpf(x), 2)


def log2p1(x: float) -> mpmath.mpf:
    """log2(1 + x), through log1p."""
    return mpmath.log1p(mpmath.mpf(x)) / mpmath.log(2)


def sin2pi(x: float) -> mpmath.mpf:
    """sin 2 pi x, from the exact argument."""
    return mpmath.sinpi(2 * mpmath.mpf(x))


def cos2pi(x: float) -> mpmath.mpf:
    """cos 2 pi x, from the exact argument."""
    return mpmath.cospi(2 * mpmath.mpf(x))


def exp(x: float) -> mpmath.mpf:
    """e^x."""
    return mpmath.exp(mpmath.mpf(x))


def db_to_gain(x: float) -> mpmath.mpf:
    """10^(x/20)."""
    return mpmath.power(10, mpmath.mpf(x) / 20)


def gain_to_db(x: float) -> mpmath.mpf:
    """20 log10 x."""
    return 20 * mpmath.log(mpmath.mpf(x)) / mpmath.log(10)


def tanpi(x: float) -> mpmath.mpf:
    """tan pi x, from the exact argument."""
    return mpmath.sinpi(mpmath.mpf(x)) / mpmath.cospi(mpmath.mpf(x))


def tanh(x: float) -> mpmath.mpf:
    """tanh x, through expm1 of 2|x|."""
    n = mpmath.expm1(2 * mpmath.mpf(min(abs(x), 1000.0)))
    return mpmath.sign(x) * n / (n + 2)


def ln_cosh(x: float) -> mpmath.mpf:
    """ln cosh x, through expm1 of |x|, or for a large one |x| - ln 2, which it is within e^(-2|x|)."""
    a = mpmath.mpf(abs(x))
    if a > 1000:
        return a - mpmath.log(2)
    n = mpmath.expm1(a)
    return mpmath.log1p(n**2 / (2 * (n + 1)))


def around(points: list[float]) -> list[float]:
    """Each point and the binary64 on each side of it."""
    out = []
    for p in points:
        out += [math.nextafter(p, -math.inf), p, math.nextafter(p, math.inf)]
    return out


def exp2_points(randoms: Iterator[int]) -> list[float]:
    """exp2's: around 0, its ends and the edges of the normal and subnormal numbers, and drawn ones."""
    out = around([0.0, 0.5, -0.5, 1.0, -1.0, 1023.0, 1023.5, 1024.0, -1022.0, -1022.5, -1074.0, -1075.0, -1076.0])
    out += [2.0**-53, -(2.0**-53), 1e-300, -1e-300, TINY, -TINY, 2.0**-900, -(2.0**-900), 1e-310, 0.1, 10.0]
    out += [uniform(randoms, -1076.0, 1024.0) for _ in range(400)]
    out += [uniform(randoms, -1.0, 1.0) for _ in range(300)]
    out += [binades(randoms, -1074, -1) for _ in range(200)]
    return [x for x in out if -1076.0 < x < 1024.0]


def exp2m1_points(randoms: Iterator[int]) -> list[float]:
    """exp2m1's: exp2's, around -54 and the edges of its forms, and drawn ones near 0."""
    out = exp2_points(randoms)
    out += around([-54.0, -53.0, 2.0**-900, -(2.0**-900), 0.5, -0.5, 1000.0, 1001.0])
    out += [binades(randoms, -1074, -1) for _ in range(300)]
    out += [uniform(randoms, -60.0, -50.0) for _ in range(50)]
    return [x for x in out if -54.0 < x < 1024.0]


def log2_points(randoms: Iterator[int]) -> list[float]:
    """log2's: around 1, its powers of 2 and the square root of 2, the edges of binary64, and drawn ones."""
    out = around([1.0, 2.0, 0.5, math.sqrt(2.0), math.sqrt(0.5), 2.0**-1022, 3.0, 10.0])
    out += [TINY, 2 * TINY, 3 * TINY, 2.0**-1073, 1e-310, 2.0**1023, 1.7976931348623157e308, 1e300, 1e-300]
    out += [abs(binades(randoms, -1074, 1023)) for _ in range(500)]
    out += [uniform(randoms, 0.5, 2.0) for _ in range(300)]
    out += [1.0 + binades(randoms, -60, -2) for _ in range(200)]
    return [x for x in out if 0.0 < x < math.inf]


def log2p1_points(randoms: Iterator[int]) -> list[float]:
    """log2p1's: around -1, 0 and the edges of its forms, and drawn ones."""
    out = around([-1.0 + 2.0**-53, -0.5, 0.0, 2.0**-900, -(2.0**-900), 1.0, 2.0**-53, -(2.0**-54)])
    out += [TINY, -TINY, 1e-310, 1.7976931348623157e308, 1e300]
    out += [uniform(randoms, -1.0, 1.0) for _ in range(400)]
    out += [binades(randoms, -1074, -1) for _ in range(300)]
    out += [abs(binades(randoms, 0, 1023)) for _ in range(100)]
    return [x for x in out if -1.0 < x < math.inf]


def turn_points(randoms: Iterator[int]) -> list[float]:
    """sin2pi's and cos2pi's: around the quarters and eighths, tiny and huge ones, and drawn ones."""
    out = around([0.0, 0.125, 0.25, 0.375, 0.5, -0.125, -0.25, -0.375, 1.0, 0.0625])
    out += [TINY, -TINY, 2.0**-900, 1e-300, 2.0**51 + 0.5, 2.0**52, 2.0**53, 1e300, -1e300, 1e-17, 1.25e-17]
    out += [uniform(randoms, -1.0, 1.0) for _ in range(500)]
    out += [binades(randoms, -1074, -4) for _ in range(200)]
    out += [binades(randoms, 0, 60) for _ in range(100)]
    return out


def exp_points(randoms: Iterator[int]) -> list[float]:
    """exp's: around 0, half a step of its table, its ends and the edge of the normal numbers, and drawn ones."""
    out = around([0.0, math.log(2) / 256, 1.0, -1.0, 708.0, -708.0, 709.782712893384, -708.3964185322641, -745.13])
    out += [2.0**-53, -(2.0**-54), 1e-300, TINY, -TINY, 709.0, -744.0, 0.1, 10.0]
    out += [uniform(randoms, -745.0, 709.7) for _ in range(300)]
    out += [uniform(randoms, -1.0, 1.0) for _ in range(300)]
    out += [binades(randoms, -1074, -1) for _ in range(100)]
    return out


def db_to_gain_points(randoms: Iterator[int]) -> list[float]:
    """db_to_gain's: around 0 and a mixer's levels, its ends and the edge of the normal numbers, and drawn ones."""
    out = around([0.0, 20.0, -20.0, 6.0, -6.0, -120.0, 6150.0, -6150.0, 6165.095, -6153.0, -6472.0, -200.0])
    out += [2.0**-50, 1e-300, TINY, -TINY]
    out += [uniform(randoms, -6472.0, 6165.0) for _ in range(300)]
    out += [uniform(randoms, -120.0, 24.0) for _ in range(300)]
    out += [binades(randoms, -1074, 3) for _ in range(100)]
    return out


def tanpi_points(randoms: Iterator[int]) -> list[float]:
    """tanpi's: sin2pi's, and beside its poles, without the poles."""
    out = [x for x in turn_points(randoms) if abs(x) < 2.0**51]
    out += [0.5 + binades(randoms, -53, -4) for _ in range(100)]
    return [x for x in out if (x - math.floor(x)) != 0.5]


def hyperbolic_points(randoms: Iterator[int]) -> list[float]:
    """tanh's and ln_cosh's: around 0, half a step of the table of exponentials, and where they become 1 and a straight
    line, and drawn ones."""
    out = around([0.0, math.log(2) / 256, math.log(2) / 512, 0.35, 1.0, -1.0, 18.7, 19.0625, 22.0, -22.0])
    out += [TINY, -TINY, 1e-300, 2.0**-900, 2.0**-480, 2.0**-30, 1e-8, 100.0, -1e4, 1e300, -1.7976931348623157e308]
    out += [uniform(randoms, -1.0, 1.0) for _ in range(300)]
    out += [uniform(randoms, -25.0, 25.0) for _ in range(300)]
    out += [binades(randoms, -1074, -1) for _ in range(200)]
    return out


FUNCTIONS: list[tuple[str, Callable[[float], mpmath.mpf], Callable[[Iterator[int]], list[float]], int]] = [
    ("exp2", exp2, exp2_points, 1),
    ("exp2m1", exp2m1, exp2m1_points, 2),
    ("log2", log2, log2_points, 3),
    ("log2p1", log2p1, log2p1_points, 4),
    ("sin2pi", sin2pi, turn_points, 5),
    ("cos2pi", cos2pi, turn_points, 6),
    ("exp", exp, exp_points, 7),
    ("db_to_gain", db_to_gain, db_to_gain_points, 8),
    ("gain_to_db", gain_to_db, log2_points, 9),
    ("tanpi", tanpi, tanpi_points, 10),
    ("tanh", tanh, hyperbolic_points, 11),
    ("ln_cosh", ln_cosh, hyperbolic_points, 12),
]


def main() -> None:
    """Write the references."""
    lines = [HEADER]
    for name, function, points, seed in FUNCTIONS:
        for x in points(splitmix64(seed)):
            hi, lo, near = nearest(function(x))
            lines.append(f"{name} {bits(x)} {bits(hi)} {bits(lo)} {near}\n")
    OUTPUT.write_text("".join(lines), encoding="utf-8")
    print(f"wrote {len(lines) - 1} values to {OUTPUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
