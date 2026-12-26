// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The manifest (docs/DESIGN.md §11.2, §11.5): what a project consists of, with the digest of every file. It is written last,
//! and only by it does what was written before count. Its own last line has the digest of all before it.

use std::fmt::{self, Write as _};

use mutos_graph::{Digest, Id, Name, Table};
use mutos_hash::sha512;
use mutos_timeline::{Medium, Sound};

use crate::kept::{Keeper, Kept, Read, Unknown, attributes, once};
use crate::reader::{Filling, Reader, Whole};
use crate::values::{Fraction, Named, digest, fraction, name};
use crate::words::{Fault, Gathered, Page, Quoted, Stop, Words, Wrong, id, text, whole};

/// The path of the manifest itself.
pub(crate) const MANIFEST: &str = "manifest.txt";

/// A file of text of a project. No name in a manifest leads out of the project.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum File {
    /// The graph.
    Graph,
    /// The scales and the rows.
    Scales,
    /// What the screen shows where.
    Canvas,
    /// The settings of the project.
    Settings,
    /// The title, the authors and the like.
    Meta,
    /// What the lanes of the timeline of this number go by.
    Guides(Number),
    /// A lane of a timeline, by the numbers of both.
    Lane(Number, Id),
    /// One that this version does not know. It is kept as it is, and not read.
    Other(Path),
}

/// The number of a timeline, from 1 on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Number(std::num::NonZeroU32);

impl Number {
    /// That of the first one.
    pub const FIRST: Self = Self(std::num::NonZeroU32::MIN);

    /// The number, unless it is 0.
    #[must_use]
    pub fn new(number: u32) -> Option<Self> {
        std::num::NonZeroU32::new(number).map(Self)
    }
}

/// How the name of every file of text ends, so that all systems open it with an editor.
const TEXT: &str = ".txt";

/// The path of a file of text that MUTOS does not know: up to four words of small letters, digits and hyphens, with slashes
/// between them, and `.txt`. None of the words has a meaning of its own on any system, and no system runs such a file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Path(String);

/// Names that Windows has for devices, whatever folder they stand in, some of them with a digit behind them.
const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];
const PORTS: [&str; 2] = ["com", "lpt"];

impl Path {
    /// The path with these words; none where they make none, or that of a file that is told in another way.
    fn new(own: &str) -> Result<Self, Fault> {
        let is_word = |word: &str| {
            let belongs = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
            let port = word.trim_end_matches(|c: char| c.is_ascii_digit());
            let is_device = DEVICES.contains(&word) || (word.len() == 4 && PORTS.contains(&port));
            (1..=64).contains(&word.len()) && word.bytes().all(belongs) && !word.starts_with('-') && !is_device
        };
        let mut words = own.split('/');
        // The manifest does not tell of itself, and media and states have lines of their own.
        let is_taken = matches!(words.clone().next(), Some("manifest" | "media" | "states"));
        if is_taken || !words.all(is_word) || own.split('/').count() > 4 {
            return Err(Fault::Word);
        }
        let mut path = String::new();
        path.try_reserve_exact(own.len() + TEXT.len())?;
        path.push_str(own);
        path.push_str(TEXT);
        Ok(Self(path))
    }

    /// The path, from the folder of the project on.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for File {
    /// Its path within the project.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Graph => write!(f, "graph{TEXT}"),
            Self::Scales => write!(f, "scales{TEXT}"),
            Self::Canvas => write!(f, "canvas{TEXT}"),
            Self::Settings => write!(f, "settings{TEXT}"),
            Self::Meta => write!(f, "meta{TEXT}"),
            Self::Guides(timeline) => write!(f, "timelines/{}/guides{TEXT}", timeline.0),
            Self::Lane(timeline, id) => write!(f, "timelines/{}/lanes/{id}{TEXT}", timeline.0),
            Self::Other(path) => f.write_str(&path.0),
        }
    }
}

