// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A folder that someone else has made does not lead out of itself, whatever stands in it.

use std::fs;
use std::io::Read as _;
use std::path::PathBuf;

use mutos_sys::files::{Directory, Failed};

#[path = "../any/mod.rs"]
mod any;
mod growing;
#[cfg(windows)]
mod junctions;
#[cfg(unix)]
mod links;
#[cfg(target_os = "linux")]
mod room;

/// An empty folder of its own for a test, and the same as a directory that is open.
fn folder(name: &str) -> (PathBuf, Directory) {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    if path.exists() {
        fs::remove_dir_all(&path).expect("the folder of an earlier run");
    }
    fs::create_dir_all(path.join("project")).expect("a folder");
    let project = Directory::open(&path.join("project"), 100).expect("a directory");
    (path, project)
}

/// The names in a directory, in order.
fn names(project: &Directory, path: &str) -> Vec<String> {
    let mut names = project.names(path).expect("the names");
    names.sort();
    names
}

#[test]
fn what_is_written_is_there() {
    let (path, project) = folder("written");
    assert_eq!(project.read("graph.txt").expect("nothing"), None);
    assert!(!project.has("graph.txt").expect("nothing"));
    assert_eq!(names(&project, "timelines"), [""; 0]);
    project.settle("timelines/1").expect("nothing to wait for");
    project.write("graph.txt", b"one").expect("a file");
    project.make("timelines/1/lanes").expect("directories");
    project.make("timelines/1/lanes").expect("the same directories");
    project.make("").expect("the folder itself");
    project.write("timelines/1/lanes/7.txt", b"seven").expect("a file");
    project.write("graph.txt", b"two").expect("the file anew");
    assert_eq!(project.read("graph.txt").expect("a file"), Some(b"two".to_vec()));
    assert_eq!(
        project.read("timelines/1/lanes/7.txt").expect("a file"),
        Some(b"seven".to_vec())
    );
    assert!(project.has("timelines/1/lanes/7.txt").expect("a file"));
    // The names are those of files alone, each time anew.
    assert_eq!(names(&project, ""), ["graph.txt"]);
    assert_eq!(names(&project, ""), ["graph.txt"]);
    assert_eq!(names(&project, "timelines/1/lanes"), ["7.txt"]);
    assert_eq!(project.directories("").expect("names"), ["timelines"]);
    assert_eq!(project.directories("timelines/1").expect("names"), ["lanes"]);
    assert_eq!(project.directories("timelines/1/lanes").expect("names"), [""; 0]);
    assert_eq!(project.directories("states").expect("no names"), [""; 0]);
    project
        .write("graph.txt.mutos-new", b"three")
        .expect("a file beside it");
    project.rename("graph.txt.mutos-new", "graph.txt").expect("its place");
    project.settle("").expect("names on the medium");
    assert_eq!(names(&project, ""), ["graph.txt"]);
    assert_eq!(fs::read(path.join("project/graph.txt")).expect("a file"), b"three");
    project.remove("graph.txt").expect("a file");
    project.remove("graph.txt").expect("nothing");
    assert_eq!(project.read("graph.txt").expect("nothing"), None);
    // No directory is made where a file is to be written, and none is renamed that is not there.
    for failed in [
        project.write("states/one", b"one"),
        project.rename("graph.txt", "canvas.txt"),
        project.rename("states/one", "states/two"),
    ] {
        assert!(matches!(failed, Err(Failed::System(error)) if error.kind() == std::io::ErrorKind::NotFound));
    }
}

#[test]
fn many_names_are_told_each_once() {
    let (path, project) = folder("many");
    let all: Vec<String> = (0..2000)
        .map(|which| format!("a-file-with-a-long-name-{which:04}.txt"))
        .collect();
    for name in &all {
        fs::write(path.join("project").join(name), b"").expect("a file");
    }
    assert_eq!(names(&project, ""), all);
}

#[test]
fn no_path_leads_out() {
    let (path, project) = folder("names");
    fs::write(path.join("outside.txt"), b"outside").expect("a file");
    fs::write(path.join("project/a"), b"a").expect("a file");
    let long = "a".repeat(256);
    let deep = ["a"; 600].join("/");
    let absolute = path.join("outside.txt").to_string_lossy().into_owned();
    let refused = [
        "..",
        "../outside.txt",
        "a/../../outside.txt",
        "./a",
        "a/.",
        "a//b",
        "a/",
        "/",
        "/a",
        "a\\b",
        "..\\outside.txt",
        "C:a",
        "a:b",
        "a b",
        "a\0b",
        "ä",
        ".a",
        "a.",
        "a\n",
        "~",
        &long,
        &deep,
        &absolute,
    ];
    for path in refused {
        assert!(matches!(project.read(path), Err(Failed::Name)), "{path:?}");
        assert!(matches!(project.has(path), Err(Failed::Name)), "{path:?}");
        assert!(matches!(project.names(path), Err(Failed::Name)), "{path:?}");
        assert!(matches!(project.directories(path), Err(Failed::Name)), "{path:?}");
        assert!(matches!(project.make(path), Err(Failed::Name)), "{path:?}");
        assert!(matches!(project.write(path, b""), Err(Failed::Name)), "{path:?}");
        assert!(matches!(project.remove(path), Err(Failed::Name)), "{path:?}");
        assert!(matches!(project.settle(path), Err(Failed::Name)), "{path:?}");
        assert!(matches!(project.directory(path), Err(Failed::Name)), "{path:?}");
        assert!(matches!(project.grow(path, 0), Err(Failed::Name)), "{path:?}");
        assert!(matches!(project.settling(path), Err(Failed::Name)), "{path:?}");
        assert!(matches!(project.lock(path), Err(Failed::Name)), "{path:?}");
        assert!(matches!(project.remove_directory(path), Err(Failed::Name)), "{path:?}");
        assert!(matches!(project.rename(path, "b"), Err(Failed::Name)), "{path:?}");
        assert!(matches!(project.rename("a", path), Err(Failed::Name)), "{path:?}");
    }
    // The folder itself is no file, and a file does not go to another directory.
    assert!(matches!(project.read(""), Err(Failed::Name)));
    assert!(matches!(project.write("", b""), Err(Failed::Name)));
    assert!(matches!(project.remove(""), Err(Failed::Name)));
    project.make("b").expect("a directory");
    assert!(matches!(project.rename("a", "b/a"), Err(Failed::Name)));
    assert_eq!(fs::read(path.join("outside.txt")).expect("a file"), b"outside");
    assert_eq!(names(&project, ""), ["a"]);
}

