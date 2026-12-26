// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What tells the things of a graph apart: numbers, and the names of ports, parameters and kinds of nodes.

use std::collections::TryReserveError;
use std::fmt;
use std::num::NonZeroU64;
use std::sync::Arc;

/// The number of a thing of a project: of a node, of a row of a mixer, of the definition of a subgraph, of a lane, a clip or
/// a note. All of these are counted together from 1 on, and a number is never given a second time, so that it always means
/// the one thing, whatever is taken away or put in beside it (docs/DESIGN.md §3.9).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Id(NonZeroU64);

impl Id {
    /// The first number that a project gives.
    pub const FIRST: Self = Self(NonZeroU64::MIN);

    /// The number, unless it is 0.
    #[must_use]
    pub fn new(number: u64) -> Option<Self> {
        NonZeroU64::new(number).map(Self)
    }

    /// The number as an integer.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0.get()
    }

    /// The number after it; none after the last one of 64 bits.
    #[must_use]
    pub fn next(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }
}

impl fmt::Debug for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// The name of a port, a parameter, a kind of node or a choice: letters and digits of ASCII, `-` and `_`, the first of which is
/// a letter, as what begins otherwise is a number in a file. Edges and files name things by it. What a screen shows of the
/// thing is another text, in the user's language.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name(Arc<String>);

/// Why a text is no name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameError {
    /// It does not begin with a letter, or has a character that names do not have.
    Characters,
    /// There is no memory for it.
    Memory(TryReserveError),
}

impl fmt::Display for NameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Characters => {
                f.write_str("a name has letters and digits of ASCII, - and _, and begins with a letter")
            }
            Self::Memory(error) => write!(f, "there is no memory for a name: {error}"),
        }
    }
}

impl std::error::Error for NameError {}

impl Name {
    /// The name of a text.
    ///
    /// # Errors
    ///
    /// Where the text is no name, or there is no memory for it.
    pub fn new(text: &str) -> Result<Self, NameError> {
        let belongs = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
        if !text.starts_with(|c: char| c.is_ascii_alphabetic()) || !text.bytes().all(belongs) {
            return Err(NameError::Characters);
        }
        let mut name = String::new();
        name.try_reserve_exact(text.len()).map_err(NameError::Memory)?;
        name.push_str(text);
        Ok(Self(Arc::new(name)))
    }

    /// The name as a text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Which port or parameter of a node: its name, and, where a node has several alike, as a mixer has one of each for every
/// row, the row's number.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Slot {
    /// The name, which those alike share.
    pub name: Name,
    /// The number of the row that it belongs to, if to any.
    pub row: Option<Id>,
}

impl From<Name> for Slot {
    fn from(name: Name) -> Self {
        Self { name, row: None }
    }
}

impl fmt::Debug for Slot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.row {
            None => write!(f, "{}", self.name),
            Some(row) => write!(f, "{}#{row}", self.name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Id, Name, NameError, Slot};

    #[test]
    fn numbers_begin_at_1_and_end() {
        assert_eq!(Id::new(0), None);
        assert_eq!(Id::new(1), Some(Id::FIRST));
        assert_eq!(Id::FIRST.next(), Id::new(2));
        assert_eq!(Id::new(u64::MAX).and_then(Id::next), None);
    }

    #[test]
    fn names_have_plain_characters() {
        for text in ["in", "low-pass_2", "a", "A", "x0"] {
            assert_eq!(Name::new(text).map(|name| name.as_str() == text), Ok(true));
        }
        for text in ["", " ", "a b", "é", "音", "a\n", "a.b", "a\0", "0", "12dB", "-a", "_a"] {
            assert_eq!(Name::new(text), Err(NameError::Characters), "{text:?}");
        }
    }

    #[test]
    fn a_slot_is_told_with_its_row() {
        let name = Name::new("level").expect("a name");
        let row = Id::new(7);
        assert_eq!(format!("{:?}", Slot::from(name.clone())), "level");
        assert_eq!(format!("{:?}", Slot { name, row }), "level#7");
    }
}
