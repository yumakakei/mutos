# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).

"""Write the references of the IIR filters' second-order designs and of the responses of sections.

    python3 scripts/iir_references.py

The cookbook's sections (mutos_kernels::iir::design::cookbook): for each kind, the formulas of Bristow-Johnson's Audio
EQ Cookbook at 100 digits and more from the exact binary64 frequency f0, quality Q and gain in decibels, w0 = 2 pi f0,
alpha = sin w0/(2Q), A = 10^(gain/40), each coefficient over a0; at chosen and drawn frequencies from 2^-450 to
1/2 - 2^-40, qualities from 0.05 to 10^12 and gains from -60 to 60 dB. They are written about the end near f0,
as the crate holds them (mutos_kernels::iir::Near): with w = z - sigma, sigma = 1 below f0 = 1/4 and -1 from there on,
(beta0 w^2 + beta1 w + beta2)/(w^2 + alpha1 w + alpha2). And the responses of these designs, at 0 and at 1/2, right
beside both, and at f0 and about it.

The responses of sections of given coefficients (mutos_kernels::iir::Section::response): of the cookbook's sections
rounded to binary64 and of sections drawn with their poles inside the unit circle, their poles near it and near 1 among
them, (b0 + b1 z^-1 + b2 z^-2)/(1 + a1 z^-1 + a2 z^-2) at z = exp(2 pi i t) for chosen t.

The analog prototypes (mutos_kernels::iir::prototype): Butterworth's, Chebyshev's of types I and II, Linkwitz and
Riley's, Bessel's, normalized for its delay and for its magnitude, and the elliptic ones of a ripple and an attenuation,
of chosen orders, their poles and zeros from their formulas at 60 digits, Bessel's the roots of the reverse Bessel
polynomial by mpmath's polyroots at 200 digits and its magnitude's cutoff by bisection, and the elliptic ones' through
mpmath's kfrom and qfrom for the degree equation, its ellipf for the inverse sn and its Jacobian elliptic functions. The
magnitude of an elliptic one of order N has its extrema in the passband at omega = cd(iK/N, k), i from 0 to N - 1, 1
where i is odd and 10^(-Ap/20) where it is even, and also 1 or that at 0; and in the stopband 10^(-As/20) at 1/(k omega)
of the latter. And designs (mutos_kernels::iir::transform::sections): each prototype taken to a lowpass, a highpass, a
bandpass or a bandstop of prewarped edges, some right beside 0 or the Nyquist frequency, and through the bilinear
transform at 60 digits, and the response of that exact digital filter at chosen t, at the edges and about them.

It writes crates/mutos-kernels/tests/data/iir.txt, every binary64 in hexadecimal and every integer in decimal:
  cookbook kind f0 Q gain beta0 beta1 beta2 alpha1 alpha2   each coefficient as a double-double (high, low)
  respond cookbook|matched kind f0 Q gain t re im           re and im as double-doubles
  response b0 b1 b2 a1 a2 t re im
  root family N parameter second pole|zero re im      a root of the upper half plane or a real one
  gain family N parameter second k
  ripple N Ap As omega size                     of an elliptic prototype, an extremum of its magnitude in either band
  design family N parameter second band low high t re im
  matched kind f0 Q gain beta0 beta1 beta2 alpha1 alpha2

The matched sections (mutos_kernels::iir::design::matched) follow Vicanek's "Matched Second Order Digital Filters"
(2016), section 4, as the paper has them, at 100 digits and more from the exact binary64 frequency, quality and gain.
"""

import math
import struct
from collections.abc import Iterator
from pathlib import Path

import mpmath

mpmath.mp.dps = 60

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "crates" / "mutos-kernels" / "tests" / "data" / "iir.txt"
MASK = (1 << 64) - 1
KINDS = ["lowpass", "highpass", "bandpass", "notch", "allpass", "peaking", "lowshelf", "highshelf"]

