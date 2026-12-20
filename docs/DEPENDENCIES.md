<!--
SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
SPDX-License-Identifier: GPL-3.0-or-later

This file is part of MUTOS. The SPDX lines name its copyright holder and its license, in the machine-readable form of the REUSE specification: the GNU General Public License, version 3 or any later version (LICENSES/GPL-3.0-or-later.txt).
-->

# Dependencies

Every dependency of MUTOS, and every pinned tool that its build and CI use: what it is, why it is used rather than written, its license, and the version or commit that it is pinned to. A dependency is added only with its entry here, in the same commit (docs/DESIGN.md §9). Every pin is the latest release at the time it is set, and is moved up regularly.

## Libraries

None. The workspace takes no crate from crates.io: `Cargo.lock` names the workspace's own crates only, and cargo always runs with `--locked`.

## Toolchain and tools

| Tool | Version | Pinned in | License | Why |
| --- | --- | --- | --- | --- |
| Rust: rustc, cargo, clippy, rustfmt | the latest stable; `rust-version` 1.100, the stable release at the project's start (1.100.1 on 2026-12-20) | `rust-toolchain.toml`, `Cargo.toml` | MIT OR Apache-2.0 | The language of the workspace. |
| LLVM: Clang, LLD | major version 23. Windows 23.1.7 and macOS 23.1.5, the latest releases with archives for those systems on 2026-12-20 (23.1.8 has none for Windows on x86-64 or for macOS), and 23.1.5, as every release from 23.1.3, has the ld64.lld that reads the macOS 27 SDK; on Ubuntu, apt.llvm.org's `llvm-toolchain-<codename>-23` | `ci/setup.sh`: the SHA-256 of the Windows and macOS release archives, and the fingerprint of apt.llvm.org's signing key on Ubuntu | Apache-2.0 WITH LLVM-exception | Clang drives the link and LLD links on every system (`.cargo/config.toml`). Clang is to compile the C23 of the layout checks and the C++26 of the Qt frontend (docs/DESIGN.md §7, §9). |
| REUSE tool | 6.3.0, the latest release on 2026-12-20 | `ci/reuse-requirements.txt`: its version and the SHA-256 of each of its files on PyPI | GPL-3.0-or-later, with data under Apache-2.0, CC0-1.0 and CC-BY-SA-4.0 | Checks that every file names its copyright holder and license in the form of the REUSE specification (`reuse lint`, `ci/reuse.sh`). Its rules are the specification itself, which a check of the project's own would only repeat. |
| attrs, boolean.py, click, Jinja2, license-expression, MarkupSafe, python-debian, python-magic, tomlkit | 26.1.0, 5.0, 8.5.1, 3.1.6, 30.4.4, 3.0.4, 1.1.1, 0.4.27, 0.15.3, each the latest release on 2026-12-20 | `ci/reuse-requirements.txt`, as above | MIT; BSD-2-Clause; BSD-3-Clause; BSD-3-Clause; Apache-2.0; BSD-3-Clause; GPL-2.0-or-later; MIT; MIT | The REUSE tool's own dependencies. Pinned with their hashes, they keep the check the same on every run. |

The runners of the CI provide what the scripts of `ci/` use around these tools, unpinned, as parts of their systems: bash, curl, gpg, zstd and tar, Python 3 with its `venv` module, in which `ci/reuse.sh` installs the REUSE tool, and libmagic, through which the REUSE tool tells the encodings of files (Ubuntu's libmagic1).
