<!--
SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
SPDX-License-Identifier: AGPL-3.0-or-later

This file is part of MUTOS. The SPDX lines name its copyright holder and its license, in the machine-readable form of the REUSE specification: the GNU Affero General Public License, version 3 or any later version (LICENSES/AGPL-3.0-or-later.txt).
-->

# MUTOS
A DAW in the making, in which music is made by editing the flow of signals directly, as a directed graph. Its window shows the timeline above and the topology, the graph, below. MUTOS (**MU**sic **TO**pology **S**ystem) is for Linux, Windows and macOS.

English | [日本語](README.ja.md)

## What it is to be

- **The graph is the only truth.** Where every signal comes from and where it goes is an edge of the graph: there are no hidden sends and no implicit upmixes or downmixes. Mixers are nodes too, as many as a project needs, for group buses, stems and monitor mixes. The graph does not change in time; notes, automation and tempo live on the timeline.
- **Free.** Every number and every method that decides how the processing behaves is a setting with a documented default, such as the length and window of a resampler's filter, the pan law, and the lengths of ramps and buffers. Settings that affect the sound are saved in the project.
- **Deterministic.** The same build and the same project give the same output bit for bit, however the threads are timed and however the audio is divided into blocks. Parts of the graph can be rendered ahead in the background (prerendering), and playback with them is bit for bit the same as without them.
- **64-bit float throughout.** The audio inside the graph is 64-bit floating point. MUTOS quantizes to the device's format itself, so that the integer samples it makes reach the device as they are.
- **Plugins kept apart.** CLAP, VST3 and AU plugins run in processes of their own, isolated by every means that each system offers, so that a plugin that crashes does not bring MUTOS down.
- **At home on each system.** WinUI on Windows, SwiftUI on macOS, and Qt with KDE Frameworks on Linux (Wayland), each following its system's design guidelines. The timeline and the graph can be operated with the keyboard alone.
- **Spatial audio to come.** Channel layouts are data rather than a fixed list of formats, so that sound can later be placed anywhere in space and rendered for any arrangement of loudspeakers or for headphones.

## Where it stands

Milestone M1 of the plan ([docs/DESIGN.md](docs/DESIGN.md) §14), the first of the shared computational parts, is under way. Four parts are in `mutos-kernels`: the sum by a binary tree of fixed shape that every mixer takes; the discrete Fourier transform of any length, complex and real; resampling by powers of 2 through cascades of halfband stages, Kaiser-windowed and elliptic, designed in double-double; and IIR filters, as cascades of sections run in direct form I, transposed direct form II or as state variable filters, designed by RBJ's Cookbook, by Vicanek's matched forms, or from Butterworth's, Chebyshev's, elliptic, Bessel's and Linkwitz and Riley's prototypes of any order. Each has a bound of its error that its tests hold it to, and all are fuzzed with libFuzzer on every push and once a day. The halfband stages and the IIR filters run kernels in assembly for AVX2, AVX-512 and NEON, chosen at run time; `mutos-tools bench` times the parts in the dist profile at each level of instruction set that the processor has, which decides on such forms. The other seventeen crates are still empty; around them are the project's lints, the toolchain's files, and the CI on Windows and Ubuntu (x86-64 and AArch64) and on macOS. Nothing plays yet.

| Crate | What it is to hold | Milestone |
| --- | --- | --- |
| `mutos-kernels` | The shared computational parts: the FFT, convolution, sample-rate conversion, filters and the like, in portable Rust and in assembly | M1 |
| `mutos-graph` | The graph: nodes, typed ports and edges, channel layouts, the checks of types and of cycles, delay compensation | M2, M3 |
| `mutos-timeline` | The timeline: lanes, time in beats and in seconds as rational numbers, the tempo map | M2 |
| `mutos-project` | Project files: the folder form and the single-file form | M2, M8 |
| `mutos-engine` | The engine: compiling the graph, running it in parallel | M3 |
| `mutos-mixer` | The mixers: stereo, and spatial later | M3 |
| `mutos-nodes` | The built-in nodes | M3, M8 |
| `mutos-media` | Importing media: WAV and BW64, then FLAC and MP3 | M3, M8 |
| `mutos-tools` | Tools without a user interface: benchmarks of the shared parts, rendering a project to a file, checks | M1, M3 |
| `mutos-prerender` | Prerendering in the background | M4 |
| `mutos-io` | Audio devices: WASAPI, ASIO, Core Audio, PipeWire, ALSA | M5 |
| `mutos-ipc` | The channel to the processes that host plugins | M6 |
| `mutos-sandbox` | The isolation of those processes on each system | M6 |
| `mutos-plugin-host` | The program that hosts CLAP, VST3 and AUv2 plugins | M6 |
| `mutos-canvas` | The model of the canvases of the timeline and the graph, with their accessibility | M7 |
| `mutos-capi` | The C interface through which the frontends call MUTOS | M7 |
| `mutos-optim` | The parts of numerical optimization | with its first node |
| `mutos-sys` | The operating systems' functions, declared by hand | as needed |

## The design

- [docs/DESIGN.md](docs/DESIGN.md): the principles, the architecture, the formats, the policies and the milestones.
- [docs/NODES.md](docs/NODES.md): the built-in nodes.
- [docs/ALGORITHMS.md](docs/ALGORITHMS.md): the computational parts that the nodes share, with their sources.
- [docs/DEPENDENCIES.md](docs/DEPENDENCIES.md): what MUTOS depends on, why, under which license, and at which version.

Each design document has a Japanese version beside it ([docs/DESIGN.ja.md](docs/DESIGN.ja.md) and so on).

## Building and testing

You need the latest stable Rust, and Clang and LLD, with which MUTOS links on every system (`.cargo/config.toml`). The builds for x86-64 are for x86-64-v3 (AVX2, FMA, BMI2), and those for macOS for Apple silicon and macOS 27 and later.

```bash
cargo build --release --locked
```

```bash
bash ci/rust.sh
```

`cargo build --profile dist --locked` builds MUTOS as it is distributed, with link-time optimization across its crates. `ci/rust.sh` checks the layout, clippy with every warning an error, and the documentation, and runs the tests in the dev and the release profile. `bash ci/targets.sh test` builds the workspace for x86-64-v4 with vectors of 512 bits, and tests it where the processor has AVX-512. `bash ci/reuse.sh` checks the licensing of every file with the REUSE tool, which it installs at the pinned version into an environment of its own.

```bash
bash ci/fuzz.sh setup
```

```bash
bash ci/fuzz.sh 60 fuzz-run/corpora fuzz-run/crashes
```

`ci/fuzz.sh` fuzzes each target of `fuzz/libfuzzer` with libFuzzer for the seconds given, on x86-64 Linux, and keeps the corpora that it grows and the inputs that fail in the folders given. `setup` installs, through rustup, the nightly Rust and the cargo-fuzz that it pins. `bash ci/python.sh` checks the scripts of `scripts/`, which derive constants and write the references of the tests with mpmath, with ruff. The workflow `measure.yml`, started by hand, times the shared parts of `mutos-kernels` at every level of instruction set on the processors of GitHub's runners, of x86-64 and of AArch64 (`ci/measure.sh`). Given loops in assembler, it times these on the x86-64 ones instead, by which the forms that a kernel could take are compared before one is written (`ci/loops.rs`).

## License

MUTOS is free software under the GNU Affero General Public License, version 3 or any later version (`LICENSES/AGPL-3.0-or-later.txt`). Each file names its copyright holder and license in the form of the [REUSE](https://reuse.software/) specification.

VST is a registered trademark of Steinberg Media Technologies GmbH.