impl File {
    /// The same file once more, where there is memory for its path.
    pub(crate) fn copied(&self) -> Result<Self, std::collections::TryReserveError> {
        Ok(match self {
            Self::Graph => Self::Graph,
            Self::Scales => Self::Scales,
            Self::Canvas => Self::Canvas,
            Self::Settings => Self::Settings,
            Self::Meta => Self::Meta,
            Self::Guides(timeline) => Self::Guides(*timeline),
            Self::Lane(timeline, id) => Self::Lane(*timeline, *id),
            Self::Other(path) => {
                let mut own = String::new();
                own.try_reserve_exact(path.0.len())?;
                own.push_str(&path.0);
                Self::Other(Path(own))
            }
        })
    }

    pub(crate) fn read(path: &str) -> Result<Self, Fault> {
        let own = path.strip_suffix(TEXT).ok_or(Fault::Word)?;
        Ok(match own {
            "graph" => Self::Graph,
            "scales" => Self::Scales,
            "canvas" => Self::Canvas,
            "settings" => Self::Settings,
            "meta" => Self::Meta,
            _ => match Self::of_timeline(own) {
                Some(file) => file,
                None => Self::Other(Path::new(own)?),
            },
        })
    }

    fn of_timeline(path: &str) -> Option<Self> {
        let (timeline, rest) = path.strip_prefix("timelines/")?.split_once('/')?;
        let timeline = Number::new(whole(timeline).ok()?)?;
        if rest == "guides" {
            return Some(Self::Guides(timeline));
        }
        let id = whole(rest.strip_prefix("lanes/")?).ok().and_then(Id::new)?;
        Some(Self::Lane(timeline, id))
    }
}

/// What a project consists of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    /// The number that the next thing gets. No number is given a second time, whatever has been deleted.
    pub next: Id,
    /// The files of text, and the digest that each had when MUTOS wrote it. One that has another now was edited by hand.
    pub files: Table<File, Digest>,
    /// The media, by their digests.
    pub media: Table<Digest, Medium>,
    /// The digests of the states of plugins.
    pub states: Table<Digest, ()>,
    /// What this version does not know.
    pub kept: Kept,
}

/// The place at which the file is being read.
#[derive(Default)]
struct Place {
    next: Option<Id>,
    files: Gathered<File, Digest>,
    media: Gathered<Digest, Medium>,
    states: Gathered<Digest, ()>,
    filling: Option<Filling<()>>,
    keeper: Keeper,
}

/// The kind and the format of a medium: `audio/wav`.
fn sort(word: &str) -> Result<(Name, Name), Fault> {
    let (kind, format) = word.split_once('/').ok_or(Fault::Word)?;
    Ok((name(kind)?, name(format)?))
}

impl Place {
    fn entry(&mut self, line: usize, kind: &str, mut words: Words<'_>) -> Result<(), Stop> {
        let at = (line, words);
        let none = |words| attributes(words, |_, _| Ok(false));
        match kind {
            "next" => {
                once(&mut self.next, words.read(id)?)?;
                self.keeper.told(0, at, (None, kind), none(words)?)?;
            }
            "file" => {
                let (file, digest) = (words.read(File::read)?, words.read(digest)?);
                self.keeper
                    .told(0, at, (None, format_args!("file {file}")), none(words)?)?;
                self.files.push(file, line, digest)?;
            }
            "state" => {
                let state = words.read(digest)?;
                let told = format_args!("state {}", Named(state));
                self.keeper.told(0, at, (None, told), none(words)?)?;
                self.states.push(state, line, ())?;
            }
            _ => {
                let (digest, (kind, format)) = (words.read(digest)?, words.read(sort)?);
                let (mut called, mut channels, mut frames, mut rate) = (None, None, None, None);
                let unknown = attributes(words, |attribute, value| match attribute {
                    "name" => once(&mut called, text(value)?),
                    "channels" => once(&mut channels, whole(value)?),
                    "frames" => once(&mut frames, whole(value)?),
                    "rate" => once(&mut rate, fraction(value)?),
                    _ => Ok(false),
                })?;
                let sound = match (channels, frames, rate) {
                    (None, None, None) => None,
                    (Some(channels), Some(frames), Some(rate)) => Some(Sound { channels, frames, rate }),
                    _ => return Err(Fault::Missing.into()),
                };
                if sound.is_some_and(|sound: Sound| !sound.is_one()) {
                    return Err(Fault::Number.into());
                }
                let told = format_args!("medium {}", Named(digest));
                self.keeper.told(0, at, (None, told), unknown)?;
                let medium = Medium {
                    kind,
                    format,
                    name: called.unwrap_or_default(),
                    sound,
                };
                self.media.push(digest, line, medium)?;
            }
        }
        Ok(())
    }
}

