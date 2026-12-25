# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).

"""Write the references of the tempo map.

    python3 scripts/tempo_references.py

Tempo maps, those that music has and those at the edges of what is allowed (tempi from 2^-400 to 2^400, curves that all
but stop, that stand upright at a point, whose handles lie below 0, segments of 2^-40 beats and of 2^60, and points that
lie as far from beat 0), each with beats, the exact seconds on which they fall and the exact tempo there, by mpmath from
the exact binary64 numbers and fractions. With x(t) the part of a segment that has passed and y(t) the tempo there, the
time is the integral of x'(t)/y(t). Here it is taken in closed form, which the map does not use: by partial fractions,
as the sum over the roots r of y of x'(r)/y'(r) (log(t - r) - log(-r)), with thousands of bits, as the terms cancel. For
the curves of music it is taken by tanh-sinh quadrature as well, and the script fails where the two differ.

It writes crates/mutos-timeline/tests/data/tempo.txt: for each map its points, each with the beat as a fraction, the
tempo and the shape, then the beats asked for, each with the seconds and the tempo as double-doubles, and how much the
map may err by what its documentation promises: in the seconds, in the tempo, and in the beat found for those seconds.
Every binary64 is in hexadecimal.
"""

import struct
from collections.abc import Iterator
from fractions import Fraction
from functools import cache
from pathlib import Path

import mpmath
from mpmath import mp, mpc, mpf

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "crates" / "mutos-timeline" / "tests" / "data" / "tempo.txt"
MASK = (1 << 64) - 1
LIMIT = (1 << 63) - 1

# The bits of the sums over a map, whose seconds may span 2^1000, and those of the partial fractions.
mp.prec = 2000
WIDE = 6000

# What the documentation of the map promises: of the seconds, the part, and that for each segment; of the length of a
# segment; of the values of a curve; and of a beat.
SECONDS, SEGMENT, LENGTH, VALUES, BEAT = (mpf(2) ** -k for k in (87, 104, 98, 100, 100))

HEADER = """\
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Written by scripts/tempo_references.py with mpmath; do not edit.
# map
# point beat tempo [to | x1 y1 x2 y2 to]
# beat beat seconds (high, low) tempo (high, low), and by how much the seconds, the tempo and the beat may err
"""

Shape = tuple[float, ...]
Point = tuple[Fraction, float, Shape]


def splitmix64(state: int) -> Iterator[int]:
    """SplitMix64, as the Rust tests have it."""
    while True:
        state = (state + 0x9E3779B97F4A7C15) & MASK
        z = state
        z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & MASK
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & MASK
        yield z ^ (z >> 31)


DRAWS = splitmix64(20261224)


def draw(low: float, high: float) -> float:
    """A binary64 between two."""
    return low + (high - low) * (next(DRAWS) >> 11) * 2.0**-53


def word(x: float) -> str:
    """One binary64 in hexadecimal."""
    return struct.pack(">d", x).hex()


def words(x: mpf) -> str:
    """The two parts of a double-double in hexadecimal."""
    high = float(x)
    return f"{word(high)} {word(float(x - mpf(high)))}"


def powers(values: list[mpf]) -> list[mpf]:
    """The coefficients by the powers of t, from the highest, of a cubic Bezier's four values."""
    a, b, c, d = values
    return [d - 3 * c + 3 * b - a, 3 * (a - 2 * b + c), 3 * (b - a), a]


def slope(polynomial: list[mpf]) -> list[mpf]:
    """The derivative of a polynomial, its coefficients from the highest."""
    degree = len(polynomial) - 1
    return [c * (degree - k) for k, c in enumerate(polynomial[:-1])]


def divided(numerator: list[mpf], denominator: list[mpf]) -> tuple[list[mpf], list[mpf]]:
    """The quotient and the rest of two polynomials."""
    quotient, rest = [], list(numerator)
    while len(rest) >= len(denominator):
        factor = rest[0] / denominator[0]
        quotient.append(factor)
        padded = denominator + [mpf(0)] * (len(rest) - len(denominator))
        rest = [r - factor * d for r, d in zip(rest, padded, strict=True)][1:]
    return quotient, rest


