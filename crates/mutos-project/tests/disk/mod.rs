// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A disk that forgets where the power fails: any of the names for which no one has waited, and any part of what files hold for
//! which no one has.

#![allow(dead_code, reason = "each file of tests takes what it needs")]

use std::collections::{BTreeMap, TryReserveError};

use mutos_project::folder::Folder;

/// Whether all disks are looked at, or a part of them: in the dev profile each takes some twenty times as long.
pub const ALL: bool = !cfg!(debug_assertions);

/// Something in a directory: a file, or another directory.
#[derive(Clone, Debug)]
enum Node {
    File {
        bytes: Vec<u8>,
        /// Whether all of it is on the medium.
        is_kept: bool,
    },
    Directory {
        /// What it has now, what the medium has of it, and what has been done since.
        now: BTreeMap<String, usize>,
        kept: BTreeMap<String, usize>,
        pending: Vec<Change>,
    },
}

impl Node {
    /// In how many ways it can come out where the power fails.
    fn ways(&self) -> usize {
        match self {
            Node::File { is_kept: true, .. } => 1,
            Node::File { .. } => 3,
            Node::Directory { pending, .. } => 1 << pending.len(),
        }
    }

    /// One of these: a file for which no one has waited has nothing, a part or all, and of the names in a directory any that
    /// have changed are as they were or as they are.
    fn way(&self, which: usize) -> Node {
        match self {
            Node::File { bytes, is_kept } => {
                let length = if *is_kept { bytes.len() } else { bytes.len() * which / 2 };
                Node::File {
                    bytes: bytes[..length].to_vec(),
                    is_kept: true,
                }
            }
            Node::Directory { kept, pending, .. } => {
                let mut names = kept.clone();
                let done = pending.iter().enumerate().filter(|(at, _)| which >> at & 1 == 1);
                done.for_each(|(_, more)| change(&mut names, more));
                Node::Directory {
                    now: names.clone(),
                    kept: names,
                    pending: vec![],
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
enum Change {
    Put(String, usize),
    Rename(String, String),
    Remove(String),
}

fn change(names: &mut BTreeMap<String, usize>, change: &Change) {
    match change {
        Change::Put(name, node) => _ = names.insert(name.clone(), *node),
        Change::Rename(from, to) => {
            if let Some(node) = names.remove(from) {
                names.insert(to.clone(), node);
            }
        }
        Change::Remove(name) => _ = names.remove(name),
    }
}

/// A disk with one folder.
#[derive(Clone, Debug)]
pub struct Disk {
    nodes: Vec<Node>,
    /// The disk after each step of what is done to it, where that is asked for.
    pub moments: Option<Vec<Disk>>,
    /// How many more things can be done before one fails.
    pub left: Option<usize>,
    /// Whether what is written anew is another file by the same name, the one before it being taken away, or the same file.
    pub is_other: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Broken;

impl From<TryReserveError> for Broken {
    fn from(_: TryReserveError) -> Self {
        Self
    }
}

impl From<std::fmt::Error> for Broken {
    fn from(_: std::fmt::Error) -> Self {
        Self
    }
}

impl Disk {
    pub fn new() -> Self {
        let nodes = vec![Node::Directory {
            now: BTreeMap::new(),
            kept: BTreeMap::new(),
            pending: vec![],
        }];
        Self {
            nodes,
            moments: None,
            left: None,
            is_other: false,
        }
    }

    /// Both kinds of disks.
    pub fn both() -> [Self; 2] {
        [false, true].map(|is_other| Self {
            is_other,
            ..Self::new()
        })
    }

    /// Something is about to be done, which may fail.
    fn begin(&mut self) -> Result<(), Broken> {
        match &mut self.left {
            Some(0) => Err(Broken),
            Some(left) => {
                *left -= 1;
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// A moment at which the power may fail.
    fn moment(&mut self) {
        if let Some(mut moments) = self.moments.take() {
            moments.push(self.clone());
            self.moments = Some(moments);
        }
    }

    fn node(&self, path: &str) -> Option<usize> {
        let mut parts = path.split('/').filter(|part| !part.is_empty());
        parts.try_fold(0, |at, part| match &self.nodes[at] {
            Node::Directory { now, .. } => now.get(part).copied(),
            Node::File { .. } => panic!("{path} leads through a file"),
        })
    }

    fn apart(path: &str) -> (&str, &str) {
        path.rsplit_once('/').unwrap_or(("", path))
    }

    fn put(&mut self, directory: &str, more: Change) {
        let at = self
            .node(directory)
            .unwrap_or_else(|| panic!("there is no {directory}"));
        let Node::Directory { now, pending, .. } = &mut self.nodes[at] else {
            panic!("{directory} is a file");
        };
        change(now, &more);
        pending.push(more);
        self.moment();
    }

    /// The disk after the power has failed now, if each thing on it comes out in the way that is chosen, of so many.
    pub fn after(&self, mut choose: impl FnMut(usize) -> usize) -> Disk {
        let nodes = self.nodes.iter().map(|node| node.way(choose(node.ways())));
        Disk {
            nodes: nodes.collect(),
            moments: None,
            left: None,
            is_other: self.is_other,
        }
    }

    /// Every disk that there can be after the power has failed now; or, of so many, each twenty-ninth, among which is the one that has
    /// only what was on the medium for certain, and the last, which has all.
    pub fn after_a_failure(&self) -> impl Iterator<Item = Disk> + '_ {
        let count: usize = self.nodes.iter().map(Node::ways).product();
        let some = (0..count).filter(move |which| ALL || which % 29 == 0 || which + 1 == count);
        some.map(|which| {
            let mut rest = which;
            self.after(|ways| {
                let way = rest % ways;
                rest /= ways;
                way
            })
        })
    }

    /// The names of the files in a directory, or of the directories.
    fn names_of(&mut self, directory: &str, are_files: bool) -> Result<Vec<String>, Broken> {
        self.begin()?;
        let Some(Node::Directory { now, .. }) = self.node(directory).map(|at| &self.nodes[at]) else {
            return Ok(vec![]);
        };
        let is_file = |at: &usize| matches!(self.nodes[*at], Node::File { .. });
        let names = now.iter().filter(|(_, at)| is_file(at) == are_files);
        Ok(names.map(|(name, _)| name.clone()).collect())
    }

    /// All files that there are, by their paths.
    pub fn files(&self) -> BTreeMap<String, Vec<u8>> {
        let mut files = BTreeMap::new();
        let mut open = vec![(String::new(), 0)];
        while let Some((path, at)) = open.pop() {
            match &self.nodes[at] {
                Node::File { bytes, .. } => _ = files.insert(path, bytes.clone()),
                Node::Directory { now, .. } => {
                    let within = |name: &String| {
                        if path.is_empty() {
                            name.clone()
                        } else {
                            format!("{path}/{name}")
                        }
                    };
                    open.extend(now.iter().map(|(name, node)| (within(name), *node)));
                }
            }
        }
        files
    }
}

impl Folder for Disk {
    type Error = Broken;

    fn read(&mut self, path: &str) -> Result<Option<Vec<u8>>, Broken> {
        self.begin()?;
        Ok(self.node(path).map(|at| match &self.nodes[at] {
            Node::File { bytes, .. } => bytes.clone(),
            Node::Directory { .. } => panic!("{path} is a directory"),
        }))
    }

    fn has(&mut self, path: &str) -> Result<bool, Broken> {
        self.begin()?;
        Ok(self.node(path).is_some())
    }

    fn names(&mut self, directory: &str) -> Result<Vec<String>, Broken> {
        self.names_of(directory, true)
    }

    fn directories(&mut self, directory: &str) -> Result<Vec<String>, Broken> {
        self.names_of(directory, false)
    }

    fn make(&mut self, directory: &str) -> Result<(), Broken> {
        self.begin()?;
        let mut within = String::new();
        for part in directory.split('/').filter(|part| !part.is_empty()) {
            let path = if within.is_empty() {
                part.to_owned()
            } else {
                format!("{within}/{part}")
            };
            if self.node(&path).is_none() {
                self.nodes.push(Node::Directory {
                    now: BTreeMap::new(),
                    kept: BTreeMap::new(),
                    pending: vec![],
                });
                self.put(&within, Change::Put(part.to_owned(), self.nodes.len() - 1));
                self.settle(&within)?;
            }
            within = path;
        }
        Ok(())
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), Broken> {
        // One that fails may have written all, and no one knows whether it is on the medium.
        let result = self.begin();
        let (directory, name) = Self::apart(path);
        if self.is_other && self.node(path).is_some() {
            self.put(directory, Change::Remove(name.to_owned()));
        }
        let at = self.node(path).unwrap_or(self.nodes.len());
        let node = |is_kept| Node::File {
            bytes: bytes.to_vec(),
            is_kept,
        };
        if at == self.nodes.len() {
            self.nodes.push(node(false));
            self.put(directory, Change::Put(name.to_owned(), at));
        } else {
            self.nodes[at] = node(false);
            self.moment();
        }
        result?;
        self.nodes[at] = node(true);
        self.moment();
        Ok(())
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), Broken> {
        self.begin()?;
        let ((directory, from), (other, to)) = (Self::apart(from), Self::apart(to));
        assert_eq!(directory, other);
        self.put(directory, Change::Rename(from.to_owned(), to.to_owned()));
        Ok(())
    }

    fn remove(&mut self, path: &str) -> Result<(), Broken> {
        self.begin()?;
        let (directory, name) = Self::apart(path);
        self.put(directory, Change::Remove(name.to_owned()));
        Ok(())
    }

    fn settle(&mut self, directory: &str) -> Result<(), Broken> {
        self.begin()?;
        let Some(at) = self.node(directory) else { return Ok(()) };
        let Node::Directory { now, kept, pending } = &mut self.nodes[at] else {
            panic!("{directory} is a file");
        };
        kept.clone_from(now);
        pending.clear();
        self.moment();
        Ok(())
    }
}
