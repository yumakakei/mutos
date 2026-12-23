# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).

"""Write the references of the running filters: outputs of noise through the IIR filters and the halfband stages.

    python3 scripts/run_references.py

The tests of the running filters measure their errors against references in double-double that the tests compute
themselves, from the coefficients of the plans and by the same recursions. These outputs come from the definitions
alone, at 60 digits, so that a mistake which the crate and those references shared would show:

- of a cascade of second-order sections, given by the binary64 b0, b1, b2, a1 and a2 of each, from
  y_n = b0 x_n + b1 x_(n-1) + b2 x_(n-2) - a1 y_(n-1) - a2 y_(n-2), whatever structure a plan takes;
- of a halfband stage of a passband and an attenuation, from its transfer function at the higher rate, with no
  polyphase form: the whole input through H(z), of which a decimator keeps every second output; or the input with zeros
  between, through 2 H(z). An elliptic stage's H is (A0(z^2) + z^-1 A1(z^2))/2 of the design's exact coefficients, and a
  Kaiser-windowed one's the sum of its exact taps.

It writes crates/mutos-kernels/tests/data/runs.txt, every binary64 in hexadecimal and every integer in decimal:
  filter seed count (b0 b1 b2 a1 a2)...         a cascade, and its input: count numbers of [-1, 1) by SplitMix64
  elliptic seed count passband attenuation      a stage
  windowed seed count passband attenuation d    a stage of 2d + 1 taps
  out n value                                   the output n of the filter before, as a double-double (high, low)
  down n value                                  that of the stage before as a decimator
  up n value                                    and as an interpolator
"""

from pathlib import Path

import mpmath

import halfband_references as halfbands
import iir_references as iir

mpmath.mp.dps = 60

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "crates" / "mutos-kernels" / "tests" / "data" / "runs.txt"

# The head of the file written, which names its copyright holder and license as every file of the repository does.
HEADER = """\
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Written by scripts/run_references.py with mpmath; do not edit.
# Binary64 bits in hexadecimal; the kinds of line are those of the script's documentation.
"""

COUNT = 600
# One output in so many is written.
STEP = 7

CASCADES = [
    [
        ("lowpass", 0.02, 0.7071067811865476, 0.0),
        ("peaking", 0.1, 4.0, 12.0),
        ("highshelf", 0.25, 0.7, -6.0),
        ("notch", 0.3, 10.0, 0.0),
        [0.25, 0.25, 0.0, -0.5, 0.0],
    ],
    [("highpass", 0.0007, 0.7, 0.0), ("lowpass", 0.001, 8.0, 0.0)],
    [("bandpass", 0.05, 30.0, 0.0)],
]
STAGES = [("elliptic", 0.225, 120.0), ("elliptic", 0.1125, 120.0), ("elliptic", 0.1, 60.0)]
# Of Kaiser-windowed stages, the half length and the window's attenuation that the design rises to.
WINDOWED = [(0.2, 100.0, 33, 100.0), (0.1, 60.0, 7, 62.0), (0.225, 120.0, 79, 121.0)]


def noise(seed: int, count: int) -> list[mpmath.mpf]:
    """Numbers of [-1, 1), as the tests draw them: 52 random bits each."""
    randoms = iir.splitmix64(seed)
    return [mpmath.mpf(2 * (next(randoms) >> 12)) * mpmath.mpf(2) ** -52 - 1 for _ in range(count)]


def section(b: list[mpmath.mpf], a: list[mpmath.mpf], x: list[mpmath.mpf]) -> list[mpmath.mpf]:
    """x through (sum of b_k z^-k)/(1 + sum of a_k z^-k), k from 0 and from 1."""
    y: list[mpmath.mpf] = []
    for n in range(len(x)):
        forward = mpmath.fsum(c * x[n - k] for k, c in enumerate(b) if n >= k and c != 0)
        back = mpmath.fsum(c * y[n - k] for k, c in enumerate(a, 1) if n >= k and c != 0)
        y.append(forward - back)
    return y


def elliptic(p: float, attenuation: float, x: list[mpmath.mpf]) -> list[mpmath.mpf]:
    """x through H of the elliptic halfband."""
    count, _ = halfbands.order(p, attenuation)
    a = halfbands.coefficients(p, count)
    paths = []
    for path in range(2):
        y = [mpmath.mpf(0)] * path + x[: len(x) - path]
        for c in a[path::2]:
            y = section([c, 0, 1], [0, c], y)
        paths.append(y)
    return [(first + second) / 2 for first, second in zip(*paths, strict=True)]


def windowed(d: int, attenuation: float, x: list[mpmath.mpf]) -> list[mpmath.mpf]:
    """x through H of the Kaiser-windowed halfband of 2d + 1 taps."""
    beta = halfbands.kaiser_beta(attenuation)
    taps = [halfbands.tap(d, abs(k - d), beta) for k in range(2 * d + 1)]
    return section(taps, [], x)


def main() -> None:
    """Write the references."""
    lines = []
    seed = 0x72756E73

    def write(kind: str, outputs: list[mpmath.mpf]) -> None:
        lines.extend(f"{kind} {n} {iir.pair(outputs[n])}" for n in range(0, len(outputs), STEP))

    for cascade in CASCADES:
        seed += 1
        given = [c if isinstance(c, list) else [iir.rounded(v) for v in iir.cookbook(*c)] for c in cascade]
        lines.append(f"filter {seed} {COUNT} " + " ".join(iir.bits(v + 0.0) for c in given for v in c))
        y = noise(seed, COUNT)
        for c in given:
            exact = [mpmath.mpf(v) for v in c]
            y = section(exact[:3], exact[3:], y)
        write("out", y)
    for kind, p, attenuation, *design in STAGES + [("windowed", *stage) for stage in WINDOWED]:
        seed += 1
        half = f" {design[0]}" if design else ""
        lines.append(f"{kind} {seed} {COUNT} {iir.bits(p)} {iir.bits(attenuation)}{half}")
        x = noise(seed, COUNT)
        between = [value for number in x for value in (2 * number, mpmath.mpf(0))]
        through = (lambda x, d=design: windowed(*d, x)) if design else (lambda x, s=(p, attenuation): elliptic(*s, x))
        write("down", through(x)[::2])
        write("up", through(between))
    OUTPUT.write_text(HEADER + "".join(line + "\n" for line in lines), encoding="utf-8")
    print(f"wrote {len(lines)} lines to {OUTPUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