def integral(x: list[mpf], y: list[mpf], t: mpf) -> mpf:
    """The integral of x'/y from 0 to t for the four values of each, by partial fractions."""
    with mp.workprec(WIDE):
        tempo = powers(y)
        while len(tempo) > 1 and tempo[0] == 0:
            tempo = tempo[1:]
        whole, rest = divided(slope(powers(x)), tempo)
        degree = len(whole)
        result = sum((c * t ** (degree - k) / (degree - k) for k, c in enumerate(whole)), mpf(0))
        if len(tempo) > 1:
            turning = slope(tempo)
            for root in mpmath.polyroots(tempo, maxsteps=5000, extraprec=2 * WIDE):
                residue = mpmath.polyval(rest, root) / mpmath.polyval(turning, root)
                result += residue * (mpmath.log(mpc(t - root)) - mpmath.log(mpc(-root)))
        return mpmath.re(result)


class Segment:
    """A tempo's way over a segment, of which x is the part that has passed and y the tempo, both by t."""

    def __init__(self, tempo: float, shape: Shape) -> None:
        """The segment from a tempo on; a shape is (), (to,) or (x1, y1, x2, y2, to)."""
        self.straight = len(shape) <= 1
        thirds = [mpf(0), mpf(1) / 3, mpf(2) / 3, mpf(1)]
        if self.straight:
            end = mpf(shape[0]) if shape else mpf(tempo)
            self.x, self.y = thirds, [tempo + (end - tempo) * x for x in thirds]
            self.y[3] = end
        else:
            x1, y1, x2, y2, to = map(mpf, shape)
            self.x, self.y = [mpf(0), x1, x2, mpf(1)], [mpf(tempo), y1, y2, to]
        self.minutes = cache(self.minutes_uncached)

    def tempo(self, t: mpf) -> mpf:
        """y(t)."""
        return mpmath.polyval(powers(self.y), t)

    def parameter(self, part: mpf) -> mpf:
        """The t at which a part of the segment has passed."""
        if self.straight or part <= 0 or part >= 1:
            return min(max(part, mpf(0)), mpf(1))
        with mp.workprec(500):
            coefficients, low, high = powers(self.x), mpf(0), mpf(1)
            for _ in range(450):
                middle = (low + high) / 2
                if mpmath.polyval(coefficients, middle) < part:
                    low = middle
                else:
                    high = middle
            return high

    def minutes_uncached(self, t: mpf) -> mpf:
        """The time from 0 to t, in minutes for each beat of the segment."""
        if self.straight and self.y[0] == self.y[3]:
            return t / self.y[0]
        if self.straight:
            # As partial fractions have it for one root, but without dividing by the difference of the thirds' rounding.
            change = self.y[3] - self.y[0]
            return mpmath.log1p(change * t / self.y[0]) / change
        return integral(self.x, self.y, t)

    def moved(self, t: mpf) -> mpf:
        """What an error of the four values, of a part of each, moves in that time at most, over that part."""
        if self.straight or min(self.y) >= 0:
            return mpf(0)
        step, total = mpf(2) ** -300, mpf(0)
        for k in range(4):
            values = [y * (1 + step) if j == k else y for j, y in enumerate(self.y)]
            total += abs(integral(self.x, values, t) - self.minutes(t)) / step
        return total


