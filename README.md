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
- **Accurate.** Each part of the computation promises how near it comes to the exact result, and the tests measure every form of it against references of higher precision. The promise holds however the threads are timed, however the audio is divided into blocks, and whether or not parts of the graph are rendered ahead in the background (prerendering).
- **64-bit float throughout.** The audio inside the graph is 64-bit floating point. MUTOS quantizes to the device's format itself, so that the integer samples it makes reach the device as they are.
- **Plugins kept apart.** CLAP, VST3 and AU plugins run in processes of their own, isolated by every means that each system offers, so that a plugin that crashes does not bring MUTOS down.
- **At home on each system.** WinUI on Windows, SwiftUI on macOS, and Qt with KDE Frameworks on Linux (Wayland), each following its system's design guidelines. The timeline and the graph can be operated with the keyboard alone.
- **Spatial audio to come.** Channel layouts are data rather than a fixed list of formats, so that sound can later be placed anywhere in space and rendered for any arrangement of loudspeakers or for headphones.
- **Counterpoint.** Beside the piano roll, which stacks notes into chords, a screen is to join notes into melodies and lay the melodies over one another. Countermelodies are to be made, and existing ones evaluated and improved, by optimization over a mathematical model of the rules, without machine learning.
- **States told at a glance.** What is on or off is a switch that slides, not a button that changes its shade. The fonts can be changed freely.
- **Several people on one project.** They work at the same time over a network, some on the timeline and others on the graph, encrypted from end to end with post-quantum exchange of keys and signatures.

## Where it stands

Milestones M1 and M2 of the plan ([docs/DESIGN.md](docs/DESIGN.md) §14) are in place: the first of the computational parts that nodes share, and the graph, the timeline, the project files and the recovery of work that is not saved. The engine, milestone M3, is next. MUTOS makes no sound yet.

`mutos-math` holds the elementary functions: sines, powers, logarithms, tanh and the like. Each errs by at most a little more than half a unit in the last place, the least that a rounding can, where those of the systems' own libraries err by up to several.

`mutos-kernels` has four parts so far:

- **Summation:** over a tree of a fixed shape, which every mixer uses.
- **Fourier transform:** the discrete transform of any length, of complex and of real numbers.
- **Resampling:** by powers of two, through stages of Kaiser-windowed and elliptic halfbands, designed in double-double.
- **IIR filters:** cascades of sections, run in the direct form I, the transposed direct form II or the state variable form. They can be designed by RBJ's cookbook, by Vicanek's matched designs, or from prototypes of any order after Butterworth, Chebyshev, elliptic, Bessel and Linkwitz–Riley.

Each has a bound on its error, is tested to stay within it, and is fuzzed with libFuzzer at every push and once a day.

Kernels in assembly are chosen at run time to suit the processor. The elementary functions, the stages of halfbands and the IIR filters have them for AVX2, AVX-512 and NEON, and the Fourier transform for AVX2 and AVX-512. Which forms are added is decided by `mutos-tools bench`, which times the parts at each level of instruction set.

`mutos-timeline` holds positions as exact fractions of beats and of seconds. Its tempo map leads from beats to seconds and back, along tempi that stay, change in straight lines or follow any curve that is drawn. Its lanes hold notes, controls whose values go from point to point along lines and curves of their space, clips of audio with their takes, and marks. Each can go by a tempo, a metre, a key and a tuning of its own.

A note has any pitch, by its name or by a number, with the sign of any tradition. Scales, keys, chords and tunings are data of one form, which need not have twelve steps nor repeat at the octave, and rows put their notes into an order.

`mutos-graph` holds the graph: nodes, the edges between their typed ports, and subgraphs, one in another as deep as one likes. It checks that types and channel layouts fit and that no signal goes round for ever, without expanding the subgraphs, and expands them.

