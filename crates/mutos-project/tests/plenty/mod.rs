// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A folder whose own memory is always there, for the tests of what does without some of it.

use std::collections::{BTreeMap, TryReserveError};
use std::fmt;

use mutos_project::folder::Folder;

use super::scarce::with_all;

/// A folder whose own memory is always there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Files {
    pub files: BTreeMap<String, Vec<u8>>,
    /// Whether the texts get no names, as where the power fails once the manifest is replaced.
    pub is_cut_short: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct NoMemory;

impl From<TryReserveError> for NoMemory {
    fn from(_: TryReserveError) -> Self {
        Self
    }
}

impl From<fmt::Error> for NoMemory {
    fn from(_: fmt::Error) -> Self {
        Self
    }
}

impl Files {
    /// The names in a directory: those of its files, or of its directories.
    fn within(&self, directory: &str, are_files: bool) -> Vec<String> {
        let rest = |path: &String| match directory {
            "" => Some(path.clone()),
            _ => Some(path.strip_prefix(directory)?.strip_prefix('/')?.to_owned()),
        };
        let first = |rest: String| match rest.split_once('/') {
            Some((name, _)) => (name.to_owned(), false),
            None => (rest, true),
        };
        let mut names: Vec<_> = self.files.keys().filter_map(rest).map(first).collect();
        names.dedup();
        names.retain(|(_, is_file)| *is_file == are_files);
        names.into_iter().map(|(name, _)| name).collect()
    }
}

impl Folder for Files {
    type Error = NoMemory;

    fn read(&mut self, path: &str) -> Result<Option<Vec<u8>>, NoMemory> {
        with_all(|| Ok(self.files.get(path).cloned()))
    }

    fn has(&mut self, path: &str) -> Result<bool, NoMemory> {
        Ok(self.files.contains_key(path))
    }

    fn names(&mut self, directory: &str) -> Result<Vec<String>, NoMemory> {
        with_all(|| Ok(self.within(directory, true)))
    }

    fn directories(&mut self, directory: &str) -> Result<Vec<String>, NoMemory> {
        with_all(|| Ok(self.within(directory, false)))
    }

    fn make(&mut self, _: &str) -> Result<(), NoMemory> {
        Ok(())
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), NoMemory> {
        with_all(|| self.files.insert(path.to_owned(), bytes.to_owned()));
        Ok(())
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), NoMemory> {
        let is_text = |path: &str| {
            !["manifest.", "media/", "states/"]
                .iter()
                .any(|own| path.starts_with(own))
        };
        if self.is_cut_short && is_text(to) {
            return Err(NoMemory);
        }
        with_all(|| {
            let bytes = self.files.remove(from).unwrap_or_else(|| panic!("there is no {from}"));
            self.files.insert(to.to_owned(), bytes);
        });
        Ok(())
    }

    fn remove(&mut self, path: &str) -> Result<(), NoMemory> {
        with_all(|| self.files.remove(path));
        Ok(())
    }

    fn settle(&mut self, _: &str) -> Result<(), NoMemory> {
        Ok(())
    }
}
