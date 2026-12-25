# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).

"""Write the references of the tunings: how high notes sound that tell a name.

    python3 scripts/tuning_references.py

For tunings that music has, such as one by pure fifths, one of 53 steps to the octave and bells that have no octave, and
for numbers at the ends of binary64, the exact height of some names, by mpmath at 400 bits from the exact binary64
numbers: that of the scale's note with the letter and the nearest sign, as many periods higher or lower as the octave
asks for, and by equal semitones what the two signs differ by; all of it moved so that the reference has its frequency.

It writes crates/mutos-timeline/tests/data/tuning.txt: for each tuning a line with its period, its root and its
reference, one for each note of the scale, and then names with their heights as double-doubles and with what the numbers
make up of which these come, without their signs. Every binary64 is in hexadecimal.
"""

import struct
from collections.abc import Iterator
from dataclasses import dataclass, field
from fractions import Fraction
from pathlib import Path

import mpmath
from mpmath import mp, mpf

mp.prec = 400

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "crates" / "mutos-timeline" / "tests" / "data" / "tuning.txt"

HEADER = """\
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Written by scripts/tuning_references.py with mpmath; do not edit.
# tuning: period or none : letter and alteration of the root : letter, alteration, octave and hertz of the reference
# degree, or down for one that is on the way down alone: height letters alteration
# note: letter alteration octave : height (high, low) : the size of the numbers of which it comes
"""

LETTERS = "CDEFGAB"
NATURAL = (0, 2, 4, 5, 7, 9, 11)

Name = tuple[str, float]
Degree = tuple[float, int, float]


