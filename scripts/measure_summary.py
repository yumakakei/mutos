#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).
"""Write tables of what ci/measure.sh measured, in Markdown, one for each kind of processor.

    python3 scripts/measure_summary.py RESULTS...

Each of RESULTS is the directory of one machine: the processor's name in processor.txt and, where it was measured, what
`mutos-tools bench --json` wrote in each round for each build, in BUILD-ROUND.json. A part's time in a build is the
median over the rounds of a machine and then over the machines of the same processor. So is the ratio of two builds,
which is taken within each round, where they ran in turn: x86-64-v4's time over x86-64-v3's, and over x86-64-v4's those
of x86-64-v4 with vectors of 256 bits and with gathers and scatters.
"""

import json
import sys
from collections import Counter, defaultdict
from collections.abc import Callable
from math import exp, log
from pathlib import Path
from statistics import fmean, median

BUILDS = ("v3", "v4", "v4-256", "v4-gathers")
RATIOS = (("v4", "v3"), ("v4-256", "v4"), ("v4-gathers", "v4"))

# The time of each part in each build, in one round.
type Round = dict[str, dict[str, float]]


def read(file: Path) -> dict[str, float]:
    """The time of each part that a run of the bench timed, in nanoseconds."""
    return {part["name"]: part["median"] for part in json.loads(file.read_text(encoding="utf-8"))["measurements"]}


def rounds(machine: Path) -> list[Round]:
    """The rounds that every build ran on a machine."""
    count = len(list(machine.glob(f"{BUILDS[-1]}-*.json")))
    return [{build: read(machine / f"{build}-{one}.json") for build in BUILDS} for one in range(1, count + 1)]


def table(machines: list[list[Round]]) -> str:
    """The table of the machines of one processor."""

    def middle(value: Callable[[Round], float]) -> float:
        return median(median(map(value, machine)) for machine in machines)

    head = ["Part", *(f"{build}, ns" for build in BUILDS), *(f"{new} / {old}" for new, old in RATIOS)]
    lines = [f"| {' | '.join(head)} |", f"| --- |{' ---: |' * (len(head) - 1)}"]
    logarithms = []
    for part in machines[0][0][BUILDS[0]]:
        times = [middle(lambda one, build=build, part=part: one[build][part]) for build in BUILDS]
        ratios = [middle(lambda one, a=new, b=old, part=part: one[a][part] / one[b][part]) for new, old in RATIOS]
        logarithms.append([log(ratio) for ratio in ratios])
        cells = [f"{time:.3g}" for time in times] + [f"{ratio:.2f}" for ratio in ratios]
        lines.append(f"| {part} | {' | '.join(cells)} |")
    means = [f"{exp(fmean(column)):.2f}" for column in zip(*logarithms, strict=True)]
    lines.append(f"| Geometric mean |{' |' * len(BUILDS)} {' | '.join(means)} |")
    return "\n".join(lines)


def main() -> None:
    """Read the directories and write the tables."""
    if len(sys.argv) == 1:
        sys.exit(__doc__)
    seen: Counter[str] = Counter()
    measured = defaultdict(list)
    for machine in map(Path, sys.argv[1:]):
        processor = (machine / "processor.txt").read_text(encoding="utf-8").strip()
        seen[processor] += 1
        if found := rounds(machine):
            measured[processor].append(found)
    print("# The processors\n")
    for processor, count in seen.most_common():
        print(f"- {processor}: {count}{'' if processor in measured else ', without AVX-512'}")
    for processor, machines in measured.items():
        print(f"\n# {processor}\n\n{len(machines)} machines, {len(machines[0])} rounds on each\n\n{table(machines)}")


if __name__ == "__main__":
    main()
