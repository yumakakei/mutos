// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! `mutos-plugin-host`, the executable in which MUTOS hosts plugins, one process for each plugin
//! binary, isolated by each system's means (docs/DESIGN.md §10). It is to host CLAP, VST3 and AUv2
//! plugins, their ABIs declared by hand in Rust (docs/DESIGN.md §7).
//!
//! Nothing is hosted yet: the program is filled in milestone M6 (docs/DESIGN.md §14).

use std::process::ExitCode;

const USAGE: &str = "\
usage: mutos-plugin-host

MUTOS starts this program to host plugins; it hosts none yet.";

fn main() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}