class Map:
    """The seconds of beats, from beat 0 on."""

    def __init__(self, points: list[Point]) -> None:
        """The map of points in their order."""
        self.points = points
        self.at = [mpf(at.numerator) / at.denominator for at, _, _ in points]
        self.segments = [Segment(tempo, shape) for _, tempo, shape in points[:-1]]
        self.segments.append(Segment(points[-1][1], ()))
        self.lengths = [after - before for before, after in zip(self.at, self.at[1:], strict=False)] + [mpf(1)]
        self.whole = [60 * d * s.minutes(mpf(1)) for d, s in zip(self.lengths, self.segments, strict=True)][:-1]

    def segment(self, beat: mpf) -> int:
        """The segment of a beat."""
        return max(0, sum(at <= beat for at in self.at) - 1)

    def place(self, beat: mpf) -> tuple[int, mpf, mpf]:
        """The segment of a beat, t there, and the seconds from the point on."""
        k = self.segment(beat)
        part = (beat - self.at[k]) / self.lengths[k]
        if part < 0 or k == len(self.segments) - 1:
            return k, mpf(0), 60 * (beat - self.at[k]) / self.segments[k].y[0]
        t = self.segments[k].parameter(part)
        return k, t, 60 * self.lengths[k] * self.segments[k].minutes(t)

    def held(self, stretch: int) -> bool:
        """Whether the tempo stays as it is before the first point, stretch 0, or from the point with this number on."""
        segment = self.segments[stretch - 1]
        return stretch in (0, len(self.at)) or (segment.straight and segment.y[0] == segment.y[3])

    def slack(self, k: int, t: mpf) -> mpf:
        """The seconds that the part of a segment's length by which a place in it may err takes at t."""
        held = self.held(k + 1) or t == 0
        return mpf(0) if held else LENGTH * self.lengths[k] * 60 / self.segments[k].tempo(t)

    def spent(self, beat: mpf) -> mpf:
        """The seconds that come into those of a beat: of a tempo that holds, those from it to beat 0."""
        low, high = min(beat, mpf(0)), max(beat, mpf(0))
        first, last = (sum(at <= place for at in self.at) for place in (low, high))
        total = mpf(0)
        for stretch in range(first, last + 1):
            begins = self.at[stretch - 1] if stretch else low
            ends = self.at[stretch] if stretch < len(self.at) else high
            if self.held(stretch):
                total += 60 * (min(high, ends) - max(low, begins)) / self.segments[max(stretch - 1, 0)].y[0]
                continue
            # Where it changes, those from the segment's beginning to either, and all of them if the other lies beyond.
            reached = [abs(self.place(place)[2]) for place in (low, high) if begins <= place < ends]
            total += max(reached, default=mpf(0)) + (self.whole[stretch - 1] if stretch < last else 0)
        return total

    def line(self, at: Fraction) -> str:
        """The line of a beat."""
        beat = mpf(at.numerator) / at.denominator
        (origin, start, before), (k, t, after) = self.place(mpf(0)), self.place(beat)
        between = sum(self.whole[min(origin, k) : max(origin, k)], mpf(0))
        seconds = (between if k >= origin else -between) + after - before
        segment, length = self.segments[k], self.lengths[k]
        tempo = segment.tempo(t)
        # The bounds of the documentation, as far as the times go that come into this beat's.
        slack, stretch, zero = self.slack(k, t), *(sum(at <= place for at in self.at) for place in (beat, 0))
        error = (SECONDS + SEGMENT * (abs(stretch - zero) + 1)) * self.spent(beat) + slack + self.slack(origin, start)
        for j in range(min(origin, k), max(origin, k) + 1):
            reached = [s for i, s in ((origin, start), (k, t)) if i == j]
            for s in [*reached, *([mpf(1)] if j < max(origin, k) else [])]:
                error += VALUES * 60 * self.lengths[j] * self.segments[j].moved(s)
        part = (beat - self.at[k]) / length
        near = [segment.tempo(segment.parameter(part + side * LENGTH)) for side in (-1, 1)]
        size = mpmath.polyval(powers([abs(y) for y in segment.y]), t)
        # Rounding to a binary64 takes up to half a unit in the last place.
        tempo_error = max(abs(y - tempo) for y in near) + VALUES * size + mpf(2) ** -53 * tempo
        # The seconds of a point, a little less, are those of a beat before it, at the tempo that ends there.
        faster = max(tempo, self.segments[k - 1].y[3]) if k and beat == self.at[k] else tempo
        exact = self.held(stretch) or (segment.straight and slack == 0)
        beat_error = 2 * error * faster / 60 + 2 * LENGTH * (0 if exact else length)
        beat_error += BEAT * abs(beat)
        errors = " ".join(word(float(e)) for e in (error, tempo_error, beat_error))
        return f"beat {at.numerator}/{at.denominator} {words(seconds)} {words(tempo)} {errors}\n"


def curve(x1: float, y1: float, x2: float, y2: float, to: float) -> Shape:
    """A curve's shape."""
    return (x1, y1, x2, y2, to)