impl Reader for Place {
    type Target = ();

    const KINDS: &[&str] = &["next", "file", "state", "medium"];

    fn keeper(&mut self) -> &mut Keeper {
        &mut self.keeper
    }

    fn filling(&mut self) -> &mut Option<Filling<()>> {
        &mut self.filling
    }

    fn level(&self, _: &str) -> Option<usize> {
        Some(0)
    }

    fn known(&mut self, line: usize, kind: &str, words: Words<'_>) -> Result<(), Stop> {
        // By the manifest all other files are proved. What cannot be read of what is known here is therefore never passed over.
        self.entry(line, kind, words).map_err(|stop| Stop::At(stop.at(line)))
    }

    fn filled(&mut self, _: (usize, Words<'_>), (): (), _: Whole, _: Unknown) -> Result<(), Stop> {
        Ok(())
    }
}

/// The media and the states of some lines as a manifest has them, and what is not known of them.
pub(crate) type Stored = (Table<Digest, Medium>, Table<Digest, ()>, Kept);

pub(crate) fn stored(text: &str) -> Result<Read<Stored>, Wrong> {
    let mut place = Place::default();
    place.read_all(text, "project")?;
    let mut end = || {
        let (media, states) = (place.media.take()?, place.states.take()?);
        let keeper = std::mem::take(&mut place.keeper);
        Ok(keeper.finish(|kept| (media, states, kept))?)
    };
    end().map_err(|stop: Stop| stop.at(text.lines().count()))
}

/// How the last line begins, which has the digest of all before it.
const END: &str = "end ";

impl Manifest {
    /// Reads the file.
    ///
    /// # Errors
    ///
    /// Where a line of a known kind is wrong, the first one, or the last one, if it does not have the digest of all before it:
    /// the file is not whole then, or something else than MUTOS has changed it.
    pub fn read(text: &str) -> Result<Read<Self>, Wrong> {
        let last = text.lines().count();
        let wrong = |what| Wrong { line: last, what };
        let begins = text
            .strip_suffix('\n')
            .ok_or(wrong(Fault::End))?
            .rfind('\n')
            .map_or(0, |at| at + 1);
        let (all, end) = text.split_at(begins);
        let told = end.trim_end().strip_prefix(END).ok_or(wrong(Fault::End))?;
        if digest(told).map_err(wrong)?.0 != sha512(all.as_bytes()) {
            return Err(wrong(Fault::Digest));
        }
        let mut place = Place::default();
        place.read_all(all, "project")?;
        let mut end = || {
            let next = place.next.ok_or(Fault::Missing)?;
            let (files, media, states) = (place.files.take()?, place.media.take()?, place.states.take()?);
            let keeper = std::mem::take(&mut place.keeper);
            let read = keeper.finish(|kept| Self {
                next,
                files,
                media,
                states,
                kept,
            });
            Ok(read?)
        };
        end().map_err(|stop: Stop| stop.at(last))
    }