#[test]
fn no_more_is_read_than_is_allowed() {
    let (path, project) = folder("large");
    fs::write(path.join("project/fits"), [1; 100]).expect("a file");
    fs::write(path.join("project/large"), [1; 101]).expect("a file");
    fs::File::create(path.join("project/huge"))
        .expect("a file")
        .set_len(1 << 30)
        .expect("a file with nothing in it");
    assert_eq!(project.read("fits").expect("a file"), Some(vec![1; 100]));
    assert!(matches!(project.read("large"), Err(Failed::Large)));
    assert!(matches!(project.read("huge"), Err(Failed::Large)));
    assert!(project.has("huge").expect("a file"));
}

#[test]
fn a_directory_is_no_file_and_a_file_no_directory() {
    let (path, project) = folder("kinds");
    fs::create_dir_all(path.join("project/graph.txt/within")).expect("a directory");
    fs::write(path.join("project/timelines"), b"a file").expect("a file");
    assert!(matches!(project.read("graph.txt"), Err(Failed::Kind)));
    assert!(matches!(project.has("graph.txt"), Err(Failed::Kind)));
    project.write("graph.txt", b"one").expect_err("a directory");
    project.remove("graph.txt").expect_err("a directory");
    assert!(path.join("project/graph.txt/within").is_dir());
    for failed in [
        project.make("timelines/1"),
        project.make("timelines"),
        project.write("timelines/1.txt", b"one"),
        project.settle("timelines"),
        project.names("timelines").map(drop),
    ] {
        assert!(matches!(failed, Err(Failed::Kind)), "{failed:?}");
    }
    // Windows says of what lies below a file that it is not there.
    let below = project.read("timelines/1.txt");
    assert!(matches!(below, Ok(None) | Err(Failed::Kind)), "{below:?}");
    assert_eq!(names(&project, ""), ["timelines"]);
    assert!(matches!(
        Directory::open(&path.join("project/timelines"), 100),
        Err(Failed::Kind)
    ));
    Directory::open(&path.join("nowhere"), 100).expect_err("nothing");
}

/// What is read-only, or read by someone at the moment, is replaced and taken away all the same.
#[test]
fn no_one_has_to_let_go_of_a_file() {
    let (path, project) = folder("held");
    let own = path.join("project");
    for name in ["graph.txt", "canvas.txt", "scales.txt"] {
        fs::write(own.join(name), b"old").expect("a file");
        let mut rights = fs::metadata(own.join(name)).expect("a file").permissions();
        rights.set_readonly(true);
        fs::set_permissions(own.join(name), rights).expect("a file that is read-only");
    }
    let open = |name: &str| fs::File::open(own.join(name)).expect("a file");
    let readers = ["graph.txt", "canvas.txt", "scales.txt"].map(open);
    project.write("graph.txt", b"new").expect("the file anew");
    project.write("canvas.txt.mutos-new", b"new").expect("a file beside it");
    project.rename("canvas.txt.mutos-new", "canvas.txt").expect("its place");
    project.remove("scales.txt").expect("no file");
    assert_eq!(names(&project, ""), ["canvas.txt", "graph.txt"]);
    assert_eq!(project.read("graph.txt").expect("a file"), Some(b"new".to_vec()));
    assert_eq!(project.read("canvas.txt").expect("a file"), Some(b"new".to_vec()));
    // Whoever was reading goes on with what was there.
    for mut reader in readers {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).expect("the old file");
        assert_eq!(bytes, b"old");
    }
}

/// SplitMix64, by which bytes are drawn.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (*state ^ (*state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[test]
fn the_seeds_of_the_fuzz_target_stay_within_too() {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("seeds");
    for kind in ["seeds", "regressions"] {
        let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../fuzz/{kind}/paths"));
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries {
            any::paths(
                &path,
                &fs::read(entry.expect("a directory entry").path()).expect("an input"),
            );
        }
    }
}

#[test]
fn any_path_in_any_folder_stays_within() {
    let mut state = std::env::var("STATE").map_or(1, |state| state.parse().expect("a number"));
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("any");
    let mut counts = any::Counts::default();
    for _ in 0..200 {
        let bytes: Vec<u8> = (0..25).flat_map(|_| next(&mut state).to_le_bytes()).collect();
        let more = any::paths(&path, &bytes);
        counts.done += more.done;
        counts.linked += more.linked;
    }
    println!("{counts:?}");
    assert!(
        counts.done > 1000 && (counts.linked > 100 || cfg!(windows)),
        "{counts:?}"
    );
}
