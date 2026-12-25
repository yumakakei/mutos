# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).

"""Write the references of the resampling stages' designs and responses.

    python3 scripts/halfband_references.py

Elliptic halfbands (mutos_kernels::halfband::elliptic): a stage that passes [0, p] cycles per sample has the selectivity
k = tan^2 pi p and the nome q = exp(-pi AGM(1, k')/AGM(1, k)), k' = sqrt(1 - k^2), which this script computes at 120
digits from the exact k of each binary64 p, for special passbands down to 2^-1074 and up to just below 1/4, the
passbands of the stages that pass the whole band of a base rate, and passbands that SplitMix64 draws. The order N for an
attenuation of A decibels is the least odd number for which 4 q^(N/2)/(1 + 4 q^(N/2)) <= 10^(-A/10), A taken at most 20
log10 2^53 and N = 1 below 2^-900 dB as the kernel takes them; and the coefficients of a design of order N are a = (1 -
x)/(1 + x), x = sqrt((1 - k w^2)(1 - w^2/k))/(1 + w^2), w = sqrt(k) sn(2cK/N, k), through mpmath's sn. For the
coefficients rounded to binary64 it writes their delay at 0 Hz, their response at chosen frequencies and the largest
magnitude of their response over the stopband, [1/2 - p, 1/2].

Kaiser-windowed halfbands (mutos_kernels::halfband::kaiser): the taps h_n = sin(pi n/2)/(pi n) I_0(beta sqrt(1 -
(n/d)^2))/I_0(beta) through mpmath's besseli at 60 digits, for chosen and drawn pairs of d and beta; for the taps of
Kaiser's estimates at attenuations and passbands, rounded to binary64, the largest magnitude of their stopband, from a
grid of 40 points a tap refined by golden sections about its four largest, and their response at chosen frequencies;
and the points of the stopband's bound, lambda = -4 S sin^2(i pi/(2J)), with 4 S sin^2((J - i) pi/(2J)), the term whose
rounding places the point beyond i = J/2.

Edges, the stages beside the base rate: the same of h_n = sin(2 pi n t)/(pi n) under the window, h_0 = 2t, t halfway
from the passband's end p to 1/4; and the largest magnitude of their response over all of their stopband, [1/4, 1/2],
and of the response less 1 over their passband.

Plans of stages: the largest sum of the magnitudes of the response at the 2^m - 1 frequencies that fold onto one of the
base band, over that whole band, from 0 up to the Nyquist frequency, or as far as the halfbands of a plan pass it.

It writes crates/mutos-kernels/tests/data/halfband.txt, a line for each reference, every binary64 in hexadecimal and
every integer in decimal:
  nome p q(high, low) near                          near: 1 where q lies within 2^-90 of itself of a midpoint
  order p A N ambiguous                             ambiguous: 1 where the bound lies within 2^-60 of an odd number
  coefficient p N c a(high, low)
  delay p N delay(high, low)                        of the coefficients rounded to binary64
  eresponse p N t re(high, low) im(high, low)       of the coefficients rounded to binary64
  epeak p N peak(high, low)                         of the coefficients rounded to binary64
  tap d n beta h(high, low) near
  peak d beta p peak(high, low) sum                 sum: the taps' sum in order, by which the tests know them
  kresponse d beta t re(high, low) im(high, low)
  point J i S lambda(high, low) term
  edgetap d n t beta h(high, low) near
  edgepeak d beta p stop(high, low) pass(high, low) sum
  edgeresponse d beta p t re(high, low) im(high, low)
  fold m band (kind p A length)... sum(high, low) f   from the stage beside the base rate; length: d, or an elliptic N
"""

import cmath
import math
import struct
from collections.abc import Callable, Iterator
from pathlib import Path

import mpmath

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "crates" / "mutos-kernels" / "tests" / "data" / "halfband.txt"
MASK = (1 << 64) - 1
ATTESTED = 319.0917954038201
TINY_ATTENUATION = 2.0**-900

# The head of the file written, which names its copyright holder and license as every file of the repository does.
HEADER = """\
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Written by scripts/halfband_references.py with mpmath; do not edit.
# Binary64 bits in hexadecimal and integers in decimal; the kinds of line are those of the script's documentation.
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


def rounded(value: mpmath.mpf) -> float:
    """The binary64 nearest to value, ties to even; a subnormal value as an integer count of 2^-1074, which
    mpmath's own conversion rounds twice."""
    if abs(value) >= mpmath.mpf(2) ** -1022:
        return float(value)
    scaled = value * mpmath.mpf(2) ** 1074
    whole = int(mpmath.floor(scaled))
    rest = scaled - whole
    if rest > 0.5 or (rest == 0.5 and whole % 2 == 1):
        whole += 1
    return math.ldexp(float(whole), -1074)


