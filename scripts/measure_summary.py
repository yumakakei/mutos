#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).
"""Write tables of what ci/measure.sh measured, in Markdown, for each kind of processor and length of the blocks.

    python3 scripts/measure_summary.py RESULTS...

Each of RESULTS is the directory of one machine: the processor's name in processor.txt, and what
`mutos-tools bench --level all --json` wrote in each round in blocks of L samples, in L/round-N.json. A part's time at a
level is the median over the rounds of a machine and then over the machines of the same processor. So is the ratio of a
level's time to that of the level before it, which is taken within each round, where the two took turns: the last level
is the one that plans take on the processor. The parts that have no kernels have one time each.

Machines of one name have tables of their own where they did not time the same, as a virtual machine may hide some
levels of its processor's. The times are in nanoseconds, and those of loops in assembler in cycles, which have no
levels.
"""

import json
import sys
from collections import defaultdict
from math import exp, log
from pathlib import Path
from statistics import fmean, median

# The times of a part at each level by the levels' names, and of a part without kernels under None.
type Times = dict[str | None, float]


def read(file: Path) -> dict[str, Times]:
    """The times of each part in one round."""
    parts = defaultdict(dict)
    for part in json.loads(file.read_text(encoding="utf-8"))["measurements"]:
        parts[part["name"]][part["level"]] = part["median"]
    return parts


def middle(machines: list[list[float]]) -> float:
    """The median over the machines of the medians over the rounds of each."""
    return median(median(rounds) for rounds in machines)


def table(machines: list[list[dict[str, Times]]], names: list[str]) -> str:
    """The table of these parts, all with kernels or all without, on the machines of one processor."""
    levels = list(machines[0][0][names[0]])
    steps = list(zip(levels[1:], levels, strict=False))
    head = ["Part", *(level or "time" for level in levels), *(f"{new} / {old}" for new, old in steps)]
    lines = [f"| {' | '.join(head)} |", f"| --- |{' ---: |' * (len(head) - 1)}"]
    logarithms = []
    for name in names:
        times = [middle([[one[name][level] for one in rounds] for rounds in machines]) for level in levels]
        ratios = [middle([[one[name][a] / one[name][b] for one in rounds] for rounds in machines]) for a, b in steps]
        logarithms.append([log(ratio) for ratio in ratios])
        cells = [f"{time:.3g}" for time in times] + [f"{ratio:.2f}" for ratio in ratios]
        lines.append(f"| {name} | {' | '.join(cells)} |")
    if steps:
        means = [f"{exp(fmean(column)):.2f}" for column in zip(*logarithms, strict=True)]
        lines.append(f"| Geometric mean |{' |' * len(levels)} {' | '.join(means)} |")
    return "\n".join(lines)


def rounds(machine: Path) -> dict[int, list[dict[str, Times]]]:
    """The rounds of one machine by the length of the blocks."""
    lengths = sorted(int(results.name) for results in machine.iterdir() if results.is_dir())
    return {length: [read(file) for file in sorted((machine / f"{length}").glob("round-*.json"))] for length in lengths}


def main() -> None:
    """Read the directories and write the tables."""
    if len(sys.argv) == 1:
        sys.exit(__doc__)
    processors = defaultdict(list)
    for machine in map(Path, sys.argv[1:]):
        lengths = rounds(machine)
        first = next(iter(lengths.values()))[0]
        timed = tuple((name, *times) for name, times in first.items())
        processors[(machine / "processor.txt").read_text(encoding="utf-8").strip(), timed].append(lengths)
    for (processor, timed), machines in sorted(processors.items(), key=lambda item: -len(item[1])):
        levels = ", ".join(dict.fromkeys(level for _, *levels in timed for level in levels if level))
        has = f", with the levels {levels}" if levels else ""
        print(f"# {processor}\n\nMachines: {len(machines)}{has}\n")
        for length, first in machines[0].items():
            print(f"## Blocks of {length} samples, {len(first)} rounds\n")
            for kernels in (True, False):
                if names := [name for name, times in first[0].items() if (None not in times) == kernels]:
                    print(table([machine[length] for machine in machines], names) + "\n")


if __name__ == "__main__":
    main()
