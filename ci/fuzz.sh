#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt). It follows Keptone's ci/fuzz.sh, and through
# it ADLplug-Next's, by the same author.
#
#   ci/fuzz.sh setup
#   ci/fuzz.sh targets [<part>/<parts>]
#   ci/fuzz.sh <seconds> <corpora> <crashes> [<earlier crashes> [<target>...]]
#
# Fuzzes every target of fuzz/libfuzzer, or those that are named, with
# libFuzzer, each for <seconds>, on Linux for x86-64 (docs/DESIGN.md §13).
# cargo-fuzz builds the targets with the
# nightly toolchain pinned below, as it builds them by default: optimized, with
# debug assertions, overflow checks and the address sanitizer. libFuzzer itself,
# which libfuzzer-sys compiles from the sources it carries, is compiled by
# Clang, as the project's own C and C++ are to be.
#
# `setup` installs that toolchain, through rustup, and the cargo-fuzz pinned
# below, as a CI runner needs; a machine of one's own needs it once. The pins are
# the latest releases at the time they are set (docs/DEPENDENCIES.md).
#
# `targets` names the targets, a line each: all of them, or one of so many parts
# of them, for jobs that share the work.
#
# Before anything is built for fuzzing, the fuzz crate's layout and lints are
# checked as the workspace's are (ci/rust.sh), by the stable toolchain, and so
# is its Cargo.lock, which must not need to change.
#
# A target runs on a corpus of its own in <corpora>/<target>/, given first,
# which it grows and which may carry over from an earlier run; on its seed
# inputs (fuzz/seeds/<target>/) and the inputs that once made it fail
# (fuzz/regressions/<target>/); and with its dictionary
# (fuzz/dict/<target>.dict), where it has one. An input that fails is written to
# <crashes>/<target>/. Once a target has run, its corpus is merged down to the
# fewest inputs that reach what all of it reached, if the run changed it.
#
# Given <earlier crashes>, a folder or "" for none, each target first runs once
# on the inputs under <earlier crashes>/<target>/ that failed in an earlier run.
# They are kept in <crashes>/<target>/ again until none of them fails any more,
# so that a run that is stopped before that loses none, and while one fails, the
# target is not fuzzed: fuzzing looks for inputs at random, and a later run need
# not come upon the same one, so it is replayed until it is fixed. The script
# fails when any target fails.
#
# No run of a target lasts longer than the time it was given and ten minutes
# more: a target that does not end by then, wedged, or held up for ever by one
# input, is stopped and counted as a failure, so that the targets after it
# still run, and the run ends by itself with what it found kept.
set -euo pipefail

toolchain=nightly-2026-12-20
cargo_fuzz=0.13.2

if [ "${1:-}" = setup ]; then
  rustup toolchain install "$toolchain" --profile minimal --no-self-update
  cargo install cargo-fuzz --version "$cargo_fuzz" --locked
  cargo fuzz --version
  exit 0
fi

shopt -s nullglob
# Each target is a file of its own there, and has its name.
sources=(fuzz/libfuzzer/fuzz_targets/*.rs)
all=("${sources[@]##*/}")
all=("${all[@]%.rs}")

