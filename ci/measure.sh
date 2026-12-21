#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).
#
#   ci/measure.sh build PROGRAM
#   ci/measure.sh run PROGRAM RESULTS ROUNDS [FILTER]
#
# Times the shared computational parts at every level of instruction set that a
# processor has (docs/DESIGN.md §7.3), for .github/workflows/measure.yml and for
# any machine at hand: the kernels in assembly and the portable forms beside one
# another in one program, that of the dist profile, as it is distributed.
#
# `build` builds mutos-tools and copies it to PROGRAM.
#
# `run` writes the processor's name to the directory RESULTS and runs
# `mutos-tools bench` at all levels ROUNDS times over, for the parts whose names
# contain FILTER, or all of them, the results of round N in RESULTS/round-N.json.
# Within a round the parts and the levels take turns, so that a moment when the
# machine did something else reaches each of them alike, and each round is a run
# of its own, whose memory the system places anew. It stays on one core where
# the system lets a program choose, which macOS does not.
# scripts/measure_summary.py makes tables of the results.
set -euo pipefail

build() {
    cargo build --locked --profile dist --package mutos-tools
    cp target/dist/mutos-tools "$1"
}

# The processor's name, as the system gives it.
processor() {
    if [[ $(uname -s) == Darwin ]]; then
        sysctl -n machdep.cpu.brand_string
    else
        LC_ALL=C lscpu | sed -n 's/^Model name:[[:space:]]*//p' | head -n 1
    fi
}

run() {
    local program=$1 results=$2 rounds=$3 filter=${4:-} round
    local pin=()
    if ! [[ $rounds =~ ^[1-9][0-9]*$ ]]; then
        echo "error: the rounds are to be a number from 1, not '$rounds'" >&2
        return 1
    fi
    if command -v taskset > /dev/null; then
        pin=(taskset --cpu-list 1)
    fi
    mkdir -p "$results"
    processor | tee "$results/processor.txt"
    for ((round = 1; round <= rounds; round++)); do
        # An empty array is an unset one to macOS' bash 3.2.
        ${pin[@]+"${pin[@]}"} "$program" bench --level all --filter "$filter" --json "$results/round-$round.json" > /dev/null
    done
    echo "measured in $rounds rounds"
}

case "${1:-}" in
build)
    (($# == 2)) || { echo "usage: ci/measure.sh build PROGRAM" >&2; exit 2; }
    build "$2"
    ;;
run)
    (($# == 4 || $# == 5)) || { echo "usage: ci/measure.sh run PROGRAM RESULTS ROUNDS [FILTER]" >&2; exit 2; }
    run "${@:2}"
    ;;
*)
    echo "usage: ci/measure.sh build PROGRAM | ci/measure.sh run PROGRAM RESULTS ROUNDS [FILTER]" >&2
    exit 2
    ;;
esac
