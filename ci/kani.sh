#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).
#
#   ci/kani.sh setup
#   ci/kani.sh
#
# Proves with Kani, for every input that a proof names, that the arithmetic of
# sizes, indices and fractions neither overflows nor panics (docs/DESIGN.md
# §13.4), on Linux for x86-64. The proofs lie in the crates, in modules that are
# built for Kani alone (#[cfg(kani)]), each beside the code of which it speaks.
#
# `setup` installs the Kani pinned below, as a CI runner needs; a machine of
# one's own needs it once. Its programs come from its release, whose checksum is
# checked here, and `cargo kani` itself from crates.io; rustup then installs the
# Rust that this Kani is built against, which it names. The pin is the latest
# release at the time it is set (docs/DEPENDENCIES.md).
#
# A proof stubs what it leaves to other proofs or to the tests, which Kani calls
# unstable, and takes as long as a solver needs: seconds, for the most part. One
# that takes ten minutes is stopped, and counts as failed.
set -euo pipefail

kani=0.69.0
checksum=1e1085ea784c153027bc0160b37fc530efbebad31751158f2a8063684de23e35

if [ "${1:-}" = setup ]; then
  folder=$(mktemp -d)
  bundle=$folder/kani-$kani-x86_64-unknown-linux-gnu.tar.gz
  curl --fail --location --silent --show-error --output "$bundle" \
    "https://github.com/model-checking/kani/releases/download/kani-$kani/${bundle##*/}"
  echo "$checksum  $bundle" | sha256sum --check
  cargo install kani-verifier --version "$kani" --locked
  cargo kani setup --use-local-bundle "$bundle"
  rm -r "$folder"
  exit 0
fi

version=$(cargo kani --version)
echo "$version"
if ! grep -qw "$kani" <<<"$version"; then
  echo "error: ci/kani.sh pins Kani $kani: bash ci/kani.sh setup installs it" >&2
  exit 1
fi

mapfile -t crates < <(grep -rl --include='*.rs' '^#\[kani::proof\]' crates | cut -d/ -f2 | sort -u)
if [ ${#crates[@]} -eq 0 ]; then
  echo "error: no crate has a proof" >&2
  exit 1
fi
for crate in "${crates[@]}"; do
  echo "== $crate"
  cargo kani --package "$crate" --target-dir target/kani --output-format terse --jobs \
    -Z stubbing -Z unstable-options --harness-timeout 10m
done