def ritardando(before: int, after: int, power: int) -> Shape:
    """The curve on which the tempo to a power is a straight line over the beats, 2 or 3."""
    a, b = Fraction(before), Fraction(after)
    first = a / (a + b) * Fraction(2, 3) if power == len("ab") else a * a / (a * a + a * b + b * b)
    second = first + Fraction(1, 3) if power == len("ab") else 1 - b * b / (a * a + a * b + b * b)
    return curve(float(first), float(a + (b - a) / 3), float(second), float(b - (b - a) / 3), float(b))


def of_music() -> Iterator[list[Point]]:
    """Maps as music has them."""
    f = Fraction
    yield [(f(0), 120.0, ())]
    yield [(f(0), 120.0, ()), (f(4), 90.5, ()), (f(17, 3), 200.25, ()), (f(1000), 33.3, ())]
    yield [(f(16), 97.0, (61.0,)), (f(24), 97.0, ())]
    yield [(f(-16), 60.0, (180.0,)), (f(-3), 180.0, ()), (f(5, 7), 72.0, (72.0,)), (f(9), 71.0, ())]
    yield [(f(0), 120.0, ()), (f(12), 120.0, (60.0,)), (f(16), 120.0, ())]
    for power in (2, 3):
        yield [(f(0), 120.0, ritardando(120, 60, power)), (f(4), 50.0, ritardando(50, 133, power)), (f(12), 133.0, ())]
    yield [
        (f(0), 120.0, curve(0.42, 120.0, 0.58, 60.0, 60.0)),
        (f(8), 60.0, curve(0.0, 60.0, 1.0, 90.0, 90.0)),
        (f(16), 90.0, ()),
    ]
    points: list[Point] = []
    beat, tempo = f(-60), 100.0
    for k in range(40):
        to = draw(40.0, 220.0)
        shapes = [(), (to,), curve(draw(0, 1), draw(40, 220), draw(0, 1), draw(40, 220), to)]
        points.append((beat, tempo, shapes[k % 3]))
        beat += f(1 + next(DRAWS) % 40, 1 + next(DRAWS) % 12)
        tempo = to if k % 4 else draw(40.0, 220.0)
    yield points


def of_the_edges() -> Iterator[list[Point]]:
    """Maps at the edges of what is allowed."""
    f = Fraction

    def one(tempo: float, shape: Shape, length: Fraction | None = None) -> list[Point]:
        return [(f(0), tempo, shape), (length or f(1), 100.0, ())]

    # Tempi next to each other, and as far apart as they may be. A double-double of 7/3 is not 1 over itself.
    yield one(120.0, (120.0 + 2.0**-46,), f(7))
    for tempo, to in ((2.0**-400, 2.0**400), (2.0**400, 2.0**-400), (1e-7, 1e11)):
        yield one(tempo, (to,), f(7, 3))
        yield one(tempo, curve(0.25, tempo, 0.75, to, to), f(3))
    # Curves that stand upright at a point, or start or end level.
    yield one(100.0, curve(1.0, 100.0, 0.0, 50.0, 50.0))
    yield one(100.0, curve(1.0, 300.0, 0.0, 5.0, 50.0), f(5))
    yield one(100.0, curve(0.0, 80.0, 0.0, 60.0, 50.0))
    yield one(100.0, curve(1.0, 80.0, 1.0, 60.0, 50.0))
    yield one(100.0, curve(1.3, 80.0, 0.7, 60.0, 50.0))
    yield one(100.0, curve(0.0, 700.0, 1.0, 1.0, 50.0))
    # Handles below 0, and curves that all but stop.
    yield one(100.0, curve(0.3, -20.0, 0.6, 130.0, 100.0))
    for low in (1e-3, 1e-9, 1e-12):
        yield one(100.0, curve(0.2, -100.0 / 3 + low, 0.7, -100.0 / 3 + low, 100.0), f(2))
    yield one(100.0, curve(0.0, 1e-9, 1.0, 1e-9, 100.0), f(2))
    # Lengths as small and as large as fractions go, and places far away.
    yield one(100.0, curve(0.1, 30.0, 0.7, 400.0, 90.0), f(1, 1 << 40))
    yield one(100.0, curve(0.1, 30.0, 0.7, 400.0, 90.0), f(1 << 60))
    yield [
        (f((1 << 40) + 1, 3), 100.0, (40.0,)),
        (f((1 << 40) + 2, 3), 90.0, curve(0.5, 9.0, 0.6, 7.0, 80.0)),
        (f(1 << 41), 80.0, ()),
    ]
    yield [
        (f(-(1 << 50)), 100.0, (40.0,)),
        (f(-(1 << 49)), 90.0, curve(0.5, 9.0, 0.6, 7.0, 80.0)),
        (f(-5, 7), 80.0, ()),
    ]
    # Tempi that hold around beat 0, or near it, from or up to points as far away as fractions go.
    far = f(1 << 62)
    yield [(far, 100.0, (40.0,)), (far + 5, 90.0, ())]
    yield [(-far, 90.0, curve(0.1, 30.0, 0.7, 400.0, 90.0)), (5 - far, 100.0, ())]
    yield [(-far, 110.0, ()), (far, 70.0, (90.0,)), (far + 9, 90.0, ())]
    yield [(-far, 110.0, ()), (f(-1, 7), 70.0, (90.0,)), (f(3), 90.0, ()), (far, 60.0, ())]
    yield [(-far, 110.0, (110.0,)), (f(1, 9), 110.0, (90.0,)), (f(3), 90.0, ())]
    # Slow ones that hold far from beat 0 on both sides of it, and a fast one between.
    yield [(-far, 1.1e-6, ()), (-far / 2, 0.9e6, ()), (far / 2, 1.3e-6, ())]
    for spread in (1.0, 3.0, 30.0):
        for _ in range(8):
            ends = sorted((draw(0, 1), draw(0, 1)), reverse=next(DRAWS) % 2 == 0)
            y = [100.0 * 2.0 ** draw(-spread, spread) for _ in range(4)]
            yield one(y[0], curve(ends[0], y[1], ends[1], y[2], y[3]), f(1 + next(DRAWS) % 9, 1 + next(DRAWS) % 9))