`mutos-sys` opens the files of a project by their names below its folder. A folder that someone else has made does not lead out of itself: no link is followed, only regular files are read, and nothing that stands in the place of one makes MUTOS wait. It calls the functions of Linux, macOS and Windows that can do this, which it declares by hand. It also keeps files that no other user can open, to which more is added while a thread waits for them to be on the disk, and locks by which a second MUTOS stays away.

`mutos-edit` changes a project: by steps, each of which is made as a whole or not at all, tells which nodes and which part of which lanes it concerns, and can be undone and made again. A project in which something is wrong, as in files that someone has edited by hand, can be put right step by step.

`mutos-project` reads and writes the files of a project: text in lines, easy to edit by hand, for the graph, the lanes, the scales and all else, and a manifest with the SHA-512 hash of every file, which `mutos-hash` computes. It reads all files of a project together and tells at once what is wrong with any of them. What it does not know in a file, such as what a later version has added, it keeps and writes back. It brings a library of more than 500 scales, chords and tunings from many traditions, each with where it is from. It tells each edit in lines of the same form too, by which another copy of the project can follow it. It saves a project as a folder such that, at whatever moment the power fails, the folder holds the project whole, as it was before or as it is after, and it writes over nothing that someone else has changed.

`mutos-core` holds a project while someone works on it. Whatever is done goes into a recovery journal right after it has been done, and the journal is gone once the project is saved. Where MUTOS or the system comes to an end in between, the work is taken up again from there.

Apart from `mutos-tools`, the other 12 crates are still empty. Around them stand the settings of the lints and the toolchain, and a CI on Windows and Ubuntu (both on x86-64 and AArch64) and macOS.

| Crate | What it is to hold | Milestone |
| --- | --- | --- |
| `mutos-math` | The elementary functions of signals and of plans, on which all others rest | M1 |
| `mutos-kernels` | The shared computational parts: the FFT, convolution, sample-rate conversion, filters and the like, in portable Rust and in assembly | M1 |
| `mutos-graph` | The graph: nodes, typed ports and edges, channel layouts, the checks of types and of cycles, delay compensation | M2, M3 |
| `mutos-hash` | SHA-512, the one hash of MUTOS, and authentication codes made with it | M2 |
| `mutos-timeline` | The timeline: lanes, time in beats and in seconds as rational numbers, the tempo map | M2 |
| `mutos-edit` | Edit operations, undo and redo, and what of a project a change concerns | M2 |
| `mutos-project` | Project files: the folder form and the single-file form | M2, M8 |
| `mutos-core` | The core process: the one state of a project, saving it, the recovery journal, and later the other processes | M2, M5, M6 |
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

`ci/fuzz.sh` fuzzes each target of `fuzz/libfuzzer` with libFuzzer for the seconds given, on x86-64 Linux, and keeps the corpora that it grows and the inputs that fail in the folders given. `setup` installs, through rustup, the nightly Rust and the cargo-fuzz that it pins. `bash ci/python.sh` checks the scripts of `scripts/`, which derive constants and write the references of the tests with mpmath, with ruff. The workflow `measure.yml`, started by hand, times the shared parts of `mutos-kernels` at every level of instruction set on the processors of GitHub's runners, of x86-64 and of AArch64 (`ci/measure.sh`). Given loops in assembler, it times these instead, by which the forms that a kernel could take are compared before one is written (`ci/loops/`).

```bash
bash ci/kani.sh setup
```

```bash
bash ci/kani.sh
```

`ci/kani.sh` proves with [Kani](https://github.com/model-checking/kani), on x86-64 Linux, that computations in integers neither overflow nor panic, for every input that their proofs name. `setup` installs the pinned Kani, and through rustup the Rust that it is built against.

## Reporting a vulnerability

Please report a fault that could be exploited in the way that [SECURITY.md](SECURITY.md) describes, not in a public issue.

## License

MUTOS is free software under the GNU Affero General Public License, version 3 or any later version (`LICENSES/AGPL-3.0-or-later.txt`). Each file names its copyright holder and license in the form of the [REUSE](https://reuse.software/) specification.

VST is a registered trademark of Steinberg Media Technologies GmbH.
