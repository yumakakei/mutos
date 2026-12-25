// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! `mutos-tools bench` as a program: every part runs, the table and the JSON give each a time above 0,
//! a filter takes the parts that it names, and arguments that it does not take are refused. How long
//! the parts take is not checked, as it differs with the machine.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The program with these arguments.
fn run(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mutos-tools"))
        .args(arguments)
        .output()
        .expect("the program")
}

/// The values of a key in the JSON that the program writes: a line for each measurement.
fn values(json: &str, key: &str) -> Vec<String> {
    json.lines()
        .filter_map(|line| line.split_once(&format!("\"{key}\": ")))
        .map(|(_, rest)| rest.trim_start_matches('"').to_owned())
        .map(|rest| {
            let end = rest.find(['"', ',', '}']).unwrap_or(rest.len());
            rest[..end].to_owned()
        })
        .collect()
}

#[test]
fn every_part_runs_and_is_timed() {
    let json = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("bench.json");
    let path = json.to_str().expect("a path of characters");
    // Ten microseconds are a hundred ticks of Windows' clock, one of which can be longer than a block
    // of 16 samples takes.
    let output = run(&[
        "bench",
        "--samples",
        "1",
        "--time",
        "0.01",
        "--block",
        "16",
        "--level",
        "all",
        "--json",
        path,
    ]);
    let table = String::from_utf8(output.stdout).expect("a table");
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let text = std::fs::read_to_string(&json).expect("the JSON");
    let (heading, text) = text.split_once("\"measurements\": [").expect("the measurements");
    let reference: f64 = values(heading, "median")[0].parse().expect("a time");
    assert!(reference > 0.0 && reference.is_finite(), "{reference}");
    let names = values(text, "name");
    // The parts with kernels ran at each level, the portable form's among them, and the others at none.
    let levels = values(text, "level");
    assert_eq!(levels.len(), names.len());
    for (name, level) in names.iter().zip(&levels) {
        let kernels = ["chain ", "edge ", "fft ", "halfband ", "iir ", "math "]
            .iter()
            .any(|kind| name.starts_with(kind))
            && !name.contains("one by one");
        assert_eq!(level != "null", kernels, "{name} at {level}");
    }
    let at = |level: &str| levels.iter().filter(|&other| other == level).count();
    let portable = at("portable");
    assert!(portable > 0);
    assert!(
        levels.iter().all(|level| level == "null" || at(level) == portable),
        "{levels:?}"
    );
    for kind in [
        "sum ",
        "fft complex ",
        "fft real ",
        "fft real inverse ",
        "edge ",
        "halfband windowed ",
        "halfband elliptic ",
        "iir direct form I ",
        "iir state variable ",
        "math ",
    ] {
        assert!(names.iter().any(|name| name.starts_with(kind)), "{kind}");
        assert!(table.contains(kind), "{kind}");
    }
    let medians: Vec<f64> = values(text, "median")
        .iter()
        .map(|value| value.parse().expect("a time"))
        .collect();
    assert_eq!(medians.len(), names.len());
    assert!(
        medians.iter().all(|&median| median > 0.0 && median.is_finite()),
        "{medians:?}"
    );
}

#[test]
fn a_filter_takes_the_parts_it_names() {
    let output = run(&["bench", "--samples", "1", "--time", "0", "--filter", "fft real 64"]);
    let table = String::from_utf8(output.stdout).expect("a table");
    assert!(output.status.success());
    // Two lines of heading, the part's, and the reference loop's.
    let lines: Vec<&str> = table.lines().skip(2).collect();
    assert_eq!(lines.len(), 2, "{table}");
    assert!(lines[0].starts_with("fft real 64 "), "{table}");
    assert!(lines[1].starts_with("reference loop: "), "{table}");
    let output = run(&["bench", "--filter", "no such part"]);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn the_heading_names_the_profile_only_where_cargo_built_it() {
    let program = PathBuf::from(env!("CARGO_BIN_EXE_mutos-tools"));
    let directory = program.parent().and_then(Path::file_name).expect("a directory");
    // The same program elsewhere, by a link, as a copy just written may still be open for another test's.
    let elsewhere = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("elsewhere");
    std::fs::create_dir_all(&elsewhere).expect("a directory");
    let link = elsewhere.join(program.file_name().expect("a name"));
    let _ = std::fs::remove_file(&link);
    std::fs::hard_link(&program, &link).expect("a link");
    let built = format!("the {} profile", directory.display());
    for (program, wanted) in [(&program, built.as_str()), (&link, "a profile unknown")] {
        let output = Command::new(program)
            .args(["bench", "--samples", "1", "--time", "0", "--filter", "fft real 64"])
            .output()
            .expect("the program");
        let table = String::from_utf8(output.stdout).expect("a table");
        let heading = table.lines().next().expect("a heading");
        assert!(heading.contains(wanted), "{heading}");
    }
}

#[test]
fn arguments_it_does_not_take_are_refused() {
    for arguments in [
        &["bench", "--samples", "0"][..],
        &["bench", "--level", "mmx"],
        &["bench", "--fast"],
        &["unknown"],
        &[],
    ] {
        assert_eq!(run(arguments).status.code(), Some(2), "{arguments:?}");
    }
    let output = run(&["bench", "--help"]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("--filter"));
}
