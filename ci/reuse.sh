#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).
#
#   ci/reuse.sh
#
# Checks with reuse lint that every file names its copyright holder and its
# license, in the form of the REUSE specification (REUSE.toml, LICENSES/). The
# REUSE tool and the packages it takes are installed into a virtual environment
# of their own, which is removed afterwards, at the versions that
# ci/reuse-requirements.txt pins: pip installs no file whose SHA-256 the list
# does not hold, and nothing that the list does not name. It needs the system's
# Python 3, and libmagic, through which the REUSE tool tells the encoding of a
# file (Ubuntu's libmagic1, which the runners have).
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
environment=$(mktemp -d)
trap 'rm -rf "$environment"' EXIT

python3 -m venv "$environment"
"$environment/bin/python" -m pip install --quiet --disable-pip-version-check \
  --require-hashes --no-deps --only-binary :all: --requirement "$root/ci/reuse-requirements.txt"
version=$("$environment/bin/reuse" --version)
echo "${version%%$'\n'*}"

cd "$root"
"$environment/bin/reuse" lint
