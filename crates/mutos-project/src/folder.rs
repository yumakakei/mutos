// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A project as a folder (docs/DESIGN.md §11.5): how it is read, and how it is saved so that whatever moment the power fails
//! at, it is whole as it was before or as it is after, and never a mixture.
//!
//! The files have names that do not change, and several of them cannot be replaced at once. So each that changes is written
//! beside the one that it replaces, with `.mutos-new` behind its name. Then the manifest is replaced, which is done at once, and
//! only then the others take their names. Where that is cut short, a file that the manifest does not know stands beside one with
//! `.mutos-new` that it does know: that one is what counts, and whoever opens the project goes on where the save ended.
//!
//! What a user puts into the folder stays, and what someone changes in a file while MUTOS has the project open is not written
//! over, unless the user gives it up, file by file.

use std::borrow::Cow;
use std::collections::TryReserveError;
use std::fmt::{self, Write as _};

use mutos_graph::{Digest, Table};
use mutos_hash::sha512;
use mutos_sys::files::{Directory, Failed};
use mutos_timeline::Medium;

use crate::document::{Fingerprint, Written};
use crate::journal::Imprint;
use crate::kept::{Notice, Read};
use crate::manifest::{File, MANIFEST, Manifest};
use crate::values::Named;
use crate::words::{Fault, Wrong};

/// Where the files of a project lie: a folder of a system, whose names are looked up without following a link, or that of a
/// test. A path has `/` between its parts and leads down from the project.
pub trait Folder {
    /// Why something could not be done. Both that it can be made of tell that there is no memory, for a list or for a text.
    type Error: From<TryReserveError> + From<fmt::Error>;

    /// What a file holds; none where there is no such file.
    ///
    /// # Errors
    ///
    /// Where there is one that cannot be read.
    fn read(&mut self, path: &str) -> Result<Option<Vec<u8>>, Self::Error>;

    /// Whether there is a file, without a look at what it holds.
    ///
    /// # Errors
    ///
    /// Where that cannot be told.
    fn has(&mut self, path: &str) -> Result<bool, Self::Error>;

    /// The names of the files in a directory, in any order; none where there is no such directory.
    ///
    /// # Errors
    ///
    /// Where they cannot be told.
    fn names(&mut self, directory: &str) -> Result<Vec<String>, Self::Error>;

    /// The names of the directories in a directory, likewise.
    ///
    /// # Errors
    ///
    /// Where they cannot be told.
    fn directories(&mut self, directory: &str) -> Result<Vec<String>, Self::Error>;

    /// Makes a directory and those in which it lies, unless they are there, and waits until they are on the medium.
    ///
    /// # Errors
    ///
    /// Where it cannot be made.
    fn make(&mut self, directory: &str) -> Result<(), Self::Error>;

    /// Writes a file anew, and waits until all that it holds is on the medium, though its name may not be there yet.
    ///
    /// # Errors
    ///
    /// Where that fails.
    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), Self::Error>;

    /// Gives a file another name in the same directory, at once in the place of a file that has it.
    ///
    /// # Errors
    ///
    /// Where that fails.
    fn rename(&mut self, from: &str, to: &str) -> Result<(), Self::Error>;

    /// Takes a file away, if it is there.
    ///
    /// # Errors
    ///
    /// Where that fails.
    fn remove(&mut self, path: &str) -> Result<(), Self::Error>;

    /// Waits until the names in a directory are on the medium as they are now, if there is such a directory.
    ///
    /// # Errors
    ///
    /// Where that fails.
    fn settle(&mut self, directory: &str) -> Result<(), Self::Error>;
}

/// One of the system, in which no link is followed and nothing but regular files is read (docs/DESIGN.md §11.13).
impl Folder for Directory {
    type Error = Failed;

    fn read(&mut self, path: &str) -> Result<Option<Vec<u8>>, Failed> {
        Self::read(self, path)
    }

    fn has(&mut self, path: &str) -> Result<bool, Failed> {
        Self::has(self, path)
    }

    fn names(&mut self, directory: &str) -> Result<Vec<String>, Failed> {
        Self::names(self, directory)
    }

