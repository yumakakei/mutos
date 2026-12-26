// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Any operations by any paths in a folder in which someone else puts files, directories and links, for the tests, which draw
//! bytes, and for the fuzz target, which is given any. What each operation comes to is told beforehand, by a look at each part of
//! the path by itself. Whatever lies outside the folder stays as it is.

#![allow(dead_code, reason = "the fuzz target and the tests take what they need")]

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use mutos_sys::files::{Directory, Failed};

#[cfg(unix)]
#[path = "unix.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;

/// Bytes that are drawn. Where there are no more, all are 0.
struct Drawn<'b>(&'b [u8]);

impl Drawn<'_> {
    fn below(&mut self, limit: usize) -> usize {
        self.0.split_off_first().map_or(0, |byte| usize::from(*byte)) % limit
    }

    fn one<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.below(of.len())]
    }

    /// A path that a file of a project can have.
    fn path(&mut self) -> String {
        let parts = 1 + self.below(3);
        let parts: Vec<_> = (0..parts).map(|_| self.one(&["a", "b", "graph.txt"])).collect();
        parts.join("/")
    }

    /// Any path, which leads out of the folder here and there, or is none on some system.
    fn any_path(&mut self) -> String {
        if self.below(3) > 0 {
            return self.path();
        }
        let parts = 1 + self.below(4);
        let wrong = [
            "..",
            ".",
            "",
            "a:b",
            "a\\b",
            ".a",
            "a.",
            "a b",
            "\u{e9}",
            "a\0",
            "\n",
            "graph.txt/",
        ];
        let mut part = || {
            if self.below(2) == 0 {
                self.one(&["a", "b", "graph.txt"])
            } else {
                self.one(&wrong)
            }
        };
        let parts: Vec<_> = (0..parts).map(|_| part()).collect();
        parts.join("/")
    }

    fn bytes(&mut self) -> Vec<u8> {
        self.one(&["", "one", "another"]).as_bytes().to_vec()
    }
}

/// What stands at a path.
#[derive(Debug, PartialEq, Eq)]
enum At {
    /// It is none that a file of a project has.
    Name,
    Nothing,
    /// A link stands on the way.
    Link,
    /// Something that is no directory stands on the way.
    Kind,
    /// A link stands there itself.
    OwnLink,
    File(Vec<u8>),
    Directory,
}

fn is_path(path: &str) -> bool {
    let known = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._-";
    path.split('/').all(|part| {
        let ends = [part.chars().next(), part.chars().last()];
        ends.iter().all(|end| end.is_some_and(|end| end != '.')) && part.chars().all(|letter| known.contains(letter))
    })
}

fn at(project: &Path, path: &str) -> At {
    if !is_path(path) {
        return At::Name;
    }
    let mut own = project.to_owned();
    let last = path.split('/').count() - 1;
    for (which, part) in path.split('/').enumerate() {
        own.push(part);
        let Ok(found) = fs::symlink_metadata(&own) else {
            return At::Nothing;
        };
        match (found.is_symlink(), found.is_dir(), which == last) {
            (true, _, false) => return At::Link,
            (true, _, true) => return At::OwnLink,
            (false, true, true) => return At::Directory,
            (false, true, false) => {}
            (false, false, false) => return At::Kind,
            (false, false, true) => return At::File(fs::read(&own).expect("a file")),
        }
    }
    unreachable!("a path has a part")
}

/// The names in a directory of its files, or of its directories.
fn listed(directory: &Path, are_files: bool) -> BTreeSet<String> {
    let entries = fs::read_dir(directory)
        .expect("a directory")
        .map(|entry| entry.expect("an entry"));
    let is_wanted = |entry: &fs::DirEntry| {
        let kind = entry.file_type().expect("a kind");
        if are_files {
            kind.is_file()
        } else {
            kind.is_dir() && !kind.is_symlink()
        }
    };
    entries
        .filter(is_wanted)
        .map(|entry| entry.file_name().into_string().expect("a text"))
        .collect()
}

/// What an operation says, without what it brings.
#[derive(Debug, PartialEq, Eq)]
enum Says {
    Done,
    Name,
    Link,
    Kind,
    Missing,
    Other,
}

fn says<T>(result: &Result<T, Failed>) -> Says {
    match result {
        Ok(_) => Says::Done,
        Err(Failed::Name) => Says::Name,
        Err(Failed::Link) => Says::Link,
        Err(Failed::Kind) => Says::Kind,
        Err(Failed::System(error)) if error.kind() == ErrorKind::NotFound => Says::Missing,
        Err(_) => Says::Other,
    }
}

