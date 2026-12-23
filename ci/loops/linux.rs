// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Where Linux's object files have the table of the loops, whose bounds the linker names after its section.

use super::Loop;

/// The macros that go to the sections of the loops' names and of the table, and back.
macro_rules! sections {
    () => {
        include_str!("linux.s")
    };
}

unsafe extern "C" {
    #[link_name = "__start_loops"]
    pub static START: Loop;
    #[link_name = "__stop_loops"]
    pub static STOP: Loop;
}