def steps(letters: int) -> int:
    """How many semitones a letter lies above C without a sign, so many letters above that."""
    return 12 * (letters // 7) + NATURAL[letters % 7]


@dataclass
class Tuning:
    """A scale on a root, and the note whose frequency is told."""

    degrees: list[Degree]
    root: Name = ("C", 0.0)
    reference: tuple[Name, int, float] = (("A", 0.0), 4, 440.0)
    period: float | None = 12.0
    names: list[tuple[Name, int]] = field(default_factory=list)
    down: list[Degree] = field(default_factory=list)

    def own(self, name: Name, octave: int) -> tuple[Fraction, Fraction]:
        """The height of a name before all is moved, and the size of the numbers of which it comes."""
        place = LETTERS.index(self.root[0])
        letters = LETTERS.index(name[0]) - place + 7 * (octave - 4)
        natural = steps(place + letters) - steps(place) - steps(letters)
        altered = Fraction(name[1]) - Fraction(self.root[1]) + natural
        base = Fraction(60 + steps(place)) + Fraction(self.root[1])
        found: tuple[tuple[Fraction, Fraction, Fraction], list[Fraction]] | None = None
        for height, own, alteration in (*self.degrees, *self.down):
            away = letters - own
            if away % 7 != 0 or (self.period is None and away != 0):
                continue
            higher = Fraction(self.period or 0.0) * (away // 7)
            differs = altered - Fraction(alteration)
            # The nearest sign, then the lesser one of the letter itself, then the lower one.
            order = abs(differs), abs(Fraction(name[1]) - differs), -differs
            if found is None or order < found[0]:
                found = order, [Fraction(height), higher, differs]
        parts = found[1] if found else [Fraction(steps(letters)), altered]
        size = sum(abs(part) for part in (*parts, Fraction(name[1]), Fraction(self.root[1])))
        return base + sum(parts), size + 60 + 24

    def height(self, name: Name, octave: int) -> tuple[mpf, mpf]:
        """The height of a name, and the size of the numbers of which it comes."""
        (own, size), (other, more) = self.own(name, octave), self.own(*self.reference[:2])
        above = 12 * mpmath.log(mpf(self.reference[2]) / 440, 2)
        apart = own - other
        return 69 + above + exact(apart), exact(size + more) + 69 + abs(above)


def exact(x: Fraction) -> mpf:
    """A fraction whose denominator is a power of two, with all of its digits."""
    with mpmath.workprec(4000):
        return mpf(x.numerator) / x.denominator


def word(x: float) -> str:
    """One binary64 in hexadecimal."""
    return struct.pack(">d", x).hex()


def by_fifths(fifth: float, first: int, count: int) -> list[Degree]:
    """Notes so many fifths above the root, each within an octave of it."""
    degrees = []
    for fifths in range(first, first + count):
        letters, octaves = (4 * fifths) % 7, (4 * fifths) // 7
        height = Fraction(fifth) * fifths - 12 * octaves
        degrees.append((float(height), letters, float(7 * fifths - 12 * octaves - steps(letters))))
    return degrees


def cents(ratio: Fraction) -> float:
    """How many semitones a ratio of frequencies is wide."""
    return float(12 * mpmath.log(mpf(ratio.numerator) / ratio.denominator, 2))


def pure() -> list[Degree]:
    """The twelve notes of a scale of small ratios, on their usual letters."""
    ratios = ["1/1", "16/15", "9/8", "6/5", "5/4", "4/3", "45/32", "3/2", "8/5", "5/3", "9/5", "15/8"]
    letters = (0, 1, 1, 2, 2, 3, 3, 4, 5, 5, 6, 6)
    return [
        (cents(Fraction(ratio)), letter, float(semitones - steps(letter)))
        for semitones, (ratio, letter) in enumerate(zip(ratios, letters, strict=True))
    ]


def commas() -> list[Degree]:
    """The notes of a makam by commas, of which an octave has 53: some letters have two of them."""
    comma = 12.0 / 53.0
    notes = (
        (0, 0, 0),
        (9, 1, 0),
        (17, 2, -1),
        (18, 2, 0),
        (22, 3, 0),
        (31, 4, 0),
        (39, 5, -1),
        (40, 5, 0),
        (44, 6, -5),
    )
    return [(float(Fraction(12 * at, 53)), letters, signs * comma) for at, letters, signs in notes]


def tunings() -> Iterator[Tuning]:
    """The tunings and the names that are asked for."""
    signs = (0.0, 1.0, -1.0, 0.5, -1.5, 0.1)
    near = [((letter, sign), octave) for letter in LETTERS for sign in signs[:3] for octave in (4,)]
    far = [
        ((letter, sign), octave)
        for letter, sign, octave in zip("CEGBDFA", (*signs, -0.3), (-3, 0, 2, 5, 9, 11, 4), strict=True)
    ]
    names = near + far
    fifth = cents(Fraction(3, 2))
    a = ("A", 0.0)
    yield Tuning(by_fifths(fifth, -10, 21), names=names)
    yield Tuning(by_fifths(float(3 * mpmath.log(5, 2)), -10, 21), ("C", 0.0), (a, 4, 415.0), names=names)
    yield Tuning(by_fifths(float(Fraction(18 * 12, 31)), -10, 21), ("E", -1.0), (a, 4, 442.0), names=names)
    yield Tuning(pure(), ("D", 0.0), (a, 4, 392.0), names=names)
    yield Tuning(commas(), ("G", 0.0), (("D", 0.0), 5, 587.3), names=names)
    yield Tuning(commas(), ("B", -5 * 12 / 53), (("C", 0.7), 3, 130.0), names=names)
    # A scale whose octave is wider than one, and one that repeats at a twelfth, in thirteen steps.
    yield Tuning([(1.004 * height, *own) for height, *own in pure()], ("C", 0.0), (a, 4, 440.0), 12.05, names=names)
    twelfth = cents(Fraction(3, 1))
    yield Tuning([(twelfth * at / 13, at, 0.0) for at in range(7)], ("C", 0.0), (a, 4, 440.0), twelfth, names=names)
    # Bells, each of which there is once; and notes that no letters write.
    bells = [
        (0.13, 0, 0.0),
        (1.9, 1, 0.0),
        (4.2, 2, 0.0),
        (4.9, 3, 0.0),
        (7.07, 4, 0.0),
        (12.3, 7, 0.0),
        (14.1, 8, 0.0),
    ]
    yield Tuning(bells, ("C", 0.0), (("E", 0.0), 4, 329.0), None, names=names)
    yield Tuning([], ("F", 1.0), (a, 4, 432.0), names=names)
    # Letters that the scale has with a sign alone, either way, and notes that it has on the way down alone.
    either = [(0.0, 0, 0.0), (2.1, 1, 0.0), (4.9, 2, 1.0), (2.9, 2, -1.0), (7.0, 4, 0.0), (9.1, 5, 0.0), (11.0, 6, 0.0)]
    yield Tuning(either, names=names, down=[(4.8, 3, 0.0), (9.9, 6, -1.0)])
    # Numbers at the ends of binary64.
    ends = [*names[:4], (("B", 1e-300), 2**31 - 1), (("C", 5e-324), -(2**31)), (("F", 1e300), 4), (("A", -1e17), 3)]
    yield Tuning(pure(), ("D", 0.3), (a, 4, 5e-324), names=ends)
    yield Tuning(pure(), ("D", -1e15), (("C", 0.1), -(2**31), 1.7976931348623157e308), 1e-300, names=ends)
    yield Tuning([(-1e300, 0, 0.1), (1e299, 1, 1e298)], ("C", 1e-20), (a, 2**31 - 1, 1e-310), 1e290, names=ends)
    yield Tuning([(0.1, 2**31 - 1, 0.1), (0.7, -(2**31), 0.3)], ("G", 0.0), (a, 4, 1e-200), names=ends)


def main() -> None:
    """Write the file."""
    lines = [HEADER]
    for tuning in tunings():
        (letter, sign), ((other, own), octave, hertz) = tuning.root, tuning.reference
        period = "none" if tuning.period is None else word(tuning.period)
        lines.append(f"tuning {period} : {letter} {word(sign)} : {other} {word(own)} {octave} {word(hertz)}\n")
        for kind, degrees in (("degree", tuning.degrees), ("down", tuning.down)):
            lines += [f"{kind} {word(height)} {letters} {word(sign)}\n" for height, letters, sign in degrees]
        for name, octave in tuning.names:
            height, size = tuning.height(name, octave)
            high = float(height)
            low = float(height - mpf(high))
            told = f"{name[0]} {word(name[1])} {octave} : {word(high)} {word(low)} : {word(float(size))}"
            lines.append(f"note {told}\n")
    OUTPUT.write_text("".join(lines), encoding="utf-8")


if __name__ == "__main__":
    main()