/// How often something has been done, and how often a link was in the way.
#[derive(Debug, Default)]
pub struct Counts {
    pub done: usize,
    pub linked: usize,
}

/// The folder, and what lies outside.
struct Ground {
    path: PathBuf,
    project: PathBuf,
    own: Directory,
    has_links: bool,
}

impl Ground {
    fn new(path: &Path) -> Self {
        if path.exists() {
            fs::remove_dir_all(path).expect("what an earlier run has left");
        }
        let project = path.join("project");
        fs::create_dir_all(&project).expect("a folder");
        fs::create_dir(path.join("other")).expect("a directory");
        for file in ["secret.txt", "other/secret.txt"] {
            fs::write(path.join(file), b"secret").expect("a file");
        }
        let own = Directory::open(&project, 1000).expect("the folder");
        let has_links = system::link(&path.join("secret.txt"), &path.join("link"), false);
        if has_links {
            fs::remove_file(path.join("link")).expect("a link");
        }
        Self {
            path: path.to_owned(),
            project,
            own,
            has_links,
        }
    }

    fn is_untouched(&self) -> bool {
        let holds = |file: &str| fs::read(self.path.join(file)).is_ok_and(|bytes| bytes == b"secret");
        let count = |directory: &str| fs::read_dir(self.path.join(directory)).expect("a directory").count();
        holds("secret.txt") && holds("other/secret.txt") && (count(""), count("other")) == (3, 1)
    }

    /// Someone else puts something into the folder, or takes it away, where that can be done.
    fn someone_changes(&self, drawn: &mut Drawn<'_>) {
        let path = self.project.join(drawn.path());
        // Only where the way to it leads over no link, as this one is not to change anything outside either.
        let above = path.parent().expect("the folder");
        if fs::canonicalize(above).ok()
            != fs::canonicalize(&self.project)
                .ok()
                .map(|own| own.join(above.strip_prefix(&self.project).expect("a path below it")))
        {
            return;
        }
        let is_link = fs::symlink_metadata(&path).is_ok_and(|found| found.is_symlink());
        let gone = if is_link || !path.is_dir() {
            fs::remove_file(&path)
        } else {
            fs::remove_dir_all(&path)
        };
        // A link to a directory is a directory on Windows.
        if gone.is_err() && is_link {
            _ = fs::remove_dir(&path);
        }
        _ = match drawn.below(7) {
            0 => Ok(()),
            1 | 2 => fs::create_dir(&path),
            3 => fs::write(&path, drawn.bytes()),
            4 => fs::hard_link(self.path.join("secret.txt"), &path),
            which if self.has_links => {
                let ends = ["../secret.txt", "../other", "graph.txt", "a", ".", "..", "nowhere"];
                let to = drawn.one(&ends);
                let to = if which == 5 {
                    PathBuf::from(to)
                } else {
                    self.project.join(to)
                };
                system::link(&to, &path, matches!(drawn.below(2), 0));
                Ok(())
            }
            _ => Ok(()),
        };
    }

    /// Reads by a path, in every way.
    fn looks(&self, path: &str) -> Says {
        let there = at(&self.project, path);
        let (read, has) = (self.own.read(path), self.own.has(path));
        let expected = match &there {
            At::Name => Says::Name,
            At::Link | At::OwnLink => Says::Link,
            At::Kind | At::Directory => Says::Kind,
            At::Nothing | At::File(_) => Says::Done,
        };
        for said in [says(&read), says(&has)] {
            assert!(is_as(&said, &expected), "{path:?}: {there:?}, {read:?}, {has:?}");
        }
        // Whatever is said, nothing is read but what stands there itself.
        let bytes = if let At::File(bytes) = &there {
            Some(bytes)
        } else {
            None
        };
        assert_eq!(read.ok().flatten().as_ref(), bytes, "{path:?}: {there:?}");
        assert_eq!(has.unwrap_or(false), bytes.is_some(), "{path:?}: {there:?}");
        let there = if path.is_empty() { At::Directory } else { there };
        let expected = match there {
            At::Name => Says::Name,
            At::Link | At::OwnLink => Says::Link,
            At::Kind | At::File(_) => Says::Kind,
            At::Nothing | At::Directory => Says::Done,
        };
        for (are_files, names) in [(true, self.own.names(path)), (false, self.own.directories(path))] {
            assert!(is_as(&says(&names), &expected), "{path:?}: {there:?}, {names:?}");
            if let (Ok(names), At::Directory) = (names, &there) {
                let count = names.len();
                let names: BTreeSet<_> = names.into_iter().collect();
                assert_eq!(
                    (names.len(), &names),
                    (count, &listed(&self.project.join(path), are_files)),
                    "{path:?}"
                );
            }
        }
        assert!(is_as(&says(&self.own.settle(path)), &expected), "{path:?}: {there:?}");
        // The folder itself is open already.
        if !path.is_empty() {
            let below = self.own.directory(path);
            assert!(is_as(&says(&below), &expected), "{path:?}: {there:?}, {below:?}");
            assert_eq!(
                below.is_ok_and(|below| below.is_some()),
                there == At::Directory,
                "{path:?}"
            );
        }
        expected
    }