    fn directories(&mut self, directory: &str) -> Result<Vec<String>, Failed> {
        Self::directories(self, directory)
    }

    fn make(&mut self, directory: &str) -> Result<(), Failed> {
        Self::make(self, directory)
    }

    fn write(&mut self, path: &str, bytes: &[u8]) -> Result<(), Failed> {
        Self::write(self, path, bytes)
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), Failed> {
        Self::rename(self, from, to)
    }

    fn remove(&mut self, path: &str) -> Result<(), Failed> {
        Self::remove(self, path)
    }

    fn settle(&mut self, directory: &str) -> Result<(), Failed> {
        Self::settle(self, directory)
    }
}

/// The manifest of the save before the last.
const OLD: &str = "manifest.old.txt";
/// What stands behind the name of a file that is to take the place of the one without it. It tells whose it is, so that no
/// copy that a user makes has it.
const NEW: &str = ".mutos-new";

/// A project that is read from a folder.
#[derive(Debug, PartialEq, Eq)]
pub struct Opened {
    /// What it consists of.
    pub manifest: Manifest,
    /// What of the manifest is not understood.
    pub notices: Vec<Notice>,
    /// The manifest of the save before the last, if there is one that can be read.
    pub old: Option<Manifest>,
    /// Its texts, each with whether it is the one that was saved.
    pub texts: Table<File, (Vec<u8>, State)>,
    /// Those that are not there.
    pub missing: Vec<File>,
    /// Whether the manifest is not whole, so that the one before it stands for it.
    pub is_from_old: bool,
}

/// How a text stands to what was saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// It is what was saved.
    Saved,
    /// So it is, but has not taken its name yet: [`finish`] gives it that.
    New,
    /// Something else than MUTOS has changed it since.
    Changed,
    /// So it has, before what was saved took its name, which it holds still. This is what was saved.
    Beside,
}

/// Why a project cannot be read.
#[derive(Debug, PartialEq, Eq)]
pub enum Unopened<E> {
    /// The folder has no manifest: it is no project.
    None,
    /// Neither the manifest nor the one before it is whole.
    Manifest(Wrong),
    /// Something cannot be read.
    Failed(E),
}

