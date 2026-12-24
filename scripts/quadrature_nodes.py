# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).

"""Write the nodes and the weights of the quadrature by which the tempo map integrates its curves.

    python3 scripts/quadrature_nodes.py

The rule of Gauss and Legendre of 24 nodes, exact for polynomials of degree 47: its nodes are the zeros of the Legendre
polynomial P of degree 24, found by Newton's method at 300 bits, and the weight of a node x is
2 / ((1 - x^2) P'(x)^2). They lie in pairs around 0. It writes crates/mutos-timeline/src/nodes.rs: for each pair the
node above 0 and the weight as double-doubles, the binary64 nearest to the number and the one nearest to the rest, in
hexadecimal.
"""

import struct
from pathlib import Path

from mpmath import mp, mpf

mp.prec = 300

NODES = 24
ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "crates" / "mutos-timeline" / "src" / "nodes.rs"

HEADER = """\
// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The nodes of the quadrature of Gauss and Legendre. Written by `scripts/quadrature_nodes.py`; do not edit.

/// The twelve nodes above 0 of the rule of 24, each with its weight, which the node as far below 0 has too: the two
/// parts of each number as the bits of binary64s.
pub const NODES: [[u64; 4]; 12] = [
"""


def legendre(x: mpf) -> tuple[mpf, mpf]:
    """The Legendre polynomial of degree NODES at x, and its derivative there."""
    before, value = mpf(1), x
    for n in range(2, NODES + 1):
        before, value = value, ((2 * n - 1) * x * value - (n - 1) * before) / n
    return value, NODES * (x * value - before) / (x * x - 1)


def node(k: int) -> tuple[mpf, mpf]:
    """The k-th largest node, from 1 on, and its weight."""
    x = mp.cos(mp.pi * (k - mpf(1) / 4) / (NODES + mpf(1) / 2))
    for _ in range(12):
        value, slope = legendre(x)
        x -= value / slope
    return x, 2 / ((1 - x * x) * legendre(x)[1] ** 2)


def parts(x: mpf) -> list[str]:
    """The two parts of a double-double, as Rust writes their bits."""

    def grouped(part: float) -> str:
        digits = struct.pack(">d", part).hex().upper()
        return "0x" + "_".join(digits[k : k + 4] for k in range(0, 16, 4))

    high = float(x)
    return [grouped(high), grouped(float(x - mpf(high)))]


def main() -> None:
    """Write the table, its nodes from the smallest up."""
    lines = []
    for k in range(NODES // 2, 0, -1):
        x, weight = node(k)
        lines += ["    [\n", *(f"        {word},\n" for word in (*parts(x), *parts(weight))), "    ],\n"]
    OUTPUT.write_text(HEADER + "".join(lines) + "];\n", encoding="utf-8")


if __name__ == "__main__":
    main()
