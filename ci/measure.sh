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
#   ci/measure.sh loops PROGRAM FILE
#   ci/measure.sh run PROGRAM RESULTS ROUNDS [FILTER [LENGTHS]]
#
# Times the shared computational parts at every level of instruction set that a
# processor has (docs/DESIGN.md §7.3), for .github/workflows/measure.yml and for
# any machine at hand: the kernels in assembly and the portable forms beside one
# another in one program, that of the dist profile, as it is distributed.
#
# `build` builds mutos-tools and copies it to PROGRAM, on Windows to PROGRAM.exe.
#
# `loops` builds a program at PROGRAM that times the loops in assembler of FILE
# instead, on x86-64 under Linux and on AArch64 under Linux and macOS (ci/loops,
# whose files x86_64.s and aarch64.s say how to write them): what instructions
# and forms of a kernel take on each processor, before a kernel is written.
# `run` takes it as it takes mutos-tools.
#
# `run` writes the processor's name to the directory RESULTS and runs
# `mutos-tools bench` at all levels ROUNDS times over, for the parts whose names
# contain FILTER, or all of them, in blocks of each of the LENGTHS, numbers of
# samples with spaces between them, or of 512: the results of round N in blocks
# of L samples in RESULTS/L/round-N.json. Within a round the lengths, the parts
# and the levels take turns, so that a moment when the machine did something else
# reaches each of them alike, and each round is a run of its own, whose memory
# the system places anew. It stays on one core under Linux, whose taskset holds
# it there; macOS lets no program choose, and Windows has no such tool in its
# shell.
# scripts/measure_summary.py makes tables of the results.
set -euo pipefail

# What the names of programs end in: .exe on Windows, whose shell here is Git's.
suffix() {
    case $(uname -s) in
    MINGW* | MSYS*) echo .exe ;;
    esac
}

build() {
    local suffix
    suffix=$(suffix)
    cargo build --locked --profile dist --package mutos-tools
    cp "target/dist/mutos-tools$suffix" "$1$suffix"
}

loops() {
    LOOPS=$(realpath "$2") rustc --edition 2024 -C opt-level=3 -C linker=clang -C link-arg=-fuse-ld=lld \
        -o "$1" ci/loops/main.rs
}

# The processor's name, as the system gives it, and on Windows the system's too,
# so that its times stand apart from those of the same processor under Linux.
processor() {
    case $(uname -s) in
    Darwin) sysctl -n machdep.cpu.brand_string ;;
    MINGW* | MSYS*)
        # The shell would take /v for a path, but not //v, which it hands on as /v.
        reg query 'HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0' //v ProcessorNameString |
            tr -d '\r' | sed -n 's/^.*REG_SZ[[:space:]]*\(.*[^[:space:]]\)[[:space:]]*$/\1, Windows/p'
        ;;
    *) LC_ALL=C lscpu | sed -n 's/^Model name:[[:space:]]*//p' | head -n 1 ;;
    esac
}

run() {
    local program results=$2 rounds=$3 filter=${4:-} round number
    program=$1$(suffix)
    local pin=() lengths=()
    read -r -a lengths <<< "${5:-512}"
    for number in "$rounds" "${lengths[@]}"; do
        if ! [[ $number =~ ^[1-9][0-9]*$ ]]; then
            echo "error: the rounds and the lengths are to be numbers from 1, not '$number'" >&2
            return 1
        fi
    done
    if command -v taskset > /dev/null; then
        pin=(taskset --cpu-list 1)
    fi
    mkdir -p "$results"
    processor | tee "$results/processor.txt"
    for ((round = 1; round <= rounds; round++)); do
        for number in "${lengths[@]}"; do
            mkdir -p "$results/$number"
            # An empty array is an unset one to macOS' bash 3.2.
            ${pin[@]+"${pin[@]}"} "$program" bench --level all --filter "$filter" --block "$number" \
                --json "$results/$number/round-$round.json" > /dev/null
        done
    done
    echo "measured in $rounds rounds, in blocks of ${lengths[*]} samples"
}

case "${1:-}" in
build)
    (($# == 2)) || { echo "usage: ci/measure.sh build PROGRAM" >&2; exit 2; }
    build "$2"
    ;;
loops)
    (($# == 3)) || { echo "usage: ci/measure.sh loops PROGRAM FILE" >&2; exit 2; }
    loops "$2" "$3"
    ;;
run)
    (($# >= 4 && $# <= 6)) || { echo "usage: ci/measure.sh run PROGRAM RESULTS ROUNDS [FILTER [LENGTHS]]" >&2; exit 2; }
    run "${@:2}"
    ;;
*)
    echo "usage: ci/measure.sh build PROGRAM | loops PROGRAM FILE | run PROGRAM RESULTS ROUNDS [FILTER [LENGTHS]]" >&2
    exit 2
    ;;
esac