/// What a folder had when a project was read from it or saved in it last.
#[derive(Clone, Copy, Debug)]
pub enum Last<'a> {
    /// No project, which is new there.
    Nothing,
    /// This manifest.
    Manifest(&'a Manifest),
    /// One that was not whole, in whose place this one before it was read ([`Opened::is_from_old`]).
    Broken(&'a Manifest),
}

/// Why a project is not saved.
#[derive(Debug, PartialEq, Eq)]
pub enum Unsaved<E> {
    /// The folder has another manifest than the one that was read or saved last. Nothing has been written.
    Another,
    /// Something else than MUTOS has changed these since it read them. Nothing has been written.
    Changed(Vec<File>),
    /// The text of this one is not given, or is another one than the manifest tells of. The project is still as it was before.
    Unfit(File),
    /// The medium or state of this digest is not in the folder, and cannot be had. The project is still as it was before.
    Medium(Digest),
    /// It failed. The project is still as it was before.
    Failed(E),
    /// It failed where the manifest was replaced. Which of the two is on the medium is not known, though either is whole.
    Unsure(E),
}

/// What became of a save.
#[derive(Debug, PartialEq, Eq)]
pub enum Saved<E> {
    /// All is in its place.
    Whole,
    /// The project is saved, but not all files have their names yet: [`finish`] goes on, or the next one who opens it.
    Unfinished(E),
}

/// Where the media and states of a project are that its folder does not have yet.
pub trait Media {
    /// Whether one of this digest is here.
    ///
    /// # Errors
    ///
    /// Where there is no memory to tell.
    fn has(&mut self, own: Digest) -> Result<bool, fmt::Error>;

    /// What one of those holds; none where it cannot be had after all, for which nothing is saved.
    ///
    /// # Errors
    ///
    /// Where there is no memory for it.
    fn read(&mut self, own: Digest) -> Result<Option<Cow<'_, [u8]>>, fmt::Error>;

    /// Whether the project is saved without one that is neither here nor in the folder.
    fn does_without(&self, own: Digest) -> bool;
}

/// These alone. What is not among them and not in the folder is missing there.
struct Given<'a>(&'a [(Digest, &'a [u8])]);

impl Media for Given<'_> {
    fn has(&mut self, own: Digest) -> Result<bool, fmt::Error> {
        Ok(self.0.iter().any(|(given, _)| *given == own))
    }

    fn read(&mut self, own: Digest) -> Result<Option<Cow<'_, [u8]>>, fmt::Error> {
        let given = self.0.iter().find(|(given, _)| *given == own);
        Ok(given.map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn does_without(&self, _: Digest) -> bool {
        true
    }
}

/// The directory of a path, and nothing for what lies in the project itself.
fn directory(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(directory, _)| directory)
}

/// A path as a text, with something behind it.
fn path(of: impl fmt::Display, end: &str) -> Result<String, TryReserveError> {
    // The names of a project are short, but how short, the paths of files that are not known tell.
    let mut length = Length(0);
    _ = write!(length, "{of}{end}");
    let mut path = String::new();
    path.try_reserve_exact(length.0)?;
    _ = write!(path, "{of}{end}");
    Ok(path)
}

struct Length(usize);

impl fmt::Write for Length {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0 = self.0.saturating_add(text.len());
        Ok(())
    }
}

/// The path of a medium: its digest and the ending of what it was found to be.
fn medium_path(digest: Digest, medium: &Medium) -> Result<String, TryReserveError> {
    path(format_args!("media/{}.{}", Named(digest), medium.format), "")
}

pub(crate) fn state_path(digest: Digest) -> Result<String, TryReserveError> {
    path(format_args!("states/{}", Named(digest)), "")
}

fn is_whole(bytes: &[u8], digest: Digest) -> bool {
    sha512(bytes) == digest.0
}

/// The path of a medium of a project, or of a state.
fn path_of(manifest: &Manifest, own: Digest) -> Result<String, TryReserveError> {
    match manifest.media.get(&own) {
        Some(medium) => medium_path(own, medium),
        None => state_path(own),
    }
}

/// A medium or a state of a project in a folder where that has been; none where it is not there, or is not what its name tells.
///
/// # Errors
///
/// Where it cannot be read.
pub fn medium<F: Folder>(folder: &mut F, manifest: &Manifest, own: Digest) -> Result<Option<Vec<u8>>, F::Error> {
    let found = folder.read(&path_of(manifest, own)?)?;
    Ok(found.filter(|bytes| is_whole(bytes, own)))
}

/// A manifest of a folder, or what is wrong with it; none where there is no such file.
fn manifest<F: Folder>(folder: &mut F, name: &str) -> Result<Option<Result<Manifest, Wrong>>, F::Error> {
    let read = read_manifest(folder, name)?;
    Ok(read.map(|read| read.map(|read| read.file)))
}

/// The same, with what of it is not understood.
fn read_manifest<F: Folder>(folder: &mut F, name: &str) -> Result<Option<Result<Read<Manifest>, Wrong>>, F::Error> {
    let Some(bytes) = folder.read(name)? else {
        return Ok(None);
    };
    // What is no text has no last line that would prove it.
    let text = str::from_utf8(&bytes).unwrap_or_default();
    match Manifest::read(text) {
        // It may be whole all the same, and no other one stands for it.
        Err(Wrong {
            what: Fault::Memory, ..
        }) => Err(fmt::Error.into()),
        read => Ok(Some(read)),
    }
}

/// The file of a project that has this path, if one can have it.
fn file_at(path: &str) -> Result<Option<File>, fmt::Error> {
    match File::read(path) {
        Ok(file) => Ok(Some(file)),
        Err(Fault::Memory) => Err(fmt::Error),
        Err(_) => Ok(None),
    }
}

/// Reads a project: its manifest, and its texts. It writes nothing.
///
/// # Errors
///
/// Where there is no project, or it cannot be read.
pub fn open<F: Folder>(folder: &mut F) -> Result<Opened, Unopened<F::Error>> {
    let mut manifest = |name| read_manifest(folder, name).map_err(Unopened::Failed);
    let old = manifest(OLD)?.and_then(Result::ok);
    let (read, is_from_old, old) = match (manifest(MANIFEST)?, old) {
        (Some(Ok(read)), old) => (read, false, old.map(|old| old.file)),
        (_, Some(old)) => (old, true, None),
        (Some(Err(wrong)), None) => return Err(Unopened::Manifest(wrong)),
        (None, None) => return Err(Unopened::None),
    };
    let Read {
        file: manifest,
        notices,
    } = read;
    let mut texts = Vec::new();
    let mut missing = Vec::new();
    let mut read = || -> Result<(), F::Error> {
        for (file, digest) in manifest.files.entries() {
            let own = folder.read(&path(file, "")?)?;
            let is_saved = |bytes: &Vec<u8>| is_whole(bytes, *digest);
            let found = match own {
                Some(own) if is_saved(&own) => Some((own, State::Saved)),
                own => {
                    let new = folder.read(&path(file, NEW)?)?.filter(is_saved);
                    let before = old.as_ref().and_then(|old| old.files.get(file));
                    let is_as_before = |own: &Vec<u8>| before.is_some_and(|before| is_whole(own, *before));
                    match (new, own) {
                        (Some(new), own) if own.as_ref().is_none_or(is_as_before) => Some((new, State::New)),
                        (Some(new), _) => Some((new, State::Beside)),
                        (None, own) => own.map(|own| (own, State::Changed)),
                    }
                }
            };
            texts.try_reserve(1)?;
            missing.try_reserve(1)?;
            match found {
                Some(found) => texts.push((file.copied()?, found)),
                None => missing.push(file.copied()?),
            }
        }
        Ok(())
    };
    read().map_err(Unopened::Failed)?;
    Ok(Opened {
        // The files of a manifest are those of a table already.
        texts: Table::of(texts).unwrap_or_default(),
        manifest,
        notices,
        old,
        missing,
        is_from_old,
    })
}

/// By what the project that was read from a folder is known again. That is made of what stands there, whatever the manifest tells
/// of it. Only a state that is missing counts as if it were there, as nothing but what its name tells can ever come there.
///
/// It waits until the manifest is on the medium by its name. A save may have been cut short right before that, and whoever goes by
/// what stands there would build upon a project that is gone where the power fails.
///
/// # Errors
///
/// Where something cannot be read.
pub fn imprint<F: Folder>(folder: &mut F, opened: &Opened) -> Result<Imprint, F::Error> {
    folder.settle("")?;
    let manifest = folder.read(MANIFEST)?.unwrap_or_default();
    let manifest = Digest(sha512(&manifest));
    let mut all = Fingerprint::default();
    all.add(MANIFEST, manifest)?;
    for (file, (bytes, _)) in opened.texts.entries() {
        all.add(file, Digest(sha512(bytes)))?;
    }
    for (state, ()) in opened.manifest.states.entries() {
        let path = state_path(*state)?;
        let own = folder.read(&path)?.map_or(*state, |bytes| Digest(sha512(&bytes)));
        all.add(path, own)?;
    }
    let fingerprint = all.finish()?;
    Ok(Imprint { fingerprint, manifest })
}

/// Goes on with a save that has replaced the manifest, and clears away what one has left that has not: gives the texts that are
/// new their names, and takes away those that the project has no more, and all others with `.mutos-new` behind a name of a project.
/// What something else has changed in the meantime stays, with what was saved beside it.
///
/// No one waits for the names that it gives: where the power fails, some files have the others again, and it is as before.
///
/// # Errors
///
/// Where something fails. The project is whole as it is saved all the same, and this can be called again.
pub fn finish<F: Folder>(folder: &mut F, now: &Manifest, old: Option<&Manifest>) -> Result<(), F::Error> {
    go_on(folder, now, old, &[])
}

/// The same, where some files are written over though something else has changed them.
fn go_on<F: Folder>(folder: &mut F, now: &Manifest, old: Option<&Manifest>, over: &[File]) -> Result<(), F::Error> {
    let mut is_settled = false;
    let mut directories = directories([Some(now), old])?;
    // A save that has not come to its end may have begun a timeline of which no manifest tells.
    for name in folder.directories("timelines")? {
        if let Some(guides @ File::Guides(_)) = file_at(&path(format_args!("timelines/{name}/guides.txt"), "")?)? {
            add_directories_of(&guides, &mut directories)?;
        }
    }
    for directory in directories {
        for name in folder.names(&directory)? {
            let between = if directory.is_empty() { "" } else { "/" };
            let own = path(format_args!("{directory}{between}{name}"), "")?;
            let Some(change) = left(folder, &own, now, old, over)? else {
                continue;
            };
            // The manifest that is read may not be on the medium yet, where a save has failed to wait for it. Nothing goes by it
            // before it is.
            if !is_settled {
                folder.settle("")?;
                is_settled = true;
            }
            match change {
                Change::Name(name) => folder.rename(&own, name),
                Change::Away => folder.remove(&own),
            }?;
        }
    }
    Ok(())
}

/// What is to be done with a file.
enum Change<'a> {
    /// It gets this name.
    Name(&'a str),
    Away,
}

/// Where the files of these projects lie.
fn directories<const N: usize>(manifests: [Option<&Manifest>; N]) -> Result<Vec<String>, TryReserveError> {
    let mut directories = Vec::new();
    for directory in ["", "media", "states"] {
        push(&mut directories, path(directory, "")?)?;
    }
    for (file, _) in manifests
        .into_iter()
        .flatten()
        .flat_map(|manifest| manifest.files.entries())
    {
        add_directories_of(file, &mut directories)?;
    }
    Ok(directories)
}

/// Adds the directories in which a file lies, and with the guides of a timeline that of its lanes, though it may have none now.
fn add_directories_of(file: &File, directories: &mut Vec<String>) -> Result<(), TryReserveError> {
    let own = path(file, "")?;
    let lanes = match file {
        File::Guides(_) => path(directory(&own), "/lanes")?,
        _ => String::new(),
    };
    for directory in [directory(&own), &lanes] {
        // And those in which it lies, each of which has the name of the next.
        for (at, _) in directory.match_indices('/').chain([(directory.len(), "")]) {
            if !directories.iter().any(|known| *known == directory[..at]) {
                push(directories, path(&directory[..at], "")?)?;
            }
        }
    }
    Ok(())
}

fn push<T>(list: &mut Vec<T>, item: T) -> Result<(), TryReserveError> {
    list.try_reserve(1)?;
    list.push(item);
    Ok(())
}

/// What a save has left to be done with a file, if anything.
fn left<'a, F: Folder>(
    folder: &mut F,
    own: &'a str,
    now: &Manifest,
    old: Option<&Manifest>,
    over: &[File],
) -> Result<Option<Change<'a>>, F::Error> {
    let known =
        |manifest: Option<&Manifest>, file: &File| manifest.and_then(|manifest| manifest.files.get(file)).copied();
    let Some(name) = own.strip_suffix(NEW) else {
        // One that the project has no more, as it was when it still had it.
        let Some(file) = file_at(own)? else { return Ok(None) };
        let Some(digest) = known(old, &file).filter(|_| known(Some(now), &file).is_none()) else {
            return Ok(None);
        };
        let is_as_before = folder.read(own)?.is_some_and(|bytes| is_whole(&bytes, digest));
        return Ok((is_as_before || over.contains(&file)).then_some(Change::Away));
    };
    let file = file_at(name)?;
    if let Some((file, digest)) = file.as_ref().and_then(|file| Some((file, known(Some(now), file)?)))
        && folder.read(own)?.is_some_and(|bytes| is_whole(&bytes, digest))
    {
        let before = known(old, file);
        return Ok(match folder.read(name)? {
            // It is there already, and was written before this one.
            Some(bytes) if is_whole(&bytes, digest) => Some(Change::Away),
            Some(bytes) if !over.contains(file) && !before.is_some_and(|before| is_whole(&bytes, before)) => None,
            _ => Some(Change::Name(name)),
        });
    }
    // Of a save that did not come to its end. No one else has files of such names in a project.
    let is_other =
        [MANIFEST, OLD].contains(&name) || name.starts_with("media/sha512-") || name.starts_with("states/sha512-");
    Ok((file.is_some() || is_other).then_some(Change::Away))
}

