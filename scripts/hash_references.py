# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).

"""Write the references of the hash: digests and authentication codes by Python's hashlib and hmac, which are OpenSSL's.

    python3 scripts/hash_references.py

The messages are the first bytes of one stream, those of SplitMix64 from the seed 20261225, each of its numbers with the
least byte first: of every length up to more than two blocks of 128 bytes, and of some lengths far beyond. The keys of
the codes are the first bytes of the same stream, from none to more than a block, and their messages follow the key in
it.

It writes crates/mutos-hash/tests/data/sha512.txt: lines of a length and a digest, and lines of the two lengths of a key
and a message and of their code.
"""

import hashlib
import hmac
import struct
from collections.abc import Iterator
from itertools import islice
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "crates" / "mutos-hash" / "tests" / "data" / "sha512.txt"
MASK = (1 << 64) - 1

HEADER = """\
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Written by scripts/hash_references.py with hashlib; do not edit.
# length digest | key message code
"""


def splitmix64(state: int) -> Iterator[int]:
    """SplitMix64, as the Rust tests have it."""
    while True:
        state = (state + 0x9E3779B97F4A7C15) & MASK
        z = state
        z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & MASK
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & MASK
        yield z ^ (z >> 31)


def main() -> None:
    """Write the file."""
    longest = 1 << 20
    stream = b"".join(struct.pack("<Q", x) for x in islice(splitmix64(20261225), longest // 8))
    lines = [HEADER]
    lengths = [*range(273), 1023, 1024, 1025, 65535, 1000000, longest]
    lines.extend(f"{length} {hashlib.sha512(stream[:length]).hexdigest()}\n" for length in lengths)
    for key in [0, 1, 20, 63, 64, 65, 127, 128, 129, 200]:
        for length in [0, 1, 111, 112, 128, 5000]:
            code = hmac.digest(stream[:key], stream[key : key + length], "sha512").hex()
            lines.append(f"{key} {length} {code}\n")
    OUTPUT.write_text("".join(lines), encoding="utf-8")


if __name__ == "__main__":
    main()
