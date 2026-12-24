<!--
SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
SPDX-License-Identifier: AGPL-3.0-or-later

This file is part of MUTOS. The SPDX lines name its copyright holder and its license, in the machine-readable form of the REUSE specification: the GNU Affero General Public License, version 3 or any later version (LICENSES/AGPL-3.0-or-later.txt).
-->

# Dependencies

Every dependency of MUTOS, and every pinned tool that its build and CI use: what it is, why it is used rather than written, its license, and the version or commit that it is pinned to. A dependency is added only with its entry here, in the same commit (docs/DESIGN.md §9). Every pin is the latest release at the time it is set, and is moved up regularly.

## Libraries

None. The workspace takes no crate from crates.io: `Cargo.lock` names the workspace's own crates only, and cargo always runs with `--locked`.

The fuzz targets, a crate outside the workspace (`fuzz/libfuzzer`), take libfuzzer-sys and what it needs from crates.io; `fuzz/libfuzzer/Cargo.lock` pins each of them, and `ci/fuzz.sh` checks that it is up to date. None of them is built into MUTOS.

| Crate | Version | License | Why |
| --- | --- | --- | --- |
| libfuzzer-sys | 0.4.13, the latest release on 2026-12-20, pinned exactly in `fuzz/libfuzzer/Cargo.toml` | (MIT OR Apache-2.0) AND NCSA | LLVM's libFuzzer, which it compiles from the sources it carries, and the macro that makes a fuzz target of a function: the coverage-guided fuzzing of every input path (docs/DESIGN.md §13). A fuzzer of the project's own would cost far more. |
| arbitrary | 1.5.0 | MIT OR Apache-2.0 | libfuzzer-sys's own, for targets that take structured inputs; MUTOS's take bytes. |
| cc | 1.15.0 | MIT OR Apache-2.0 | libfuzzer-sys's build script compiles libFuzzer with it, by Clang (`ci/fuzz.sh`). |
| find-msvc-tools, jobserver, libc, shlex | 0.1.18, 0.1.36, 0.2.192, 2.0.1 | MIT OR Apache-2.0 | cc's own, built with it on Linux. |
| cfg-if, getrandom, r-efi | 1.0.5, 0.4.4, 7.2.0 | MIT OR Apache-2.0; r-efi MIT OR Apache-2.0 OR LGPL-2.1-or-later | In `Cargo.lock` for builds on other systems; none is built on Linux, where the fuzzing runs. |

## Toolchain and tools