/// Saves a project: `now`, and those media and states that the folder does not have yet.
///
/// Where something else has changed files in the meantime, the user decides of each. What the user wants to have is read into
/// the project before it is saved. What the user gives up is told by `over`, and is written over.
///
/// # Errors
///
/// Where something else has changed a file that would be replaced, where a text does not fit `now`, or where something fails.
pub fn save<F: Folder>(
    folder: &mut F,
    last: Last<'_>,
    now: &Written,
    others: &[(Digest, &[u8])],
    over: &[File],
) -> Result<Saved<F::Error>, Unsaved<F::Error>> {
    save_from(folder, last, now, &mut Given(others), over)
}

/// The same, with media and states that are read one after the other, and only those that the folder does not have.
///
/// # Errors
///
/// Likewise, and where one of them is neither in the folder nor to be had.
pub fn save_from<F: Folder, M: Media>(
    folder: &mut F,
    last: Last<'_>,
    now: &Written,
    media: &mut M,
    over: &[File],
) -> Result<Saved<F::Error>, Unsaved<F::Error>> {
    let found = manifest(folder, MANIFEST).map_err(Unsaved::Failed)?;
    let old = manifest(folder, OLD).map_err(Unsaved::Failed)?.and_then(Result::ok);
    let before = match (found, last) {
        // What was read or saved last is there still, or gone with nothing in its place.
        (Some(Ok(found)), Last::Manifest(before)) if found == *before => Some(before),
        (None, Last::Manifest(before)) => Some(before),
        (None | Some(Err(_)), Last::Broken(before)) if old.as_ref().is_none_or(|old| old == before) => Some(before),
        // Without a manifest there is a project all the same where the one before it is there.
        (None, Last::Nothing) if old.is_none() => None,
        _ => return Err(Unsaved::Another),
    };
    if let Some(before) = before {
        // The save before this one may not have come to its end.
        finish(folder, before, old.as_ref()).map_err(Unsaved::Failed)?;
    }
    let changed = changed(folder, before, &now.manifest, over).map_err(Unsaved::Failed)?;
    if !changed.is_empty() {
        return Err(Unsaved::Changed(changed));
    }
    if let (Some(before), false) = (before, over.is_empty()) {
        // What was saved may stand beside what the user gives up, and nowhere else. It gets its name first, as a new text needs that
        // place.
        go_on(folder, before, old.as_ref(), over).map_err(Unsaved::Failed)?;
    }
    let before_that = old.as_ref();
    if let Some(own) = bring(folder, [before, before_that], &now.manifest, media).map_err(Unsaved::Failed)? {
        return Err(Unsaved::Medium(own));
    }
    let unfit = prepare(folder, [before, before_that], now, over);
    if let Some(unfit) = unfit.map_err(Unsaved::Failed)? {
        return Err(Unsaved::Unfit(unfit));
    }
    // From here on it is saved, or it is not.
    let new = path(MANIFEST, NEW).map_err(|error| Unsaved::Failed(error.into()))?;
    folder.rename(&new, MANIFEST).map_err(Unsaved::Failed)?;
    folder.settle("").map_err(Unsaved::Unsure)?;
    Ok(match go_on(folder, &now.manifest, before, over) {
        Ok(()) => Saved::Whole,
        Err(error) => Saved::Unfinished(error),
    })
}