def pair(value: mpmath.mpf) -> str:
    """value as a double-double, the binary64 nearest to it and the one nearest to the rest."""
    hi = rounded(value)
    return f"{bits(hi + 0.0)} {bits(rounded(value - mpmath.mpf(hi)) + 0.0)}"


def near(value: mpmath.mpf) -> int:
    """Whether value lies within 2^-90 of itself of a midpoint between two binary64."""
    if value == 0:
        return 0
    hi = mpmath.mpf(rounded(value))
    exponent = int(mpmath.floor(mpmath.log(abs(value), 2)))
    half_ulp = mpmath.mpf(2) ** max(exponent - 53, -1075)
    return int(abs(abs(value - hi) - half_ulp) <= abs(value) * mpmath.mpf(2) ** -90)


def largest(
    exact: Callable[[mpmath.mpf], mpmath.mpf],
    binary: Callable[[float], float],
    interval: tuple[mpmath.mpf, mpmath.mpf],
    count: int,
) -> tuple[mpmath.mpf, mpmath.mpf]:
    """The largest value of a function on an interval, and where it is: on a grid of so many steps in binary64, whose
    roundings are far below the values that are asked for, then by golden sections about the four largest."""
    low, high = interval
    step = (high - low) / count
    values = [(binary(float(low + i * step)), i) for i in range(count + 1)]
    golden = (mpmath.sqrt(5) - 1) / 2
    best = (mpmath.mpf(0), low)
    for _, i in sorted(values, reverse=True)[:4]:
        a, b = low + max(i - 1, 0) * step, low + min(i + 1, count) * step
        for _ in range(60):
            c, d = b - golden * (b - a), a + golden * (b - a)
            if exact(c) > exact(d):
                b = d
            else:
                a = c
        best = max([best] + [(exact(x), x) for x in ((a + b) / 2, low + i * step)])
    return best


# Elliptic halfbands.


def modulus(p: float) -> tuple[mpmath.mpf, mpmath.mpf]:
    """k = tan^2 pi p and k' = sqrt(1 - k^2) of the exact p."""
    k = mpmath.tan(mpmath.pi * mpmath.mpf(p)) ** 2
    return k, mpmath.sqrt(1 - k * k)


def nome(p: float) -> mpmath.mpf:
    """q = exp(-pi AGM(1, k')/AGM(1, k))."""
    k, complement = modulus(p)
    return mpmath.exp(-mpmath.pi * mpmath.agm(1, complement) / mpmath.agm(1, k))


def order(p: float, attenuation: float) -> tuple[int, int]:
    """The least odd N of the condition, and whether the bound lies within 2^-60 of itself of an odd number."""
    if attenuation < TINY_ATTENUATION:
        return 1, 0
    attenuation = min(attenuation, ATTESTED)
    epsilon = mpmath.power(10, -mpmath.mpf(attenuation) / 10)
    bound = 2 * (mpmath.log(epsilon, 2) - 2 - mpmath.log(1 - epsilon, 2)) / mpmath.log(nome(p), 2)
    n = max(1, int(mpmath.ceil(bound)))
    if n % 2 == 0:
        n += 1
    nearest = 2 * mpmath.floor((bound - 1) / 2 + mpmath.mpf(1) / 2) + 1
    return n, int(abs(bound - nearest) <= abs(bound) * mpmath.mpf(2) ** -60)