if [ "${1:-}" = targets ] && [ $# -le 2 ] && [[ ${2:-1/1} =~ ^([1-9][0-9]*)/([1-9][0-9]*)$ ]]; then
  for ((at = BASH_REMATCH[1] - 1; at < ${#all[@]}; at += BASH_REMATCH[2])); do
    echo "${all[at]}"
  done
  exit 0
fi

if [ $# -lt 3 ] || ! [[ $1 =~ ^[0-9]+$ ]]; then
  echo "usage: ci/fuzz.sh setup" >&2
  echo "       ci/fuzz.sh targets [<part>/<parts>]" >&2
  echo "       ci/fuzz.sh <seconds> <corpora> <crashes> [<earlier crashes> [<target>...]]" >&2
  exit 2
fi
seconds=$1
corpora=$2
crashes=$3
earlier=${4:-}
targets=("${@:5}")
if [ ${#targets[@]} -eq 0 ]; then
  targets=("${all[@]}")
fi

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) ;;
  *)
    echo "error: the fuzzing is for x86-64 Linux" >&2
    exit 1
    ;;
esac
version=$(cargo fuzz --version)
if [ "$version" != "cargo-fuzz $cargo_fuzz" ]; then
  echo "error: $version, where ci/fuzz.sh pins $cargo_fuzz: bash ci/fuzz.sh setup installs it" >&2
  exit 1
fi
rustc "+$toolchain" --version

listed=$(cargo "+$toolchain" fuzz list --fuzz-dir fuzz/libfuzzer | sort)
if [ -z "$listed" ] || [ "$listed" != "$(printf '%s\n' "${all[@]}" | sort)" ]; then
  echo "error: fuzz/libfuzzer/Cargo.toml names other targets than fuzz_targets/ has files" >&2
  exit 1
fi
for target in "${targets[@]}"; do
  if ! grep -qxF -- "$target" <<< "$listed"; then
    echo "error: there is no fuzz target $target" >&2
    exit 1
  fi
done

# The fuzz crate, checked as the workspace is, and built with the targets that
# are asked for. Clang compiles libFuzzer, for libfuzzer-sys's build script.
export CC=clang CXX=clang++
manifest=fuzz/libfuzzer/Cargo.toml
cargo fmt --check --manifest-path "$manifest"
cargo clippy --manifest-path "$manifest" --all-targets --locked -- -D warnings
# cargo-fuzz sets RUSTFLAGS for its instrumentation, taking any RUSTFLAGS given
# to it after its own, and cargo then reads none of the rustflags of
# .cargo/config.toml: the ones of the project's builds for x86-64 Linux are
# given again here, so that the targets are linked by LLD and built for
# x86-64-v3, as the rest of the project is.
flags="-C link-arg=-fuse-ld=lld -C target-cpu=x86-64-v3 -C target-feature=-prefer-256-bit,+prefer-no-gather,+prefer-no-scatter"
if [ ${#targets[@]} -eq ${#all[@]} ]; then
  RUSTFLAGS=$flags cargo "+$toolchain" fuzz build --fuzz-dir fuzz/libfuzzer
else
  for target in "${targets[@]}"; do
    RUSTFLAGS=$flags cargo "+$toolchain" fuzz build --fuzz-dir fuzz/libfuzzer "$target"
  done
fi
build=fuzz/libfuzzer/target/x86_64-unknown-linux-gnu/release

# libFuzzer's limits for every run below: inputs of up to 16 KiB, which hold
# 2048 binary64 numbers, and ten seconds an input, far more than any input of
# that size takes when nothing has gone wrong.
limits=(-max_len=16384 -timeout=10 -rss_limit_mb=2048)

# llvm-symbolizer names each function that an input newly covers, which
# libFuzzer prints, from the target's own debug information; where
# DEBUGINFOD_URLS is set, as Ubuntu sets it for login shells, it first asks the
# servers named there, a wait of seconds to minutes, bound to the network, that
# the target's fuzzing time pays. The variable is not passed on.
unset DEBUGINFOD_URLS

# AddressSanitizer, left to itself, ends a program at an allocation that it
# cannot make, where malloc gives NULL. The kernels take the memory whose size
# an input decides fallibly, and return an error where it cannot be had: that is
# what the targets are to see, and an allocation that must not fail still ends
# the program where it does. The variable's other settings, if any, stay.
export ASAN_OPTIONS="${ASAN_OPTIONS:+$ASAN_OPTIONS:}allocator_may_return_null=1"

# How a stopped target shows: the status timeout keeps for the time running
# out, and the ones that a program ended by a signal leaves behind.
was_stopped() {  # status
  [ "$1" -eq 124 ] || [ "$1" -eq 137 ] || [ "$1" -eq 143 ]
}

guard=$((seconds + 600))
status=0
for target in "${targets[@]}"; do
  fuzzer=$build/$target
  mkdir -p "$corpora/$target" "$crashes/$target"

  if [ -n "$earlier" ]; then
    # What libFuzzer names an input it writes out: crash-, leak-, oom- and
    # timeout- are those that failed. A slow-unit- input failed at nothing.
    failed=("$earlier/$target/"crash-* "$earlier/$target/"leak-* "$earlier/$target/"oom-* \
      "$earlier/$target/"timeout-*)
    if [ ${#failed[@]} -gt 0 ]; then
      echo "== $target: ${#failed[@]} inputs that failed in an earlier run"
      cp "${failed[@]}" "$crashes/$target/"
      code=0
      timeout --kill-after=60s "$guard" "$fuzzer" "${limits[@]}" "${failed[@]}" || code=$?
      if [ "$code" -ne 0 ]; then
        if was_stopped "$code"; then
          echo "error: $target was still replaying the inputs that failed in an earlier run after $guard seconds, and was stopped" >&2
        else
          echo "error: $target still fails on an input that failed in an earlier run" >&2
        fi
        status=1
        continue
      fi
      # None of them fails any more, and what this run finds stands alone.
      for input in "${failed[@]}"; do
        rm -f "$crashes/$target/${input##*/}"
      done
    fi
  fi

  # The seed inputs, the regressions and the dictionary that the target has.
  inputs=()
  for directory in "fuzz/seeds/$target" "fuzz/regressions/$target"; do
    if [ -d "$directory" ]; then
      inputs+=("$directory")
    fi
  done
  dictionary=()
  if [ -f "fuzz/dict/$target.dict" ]; then
    dictionary=("-dict=fuzz/dict/$target.dict")
  fi

  # The inputs the corpus holds before the run, by name, which libFuzzer makes
  # of what an input holds: whether the run added any is what decides whether
  # there is a merge to make afterwards.
  held=$(find "$corpora/$target" -maxdepth 1 -type f -printf '%f\n' | sort | sha256sum)

  echo "== $target: fuzzing for $seconds seconds"
  code=0
  timeout --kill-after=60s "$guard" "$fuzzer" "${limits[@]}" ${dictionary[@]+"${dictionary[@]}"} \
    -max_total_time="$seconds" -print_final_stats=1 -artifact_prefix="$crashes/$target/" \
    "$corpora/$target" ${inputs[@]+"${inputs[@]}"} || code=$?
  if [ "$code" -ne 0 ]; then
    if was_stopped "$code"; then
      echo "error: $target was still running $guard seconds after it began, and was stopped" >&2
    else
      echo "error: $target failed; what made it fail is above, and any input it found is in $crashes/$target/" >&2
    fi
    status=1
    continue
  fi

  # libFuzzer replays the whole corpus it is given before it fuzzes, and each
  # run adds to it what it found, so a corpus that only grew would make each
  # run start later than the last. The merge, beside the corpus and not in it,
  # leaves the next run the inputs its coverage needs; one stopped half-way
  # loses nothing. A run that left the corpus as it was has nothing to merge.
  if [ "$(find "$corpora/$target" -maxdepth 1 -type f -printf '%f\n' | sort | sha256sum)" = "$held" ]; then
    echo "== $target: the run left the corpus as it found it, and there is nothing to merge down"
    continue
  fi
  echo "== $target: merging the corpus down"
  merged=$(mktemp -d)
  code=0
  timeout --kill-after=60s "$guard" "$fuzzer" "${limits[@]}" -merge=1 "$merged" "$corpora/$target" || code=$?
  kept=("$corpora/$target"/*)
  if [ "$code" -eq 0 ]; then
    rm -rf "${corpora:?}/$target"
    mv "$merged" "$corpora/$target"
    now=("$corpora/$target"/*)
    echo "== $target: ${#kept[@]} inputs merged down to ${#now[@]}"
  else
    rm -rf "$merged"
    echo "== $target: the merge did not finish (status $code), and the corpus of ${#kept[@]} inputs carries over as it is"
  fi
done
exit $status