/// Which of the files that a save would replace or take away are not what was read or saved last, but for those that are written
/// over.
fn changed<F: Folder>(
    folder: &mut F,
    before: Option<&Manifest>,
    now: &Manifest,
    over: &[File],
) -> Result<Vec<File>, F::Error> {
    let mut changed = Vec::new();
    let known = |file: &File| before.and_then(|before| before.files.get(file));
    let gone = before.into_iter().flat_map(|before| before.files.entries());
    let gone = gone.filter(|(file, _)| now.files.get(file).is_none());
    for (file, _) in now.files.entries().iter().chain(gone) {
        let (was, is) = (known(file), now.files.get(file));
        // What MUTOS leaves as it was, something else may have changed.
        if was == is || over.contains(file) {
            continue;
        }
        let is_known = |own: &Vec<u8>| [was, is].into_iter().flatten().any(|digest| is_whole(own, *digest));
        if !folder.read(&path(file, "")?)?.as_ref().is_none_or(is_known) {
            changed.try_reserve(1)?;
            changed.push(file.copied()?);
        }
    }
    Ok(changed)
}

/// Waits until all names in the directories of these projects are on the medium.
fn settle<F: Folder>(folder: &mut F, projects: [Option<&Manifest>; 3]) -> Result<(), F::Error> {
    let directories = directories(projects)?;
    directories.iter().try_for_each(|directory| folder.settle(directory))
}

