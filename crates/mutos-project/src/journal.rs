// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The recovery journal as a file (docs/DESIGN.md §11.11): entries one after the other, each with an authentication code that
//! covers the code of the one before it. So whatever is cut off, missing, exchanged or from another journal does not match, and
//! what is read ends right before it.
//!
//! An entry has its length and its number, both as eight bytes of which the least comes first, its contents and its code. The
//! first tells of the whole project, and the others of what is done to it.

use std::collections::TryReserveError;
use std::fmt::{self, Write as _};

use mutos_graph::{Digest, Table};
use mutos_hash::HmacSha512;

use crate::document::Written;
use crate::guides::switch;
use crate::kept::{attributes, once};
use crate::manifest::{File, MANIFEST, Manifest};
use crate::values::{Named, digest};
use crate::words::{Fault, Page, Quoted, Words, text, whole};

/// The first line of a journal, which every code covers too.
const HEADING: &[u8] = b"mutos journal 1\n";
/// How many bytes a code has.
const CODE: usize = 64;
/// How many the length and the number of an entry have together.
const HEAD: usize = 16;

/// The secret by which MUTOS knows what it has written itself: 256 random bits (docs/DESIGN.md §11.8).
#[derive(Clone)]
pub struct Key(pub [u8; 32]);

/// It tells nothing of the secret.
impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(..)")
    }
}

/// What the code of an entry covers, but for its contents.
fn begun(key: &Key, before: &[u8; CODE], length: u64, number: u64) -> HmacSha512 {
    let mut code = HmacSha512::new(&key.0);
    code.update(HEADING);
    code.update(before);
    code.update(&length.to_le_bytes());
    code.update(&number.to_le_bytes());
    code
}

/// A journal that is being written: what its next entry follows.
#[derive(Clone, Debug)]
pub struct Journal {
    key: Key,
    code: [u8; CODE],
    number: u64,
}

impl Journal {
    /// One that begins, by random bits that no other one has, and the bytes with which its file begins. What an older file has
    /// left on the medium is none of its entries, whatever they told, as these bits stand in the place of a code before the first.
    #[must_use]
    pub fn begin(key: Key, own: [u8; CODE]) -> (Self, [u8; HEADING.len() + CODE]) {
        let mut bytes = [0; HEADING.len() + CODE];
        let (heading, rest) = bytes.split_at_mut(HEADING.len());
        heading.copy_from_slice(HEADING);
        rest.copy_from_slice(&own);
        let (code, number) = (own, 0);
        (Self { key, code, number }, bytes)
    }

    /// The bytes of the next entry with these contents.
    ///
    /// # Errors
    ///
    /// Where there is no memory for them. Then the next one is still the next one.
    pub fn entry(&mut self, contents: &[u8]) -> Result<Vec<u8>, TryReserveError> {
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(contents.len().saturating_add(HEAD + CODE))?;
        // No list is longer than a number of 64 bits tells.
        let length = u64::try_from(contents.len()).unwrap_or(u64::MAX);
        let mut code = begun(&self.key, &self.code, length, self.number);
        code.update(contents);
        self.code = code.finish();
        bytes.extend_from_slice(&length.to_le_bytes());
        bytes.extend_from_slice(&self.number.to_le_bytes());
        bytes.extend_from_slice(contents);
        bytes.extend_from_slice(&self.code);
        self.number += 1;
        Ok(bytes)
    }

    /// How many entries it has.
    #[must_use]
    pub const fn entries(&self) -> u64 {
        self.number
    }
}

/// What stands behind the last entry of a journal that has been read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Nothing, or room in which nothing has been written.
    Whole,
    /// Something that is no entry, as where MUTOS has ended or the power has failed while one was written.
    CutOff,
    /// The same, and behind it one that is whole: something that was there is lost.
    Broken,
}

/// The entries of a journal, from the first on, up to the first that is not whole.
#[derive(Clone, Debug)]
pub struct Entries<'a> {
    rest: &'a [u8],
    key: Option<&'a Key>,
    code: [u8; CODE],
    number: u64,
}

