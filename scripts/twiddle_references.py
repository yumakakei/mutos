#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).
"""Write the references of the cosines and sines of k/n of a turn that the FFT's plans take.

    python3 scripts/twiddle_references.py

For each pair (k, n), cos 2 pi k/n and sin 2 pi k/n by mpmath at 300 bits, from the exact fraction (k mod n)/n: every k
for n from 1 to 64; and for larger n, up to 2^53 - 1, primes among them, k at 0, 1 and 2, around each eighth of the
turn, at n - 1 and at 24 points that SplitMix64 draws, and some k of n and beyond, up to 2^64 - 1, so that the
reduction mod n is taken too. It writes crates/mutos-kernels/tests/data/twiddles.txt: for each pair a line with k
and n in decimal, the cosine and the sine each as a double-double (the binary64 nearest to the value, and the one
nearest to the rest), and a flag for each, 1 where the value lies within 2^-100 of itself of a midpoint between two
binary64, where the nearest binary64 that a double-double rounds to may be either; every binary64 in hexadecimal.
"""

import struct
from collections.abc import Iterator
from pathlib import Path

import mpmath

mpmath.mp.prec = 300

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "crates" / "mutos-kernels" / "tests" / "data" / "twiddles.txt"
MASK = (1 << 64) - 1

# The head of the file written, which names its copyright holder and license as every file of the repository does.
HEADER = """\
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Written by scripts/twiddle_references.py with mpmath; do not edit.
# k n (decimal), cos 2 pi k/n (high, low), sin 2 pi k/n (high, low): binary64 bits in hexadecimal; then a flag for
# each, 1 where the value lies within 2^-100 of itself of a midpoint between two binary64.
"""

LARGE = [
    96,
    100,
    127,
    128,
    360,
    1000,
    1024,
    4093,
    4096,
    65536,
    65537,
    1 << 20,
    3**13,
    1_000_003,
    999_999_999_989,
    1 << 40,
    (1 << 52) + 1,
    (1 << 53) - 1,
]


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


def double_double(value: mpmath.mpf) -> tuple[float, float, int]:
    """value as hi + lo, hi the binary64 nearest to it and lo the one nearest to the rest, +0 for 0, and whether it
    lies within 2^-100 of itself of a midpoint between two binary64."""
    if value == 0:
        return 0.0, 0.0, 0
    hi = float(value)
    lo = float(value - mpmath.mpf(hi))
    exponent = mpmath.floor(mpmath.log(abs(value), 2))
    half_ulp = mpmath.mpf(2) ** (exponent - 53)
    near = abs(abs(value - mpmath.mpf(hi)) - half_ulp) <= abs(value) * mpmath.mpf(2) ** -100
    return hi + 0.0, lo + 0.0, int(near)


def pairs() -> list[tuple[int, int]]:
    """The pairs (k, n) of the references."""
    out = [(k, n) for n in range(1, 65) for k in range(n)]
    randoms = splitmix64(2026)
    for n in LARGE:
        ks = {0, 1, 2, n - 1, n, n + 5, 3 * n + 1, MASK}
        for eighth in range(1, 8):
            point = eighth * n // 8
            ks.update(k for k in (point - 1, point, point + 1) if k >= 0)
        ks.update(next(randoms) % n for _ in range(24))
        out += [(k, n) for k in sorted(ks)]
    return out


def main() -> None:
    """Write the references."""
    lines = [HEADER]
    for k, n in pairs():
        turn = 2 * mpmath.mpf(k % n) / n
        c_hi, c_lo, c_near = double_double(mpmath.cospi(turn))
        s_hi, s_lo, s_near = double_double(mpmath.sinpi(turn))
        lines.append(f"{k} {n} {bits(c_hi)} {bits(c_lo)} {bits(s_hi)} {bits(s_lo)} {c_near} {s_near}\n")
    OUTPUT.write_text("".join(lines), encoding="utf-8")
    print(f"wrote {len(lines) - 1} pairs to {OUTPUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