/// Writes the media and states that the folder does not have. It tells of one that it cannot have.
fn bring<F: Folder, M: Media>(
    folder: &mut F,
    [before, old]: [Option<&Manifest>; 2],
    now: &Manifest,
    others: &mut M,
) -> Result<Option<Digest>, F::Error> {
    // A name that a save before this one has given may not be on the medium yet, nor that one is gone which it has taken away. A new
    // file by the old one of these names would take its place.
    settle(folder, [Some(now), before, old])?;
    let media = now.media.entries().iter().map(|(own, _)| *own);
    for own in media.chain(now.states.entries().iter().map(|(own, ())| *own)) {
        let has = |manifest: &Manifest| manifest.media.get(&own).is_some() || manifest.states.get(&own).is_some();
        let is_known = [before, old].into_iter().flatten().any(has);
        let is_here = others.has(own)?;
        // One that the project has had is there, or whoever opened it was told that it is not.
        if !is_here && (is_known || others.does_without(own)) {
            continue;
        }
        let path = path_of(now, own)?;
        // One that the project has had is whole. Of one that a save has left which did not come to its end, no one knows.
        if is_known && folder.has(&path)? {
            continue;
        }
        let bytes = if is_here {
            others.read(own)?
        } else {
            // The project may have had it long ago. It is written anew, as no one knows whether it is on the medium.
            medium(folder, now, own)?.map(Cow::Owned)
        };
        let Some(bytes) = bytes else {
            return Ok(Some(own));
        };
        let new = self::path(&path, NEW)?;
        folder.make(directory(&path))?;
        folder.write(&new, &bytes)?;
        folder.rename(&new, &path)?;
    }
    Ok(None)
}