    /// Takes a lock, or waits for a file, and tells what came of it.
    fn holds(&self, path: &str, is_lock: bool) -> Says {
        let there = at(&self.project, path);
        let expected = match &there {
            At::Name => Says::Name,
            At::Link | At::OwnLink => Says::Link,
            At::Kind | At::Directory => Says::Kind,
            At::Nothing | At::File(_) => Says::Done,
        };
        if is_lock {
            let above = path.rsplit_once('/').map_or("", |(above, _)| above);
            let has_place = above.is_empty() || at(&self.project, above) == At::Directory;
            let lock = self.own.lock(path);
            let said = says(&lock);
            if there == At::Nothing && !has_place {
                assert_eq!(said, Says::Missing, "{path:?}");
                return said;
            }
            assert!(is_as(&said, &expected), "{path:?}: {there:?}, {lock:?}");
            if let Ok(lock) = lock {
                assert!(lock.is_some(), "{path:?}: no one else has it");
                assert!(self.own.lock(path).is_ok_and(|again| again.is_none()), "{path:?}");
                // On Windows no one else can read it before that.
                drop(lock);
                // What the file holds is as it was, though now it is there.
                let there = if let At::File(bytes) = there { bytes } else { vec![] };
                assert_eq!(at(&self.project, path), At::File(there), "{path:?}");
            }
        } else {
            let settling = self.own.settling(path);
            assert!(is_as(&says(&settling), &expected), "{path:?}: {there:?}, {settling:?}");
            let settling = settling.ok().flatten();
            assert_eq!(settling.is_some(), matches!(there, At::File(_)), "{path:?}");
            settling
                .map_or(Ok(()), mutos_sys::files::Settling::wait)
                .expect("a file on the medium");
        }
        expected
    }

    /// Takes a directory away, which only comes to something where it is empty.
    fn takes_directory_away(&self, path: &str, there: &At, within: Says) -> Says {
        let is_empty = || {
            let mut within = fs::read_dir(self.project.join(path)).expect("a directory");
            within.next().is_none()
        };
        let is_gone = *there == At::Directory && is_empty();
        let said = says(&self.own.remove_directory(path));
        match there {
            At::Directory if is_gone => {
                assert_eq!(said, Says::Done, "{path:?}");
                assert_eq!(at(&self.project, path), At::Nothing, "{path:?}");
            }
            At::Directory | At::File(_) | At::OwnLink => {
                assert_ne!(said, Says::Done, "{path:?}: {there:?}");
                assert_eq!(at(&self.project, path), *there, "{path:?}");
            }
            _ => {
                let within = if within == Says::Missing { Says::Done } else { within };
                assert!(is_as(&said, &within), "{path:?}: {said:?}, not {within:?}");
            }
        }
        said
    }