# The head of the file written, which names its copyright holder and license as every file of the repository does.
HEADER = """\
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Written by scripts/iir_references.py with mpmath; do not edit.
# Binary64 bits in hexadecimal; the kinds of line are those of the script's documentation.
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


def cookbook(kind: str, f0: float, q: float, gain: float) -> list[mpmath.mpf]:
    """The cookbook's b0, b1, b2, a1 and a2 over a0."""
    w0 = 2 * mpmath.pi * mpmath.mpf(f0)
    c, s = mpmath.cos(w0), mpmath.sin(w0)
    alpha = s / (2 * mpmath.mpf(q))
    a = mpmath.power(10, mpmath.mpf(gain) / 40)
    root = mpmath.sqrt(a)
    poles = [1 + alpha, -2 * c, 1 - alpha]
    if kind == "lowpass":
        zeros = [(1 - c) / 2, 1 - c, (1 - c) / 2]
    elif kind == "highpass":
        zeros = [(1 + c) / 2, -(1 + c), (1 + c) / 2]
    elif kind == "bandpass":
        zeros = [alpha, mpmath.mpf(0), -alpha]
    elif kind == "notch":
        zeros = [mpmath.mpf(1), -2 * c, mpmath.mpf(1)]
    elif kind == "allpass":
        zeros = [1 - alpha, -2 * c, 1 + alpha]
    elif kind == "peaking":
        zeros = [1 + alpha * a, -2 * c, 1 - alpha * a]
        poles = [1 + alpha / a, -2 * c, 1 - alpha / a]
    elif kind == "lowshelf":
        zeros = [
            a * ((a + 1) - (a - 1) * c + 2 * root * alpha),
            2 * a * ((a - 1) - (a + 1) * c),
            a * ((a + 1) - (a - 1) * c - 2 * root * alpha),
        ]
        poles = [
            (a + 1) + (a - 1) * c + 2 * root * alpha,
            -2 * ((a - 1) + (a + 1) * c),
            (a + 1) + (a - 1) * c - 2 * root * alpha,
        ]
    else:
        zeros = [
            a * ((a + 1) + (a - 1) * c + 2 * root * alpha),
            -2 * a * ((a - 1) + (a + 1) * c),
            a * ((a + 1) + (a - 1) * c - 2 * root * alpha),
        ]
        poles = [
            (a + 1) - (a - 1) * c + 2 * root * alpha,
            2 * ((a - 1) - (a + 1) * c),
            (a + 1) - (a - 1) * c - 2 * root * alpha,
        ]
    return [zeros[0] / poles[0], zeros[1] / poles[0], zeros[2] / poles[0], poles[1] / poles[0], poles[2] / poles[0]]


def digits(f0: float, quality: float) -> int:
    """The digits in which a second-order design is computed: 100, and as many as its formulas lose, some for each that
    f0 is away from an end of the band by and for each that the quality is above 1 by."""
    return 100 + math.ceil(-6 * math.log10(min(f0, 0.5 - f0)) + 4 * math.log10(max(quality, 1.0)))


def near(coefficients: list[mpmath.mpf], f0: float) -> list[mpmath.mpf]:
    """beta0, beta1, beta2, alpha1 and alpha2 of these b0, b1, b2, a1 and a2 about the end of the band nearer to f0."""
    b0, b1, b2, a1, a2 = coefficients
    sigma = 1 if f0 < 0.25 else -1
    return [b0, b1 + 2 * sigma * b0, b0 + sigma * b1 + b2, a1 + 2 * sigma, 1 + sigma * a1 + a2]


def frequencies_about(f0: float, quality: float, *, all_over: bool) -> list[float]:
    """0, 1/2 and f0, and between; or right beside both ends too, and near f0 and about it, as far as they lie within
    the band; and of a narrow design where its resonance has fallen to half of its power."""
    out = [0.0, 0.5 * f0, f0, 0.5 - 0.5 * (0.5 - f0), 0.5]
    if quality > 1e3:
        out += [f0 * (1 - 0.5 / quality), f0 * (1 + 0.5 / quality), f0 * (1 + 5.0 / quality)]
    if all_over:
        out += [2.0**-60, 2.0**-40, 0.25, 0.5 - 2.0**-40]
        out += [f0 * factor for factor in (0.01, 0.99, 1.01, 3.0, 100.0)]
        out += [0.5 - (0.5 - f0) * factor for factor in (0.01, 3.0)]
    return sorted({t for t in out if 0.0 <= t <= 0.5})