    /// Writes the file: of the same contents always the same bytes.
    ///
    /// # Errors
    ///
    /// Where there is no memory for it.
    pub fn write(&self) -> Result<String, fmt::Error> {
        let (next, files, kept) = (self.next, &self.files, &self.kept);
        Writer { kept }.file(next, files, &self.media, &self.states)
    }
}

/// How the manifest is written: with what this version does not know of it.
pub(crate) struct Writer<'a> {
    pub(crate) kept: &'a Kept,
}

impl Writer<'_> {
    pub(crate) fn file(
        &self,
        next: Id,
        files: &Table<File, Digest>,
        media: &Table<Digest, Medium>,
        states: &Table<Digest, ()>,
    ) -> Result<String, fmt::Error> {
        let mut page = Page::new("project")?;
        self.kept.head(&mut page)?;
        write!(page, "next #{next}")?;
        self.kept.whole(&mut page, 0, None, "next")?;
        for (file, digest) in files.entries() {
            write!(page, "file {file} {}", Named(*digest))?;
            self.kept.whole(&mut page, 0, None, format_args!("file {file}"))?;
        }
        for (digest, medium) in media.entries() {
            self.medium(&mut page, *digest, medium)?;
        }
        for (state, ()) in states.entries() {
            self.state(&mut page, *state)?;
        }
        self.kept.within(&mut page, 0, None, "")?;
        let digest = Digest(sha512(page.as_str().as_bytes()));
        writeln!(page, "{END}{}", Named(digest))?;
        Ok(page.finish())
    }

    pub(crate) fn medium(&self, page: &mut Page, digest: Digest, medium: &Medium) -> fmt::Result {
        let Medium {
            kind,
            format,
            name,
            sound,
        } = medium;
        write!(page, "medium {} {kind}/{format} name={}", Named(digest), Quoted(name))?;
        // One that does not go on in time would keep the whole project from being read.
        if let Some(Sound { channels, frames, rate }) = sound.filter(Sound::is_one) {
            write!(page, " channels={channels} frames={frames} rate={}", Fraction(rate))?;
        }
        self.kept.whole(page, 0, None, format_args!("medium {}", Named(digest)))
    }

    pub(crate) fn state(&self, page: &mut Page, digest: Digest) -> fmt::Result {
        write!(page, "state {}", Named(digest))?;
        self.kept.whole(page, 0, None, format_args!("state {}", Named(digest)))
    }
}

#[cfg(test)]
mod tests {
    use super::File;

    #[test]
    fn no_name_leads_out_of_the_project() {
        for path in [
            "graph.txt",
            "scales.txt",
            "canvas.txt",
            "settings.txt",
            "meta.txt",
            "timelines/1/guides.txt",
            "timelines/12/lanes/7.txt",
            "x-notes.txt",
            "timelines/1/scores/1.txt",
            "a1-b/c.txt",
        ] {
            assert_eq!(File::read(path).map(|file| file.to_string()).as_deref(), Ok(path));
        }
        for wrong in [
            "",
            "/graph",
            "graph/",
            "../graph",
            "a/../b",
            "a.txt",
            "A",
            "ä",
            "a b",
            "con",
            "x/nul",
            "com1",
            "a/lpt9/b",
            "a/b/c/d/e",
            "manifest",
            "media/x",
            "states/x",
            "a\\b",
            "c:",
            "-a",
        ] {
            assert!(File::read(&format!("{wrong}.txt")).is_err(), "{wrong}.txt");
        }
        assert!(File::read(&format!("{}.txt", "a".repeat(65))).is_err());
        // Another end of a name, or none, is that of no file of text.
        for wrong in [
            "",
            "graph",
            "graph.TXT",
            "graph.txt ",
            "a.exe",
            ".git",
            "desktop.ini",
            "timelines/1/lanes/7",
        ] {
            assert!(File::read(wrong).is_err(), "{wrong}");
        }
    }
}