impl<'a> Entries<'a> {
    /// Those of a file; none where it is no journal. Without the key no one can tell whether MUTOS has written them: they are
    /// like a project that comes from someone else.
    #[must_use]
    pub fn new(bytes: &'a [u8], key: Option<&'a Key>) -> Option<Self> {
        let (code, rest) = bytes.strip_prefix(HEADING)?.split_first_chunk()?;
        Some(Self {
            rest,
            key,
            code: *code,
            number: 0,
        })
    }

    /// What stands behind those that have come, after which none came any more.
    #[must_use]
    pub fn end(&self) -> End {
        if self.rest.iter().all(|byte| *byte == 0) {
            End::Whole
        } else if self.has_later() {
            End::Broken
        } else {
            End::CutOff
        }
    }

    /// Whether an entry that has not come stands anywhere behind these. The code of the one before it, which its own one covers,
    /// stands right before it.
    fn has_later(&self) -> bool {
        // Of the next one it may be nothing but the code that is broken. What it should be, the one after it tells.
        if let Some((contents, _)) = entry(self.rest).filter(|_| number(self.rest) == Some(self.number))
            && let Some(key) = self.key
            && let Some(before) = code(key, &self.code, self.number, contents)
        {
            let after = &self.rest[HEAD + contents.len() + CODE..];
            let later = entry(after).filter(|_| number(after) == Some(self.number + 1));
            if later.is_some_and(|(contents, code)| is_whole(key, &before, self.number + 1, contents, code)) {
                return true;
            }
        }
        // Whoever puts together a file in which many places look like an entry can make this last no longer than that.
        let mut left = self.rest.len().saturating_mul(4);
        for at in CODE..self.rest.len().saturating_sub(HEAD) {
            let (before, rest) = self.rest.split_at(at);
            let (Some((contents, code)), Some(number)) = (entry(rest), number(rest)) else {
                continue;
            };
            // Texts are no numbers of entries: they would be larger than any journal has.
            if number.wrapping_sub(self.number) > u64::from(u32::MAX) {
                continue;
            }
            let Some(spent) = left.checked_sub(contents.len()) else {
                return true;
            };
            left = spent;
            let Some(before) = before.last_chunk() else { continue };
            if self.key.is_none_or(|key| is_whole(key, before, number, contents, code)) {
                return true;
            }
        }
        false
    }
}

/// The contents and the code of what may be an entry; none where it goes beyond the end.
fn entry(bytes: &[u8]) -> Option<(&[u8], &[u8; CODE])> {
    let (length, rest) = bytes.split_first_chunk()?;
    let length = usize::try_from(u64::from_le_bytes(*length)).ok()?;
    let own = rest.get(HEAD / 2..)?.get(..length.checked_add(CODE)?)?;
    own.split_last_chunk()
}

fn number(bytes: &[u8]) -> Option<u64> {
    bytes
        .get(HEAD / 2..)?
        .first_chunk()
        .map(|number| u64::from_le_bytes(*number))
}

/// The code that an entry should have; none where it is longer than any can be.
fn code(key: &Key, before: &[u8; CODE], number: u64, contents: &[u8]) -> Option<[u8; CODE]> {
    let mut code = begun(key, before, u64::try_from(contents.len()).ok()?, number);
    code.update(contents);
    Some(code.finish())
}

fn is_whole(key: &Key, before: &[u8; CODE], number: u64, contents: &[u8], code: &[u8; CODE]) -> bool {
    let Ok(length) = u64::try_from(contents.len()) else {
        return false;
    };
    let mut expected = begun(key, before, length, number);
    expected.update(contents);
    expected.verify(code)
}

impl<'a> Iterator for Entries<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        let (contents, code) = entry(self.rest).filter(|_| number(self.rest) == Some(self.number))?;
        let key = self.key;
        if !key.is_none_or(|key| is_whole(key, &self.code, self.number, contents, code)) {
            return None;
        }
        self.rest = &self.rest[HEAD + contents.len() + CODE..];
        (self.code, self.number) = (*code, self.number + 1);
        Some(contents)
    }
}