/// Writes all texts that are new beside what is there, and the manifest that is to be, and waits for all of it. It tells of a file
/// whose text is not what the manifest promises, and has written no manifest then.
fn prepare<F: Folder>(
    folder: &mut F,
    [before, old]: [Option<&Manifest>; 2],
    now: &Written,
    over: &[File],
) -> Result<Option<File>, F::Error> {
    let Written {
        manifest: now,
        texts,
        missing,
    } = now;
    for (file, digest) in now.files.entries() {
        let own = path(file, "")?;
        let stays = !over.contains(file) && before.and_then(|before| before.files.get(file)) == Some(digest);
        match (folder.read(&own)?, texts.get(file)) {
            (Some(bytes), _) if is_whole(&bytes, *digest) => {}
            // What something else has changed, and MUTOS has not, stays, unless it is given up.
            (Some(_), _) if stays => {}
            // Whoever opens the project next is told of it again.
            (None, None) if missing.contains(file) => {}
            (_, Some(text)) if is_whole(text, *digest) => {
                folder.make(directory(&own))?;
                folder.write(&path(file, NEW)?, text)?;
            }
            _ => return Ok(Some(file.copied()?)),
        }
    }
    if let Some(before) = before {
        // Not the bytes that are there, as they may not be whole.
        let new = path(OLD, NEW)?;
        folder.write(&new, before.write()?.as_bytes())?;
        folder.rename(&new, OLD)?;
    }
    folder.write(&path(MANIFEST, NEW)?, now.write()?.as_bytes())?;
    // The manifest tells of all that is there, among which may be what a save has left that did not come to its end.
    settle(folder, [Some(now), before, old])?;
    Ok(None)
}
