#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).
#
#   ci/targets.sh [test]
#
# Builds the workspace for the levels of x86-64 offered beside the default one.
# The default build is for x86-64-v3 (.cargo/config.toml), which ci/rust.sh
# builds and tests; beside it there is a build for x86-64-v4 (docs/DESIGN.md
# §7.3), with vectors of 512 bits and neither gathers nor scatters. LLVM keeps
# to 256 bits for x86-64-v4 and makes gathers and scatters unless told
# otherwise, which three of its tunings do: .cargo/config.toml sets them for
# every build for x86-64, and this build adds only the target CPU to the flags
# there. rustc passes them to LLVM, and warns that it does not know them: such
# features are to become an error once their replacement, -Zllvm-target-feature,
# is stable with -Zbuild-std (rust-lang/rust#162235), and the builds will then
# take the replacement. LLVM only warns of a tuning that it does not know, so
# that what it made of the portable forms is read for what the tunings are to
# bring about. The kernels in assembly for AVX-512, which are in every build, are
# left out of that. The target is named, so that build scripts, which run here,
# are built for this processor; the builds go to target/targets/.
#
# With `test`, each build's tests run too, where the processor has what the
# build needs: AVX-512 F, BW, CD, DQ and VL besides x86-64-v3's AVX2, FMA, BMI1,
# BMI2, F16C, LZCNT and MOVBE. Which of them it has, LLVM finds, as it finds
# them for -C target-cpu=native: from CPUID, and from XGETBV, which says
# whether the operating system keeps the registers that a feature needs.
# /proc/cpuinfo would not do: MSYS2's, on Windows, can leave out a feature that
# the processor has. Where the processor lacks one of them, the build is not
# tested, and the features that it lacks and the processor that LLVM names are
# printed.
set -euo pipefail

case "$(uname -s)" in
MINGW* | MSYS* | CYGWIN*) triple=x86_64-pc-windows-msvc ;;
Linux) triple=x86_64-unknown-linux-gnu ;;
*)
    echo "error: the builds for the levels of x86-64 are for x86-64 Windows and Linux" >&2
    exit 1
    ;;
esac

# The features of a list, by rustc's names, that the processor lacks, on one
# line: nothing where it has them all.
missing() {
    local features feature
    local absent=()
    features=$(rustc --print cfg -C target-cpu=native) || return
    for feature in "$@"; do
        grep -qxF -- "target_feature=\"$feature\"" <<<"$features" || absent+=("$feature")
    done
    echo "${absent[*]}"
}

# Fails unless LLVM took registers of 512 bits in a library, and no gather or
# scatter. The names of the kernels' functions tell the module or the table in
# which they lie.
check_vectors() {
    local library=$1 counts wide spread
    counts=$(llvm-objdump --disassemble --no-show-raw-insn "$library" | awk '
        /^[0-9a-f]+ <.*>:$/ { kernel = /avx512|ZMM/ }
        !kernel && /%zmm/ { wide++ }
        !kernel && /\tvp?(gather|scatter)/ { spread++ }
        END { print wide + 0, spread + 0 }')
    read -r wide spread <<<"$counts"
    echo "$library: $wide instructions on 512 bits, $spread gathers and scatters"
    if ((wide == 0 || spread > 0)); then
        echo "error: the tunings of .cargo/config.toml did not reach LLVM" >&2
        return 1
    fi
}

builds=(
    'v4 ["-C", "target-cpu=x86-64-v4"] avx2 fma bmi1 bmi2 f16c lzcnt movbe avx512f avx512bw avx512cd avx512dq avx512vl'
)
for build in "${builds[@]}"; do
    name=${build%% *}
    rest=${build#* }
    flags=${rest%]*}]
    read -r -a needs <<<"${rest##*] }"
    arguments=(--release --locked --workspace --target "$triple" --target-dir target/targets
        --config "target.$triple.rustflags=$flags")
    echo "== x86-64-$name: $flags"
    cargo build "${arguments[@]}" --all-targets
    for crate in math kernels; do
        check_vectors "target/targets/$triple/release/libmutos_$crate.rlib"
    done
    if [[ "${1:-}" == test ]]; then
        lacking=$(missing "${needs[@]}")
        if [[ -z $lacking ]]; then
            cargo test "${arguments[@]}"
        else
            echo "note: the processor lacks $lacking, of ${needs[*]}; the build is not tested"
            cpus=$(rustc --print target-cpus)
            grep -m 1 -w native <<<"$cpus" || echo "note: rustc names no host processor"
        fi
    fi
done