def beats(points: list[Point]) -> Iterator[Fraction]:
    """The beats to ask for: the points, places between them, and some before and after."""
    parts = [Fraction(1, 2), Fraction(1, 3), Fraction(1, 1000), Fraction(999, 1000), Fraction(1, 1 << 30)]
    parts += [1 - Fraction(1, 1 << 30), Fraction(next(DRAWS) % 100_003, 100_003)]
    yield from (Fraction(0), points[0][0] - Fraction(5, 3), points[-1][0] + Fraction(22, 7))
    yield from (Fraction(-1, 3), Fraction(1, 1 << 40))
    few = len(points) > len(parts)
    for k, (at, _, _) in enumerate(points):
        yield at
        if k + 1 < len(points):
            length = points[k + 1][0] - at
            yield from (at + length * part for part in ([parts[k % len(parts)]] if few else parts))


def check(points: list[Point]) -> None:
    """Hold the closed form to a quadrature."""
    for tempo, shape in ((tempo, shape) for _, tempo, shape in points if shape):
        segment = Segment(tempo, shape)
        with mp.workprec(160):
            speed, y = slope(powers(segment.x)), powers(segment.y)
            pieces = mpmath.linspace(0, 1, 17)
            other = mpmath.quad(lambda t: mpmath.polyval(speed, t) / mpmath.polyval(y, t), pieces)  # noqa: B023
            if abs(other / segment.minutes(mpf(1)) - 1) > mpf(2) ** -120:
                raise SystemExit(f"the closed form is wrong for {tempo} {shape}")


def main() -> None:
    """Write the file."""
    lines = [HEADER]
    music = list(of_music())
    for points in music:
        check(points)
    for points in [*music, *of_the_edges()]:
        lines.append("map\n")
        for at, tempo, shape in points:
            numbers = "".join(f" {word(x)}" for x in (tempo, *shape))
            lines.append(f"point {at.numerator}/{at.denominator}{numbers}\n")
        tempi = Map(points)
        fits = (b for b in dict.fromkeys(beats(points)) if abs(b.numerator) <= LIMIT and b.denominator <= LIMIT)
        lines += [tempi.line(beat) for beat in fits]
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    OUTPUT.write_text("".join(lines), encoding="utf-8")


if __name__ == "__main__":
    main()
