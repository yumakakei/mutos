// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The operating systems' functions that MUTOS calls, declared by hand, and the detection of the
//! processor's features at run time (docs/DESIGN.md §7.1, §9). No crate brings them: there is no
//! `libc`, `windows-sys` or `objc2`. The code of each system lives in files of its own, `#[cfg]`
//! appearing only on the declarations of modules, and each call is one unsafe block whose comment
//! says what makes it sound.
//!
//! The crate gains each function with the first milestone that needs it.

pub mod files;
pub mod random;