/// By what a project in a folder is known again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Imprint {
    /// Its fingerprint (docs/DESIGN.md §11.7), which any change of its files changes.
    pub fingerprint: Digest,
    /// The digest of its manifest alone, which only a save changes.
    pub manifest: Digest,
}

/// Its attributes, each with a blank before it.
impl fmt::Display for Imprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { fingerprint, manifest } = *self;
        write!(f, " fingerprint={} manifest={}", Named(fingerprint), Named(manifest))
    }
}

/// What an entry tells.
#[derive(Debug, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "a box could not tell that there is no memory for it"
)]
pub enum Entry<'a> {
    /// The whole project. It is the first entry, and no other one.
    Whole(Whole),
    /// Something that has been done, in the lines of `Document::hear`.
    Deed(&'a str),
    /// The project that a save is about to make of that in the folder.
    Saving(Imprint),
    /// The user has given up what is not saved.
    GivenUp,
}

/// A whole project, and what it was made of.
#[derive(Debug, PartialEq, Eq)]
pub struct Whole {
    /// Where its folder is, if it has one.
    pub place: Option<String>,
    /// What stood there when the journal began, as it was read or saved last.
    pub based: Option<Imprint>,
    /// What else may stand there, as no one knows whether some saves before that have come to their end.
    pub standing: Vec<Imprint>,
    /// Whether something had been done to that already.
    pub is_changed: bool,
    /// The project.
    pub manifest: Manifest,
    /// Its other files, but for those that are missing.
    pub texts: Table<File, Vec<u8>>,
}

/// What the first entry of a journal tells beside the project.
#[derive(Clone, Copy, Debug, Default)]
pub struct About<'a> {
    /// Where its folder is, if it has one.
    pub place: Option<&'a str>,
    /// What stood there when it was read or saved last.
    pub based: Option<Imprint>,
    /// What else may stand there, as no one knows whether some saves have come to their end.
    pub standing: &'a [Imprint],
    /// Whether something has been done to the project since then.
    pub is_changed: bool,
}

/// The contents of an entry with the whole project.
///
/// # Errors
///
/// Where there is no memory for them.
pub fn of_whole(now: &Written, about: &About<'_>) -> Result<Vec<u8>, fmt::Error> {
    let mut all = Page::bare();
    all.write_str(if about.is_changed { "whole changed=on" } else { "whole" })?;
    about.based.map_or(Ok(()), |project| write!(all, "{project}"))?;
    about
        .place
        .map_or(Ok(()), |place| write!(all, " place={}", Quoted(place)))?;
    all.write_str("\n")?;
    let mut standing = about.standing.iter();
    standing.try_for_each(|project| writeln!(all, "standing{project}"))?;
    let mut all = all.finish().into_bytes();
    let mut add = |path: &dyn fmt::Display, bytes: &[u8]| -> fmt::Result {
        let mut line = Page::bare();
        writeln!(line, "file {path} {}", bytes.len())?;
        for part in [line.as_str().as_bytes(), bytes] {
            all.try_reserve(part.len()).map_err(|_| fmt::Error)?;
            all.extend_from_slice(part);
        }
        Ok(())
    };
    add(&MANIFEST, now.manifest.write()?.as_bytes())?;
    for (file, bytes) in now.texts.entries() {
        add(file, bytes)?;
    }
    Ok(all)
}

/// The contents of an entry that tells of a save.
///
/// # Errors
///
/// Where there is no memory for them.
pub fn of_saving(project: Imprint) -> Result<Vec<u8>, fmt::Error> {
    let mut line = Page::bare();
    writeln!(line, "saving{project}")?;
    Ok(line.finish().into_bytes())
}

/// The contents of the entry that ends all.
pub const GIVEN_UP: &[u8] = b"given-up\n";

