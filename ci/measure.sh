#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).
#
#   ci/measure.sh build PROGRAMS
#   ci/measure.sh run PROGRAMS RESULTS ROUNDS [FILTER]
#
# Times the shared computational parts in several builds on one processor with
# AVX-512, for .github/workflows/measure.yml and for any such machine at hand:
# what x86-64-v4 brings with vectors of 512 bits and with vectors of 256, and
# what the gathers and scatters that the builds keep LLVM from making
# (docs/DESIGN.md §7.3) would. It is for x86-64 Linux.
#
# `build` builds mutos-tools in the dist profile, as it is measured and
# distributed, into the directory PROGRAMS: v3, for x86-64-v3; v4, for x86-64-v4
# with the tunings of .cargo/config.toml; v4-256, the same but that LLVM keeps to
# vectors of 256 bits where it can; and v4-gathers, as v4 but that LLVM may make
# gathers and scatters. It fails unless they differ in what they are to, as there
# would be nothing to compare.
#
# `run` writes the processor's name to the directory RESULTS, and, where it has
# AVX-512, runs `mutos-tools bench` of each build in turn, ROUNDS times over and
# all on one core, for the parts whose names contain FILTER, or all of them, the
# results of round N of a build in RESULTS/BUILD-N.json. As the builds take
# turns, a moment when the machine did something else reaches each of them
# alike. scripts/measure_summary.py makes tables of the results.
set -euo pipefail

builds=(v3 v4 v4-256 v4-gathers)

build() {
    local programs=$1 triple=x86_64-unknown-linux-gnu name flags counts wide spread most=0
    # shellcheck source=ci/vectors.sh
    source "$(dirname "$0")/vectors.sh"
    mkdir -p "$programs"
    for name in "${builds[@]}"; do
        # Added to the flags of .cargo/config.toml, whose tunings a later flag
        # turns off.
        case $name in
        v3) flags='"-C", "target-cpu=x86-64-v3"' ;;
        v4) flags='"-C", "target-cpu=x86-64-v4"' ;;
        v4-256) flags='"-C", "target-cpu=x86-64-v4", "-C", "target-feature=+prefer-256-bit"' ;;
        v4-gathers)
            flags='"-C", "target-cpu=x86-64-v4", "-C", "target-feature=-prefer-no-gather,-prefer-no-scatter"'
            ;;
        esac
        cargo build --locked --profile dist --package mutos-tools --target "$triple" \
            --target-dir "target/measure/$name" --config "target.$triple.rustflags=[$flags]"
        cp "target/measure/$name/$triple/dist/mutos-tools" "$programs/$name"
        counts=$(count_vectors "$programs/$name")
        read -r wide spread <<<"$counts"
        echo "$name: $wide instructions on 512 bits, $spread gathers and scatters"
        case $name in
        v3) ((wide == 0 && spread == 0)) ;;
        v4) ((wide > 0 && spread == 0 && (most = wide))) ;;
        v4-256) ((10 * wide < most && spread == 0)) ;;
        v4-gathers) ((wide > 0 && spread > 0)) ;;
        esac || {
            echo "error: $name is not the build that it is to be" >&2
            return 1
        }
    done
}

run() {
    local programs=$1 results=$2 rounds=$3 filter=${4:-} processor features feature round name
    if ! [[ $rounds =~ ^[1-9][0-9]*$ ]]; then
        echo "error: the rounds are to be a number from 1, not '$rounds'" >&2
        return 1
    fi
    mkdir -p "$results"
    processor=$(sed -n 's/^model name[[:space:]]*: //p' /proc/cpuinfo | head -n 1)
    echo "$processor" | tee "$results/processor.txt"
    features=$(grep -m 1 '^flags' /proc/cpuinfo)
    for feature in avx512f avx512bw avx512cd avx512dq avx512vl; do
        if ! grep -qw "$feature" <<<"$features"; then
            echo "note: it has no $feature, and nothing is measured"
            return
        fi
    done
    for ((round = 1; round <= rounds; round++)); do
        for name in "${builds[@]}"; do
            taskset --cpu-list 1 "$programs/$name" bench --filter "$filter" --json "$results/$name-$round.json" > /dev/null
        done
    done
    echo "measured in $rounds rounds"
}

case "${1:-}" in
build)
    (($# == 2)) || { echo "usage: ci/measure.sh build PROGRAMS" >&2; exit 2; }
    build "$2"
    ;;
run)
    (($# == 4 || $# == 5)) || { echo "usage: ci/measure.sh run PROGRAMS RESULTS ROUNDS [FILTER]" >&2; exit 2; }
    run "${@:2}"
    ;;
*)
    echo "usage: ci/measure.sh build PROGRAMS | ci/measure.sh run PROGRAMS RESULTS ROUNDS [FILTER]" >&2
    exit 2
    ;;
esac