def coefficients(p: float, n: int) -> list[mpmath.mpf]:
    """The design's coefficients through sn."""
    k, _ = modulus(p)
    m = k * k
    quarter = mpmath.ellipk(m)
    out = []
    for c in range(1, (n - 1) // 2 + 1):
        w = mpmath.sqrt(k) * mpmath.ellipfun("sn", 2 * c * quarter / n, m=m)
        x = mpmath.sqrt((1 - k * w * w) * (1 - w * w / k)) / (1 + w * w)
        out.append((1 - x) / (1 + x))
    return out


def elliptic_response(a: list[float], t: float) -> mpmath.mpc:
    """H = (A0(z^2) + z^-1 A1(z^2))/2 at z = exp(2 pi i t), the sections (a + z^-2)/(1 + a z^-2)."""
    z = mpmath.expjpi(2 * mpmath.mpf(t))
    paths = [mpmath.mpc(1), mpmath.mpc(1)]
    for c, coefficient in enumerate(a):
        x = mpmath.mpf(coefficient)
        paths[c % 2] *= (x + z**-2) / (1 + x * z**-2)
    return (paths[0] + paths[1] / z) / 2


def elliptic_passbands(randoms: Iterator[int]) -> list[float]:
    """The passbands of the nomes: special points, those of the whole band of a base rate, and drawn ones."""
    out = [2.0**-j for j in range(3, 61, 3)] + [1e-100, 1e-200, 1e-300, 2.0**-1074, 2.0**-100, 2.0**-101, 0.125]
    out += [0.25 - 2.0**-j for j in range(3, 56, 4)] + [math.nextafter(0.25, 0.0), 0.2071, 0.2072, 0.2165]
    out += [0.0625, 0.03125, 0.015625, 0.1, 0.2, 0.23, 0.245, 0.249]
    out += [uniform(randoms, 0.0, 0.25) for _ in range(60)]
    out += [math.ldexp(1.0 + (next(randoms) >> 12) * 2.0**-52, -3 - next(randoms) % 120) for _ in range(30)]
    return [p for p in out if 0.0 < p < 0.25]


ATTENUATIONS = [1e-300, 1e-3, 0.5, 6.0, 20.0, 60.0, 100.0, 150.0, 170.0, 200.0, 300.0, 319.0, 1000.0, 1e300]

DESIGNS = [
    (0.245, 150.0),
    (0.125, 150.0),
    (0.0625, 150.0),
    (0.1, 100.0),
    (0.249, 120.0),
    (0.24999, 200.0),
    (0.25 - 2.0**-40, 150.0),
    (1e-3, 150.0),
    (0.2, 319.0),
    (0.05, 60.0),
    (0.2071, 150.0),
    (0.2072, 150.0),
]

FREQUENCIES = [0.0, 0.01, 0.1, 0.2, 0.25, 0.3, 0.4, 0.48, 0.499, 0.5, 0.75, -0.3, 2.7]
# Right beside 0, a quarter of the rate, which is the Nyquist frequency of the lower one, and half of it.
FREQUENCIES += [2.0**-1074, 2.0**-40, 0.25 - 2.0**-40, 0.25 + 2.0**-40, 0.5 - 2.0**-40, math.nextafter(0.5, 0.0)]


def elliptic_lines(randoms: Iterator[int]) -> list[str]:
    """The lines of the elliptic halfbands."""
    lines = []
    passbands = elliptic_passbands(randoms)
    with mpmath.workdps(120):
        for p in passbands:
            q = nome(p)
            lines.append(f"nome {bits(p)} {pair(q)} {near(q)}")
        for p in passbands[::3] + [p for p, _ in DESIGNS]:
            for attenuation in ATTENUATIONS:
                n, ambiguous = order(p, attenuation)
                lines.append(f"order {bits(p)} {bits(attenuation)} {n} {ambiguous}")
        for p, attenuation in DESIGNS:
            n, _ = order(p, attenuation)
            exact = coefficients(p, n)
            for c, a in enumerate(exact, start=1):
                lines.append(f"coefficient {bits(p)} {n} {c} {pair(a)}")
            binary = [rounded(a) for a in exact]
            delay = (sum(2 * (1 - mpmath.mpf(a)) / (1 + mpmath.mpf(a)) for a in binary) + 1) / 2
            lines.append(f"delay {bits(p)} {n} {pair(delay)}")
            for t in FREQUENCIES:
                h = elliptic_response(binary, t)
                lines.append(f"eresponse {bits(p)} {n} {bits(t)} {pair(h.real)} {pair(h.imag)}")
            with mpmath.workdps(40):
                lines.append(f"epeak {bits(p)} {n} {pair(elliptic_peak(binary, p))}")
    return lines


def elliptic_peak(a: list[float], p: float) -> mpmath.mpf:
    """The largest |H| over the stopband. Its ripples crowd towards the transition, so that the points of the grid lie
    as the sines of even angles do: sin 2 pi (1/2 - t) = sin 2 pi p sin x."""
    edge = mpmath.sinpi(2 * mpmath.mpf(p))

    def exact(x: mpmath.mpf) -> mpmath.mpf:
        return abs(elliptic_response(a, mpmath.mpf(1) / 2 - mpmath.asin(edge * mpmath.sin(x)) / (2 * mpmath.pi)))

    return largest(exact, lambda x: float(exact(mpmath.mpf(x))), (mpmath.mpf(0), mpmath.pi / 2), 60 * (len(a) + 2))[0]


# Kaiser-windowed halfbands.


def tap(d: int, n: int, beta: float) -> mpmath.mpf:
    """h_n of the halfband of 2d + 1 taps and window beta."""
    if n == 0:
        return mpmath.mpf(1) / 2
    if n % 2 == 0:
        return mpmath.mpf(0)
    window = mpmath.besseli(0, beta * mpmath.sqrt(1 - (mpmath.mpf(n) / d) ** 2)) / mpmath.besseli(0, beta)
    return mpmath.sinpi(mpmath.mpf(n) / 2) / (mpmath.pi * n) * window


def kaiser_beta(attenuation: float) -> float:
    """Kaiser's estimate above 50 dB, as binary64 computes it."""
    return 0.1102 * (attenuation - 8.7)


def half_length(attenuation: float, transition: float) -> int:
    """d of Kaiser's estimate of the length, as binary64 computes it."""
    length = (attenuation - 7.95) / (2.285 * math.tau * transition) + 1.0
    least = math.ceil(max(length, 3.0))
    return (least + (7 - least % 4) % 4 - 1) // 2


def zero_phase(taps: list[float], omega: mpmath.mpf) -> mpmath.mpf:
    """h_0 + 2 sum h_k cos k omega."""
    return taps[0] + 2 * sum(mpmath.mpf(h) * mpmath.cos(k * omega) for k, h in enumerate(taps) if k > 0 and h != 0)


def binary_zero_phase(taps: list[float], omega: float) -> float:
    """The same in binary64."""
    return math.fsum([taps[0], *(2.0 * h * math.cos(k * omega) for k, h in enumerate(taps) if k > 0 and h != 0)])


def peak(taps: list[float], band: tuple[mpmath.mpf, mpmath.mpf], less: int = 0) -> mpmath.mpf:
    """The largest |H - less| over a band of omega, from a grid of 40 points a tap."""
    return largest(
        lambda omega: abs(zero_phase(taps, omega) - less),
        lambda omega: abs(binary_zero_phase(taps, omega) - less),
        band,
        40 * len(taps),
    )[0]


def kaiser_response(taps: list[float], t: float) -> mpmath.mpc:
    """exp(-2 pi i t d) (h_0 + 2 sum h_k cos 2 pi k t)."""
    d = len(taps) - 1
    return mpmath.expjpi(-2 * mpmath.mpf(t) * d) * zero_phase(taps, 2 * mpmath.pi * mpmath.mpf(t))


def kaiser_lines(randoms: Iterator[int]) -> list[str]:
    """The lines of the Kaiser-windowed halfbands."""
    lines = []
    with mpmath.workdps(60):
        pairs = [(1, 0.0), (1, 5.0), (3, 2.0**-1074), (5, 1e-300), (7, 0.5), (11, -8.0), (33, 15.79166), (61, 15.79)]
        pairs += [(101, 30.0), (199, 100.0), (49, 400.0), (25, 700.0), (25, 713.9), (4999, 40.0), (2**20 + 1, 20.0)]
        pairs += [(1 + 2 * (next(randoms) % 3000), uniform(randoms, 0.0, 60.0)) for _ in range(12)]
        for d, beta in pairs:
            ns = {1, 3, 5, d, d - 2, d - 1, d // 2, 0, 2}
            ns.update(next(randoms) % (d + 1) for _ in range(6))
            for n in sorted(x for x in ns if 0 <= x <= d):
                h = tap(d, n, beta)
                lines.append(f"tap {d} {n} {bits(beta)} {pair(h)} {near(h)}")
    with mpmath.workdps(30):
        stages = [(0.125, 152.0), (0.1, 103.0), (0.2, 62.0), (0.05, 150.0), (0.23, 150.0), (0.24, 80.0)]
        stages += [(uniform(randoms, 0.02, 0.24), uniform(randoms, 51.0, 160.0)) for _ in range(4)]
        for p, attenuation in stages:
            beta = kaiser_beta(attenuation)
            d = half_length(attenuation, 0.5 - 2.0 * p)
            if d > 400:
                continue
            with mpmath.workdps(60):
                taps = [rounded(tap(d, n, beta)) for n in range(d + 1)]
            total = 0.0
            for h in taps:
                total += h
            stop = (mpmath.pi * (1 - 2 * mpmath.mpf(p)), mpmath.pi)
            lines.append(f"peak {d} {bits(beta)} {bits(p)} {pair(peak(taps, stop))} {bits(total)}")
            for t in FREQUENCIES:
                h = kaiser_response(taps, t)
                lines.append(f"kresponse {d} {bits(beta)} {bits(t)} {pair(h.real)} {pair(h.imag)}")
    with mpmath.workdps(60):
        for count in [8, 24, 1000, 8 * 179, 2**40, 8 * (2**48 - 1)]:
            for s in [2.0**-1074, 1e-20, 0.04, 0.5 * (1 + 2.0**-50)]:
                indices = {0, 1, 2, count // 2 - 1, count // 2, count // 2 + 1, count - 2, count - 1, count}
                indices.update(next(randoms) % (count + 1) for _ in range(4))
                for i in sorted(x for x in indices if 0 <= x <= count):
                    psi = mpmath.pi * i / (2 * count)
                    value = -4 * s * mpmath.sin(psi) ** 2
                    term = 4 * s * mpmath.sin(mpmath.pi * (count - i) / (2 * count)) ** 2
                    lines.append(f"point {count} {i} {bits(s)} {pair(value)} {bits(rounded(term))}")
    return lines


# Edges, and plans of stages.


def cutoff(p: float) -> float:
    """The middle of an edge's passband's end and 1/4, as binary64 computes it."""
    return (p + 0.25) / 2.0


def edge_tap(d: int, n: int, t: float, beta: float) -> mpmath.mpf:
    """h_n of the edge of 2d + 1 taps, the ideal filter of [0, t] under the window of beta."""
    if n == 0:
        return 2 * mpmath.mpf(t)
    window = mpmath.besseli(0, beta * mpmath.sqrt(1 - (mpmath.mpf(n) / d) ** 2)) / mpmath.besseli(0, beta)
    return mpmath.sinpi(2 * n * mpmath.mpf(t)) / (mpmath.pi * n) * window


# Of edges, the passband, and the half length and the window's attenuation of a design for it.
EDGES = [(0.24, 325, 101.0), (0.24, 255, 81.0), (0.23, 93, 61.0), (0.1, 13, 62.0), (0.245, 401, 90.0)]

# Of plans, each stage's kind, passband and attenuation, and what its design comes to: d and the window's attenuation,
# or N. The last two have no edge beside the base rate, and are for the part of the band that their halfbands pass.
PLANS = [
    [("edge", 0.24, 100.0, 325, 101.0)],
    [("edge", 0.24, 80.0, 255, 81.0), ("windowed", 0.125, 80.0, 11, 80.0)],
    [
        ("edge", 0.24, 100.0, 325, 101.0),
        ("windowed", 0.125, 100.0, 15, 102.0),
        ("windowed", 0.0625, 100.0, 11, 105.0),
    ],
    [("edge", 0.24, 100.0, 325, 101.0), ("elliptic", 0.125, 100.0, 0, 0.0), ("elliptic", 0.0625, 100.0, 0, 0.0)],
    [("elliptic", 0.2, 100.0, 0, 0.0), ("elliptic", 0.1, 100.0, 0, 0.0)],
    [("windowed", 0.2, 60.0, 19, 62.0)],
]


def edge_lines(randoms: Iterator[int]) -> list[str]:
    """The lines of the edges."""
    lines = []
    with mpmath.workdps(60):
        cases = [
            (1, 0.25, 0.0),
            (3, 0.1, 5.0),
            (93, cutoff(0.23), 5.76346),
            (4999, cutoff(0.2499), 15.79),
            (7, 1e-300, 1.0),
        ]
        cases += [(5, 2.0**-1074, 1.0), (33, math.nextafter(0.5, 0.0), 10.0), (2**20 + 1, cutoff(0.249), 20.0)]
        cases += [
            (1 + 2 * (next(randoms) % 3000), uniform(randoms, 0.0, 0.5), uniform(randoms, 0.0, 60.0)) for _ in range(12)
        ]
        for d, t, beta in cases:
            ns = {0, 1, 2, 3, 4, d, d - 1, d // 2} | {next(randoms) % (d + 1) for _ in range(6)}
            for n in sorted(x for x in ns if 0 <= x <= d):
                h = edge_tap(d, n, t, beta)
                lines.append(f"edgetap {d} {n} {bits(t)} {bits(beta)} {pair(h)} {near(h)}")
    for p, d, attenuation in EDGES:
        beta = kaiser_beta(attenuation)
        with mpmath.workdps(60):
            taps = [rounded(edge_tap(d, n, cutoff(p), beta)) for n in range(d + 1)]
        total = 0.0
        for h in taps:
            total += h
        with mpmath.workdps(30):
            stop = peak(taps, (mpmath.pi / 2, mpmath.pi))
            passed = peak(taps, (mpmath.mpf(0), 2 * mpmath.pi * mpmath.mpf(p)), 1)
            lines.append(f"edgepeak {d} {bits(beta)} {bits(p)} {pair(stop)} {pair(passed)} {bits(total)}")
            for t in FREQUENCIES:
                h = kaiser_response(taps, t)
                lines.append(f"edgeresponse {d} {bits(beta)} {bits(p)} {bits(t)} {pair(h.real)} {pair(h.imag)}")
    return lines


def stage_numbers(stage: tuple[str, float, float, int, float]) -> tuple[list[float], int]:
    """The taps or the coefficients of a stage, rounded to binary64, and its d or its N."""
    kind, p, attenuation, d, estimated = stage
    with mpmath.workdps(60):
        if kind == "elliptic":
            n, _ = order(p, attenuation)
            return [rounded(a) for a in coefficients(p, n)], n
        beta = kaiser_beta(estimated)
        if kind == "edge":
            return [rounded(edge_tap(d, n, cutoff(p), beta)) for n in range(d + 1)], d
        return [rounded(tap(d, n, beta)) for n in range(d + 1)], d


def binary_magnitude(kind: str, numbers: list[float], t: float) -> float:
    """|H| of a stage in binary64."""
    if kind != "elliptic":
        return abs(binary_zero_phase(numbers, math.tau * t))
    w = cmath.exp(-2j * math.tau * t)
    paths = [complex(1.0), complex(1.0)]
    for c, a in enumerate(numbers):
        paths[c % 2] *= (a + w) / (1.0 + a * w)
    return abs(paths[0] + paths[1] * cmath.exp(-1j * math.tau * t)) / 2.0


def magnitude(kind: str, numbers: list[float], t: mpmath.mpf) -> mpmath.mpf:
    """|H| of a stage."""
    if kind != "elliptic":
        return abs(zero_phase(numbers, 2 * mpmath.pi * t))
    return abs(elliptic_response(numbers, t))


def fold_lines() -> list[str]:
    """The lines of the plans of stages."""
    lines = []
    for plan in PLANS:
        stages = [(stage[0], *stage_numbers(stage)) for stage in plan]
        images = range(1, 2 ** len(plan))
        band = min([0.5] + [2.0**i * p for i, (kind, p, *_) in enumerate(plan, 1) if kind != "edge"])
        with mpmath.workdps(30):

            def exact(f: mpmath.mpf, stages: list = stages, images: range = images) -> mpmath.mpf:
                return mpmath.fsum(
                    mpmath.fprod(magnitude(kind, h, (f + k) / 2**i) for i, (kind, h, _) in enumerate(stages, 1))
                    for k in images
                )

            def binary(f: float, stages: list = stages, images: range = images) -> float:
                return math.fsum(
                    math.prod(binary_magnitude(kind, h, (f + k) / 2**i) for i, (kind, h, _) in enumerate(stages, 1))
                    for k in images
                )

            count = 8 * max(len(numbers) for _, numbers, _ in stages)
            most, at = largest(exact, binary, (mpmath.mpf(0), mpmath.mpf(band)), max(count, 500))
            given = " ".join(
                f"{kind} {bits(p)} {bits(attenuation)} {length}"
                for (kind, p, attenuation, *_), (*_, length) in zip(plan, stages, strict=True)
            )
            lines.append(f"fold {len(plan)} {bits(band)} {given} {pair(most)} {bits(float(at))}")
    return lines


def main() -> None:
    """Write the references."""
    lines = elliptic_lines(splitmix64(0x68616C66)) + kaiser_lines(splitmix64(0x6B616973))
    lines += edge_lines(splitmix64(0x65646765)) + fold_lines()
    OUTPUT.write_text(HEADER + "".join(line + "\n" for line in lines), encoding="utf-8")
    print(f"wrote {len(lines)} references to {OUTPUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