impl<'a> Entry<'a> {
    /// What the contents of an entry tell.
    ///
    /// # Errors
    ///
    /// Where they tell nothing that this version knows, or there is no memory for it.
    pub fn read(contents: &'a [u8]) -> Result<Self, Fault> {
        if contents == GIVEN_UP {
            return Ok(Self::GivenUp);
        }
        let (mut words, mut rest) = first_line(contents)?;
        match (words.next()?, rest) {
            ("saving", []) => project(words)?.map(Self::Saving).ok_or(Fault::Missing),
            ("saving", _) => Err(Fault::Surplus),
            ("whole", _) => {
                let (mut place, mut is_changed) = (None, None);
                let based = project_with(words, |attribute, value| match attribute {
                    "place" => once(&mut place, text(value)?),
                    "changed" => once(&mut is_changed, switch(value)?),
                    _ => Ok(false),
                })?;
                let mut standing = Vec::new();
                while !rest.is_empty() {
                    let (mut words, later) = first_line(rest)?;
                    if words.next()? != "standing" {
                        break;
                    }
                    standing.try_reserve(1)?;
                    standing.push(project(words)?.ok_or(Fault::Missing)?);
                    rest = later;
                }
                let (manifest, texts) = files(rest)?;
                Ok(Self::Whole(Whole {
                    place,
                    based,
                    standing,
                    is_changed: is_changed.unwrap_or(false),
                    manifest,
                    texts,
                }))
            }
            _ => str::from_utf8(contents).map(Self::Deed).map_err(|_| Fault::Text),
        }
    }
}

/// The words of the first line of some bytes, and what stands below it.
fn first_line(bytes: &[u8]) -> Result<(Words<'_>, &[u8]), Fault> {
    let end = bytes.iter().position(|byte| *byte == b'\n').ok_or(Fault::End)?;
    let line = str::from_utf8(&bytes[..end]).map_err(|_| Fault::Text)?;
    Ok((Words::new(line), &bytes[end + 1..]))
}

/// The project of which the attributes of a line tell, if they do.
fn project(words: Words<'_>) -> Result<Option<Imprint>, Fault> {
    project_with(words, |_, _| Ok(false))
}

fn project_with<'a>(
    words: Words<'a>,
    mut others: impl FnMut(&'a str, &'a str) -> Result<bool, Fault>,
) -> Result<Option<Imprint>, Fault> {
    let (mut fingerprint, mut manifest) = (None, None);
    let unknown = attributes(words, |attribute, value| match attribute {
        "fingerprint" => once(&mut fingerprint, digest(value)?),
        "manifest" => once(&mut manifest, digest(value)?),
        _ => others(attribute, value),
    })?;
    match (fingerprint, manifest) {
        _ if !unknown.is_empty() => Err(Fault::Surplus),
        (Some(fingerprint), Some(manifest)) => Ok(Some(Imprint { fingerprint, manifest })),
        (None, None) => Ok(None),
        _ => Err(Fault::Missing),
    }
}

/// The files of a whole project, each behind a line with its path and its length, the manifest before all others.
fn files(mut rest: &[u8]) -> Result<(Manifest, Table<File, Vec<u8>>), Fault> {
    let mut manifest = None;
    let mut texts = Vec::new();
    while !rest.is_empty() {
        let (mut words, below) = first_line(rest)?;
        if words.next()? != "file" {
            return Err(Fault::Word);
        }
        let (path, length) = (words.next()?, words.read(whole::<usize>)?);
        words.end()?;
        let (own, later) = below.split_at_checked(length).ok_or(Fault::End)?;
        rest = later;
        if manifest.is_none() {
            if path != MANIFEST {
                return Err(Fault::Missing);
            }
            let own = str::from_utf8(own).map_err(|_| Fault::Text)?;
            manifest = Some(Manifest::read(own).map_err(|wrong| wrong.what)?.file);
            continue;
        }
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(own.len())?;
        bytes.extend_from_slice(own);
        texts.try_reserve(1)?;
        texts.push((File::read(path)?, bytes));
    }
    let texts = Table::of(texts).map_err(|_| Fault::Twice)?;
    Ok((manifest.ok_or(Fault::Missing)?, texts))
}
