// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The shared computational parts of MUTOS (docs/ALGORITHMS.md): the FFT and the DCT, convolution,
//! sample-rate conversion, the design and running of filters, fractional delays, antiderivative
//! antialiasing and the parts of dynamics. The nodes are built of these parts, and none of them
//! writes such an algorithm again.
//!
//! Each kernel comes first as a reference in portable Rust. A form in assembly is added only where
//! a measurement shows the portable one slower; it is written as naked functions, in a file of its
//! own for each architecture and level of instruction set (`src/x86_64/avx2.rs`,
//! `src/aarch64/neon.rs` and so on), and is tested against the reference at every level
//! (docs/DESIGN.md §7). A kernel promises an accuracy, not an order of operations (docs/DESIGN.md
//! §6.1). Unsafe code is denied here, and allowed where the kernels are and are called alone.
//!
//! The parts so far are those of milestone M1 (docs/DESIGN.md §14) that have come: [`sum`], the sum
//! of blocks by a binary tree of fixed shape, which every mixer takes; [`fft`], the discrete Fourier
//! transform of any length, complex and real; [`halfband`], resampling by powers of 2 through
//! cascades of halfband stages, Kaiser-windowed and elliptic; [`iir`], IIR filters as cascades of
//! second-order sections in three structures, with the cookbook's designs; [`elementary`], the
//! elementary functions that plans take, in double-double; [`flush`], the rules for recursive
//! states; [`level`], the levels of instruction set that plans are made for; and [`eft`] and
//! [`dd`], the error-free transformations and the double-double arithmetic on which exact sums, the
//! plans and the tests' references rest.
#![deny(unsafe_code)]

mod aligned;
#[expect(unsafe_code, reason = "kernels in assembly and their calls")]
mod arch;
mod cascade;
pub mod dd;
pub mod eft;
pub mod elementary;
pub mod fft;
pub mod flush;
pub mod halfband;
pub mod iir;
pub mod level;
#[expect(unsafe_code, reason = "room that is read only where it has been written")]
mod scratch;
pub mod sum;
