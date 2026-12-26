// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What a folder can hold under Windows to lead a reader elsewhere: junctions, which anyone can make, and symbolic links, for
//! which one needs a right that not every user has.

use std::fs;
use std::os::windows::fs::{symlink_dir, symlink_file};
use std::path::{Path, PathBuf};
use std::process::Command;

use mutos_sys::files::{Directory, Failed};

use super::{folder, names};

/// A folder with junctions to what lies outside and within, and with symbolic links, if they can be made.
fn linked(name: &str) -> (PathBuf, Directory, bool) {
    let (path, project) = folder(name);
    let own = path.join("project");
    fs::write(path.join("secret.txt"), b"secret").expect("a file");
    fs::create_dir(path.join("other")).expect("a directory");
    fs::write(path.join("other/secret.txt"), b"secret").expect("a file");
    fs::create_dir(own.join("states")).expect("a directory");
    fs::write(own.join("graph.txt"), b"graph").expect("a file");
    fs::write(own.join("states/one"), b"one").expect("a file");
    // The folder of the tests can have slashes in its path, which the command takes for the beginnings of switches.
    let plain = |path: PathBuf| path.components().collect::<PathBuf>();
    for (to, from) in [(path.join("other"), "media"), (own.join("states"), "canvas")] {
        let made = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([plain(own.join(from)), plain(to)])
            .output();
        let made = made.expect("the command");
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    }
    let made = symlink_file(path.join("secret.txt"), own.join("up.txt"))
        .and_then(|()| symlink_file("nowhere", own.join("nowhere.txt")))
        .and_then(|()| symlink_dir(path.join("other"), own.join("elsewhere")));
    if let Err(error) = &made {
        println!("symbolic links are not tested: {error}");
    }
    (path, project, made.is_ok())
}

/// All that lies outside, which nothing may have changed.
fn is_untouched(path: &Path) -> bool {
    let within = |directory: &str| fs::read_dir(path.join(directory)).expect("a directory").count();
    let holds = |file: &str| fs::read(path.join(file)).is_ok_and(|bytes| bytes == b"secret");
    holds("secret.txt") && holds("other/secret.txt") && (within(""), within("other")) == (3, 1)
}

#[test]
fn no_link_is_followed() {
    let (path, project, has_symbolic) = linked("links");
    let directories = if has_symbolic {
        &["media", "canvas", "elsewhere"][..]
    } else {
        &["media", "canvas"]
    };
    for directory in directories {
        for within in ["secret.txt", "one", "nothing"] {
            let own = format!("{directory}/{within}");
            for failed in [
                project.read(&own).map(drop),
                project.has(&own).map(drop),
                project.write(&own, b"mine"),
                project.remove(&own),
                project.rename(&own, &format!("{directory}/b")),
            ] {
                assert!(matches!(failed, Err(Failed::Link)), "{own}: {failed:?}");
            }
        }
        for failed in [
            project.names(directory).map(drop),
            project.directories(directory).map(drop),
            project.settle(directory),
            project.make(directory),
            project.make(&format!("{directory}/new")),
            project.read(directory).map(drop),
        ] {
            assert!(matches!(failed, Err(Failed::Link)), "{directory}: {failed:?}");
        }
    }
    let files = if has_symbolic {
        &["up.txt", "nowhere.txt"][..]
    } else {
        &[]
    };
    for file in files {
        for failed in [project.read(file).map(drop), project.has(file).map(drop)] {
            assert!(matches!(failed, Err(Failed::Link)), "{file}: {failed:?}");
        }
    }
    // Nor does one count as a file or a directory of the project.
    assert_eq!(names(&project, ""), ["graph.txt"]);
    assert_eq!(names(&project, "states"), ["one"]);
    assert_eq!(project.directories("").expect("names"), ["states"]);
    assert!(is_untouched(&path));
}

#[test]
fn a_link_is_replaced_and_not_what_it_leads_to() {
    let (path, project, true) = linked("replaced") else {
        return;
    };
    for file in ["up.txt", "nowhere.txt"] {
        project.write(file, b"mine").expect("a file in the place of the link");
        assert_eq!(project.read(file).expect("a file"), Some(b"mine".to_vec()));
    }
    assert!(is_untouched(&path));
    let (path, project, _) = linked("replaced");
    project.write("new.txt", b"mine").expect("a file");
    project.rename("new.txt", "up.txt").expect("the place of the link");
    project.remove("nowhere.txt").expect("the link alone");
    assert_eq!(project.read("up.txt").expect("a file"), Some(b"mine".to_vec()));
    assert_eq!(names(&project, ""), ["graph.txt", "up.txt"]);
    assert!(is_untouched(&path));
}

/// The folder itself is where the user says, and may lie behind a junction.
#[test]
fn the_folder_may_be_a_link() {
    let (path, _, _) = linked("chosen");
    let project = Directory::open(&path.join("project/canvas"), 100).expect("a directory");
    assert_eq!(project.read("one").expect("a file"), Some(b"one".to_vec()));
}

/// A file that has another name elsewhere keeps what it holds there.
#[test]
fn another_name_of_a_file_keeps_what_it_holds() {
    let (path, project, _) = linked("names-of-one");
    fs::hard_link(path.join("secret.txt"), path.join("project/graph.txt.mutos-new")).expect("another name");
    project.write("graph.txt.mutos-new", b"mine").expect("a file");
    project.rename("graph.txt.mutos-new", "graph.txt").expect("its place");
    assert_eq!(project.read("graph.txt").expect("a file"), Some(b"mine".to_vec()));
    assert!(is_untouched(&path));
}

/// The names that Win32 has for devices are those of files here, of which there are none.
#[test]
fn no_name_is_that_of_a_device() {
    let (_, project) = folder("devices");
    for name in ["con", "nul", "aux.txt", "com1", "prn"] {
        assert_eq!(project.read(name).expect("nothing"), None, "{name}");
        assert!(!project.has(name).expect("nothing"), "{name}");
    }
}