def respond_lines(design: str, name: str, coefficients: list[mpmath.mpf], frequencies: list[float]) -> list[str]:
    """The lines of a design's responses."""
    lines = []
    for t in frequencies:
        h = response(coefficients, t)
        lines.append(f"respond {design} {name} {bits(t)} {pair(h.real)} {pair(h.imag)}")
    return lines


def response(section: list, t: float) -> mpmath.mpc:
    """(b0 + b1 z^-1 + b2 z^-2)/(1 + a1 z^-1 + a2 z^-2) at z = exp(2 pi i t)."""
    b0, b1, b2, a1, a2 = (mpmath.mpf(x) for x in section)
    w = mpmath.expjpi(-2 * mpmath.mpf(t))
    return (b0 + b1 * w + b2 * w * w) / (1 + a1 * w + a2 * w * w)


def drawn_sections(randoms: Iterator[int]) -> list[list[float]]:
    """Sections with their poles inside the unit circle: drawn radii and angles, near the circle and near 1 among
    them, and drawn zeros; and first-order ones."""
    out = []
    for i in range(40):
        radius = 1 - 2.0 ** -(1 + next(randoms) % 30) if i % 2 else uniform(randoms, 0.0, 0.999)
        angle = uniform(randoms, 0.0, 0.5) if i % 3 else 2.0 ** -(1 + next(randoms) % 20)
        a1 = -2 * radius * math.cos(2 * math.pi * angle)
        a2 = radius * radius
        out.append([uniform(randoms, -2.0, 2.0), uniform(randoms, -4.0, 4.0), uniform(randoms, -2.0, 2.0), a1, a2])
    out += [
        [uniform(randoms, -2.0, 2.0), uniform(randoms, -2.0, 2.0), 0.0, uniform(randoms, -0.999, 0.999), 0.0]
        for _ in range(8)
    ]
    return out


FREQUENCIES = [0.0, 2.0**-60, 2.0**-40, 1e-6, 0.001, 0.01, 0.1, 0.2, 0.25, 0.3, 0.4999, 0.5 - 2.0**-40, 0.5, -0.3, 1.75]


def turn(k: int, n: int) -> mpmath.mpc:
    """exp(2 pi i k/n)."""
    return mpmath.expjpi(2 * mpmath.mpf(k) / n)


def chebyshev_poles(order: int, v: mpmath.mpf) -> list[mpmath.mpc]:
    """-sinh mu sin theta_k + i cosh mu cos theta_k, mu = asinh(v)/N, theta_k = pi(2k - 1)/(2N), k from 1 to N."""
    mu = mpmath.asinh(v) / order
    out = []
    for k in range(1, order + 1):
        theta = mpmath.pi * (2 * k - 1) / (2 * order)
        out.append(mpmath.mpc(-mpmath.sinh(mu) * mpmath.sin(theta), mpmath.cosh(mu) * mpmath.cos(theta)))
    return out


def bessel_roots(order: int) -> tuple[list[mpmath.mpc], mpmath.mpf]:
    """The roots of the reverse Bessel polynomial of order N, and its constant term."""
    coefficients = [
        mpmath.factorial(2 * order - k)
        / (mpmath.mpf(2) ** (order - k) * mpmath.factorial(k) * mpmath.factorial(order - k))
        for k in range(order + 1)
    ]
    with mpmath.workdps(200):
        roots = mpmath.polyroots(list(reversed(coefficients)), maxsteps=2000, extraprec=600)
    return [mpmath.mpc(r) for r in roots], coefficients[0]


def less_one(decibels: float) -> mpmath.mpf:
    """10^(x/10) - 1 for x decibels, through expm1, without its cancellation near 0 dB."""
    return mpmath.expm1(mpmath.mpf(decibels) * mpmath.log(10) / 10)