    /// Changes something by a path, and tells what came of it.
    fn changes(&self, path: &str, drawn: &mut Drawn<'_>) -> Says {
        let there = at(&self.project, path);
        let above = path.rsplit_once('/').map_or("", |(above, _)| above);
        // What the directory says in which something is to be done.
        let within = match at(&self.project, above) {
            _ if there == At::Name => Says::Name,
            At::Directory | At::Name => Says::Done,
            At::Nothing => Says::Missing,
            At::Link | At::OwnLink => Says::Link,
            At::Kind | At::File(_) => Says::Kind,
        };
        let is_directory = there == At::Directory;
        match drawn.below(6) {
            which @ (0 | 4) => {
                let mut bytes = drawn.bytes();
                let said = if which == 0 {
                    says(&self.own.write(path, &bytes))
                } else {
                    // The same in two parts.
                    let more = drawn.bytes();
                    let grown = self.own.grow(path, 1 << (4 * drawn.below(5))).and_then(|mut file| {
                        file.add(&bytes)?;
                        file.add(&more)
                    });
                    bytes.extend(&more);
                    says(&grown)
                };
                if is_directory {
                    assert_ne!(said, Says::Done, "{path:?}");
                } else {
                    // A link to a directory is a directory on Windows, and is not taken away.
                    let is_fine = is_as(&said, &within) || cfg!(windows) && there == At::OwnLink;
                    assert!(is_fine, "{path:?}: {said:?}, not {within:?}");
                    let is_written = at(&self.project, path) == At::File(bytes);
                    assert!(said != Says::Done || is_written, "{path:?}");
                }
                said
            }
            1 => {
                let said = says(&self.own.remove(path));
                let within = if within == Says::Missing { Says::Done } else { within };
                if is_directory {
                    assert_ne!(said, Says::Done, "{path:?}");
                } else if there != At::OwnLink || !cfg!(windows) {
                    assert!(is_as(&said, &within), "{path:?}: {said:?}, not {within:?}");
                    let is_there = matches!(at(&self.project, path), At::File(_) | At::OwnLink);
                    assert!(said != Says::Done || !is_there, "{path:?}");
                }
                said
            }
            5 => self.takes_directory_away(path, &there, within),
            2 => {
                let to = drawn.one(&["a", "b", "graph.txt", "a/b", ".."]);
                let to = if drawn.below(4) == 0 || above.is_empty() {
                    to.to_owned()
                } else {
                    format!("{above}/{to}")
                };
                let is_beside = is_path(&to) && to.rsplit_once('/').map_or("", |(above, _)| above) == above;
                let target = at(&self.project, &to);
                let said = says(&self.own.rename(path, &to));
                match (&there, is_beside) {
                    (At::Name, _) | (_, false) => assert_eq!(said, Says::Name, "{path:?} to {to:?}"),
                    // Directories are given no names here, though a system may do so.
                    (At::Directory, _) => {}
                    (At::Nothing, _) if within == Says::Done => assert_eq!(said, Says::Missing, "{path:?} to {to:?}"),
                    _ if within != Says::Done => assert!(is_as(&said, &within), "{path:?} to {to:?}: {said:?}"),
                    _ if target == At::Directory => assert_ne!(said, Says::Done, "{path:?} to {to:?}"),
                    _ => {
                        assert!(
                            said == Says::Done || cfg!(windows) && (there == At::OwnLink || target == At::OwnLink),
                            "{path:?} to {to:?}: {said:?}"
                        );
                        // Of two names of one file, POSIX leaves both.
                        let is_gone = path == to || at(&self.project, path) == At::Nothing || target == there;
                        let is_moved = at(&self.project, &to) == there && is_gone;
                        assert!(is_moved || said != Says::Done, "{path:?} to {to:?}");
                    }
                }
                said
            }
            _ => {
                let said = says(&self.own.make(path));
                let expected = match &there {
                    _ if path.is_empty() => Says::Done,
                    At::Name => Says::Name,
                    At::Link | At::OwnLink => Says::Link,
                    At::Kind | At::File(_) => Says::Kind,
                    At::Nothing | At::Directory => Says::Done,
                };
                assert!(is_as(&said, &expected), "{path:?}: {said:?}, not {expected:?}");
                assert!(said != Says::Done || path.is_empty() || at(&self.project, path) == At::Directory);
                said
            }
        }
    }
}

/// Whether it says what was to be expected. Of a link, and of what lies below a file, Windows says one thing or another, by what kind
/// of link it is and where it stands. What matters is that nothing comes of it, which is looked at apart.
fn is_as(said: &Says, expected: &Says) -> bool {
    said == expected || cfg!(windows) && matches!(expected, Says::Link | Says::Kind)
}

/// Does in a folder at this path, which is made anew, what the bytes tell.
pub fn paths(path: &Path, bytes: &[u8]) -> Counts {
    let mut drawn = Drawn(bytes);
    let ground = Ground::new(path);
    let mut counts = Counts::default();
    while !drawn.0.is_empty() {
        let own = |drawn: &mut Drawn<'_>| drawn.any_path();
        let said = match drawn.below(10) {
            0..5 => {
                ground.someone_changes(&mut drawn);
                continue;
            }
            5 | 6 => ground.looks(&own(&mut drawn)),
            which @ (7 | 8) => ground.holds(&own(&mut drawn), which == 7),
            _ => {
                let path = own(&mut drawn);
                ground.changes(&path, &mut drawn)
            }
        };
        assert!(ground.is_untouched(), "something outside has changed");
        counts.done += usize::from(said == Says::Done);
        counts.linked += usize::from(said == Says::Link);
    }
    counts
}
