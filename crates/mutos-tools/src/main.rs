// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! `mutos-tools`, the tools of MUTOS without a user interface: rendering a project to a file
//! (`mutos-tools render`), checks and benchmarks (docs/DESIGN.md §12).
//!
//! `bench` times the shared computational parts; `render` comes with the engine, in milestone M3
//! (docs/DESIGN.md §14).
#![forbid(unsafe_code)]

mod bench;

use std::process::ExitCode;

const USAGE: &str = "\
usage: mutos-tools <command> [options]

commands:
    bench   times the shared computational parts (mutos-tools bench --help)";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.as_slice() {
        [help] if help == "--help" || help == "-h" || help == "help" => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        [command, rest @ ..] if command == "bench" => match bench::options(rest) {
            Ok(None) => {
                println!("{}", bench::USAGE);
                ExitCode::SUCCESS
            }
            Ok(Some(options)) => match bench::bench(&options) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("error: {error}");
                    ExitCode::FAILURE
                }
            },
            Err(error) => {
                eprintln!("error: {error}\n\n{}", bench::USAGE);
                ExitCode::from(2)
            }
        },
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