def elliptic(order: int, ripple: float, attenuation: float) -> tuple[list[mpmath.mpc], list[mpmath.mpc], mpmath.mpf]:
    """The elliptic prototype's zeros, poles and gain, after Orfanidis's ellipap."""
    # mpmath's qfrom and kfrom lose a modulus near 0 to 1 - k^2 at the working precision: k1 of thousands of decibels
    # needs some 2 log10(1/k1) digits more.
    with mpmath.workdps(800):
        ep = mpmath.sqrt(less_one(ripple))
        es = mpmath.sqrt(less_one(attenuation))
        k1 = ep / es
        k = mpmath.kfrom(q=mpmath.qfrom(k=k1) ** (mpmath.mpf(1) / order))
        m = k * k
        quarter = mpmath.ellipk(m)
        v0 = (
            -mpmath.mpc(0, 1)
            * mpmath.ellipf(mpmath.asin(mpmath.mpc(0, 1) / ep), k1 * k1)
            / mpmath.ellipk(k1 * k1)
            / order
        )
        zeros, poles = [], []
        for i in range(1, order // 2 + 1):
            u = mpmath.mpf(2 * i - 1) / order
            zero = mpmath.mpc(0, 1) / (k * mpmath.ellipfun("cd", u * quarter, m=m))
            pole = mpmath.mpc(0, 1) * mpmath.ellipfun("cd", (u - mpmath.mpc(0, 1) * v0) * quarter, m=m)
            zeros += [zero, mpmath.conj(zero)]
            poles += [pole, mpmath.conj(pole)]
        if order % 2:
            poles.append(
                mpmath.mpc(mpmath.re(mpmath.mpc(0, 1) * mpmath.ellipfun("sn", mpmath.mpc(0, 1) * v0 * quarter, m=m)))
            )
        gain = mpmath.re(mpmath.fprod(-p for p in poles) / mpmath.fprod(-z for z in zeros))
        if order % 2 == 0:
            gain /= mpmath.sqrt(1 + ep * ep)
        return zeros, poles, gain


def ripple_lines(order: int, ripple: float, attenuation: float) -> list[str]:
    """The lines of the extrema of an elliptic prototype's magnitude."""
    lines = []
    with mpmath.workdps(800):
        k1 = mpmath.sqrt(less_one(ripple)) / mpmath.sqrt(less_one(attenuation))
        k = mpmath.kfrom(q=mpmath.qfrom(k=k1) ** (mpmath.mpf(1) / order))
        quarter = mpmath.ellipk(k * k)
        least, stopped = (mpmath.power(10, -mpmath.mpf(a) / 20) for a in (ripple, attenuation))
        points = []
        for i in range(order + 1):
            omega = mpmath.ellipfun("cd", mpmath.mpf(i) / order * quarter, m=k * k) if i < order else mpmath.mpf(0)
            points.append((omega, mpmath.mpf(1) if i % 2 else least))
            if i % 2 == 0 and i < order:
                points.append((1 / (k * omega), stopped))
        name = f"{order} {bits(ripple)} {bits(attenuation)}"
        lines += [f"ripple {name} {pair(omega)} {pair(size)}" for omega, size in points]
    return lines


def prototype(
    family: str, order: int, parameter: float, second: float = 0.0
) -> tuple[list[mpmath.mpc], list[mpmath.mpc], mpmath.mpf]:
    """The prototype's zeros, poles and gain."""
    if family == "elliptic":
        return elliptic(order, parameter, second)
    if family == "butterworth":
        poles = [turn(2 * k - 1 + order, 4 * order) for k in range(1, order + 1)]
        return [], poles, mpmath.mpf(1)
    if family == "linkwitz":
        half = [turn(2 * k - 1 + order // 2, 2 * order) for k in range(1, order // 2 + 1)]
        return [], half + half, mpmath.mpf(1)
    if family == "chebyshev1":
        square = less_one(parameter)
        poles = chebyshev_poles(order, 1 / mpmath.sqrt(square))
        gain = mpmath.re(mpmath.fprod(-p for p in poles))
        if order % 2 == 0:
            gain /= mpmath.sqrt(1 + square)
        return [], poles, gain
    if family == "chebyshev2":
        v = mpmath.sqrt(less_one(parameter))
        poles = [1 / p for p in chebyshev_poles(order, v)]
        zeros = [
            mpmath.mpc(0, 1 / mpmath.cos(mpmath.pi * (2 * k - 1) / (2 * order)))
            for k in range(1, order + 1)
            if 2 * k - 1 != order
        ]
        gain = mpmath.re(mpmath.fprod(-p for p in poles) / mpmath.fprod(-z for z in zeros))
        return zeros, poles, gain
    roots, constant = bessel_roots(order)
    if parameter == 1.0:
        coefficients = [
            mpmath.factorial(2 * order - k)
            / (mpmath.mpf(2) ** (order - k) * mpmath.factorial(k) * mpmath.factorial(order - k))
            for k in range(order + 1)
        ]

        def excess(w: mpmath.mpf) -> mpmath.mpf:
            value = mpmath.polyval(list(reversed(coefficients)), mpmath.mpc(0, w))
            return abs(value) ** 2 - 2 * constant**2

        low, high = mpmath.mpf("0.01"), mpmath.mpf(4 * order)
        for _ in range(400):
            middle = (low + high) / 2
            if excess(middle) > 0:
                high = middle
            else:
                low = middle
        omega = (low + high) / 2
        roots = [r / omega for r in roots]
    gain = mpmath.re(mpmath.fprod(-p for p in roots))
    return [], roots, gain


def digital(
    family: tuple[str, int, float, float], edges: tuple[str, float, float]
) -> tuple[list[mpmath.mpc], list[mpmath.mpc], mpmath.mpf]:
    """The digital filter's zeros, poles and gain: the prototype through the band's transformation, its edges
    prewarped to 2 tan(pi f), and the bilinear transform s = 2(z - 1)/(z + 1)."""
    band, low, high = edges
    zeros, poles, gain = prototype(*family)
    warp = [2 * mpmath.tan(mpmath.pi * mpmath.mpf(f)) for f in (low, high)]
    excess = len(poles) - len(zeros)
    if band == "lowpass":
        omega = warp[0]
        zeros, poles, gain = [z * omega for z in zeros], [p * omega for p in poles], gain * omega**excess
    elif band == "highpass":
        omega = warp[0]
        gain = gain * mpmath.re(mpmath.fprod(-z for z in zeros) / mpmath.fprod(-p for p in poles))
        zeros, poles = [omega / z for z in zeros] + [mpmath.mpc(0)] * excess, [omega / p for p in poles]
    else:
        centre, width = warp[0] * warp[1], warp[1] - warp[0]
        if band == "bandpass":

            def images(r: mpmath.mpc) -> list[mpmath.mpc]:
                half = r * width / 2
                root = mpmath.sqrt(half * half - centre)
                return [half + root, half - root]

            zeros = [w for z in zeros for w in images(z)] + [mpmath.mpc(0)] * excess
            poles = [w for p in poles for w in images(p)]
            gain = gain * width**excess
        else:

            def images(r: mpmath.mpc) -> list[mpmath.mpc]:
                half = width / (2 * r)
                root = mpmath.sqrt(half * half - centre)
                return [half + root, half - root]

            gain = gain * mpmath.re(mpmath.fprod(-z for z in zeros) / mpmath.fprod(-p for p in poles))
            notch = mpmath.mpc(0, mpmath.sqrt(centre))
            zeros = [w for z in zeros for w in images(z)] + [notch, -notch] * excess
            poles = [w for p in poles for w in images(p)]
    gain = gain * mpmath.re(mpmath.fprod(2 - z for z in zeros) / mpmath.fprod(2 - p for p in poles))
    excess = len(poles) - len(zeros)
    zeros = [(2 + z) / (2 - z) for z in zeros] + [mpmath.mpc(-1)] * excess
    poles = [(2 + p) / (2 - p) for p in poles]
    return zeros, poles, gain


PROTOTYPES = (
    [("butterworth", n, 0.0, 0.0) for n in (1, 2, 3, 4, 5, 8, 13, 20, 50)]
    + [("linkwitz", n, 0.0, 0.0) for n in (2, 4, 8, 24)]
    + [("chebyshev1", n, r, 0.0) for n in (1, 2, 5, 8, 12) for r in (0.01, 1.0, 3.0, 40.0)]
    + [("chebyshev2", n, a, 0.0) for n in (1, 2, 5, 8, 12) for a in (20.0, 60.0, 150.0)]
    # Every one of Bessel's that there is.
    + [("bessel", n, norm, 0.0) for n in range(1, 26) for norm in (0.0, 1.0)]
    + [("elliptic", n, r, a) for n in (1, 2, 3, 4, 5, 8, 12) for r, a in ((0.1, 40.0), (1.0, 60.0), (0.01, 120.0))]
    # Beyond the usual: an attenuation near the ripple, whose modulus k1 exceeds 1/sqrt(2); one of thousands of
    # decibels, whose k1 lies below 2^-450; Chebyshev's of a ripple below 10^-36 dB and of an attenuation above
    # 361 dB, whose asinh takes an argument beyond 2^60.
    + [("elliptic", n, r, a) for n in (2, 3, 4, 7) for r, a in ((3.0, 4.5), (1.0, 1.5))]
    + [("elliptic", n, 1.0, 2800.0) for n in (2, 4, 5)]
    + [("chebyshev1", n, 1e-40, 0.0) for n in (2, 5)]
    + [("chebyshev2", n, 400.0, 0.0) for n in (2, 5)]
)

DESIGNS = [
    ("butterworth", 4, 0.0, 0.0),
    ("butterworth", 9, 0.0, 0.0),
    ("linkwitz", 4, 0.0, 0.0),
    ("chebyshev1", 5, 1.0, 0.0),
    ("chebyshev1", 6, 0.1, 0.0),
    ("chebyshev2", 5, 60.0, 0.0),
    ("chebyshev2", 4, 40.0, 0.0),
    ("bessel", 4, 1.0, 0.0),
    ("bessel", 8, 0.0, 0.0),
    ("elliptic", 5, 0.5, 60.0),
    ("elliptic", 8, 0.1, 100.0),
]

BANDS = [
    ("lowpass", 0.1, 0.0),
    ("lowpass", 1e-3, 0.0),
    ("lowpass", 1e-7, 0.0),
    ("lowpass", 0.4999999, 0.0),
    ("highpass", 0.2, 0.0),
    ("highpass", 1e-9, 0.0),
    ("highpass", 0.4999, 0.0),
    ("bandpass", 0.1, 0.15),
    ("bandpass", 1e-6, 0.49),
    ("bandpass", 1e-6, 1.01e-6),
    ("bandstop", 0.2, 0.3),
    ("bandstop", 1e-5, 0.499),
    ("bandpass", 0.1, 0.1 * (1 + 2.0**-27)),
    ("bandpass", 1e-6, 1e-6 * (1 + 2.0**-27)),
    ("bandstop", 0.3, 0.3 * (1 + 2.0**-20)),
]

DESIGN_FREQUENCIES = [0.0, 1e-4, 0.05, 0.125, 0.25, 0.4, 0.5]


def square_root(x: mpmath.mpf) -> mpmath.mpf | None:
    """The square root, or None below 0."""
    return None if x < 0 else mpmath.sqrt(x)


def bandpass_numerator(b_1: mpmath.mpf, b_2: mpmath.mpf) -> list[mpmath.mpf] | None:
    """The matched bandpass's b0, b1 and b2 from B1 and B2."""
    root = square_root(b_1)
    if root is None:
        return None
    b1 = -root / 2
    other = square_root(b_2 + b1 * b1)
    if other is None:
        return None
    b0 = (other - b1) / 2
    return [b0, b1, -b0 - b1]


def peaking_numerator(b_0: mpmath.mpf, b_1: mpmath.mpf, b_2: mpmath.mpf) -> list[mpmath.mpf] | None:
    """The matched peaking filter's b0, b1 and b2 from B0, B1 and B2, by Vicanek's equation (29)."""
    root = square_root(b_1)
    if root is None:
        return None
    w = (mpmath.sqrt(b_0) + root) / 2
    other = square_root(w * w + b_2)
    if other is None:
        return None
    b0 = (w + other) / 2
    return [b0, (mpmath.sqrt(b_0) - root) / 2, -b_2 / (4 * b0)]


def numerator(kind: str, big_a: list, phi: list, scale: mpmath.mpf, q_factor: float) -> list[mpmath.mpf] | None:
    """The matched section's b0, b1 and b2 from A0, A1, A2, phi0, phi1, phi2 and the peaking filter's G^2, or None
    where a square root's argument lies below 0."""
    phi0, phi1, phi2 = phi
    r0 = big_a[0] * phi0 + big_a[1] * phi1 + big_a[2] * phi2
    slope = -big_a[0] + big_a[1] + 4 * (phi0 - phi1) * big_a[2]
    if kind == "highpass":
        b0 = mpmath.sqrt(r0) * mpmath.mpf(q_factor) / (4 * phi1)
        return [b0, -2 * b0, b0]
    if kind == "lowpass":
        root = square_root((r0 * mpmath.mpf(q_factor) ** 2 - big_a[0] * phi0) / phi1)
        b0 = None if root is None else (mpmath.sqrt(big_a[0]) + root) / 2
        return None if b0 is None else [b0, mpmath.sqrt(big_a[0]) - b0, mpmath.mpf(0)]
    base = 0 if kind == "bandpass" else big_a[0]
    b_2 = (r0 * scale - slope * scale * phi1 - base) / (4 * phi1 * phi1)
    b_1 = slope * scale + base + 4 * (phi1 - phi0) * b_2
    return bandpass_numerator(b_1, b_2) if kind == "bandpass" else peaking_numerator(big_a[0], b_1, b_2)


def matched(kind: str, f0: float, q_factor: float, gain: float) -> list[mpmath.mpf] | None:
    """Vicanek's matched section, or None where a square root's argument lies below 0."""
    w0 = 2 * mpmath.pi * mpmath.mpf(f0)
    g = mpmath.power(10, mpmath.mpf(gain) / 20)
    q = 1 / (2 * mpmath.mpf(q_factor) * (mpmath.sqrt(g) if kind == "peaking" else 1))
    if q <= 1:
        a1 = -2 * mpmath.exp(-q * w0) * mpmath.cos(mpmath.sqrt(1 - q * q) * w0)
    else:
        a1 = -2 * mpmath.exp(-q * w0) * mpmath.cosh(mpmath.sqrt(q * q - 1) * w0)
    a2 = mpmath.exp(-2 * q * w0)
    phi1 = mpmath.sin(w0 / 2) ** 2
    phi0 = 1 - phi1
    big_a = [(1 + a1 + a2) ** 2, (1 - a1 + a2) ** 2, -4 * a2]
    out = numerator(kind, big_a, [phi0, phi1, 4 * phi0 * phi1], g * g, q_factor)
    return None if out is None else [*out, a1, a2]


MATCHED = [
    (0.01, 0.7071, 0.0),
    (0.1, 3.0, 6.0),
    (0.2, 0.5, -12.0),
    (0.3, 2.0, 18.0),
    (0.49, 1.0, -6.0),
    (0.4999999, 30.0, 6.0),
    (1e-4, 10.0, 24.0),
    (1e-6, 0.7071, 6.0),
    (1e-6, 0.05, -20.0),
    (2.0**-30, 2.0, -12.0),
    (2.0**-40, 0.5, 12.0),
    (0.2, 0.05, 40.0),
    (0.3, 0.05, 40.0),
    (0.2, 1e6, 6.0),
    (0.3, 1e9, -12.0),
    (1e-6, 1e11, 24.0),
    (0.125, 1e11, -3.0),
    (2.0**-40, 1e9, 3.0),
    (0.5 - 2.0**-20, 1e11, 6.0),
    (2.0**-450, 0.7071, 12.0),
]


def second_order_lines(randoms: Iterator[int]) -> list[str]:
    """The lines of the cookbook's sections and of the responses of sections."""
    lines = []
    designs = []
    for kind in KINDS:
        points = [
            (0.1, 0.7071, 6.0),
            (2.0**-30, 0.5, -12.0),
            (2.0**-60, 0.7071, 12.0),
            (1e-6, 100.0, 3.0),
            (0.4999, 10.0, 24.0),
            (0.5 - 2.0**-40, 0.7071, 12.0),
            (0.5 - 1e-6, 100.0, -3.0),
            (1e-3, 100.0, -60.0),
            (0.25, 0.05, 60.0),
            (0.2, 1e6, 6.0),
            (0.3, 1e9, -12.0),
            (1e-6, 1e12, 24.0),
            (0.125, 1e12, -3.0),
            (0.5 - 2.0**-20, 1e11, 3.0),
            (2.0**-450, 0.7071, 12.0),
        ]
        chosen = len(points)
        points += [
            (uniform(randoms, 1e-4, 0.5), uniform(randoms, 0.05, 30.0), uniform(randoms, -60.0, 60.0))
            for _ in range(12)
        ]
        for index, (f0, q, drawn) in enumerate(points):
            gain = drawn if kind in ("peaking", "lowshelf", "highshelf") else 0.0
            name = f"{kind} {bits(f0)} {bits(q)} {bits(gain)}"
            with mpmath.workdps(digits(f0, q)):
                exact = cookbook(kind, f0, q, gain)
                lines.append(f"cookbook {name} " + " ".join(pair(c) for c in near(exact, f0)))
                lines += respond_lines("cookbook", name, exact, frequencies_about(f0, q, all_over=index < chosen))
            designs.append([rounded(c) + 0.0 for c in exact])
    for section in designs[::5] + drawn_sections(randoms):
        for t in FREQUENCIES:
            # A design of a frequency near 0 may have its poles rounded onto z = 1, where it has no response.
            try:
                with mpmath.workdps(150):
                    h = response(section, t)
            except ZeroDivisionError:
                continue
            coefficients = " ".join(bits(c) for c in section)
            lines.append(f"response {coefficients} {bits(t)} {pair(h.real)} {pair(h.imag)}")
    return lines


def order_lines() -> list[str]:
    """The lines of the prototypes and of their digital designs."""
    lines = []
    for family, order, parameter, second in PROTOTYPES:
        zeros, poles, gain = prototype(family, order, parameter, second)
        name = f"{family} {order} {bits(parameter)} {bits(second)}"
        for kind, roots in (("pole", poles), ("zero", zeros)):
            for root in roots:
                if mpmath.im(root) >= 0 or abs(mpmath.im(root)) < mpmath.mpf(10) ** -40:
                    root_line = f"{pair(mpmath.re(root))} {pair(max(mpmath.im(root), 0))}"
                    lines.append(f"root {name} {kind} {root_line}")
        lines.append(f"gain {name} {pair(gain)}")
        if family == "elliptic" and second <= 120.0:
            lines += ripple_lines(order, parameter, second)
    for family in DESIGNS:
        for band, low, high in BANDS:
            zeros, poles, gain = digital(family, (band, low, high))
            name = f"{family[0]} {family[1]} {bits(family[2])} {bits(family[3])}"
            edges = [edge * factor for edge in (low, high) for factor in (0.5, 1.0, 1.5)]
            for t in DESIGN_FREQUENCIES + [t for t in edges if 0.0 < t < 0.5]:
                z = mpmath.expjpi(2 * mpmath.mpf(t))
                h = gain * mpmath.fprod(z - w for w in zeros) / mpmath.fprod(z - p for p in poles)
                head = f"design {name} {band} {bits(low)} {bits(high)} {bits(t)}"
                lines.append(f"{head} {pair(mpmath.re(h))} {pair(mpmath.im(h))}")
    return lines


def matched_lines(randoms: Iterator[int]) -> list[str]:
    """The lines of the matched sections."""
    lines = []
    for kind in ("lowpass", "highpass", "bandpass", "peaking"):
        points = MATCHED + [
            (uniform(randoms, 1e-3, 0.499), uniform(randoms, 0.3, 10.0), uniform(randoms, -24.0, 24.0))
            for _ in range(10)
        ]
        for index, (f0, q_factor, drawn) in enumerate(points):
            gain = drawn if kind == "peaking" else 0.0
            with mpmath.workdps(digits(f0, q_factor)):
                exact = matched(kind, f0, q_factor, gain)
                if exact is not None:
                    name = f"{kind} {bits(f0)} {bits(q_factor)} {bits(gain)}"
                    lines.append(f"matched {name} " + " ".join(pair(c) for c in near(exact, f0)))
                    frequencies = frequencies_about(f0, q_factor, all_over=index < len(MATCHED))
                    lines += respond_lines("matched", name, exact, frequencies)
    return lines


def main() -> None:
    """Write the references."""
    randoms = splitmix64(0x69697200)
    lines = second_order_lines(randoms) + order_lines() + matched_lines(randoms)
    OUTPUT.write_text(HEADER + "".join(line + "\n" for line in lines), encoding="utf-8")
    print(f"wrote {len(lines)} references to {OUTPUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