| Tool | Version | Pinned in | License | Why |
| --- | --- | --- | --- | --- |
| Rust: rustc, cargo, clippy, rustfmt | the latest stable; `rust-version` 1.100, the stable release at the project's start (1.100.1 on 2026-12-20) | `rust-toolchain.toml`, `Cargo.toml` | MIT OR Apache-2.0 | The language of the workspace. |
| LLVM: Clang, LLD | major version 23. Windows 23.1.7 and macOS 23.1.5, the latest releases with archives for those systems on 2026-12-20 (23.1.8 has none for Windows on x86-64 or for macOS), and 23.1.5, as every release from 23.1.3, has the ld64.lld that reads the macOS 27 SDK; on Ubuntu, apt.llvm.org's `llvm-toolchain-<codename>-23` | `ci/setup.sh`: the SHA-256 of the Windows and macOS release archives, and the fingerprint of apt.llvm.org's signing key on Ubuntu | Apache-2.0 WITH LLVM-exception | Clang drives the link and LLD links on every system (`.cargo/config.toml`). Clang is to compile the C23 of the layout checks and the C++26 of the Qt frontend (docs/DESIGN.md §7, §9). `llvm-objdump`, which comes with them, reads the builds for x86-64-v4 for the vectors that they take (`ci/targets.sh`, `ci/measure.sh`). |
| REUSE tool | 6.3.0, the latest release on 2026-12-20 | `ci/reuse-requirements.txt`: its version and the SHA-256 of each of its files on PyPI | GPL-3.0-or-later, with data under Apache-2.0, CC0-1.0 and CC-BY-SA-4.0 | Checks that every file names its copyright holder and license in the form of the REUSE specification (`reuse lint`, `ci/reuse.sh`). Its rules are the specification itself, which a check of the project's own would only repeat. |
| attrs, boolean.py, click, Jinja2, license-expression, MarkupSafe, python-debian, python-magic, tomlkit | 26.1.0, 5.0, 8.5.1, 3.1.6, 30.4.4, 3.0.4, 1.1.1, 0.4.27, 0.15.3, each the latest release on 2026-12-20 | `ci/reuse-requirements.txt`, as above | MIT; BSD-2-Clause; BSD-3-Clause; BSD-3-Clause; Apache-2.0; BSD-3-Clause; GPL-2.0-or-later; MIT; MIT | The REUSE tool's own dependencies. Pinned with their hashes, they keep the check the same on every run. |
| Python | 3.14, the target of `ruff.toml` | `ruff.toml` | PSF-2.0 | The language of `scripts/`, which derive the constants of the FFT's bounds and write the references of the tests. They run by hand, when what they derive or write is to change, and the CI only checks them; `scripts/measure_summary.py` makes the tables of a measurement, with the runner's Python. |
| mpmath | 1.4.1, the latest release on 2026-12-20, with which the references were written (Arch Linux's package) | the references that it wrote, in `crates/mutos-math/tests/data/`, `crates/mutos-kernels/tests/data/` and `crates/mutos-timeline/tests/data/` | BSD-3-Clause | Arithmetic of any precision, for the scripts: `scripts/fft_constants.py` derives the butterflies' constants (docs/ALGORITHMS.md §2.8); `scripts/twiddle_references.py` writes the cosines and sines against which the FFT's twiddles are checked, `scripts/elementary_references.py` the values of the elementary functions (§2.9), whose tables and polynomials `scripts/math_tables.py` makes and whose bounds `scripts/math_bounds.py` derives, and `scripts/halfband_references.py` the elliptic halfbands' nomes, orders, coefficients, delays and responses, through mpmath's Jacobian elliptic functions, and the Kaiser-windowed halfbands' taps, through its Bessel function, their stopbands' peaks and responses, and the points of their bound (§2.1); `scripts/iir_references.py` writes the cookbook's and the matched sections' coefficients, the sections' responses, the prototypes' roots and gains, Bessel's through its polyroots and the elliptic ones' through its Jacobian elliptic functions, and the designs' responses (§2.3); `scripts/run_references.py` outputs of the running filters and stages from their definitions alone; and `scripts/quadrature_nodes.py` writes the nodes by which the tempo map integrates, and `scripts/tempo_references.py` the seconds of beats on tempo curves in closed form (§2.20). Doing so in double-double would not reach far enough beyond binary64 to check what is computed in double-double. |
| ruff | 0.17.8, the latest release on 2026-12-20 | `.github/workflows/ci.yml` | MIT | Checks the Python of `scripts/`: its rules and its layout (`ci/python.sh`, `ruff.toml`). |
| Rust nightly | `nightly-2026-12-20`, the latest on 2026-12-20 | `ci/fuzz.sh` | MIT OR Apache-2.0 | cargo-fuzz builds the fuzz targets with options that only a nightly rustc takes, for the address sanitizer and the coverage that guides libFuzzer. The workspace is built by the stable toolchain alone. |
| cargo-fuzz | 0.13.2, the latest release on 2026-12-20 | `ci/fuzz.sh` | MIT OR Apache-2.0 | Builds the fuzz targets for libFuzzer (`ci/fuzz.sh setup` installs it). |
| actions/upload-artifact | v7.0.2, commit `cf430e030ddbb5b0abf93d22962f4752f3646cd9`, the latest release on 2026-12-20 | `.github/workflows/ci.yml`, `.github/workflows/fuzz.yml`, `.github/workflows/measure.yml` | MIT | GitHub's own action, and the only action the CI uses: it keeps a run's fuzzing corpora and the inputs that failed, for the next run to carry on from and to replay, and the programs and the times of a measurement, for its jobs to pass on. |

The runners of the CI provide what the scripts of `ci/` use around these tools, unpinned, as parts of their systems: bash, curl, gpg, zstd and tar, Python 3 with its `venv` module, in which `ci/reuse.sh` installs the REUSE tool, and libmagic, through which the REUSE tool tells the encodings of files (Ubuntu's libmagic1); rustup, through which `ci/fuzz.sh setup` installs the nightly toolchain, and the coreutils with which `ci/fuzz.sh` limits and compares its runs; gh, with which `.github/workflows/fuzz.yml` takes the corpus of the last run and the jobs of `.github/workflows/measure.yml` what the ones before them kept; taskset, which holds a measurement on one core; and pipx, which installs ruff apart from the system's Python.
