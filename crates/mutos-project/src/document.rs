// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A project with all that its files hold (docs/DESIGN.md §11.2): what edits change, and beside it what this version of MUTOS
//! does not know, which stays where it stands however often the project is read and written.

use std::collections::{HashSet, TryReserveError};
use std::fmt::{self, Write as _};

use mutos_edit::{Project, Refused};
use mutos_graph::{Digest, Id, Kind, Table};
use mutos_hash::sha512;

use crate::canvas::{self, CanvasFile};
use crate::folder::state_path;
use crate::graph::{self, GraphFile};
use crate::guides::{self, GuidesFile};
use crate::journal::Imprint;
use crate::kept::{Kept, Notice, Read};
use crate::lane::{self, LaneFile};
use crate::manifest::{self, File, MANIFEST, Manifest, Number};
use crate::meta::{self, MetaFile};
use crate::scales::{self, ScalesFile};
use crate::settings::{self, SettingsFile};
use crate::words::{Fault, Numbering, Page, Wrong, written};

/// A project with all that its files hold.
#[derive(Debug, PartialEq)]
pub struct Document {
    /// What this version knows, which edits change.
    pub project: Project,
    /// The number of the project's timeline.
    timeline: Number,
    pub(crate) kept: Beside,
    others: Table<File, Other>,
}

/// What this version does not know of the files that it does. That of a thing that is gone stays here, for it may come back.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Beside {
    pub(crate) manifest: Kept,
    pub(crate) graph: Kept,
    pub(crate) scales: Kept,
    pub(crate) canvas: Kept,
    pub(crate) settings: Kept,
    pub(crate) meta: Kept,
    pub(crate) guides: Kept,
    pub(crate) lanes: Table<Id, Kept>,
}

impl Beside {
    /// What is not known of a lane alone.
    pub(crate) fn of_lane(id: Id, kept: Kept) -> Result<Self, TryReserveError> {
        let mut beside = Self::default();
        beside.lanes.insert(id, kept)?;
        Ok(beside)
    }

    /// The numbers that lines which are not known have.
    pub(crate) fn numbers(&self) -> impl Iterator<Item = Id> {
        let Self {
            manifest,
            graph,
            scales,
            canvas,
            settings,
            meta,
            guides,
            lanes,
        } = self;
        let files = [manifest, graph, scales, canvas, settings, meta, guides];
        let lanes = lanes.entries().iter().map(|(_, kept)| kept);
        files.into_iter().chain(lanes).flat_map(Kept::numbers)
    }

    /// Makes room for all that [`Self::join`] takes in, which needs no more of it then.
    pub(crate) fn make_room(&mut self, other: &Self) -> Result<(), TryReserveError> {
        self.manifest.make_room(&other.manifest)?;
        self.graph.make_room(&other.graph)?;
        self.scales.make_room(&other.scales)?;
        self.canvas.make_room(&other.canvas)?;
        self.settings.make_room(&other.settings)?;
        self.meta.make_room(&other.meta)?;
        self.guides.make_room(&other.guides)?;
        for (id, kept) in other.lanes.entries() {
            if self.lanes.get(id).is_none() {
                self.lanes.insert(*id, Kept::default())?;
            }
            let own = self.lanes.get_mut(id);
            own.map_or(Ok(()), |own| own.make_room(kept))?;
        }
        Ok(())
    }

    /// Takes what is not known of some things in, in the place of what was not known of them before: of these lanes, all that
    /// was not. There is room for it already.
    pub(crate) fn join(&mut self, other: Self, whole: &HashSet<Id>) {
        self.manifest.join(other.manifest);
        self.graph.join(other.graph);
        self.scales.join(other.scales);
        self.canvas.join(other.canvas);
        self.settings.join(other.settings);
        self.meta.join(other.meta);
        self.guides.join(other.guides);
        for (id, kept) in other.lanes.into_entries() {
            match self.lanes.get_mut(&id) {
                Some(own) if whole.contains(&id) => *own = kept,
                Some(own) => own.join(kept),
                None => {}
            }
        }
    }
}

/// A file that is not read: of a kind that this version does not know, with a lane of such a sort, or of a second timeline. Or
/// one that is missing.
#[derive(Debug, PartialEq, Eq)]
struct Other {
    held: Held,
    /// Whether the project told of the lane that it holds when it was read. It goes with that then.
    is_told: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Held {
    /// All that it holds.
    Bytes(Vec<u8>),
    /// The digest of what no one has any more.
    Missing(Digest),
}

/// What the files of a project were found to hold.
#[derive(Debug, PartialEq)]
pub struct Found {
    /// The project.
    pub document: Document,
    /// What of them is not understood, file by file.
    pub notices: Vec<(File, Notice)>,
}

/// Why the files of a project cannot be read.
#[derive(Debug, PartialEq, Eq)]
pub enum Unread {
    /// These are wrong, each at the line that is told.
    Wrong(Vec<(File, Wrong)>),
    /// Something has this number, behind which there is no other for anything new.
    Number(Id),
    /// There is no memory for them.
    Memory,
}

impl From<TryReserveError> for Unread {
    fn from(_: TryReserveError) -> Self {
        Self::Memory
    }
}

/// The files of a project as they are written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// The manifest, which tells of the others.
    pub manifest: Manifest,
    /// All others, but for those that are missing.
    pub texts: Table<File, Vec<u8>>,
    /// Those of which no one has the text any more, though the manifest tells of them, so that they count once they are back.
    pub missing: Vec<File>,
}

impl Written {
    /// By what the project is known again once it has been saved in a folder.
    ///
    /// # Errors
    ///
    /// Where there is no memory to look at it.
    pub fn imprint(&self) -> Result<Imprint, fmt::Error> {
        let manifest = Digest(sha512(self.manifest.write()?.as_bytes()));
        let mut all = Fingerprint::default();
        all.add(MANIFEST, manifest)?;
        for (file, bytes) in self.texts.entries() {
            all.add(file, Digest(sha512(bytes)))?;
        }
        for (state, ()) in self.manifest.states.entries() {
            all.add(state_path(*state).map_err(memory)?, *state)?;
        }
        let fingerprint = all.finish()?;
        Ok(Imprint { fingerprint, manifest })
    }
}

/// The digest of the paths and the digests of all files, in the order of their paths, as `sha512sum` tells them.
#[derive(Default)]
pub(crate) struct Fingerprint(Vec<(String, Digest)>);

impl Fingerprint {
    pub(crate) fn add(&mut self, path: impl fmt::Display, digest: Digest) -> fmt::Result {
        push(&mut self.0, (written(path)?, digest)).map_err(memory)
    }

    pub(crate) fn finish(mut self) -> Result<Digest, fmt::Error> {
        self.0.sort_unstable();
        let mut all = Page::bare();
        let mut files = self.0.iter();
        files.try_for_each(|(path, digest)| writeln!(all, "{digest:?}  {path}"))?;
        Ok(Digest(sha512(all.as_str().as_bytes())))
    }
}

fn push<T>(list: &mut Vec<T>, item: T) -> Result<(), TryReserveError> {
    list.try_reserve(1)?;
    list.push(item);
    Ok(())
}

/// The reading of one file after the other.
struct Reading {
    numbers: Numbering,
    notices: Vec<(File, Notice)>,
    wrong: Vec<(File, Wrong)>,
}

impl Reading {
    /// What a file holds; none where it is wrong, which is told when all have been read.
    fn file<T>(
        &mut self,
        file: &File,
        bytes: &[u8],
        read: impl FnOnce(&str, &mut Numbering) -> Result<Read<T>, Wrong>,
    ) -> Result<Option<T>, TryReserveError> {
        let read = match str::from_utf8(bytes) {
            Ok(text) => read(text, &mut self.numbers),
            Err(error) => {
                let before = &bytes[..error.valid_up_to()];
                let line = before.split(|byte| *byte == b'\n').count();
                Err(Wrong {
                    line,
                    what: Fault::Text,
                })
            }
        };
        match read {
            Ok(read) => {
                for notice in read.notices {
                    push(&mut self.notices, (file.copied()?, notice))?;
                }
                Ok(Some(read.file))
            }
            Err(wrong) => push(&mut self.wrong, (file.copied()?, wrong)).map(|()| None),
        }
    }
}

/// The reading of a file whose things have no numbers, or none that could be missing.
fn plain<T>(read: fn(&str) -> Result<Read<T>, Wrong>) -> impl FnOnce(&str, &mut Numbering) -> Result<Read<T>, Wrong> {
    move |text, _| read(text)
}

impl Default for Document {
    fn default() -> Self {
        Self::new(Project::default())
    }
}

impl Document {
    /// The document of a project in whose files nothing stands yet that this version does not know.
    #[must_use]
    pub fn new(project: Project) -> Self {
        Self {
            project,
            timeline: Number::FIRST,
            kept: Beside::default(),
            others: Table::EMPTY,
        }
    }

    /// Reads a project from its manifest and its other files. Those of which the manifest does not tell are not looked at, and
    /// one of which it tells and that is not here stays missing. What someone has written by hand without a number gets one.
    ///
    /// # Errors
    ///
    /// Where a file cannot be read, all of those. That the project is right, this does not tell: [`Project::check`] does.
    pub fn read(manifest: Manifest, mut texts: Table<File, Vec<u8>>) -> Result<Found, Unread> {
        let Manifest {
            next,
            files,
            media,
            states,
            kept,
        } = manifest;
        let numbers = Numbering::after(
            next,
            texts.entries().iter().flat_map(|(_, bytes)| str::from_utf8(bytes)),
        );
        let mut reading = Reading {
            numbers,
            notices: Vec::new(),
            wrong: Vec::new(),
        };
        // This version has one timeline. Where a later one has made more of them, the others stay as they are.
        let timelines = files.entries().iter().filter_map(|(file, _)| match file {
            File::Guides(timeline) | File::Lane(timeline, _) => Some(*timeline),
            _ => None,
        });
        let mut document = Self {
            timeline: timelines.min().unwrap_or(Number::FIRST),
            ..Self::default()
        };
        document.kept.manifest = kept;
        (document.project.media, document.project.states) = (media, states);
        for (file, digest) in files.entries() {
            let bytes = texts.get_mut(file).map(std::mem::take);
            document.take(&mut reading, file, bytes.map_or(Held::Missing(*digest), Held::Bytes))?;
        }
        if !reading.wrong.is_empty() {
            let is_of_memory = |(_, wrong): &(File, Wrong)| wrong.what == Fault::Memory;
            return Err(if reading.wrong.iter().any(is_of_memory) {
                Unread::Memory
            } else {
                Unread::Wrong(reading.wrong)
            });
        }
        // Whatever has a number, or may have one that this version cannot tell, has it before the next one that is given.
        document.project.next = next;
        document.project.pass_numbers().map_err(|refused| match refused {
            Refused::Number(id) => Unread::Number(id),
            _ => Unread::Memory,
        })?;
        let unknown = document.unknown().max();
        document.pass(unknown).map_err(Unread::Number)?;
        document.project.beyond = document.beyond_with(document.unknown())?;
        let notices = reading.notices;
        Ok(Found { document, notices })
    }

    /// Takes a file into the project, or keeps it as it is.
    fn take(&mut self, reading: &mut Reading, file: &File, held: Held) -> Result<(), TryReserveError> {
        let (project, kept) = (&mut self.project, &mut self.kept);
        let timeline = &mut project.timeline;
        let is_taken = match (file, &held) {
            (File::Graph, Held::Bytes(bytes)) => {
                if let Some(read) = reading.file(file, bytes, GraphFile::read_with)? {
                    (project.graph, project.names, kept.graph) = (read.graph, read.names, read.kept);
                }
                true
            }
            (File::Scales, Held::Bytes(bytes)) => {
                if let Some(read) = reading.file(file, bytes, ScalesFile::read_with)? {
                    (timeline.scales, timeline.steps, timeline.rows) = (read.scales, read.steps, read.rows);
                    kept.scales = read.kept;
                }
                true
            }
            (File::Canvas, Held::Bytes(bytes)) => {
                if let Some(read) = reading.file(file, bytes, plain(CanvasFile::read))? {
                    (timeline.order, project.places, kept.canvas) = (read.lanes, read.places, read.kept);
                }
                true
            }
            (File::Settings, Held::Bytes(bytes)) => {
                if let Some(read) = reading.file(file, bytes, plain(SettingsFile::read))? {
                    (project.settings, kept.settings) = (read.settings, read.kept);
                }
                true
            }
            (File::Meta, Held::Bytes(bytes)) => {
                if let Some(read) = reading.file(file, bytes, plain(MetaFile::read))? {
                    (project.work, kept.meta) = (read.work, read.kept);
                }
                true
            }
            (File::Guides(own), Held::Bytes(bytes)) if *own == self.timeline => {
                if let Some(read) = reading.file(file, bytes, GuidesFile::read_with)? {
                    (timeline.goes_by, timeline.guides) = (read.goes_by, read.guides);
                    (timeline.statements, kept.guides) = (read.statements, read.kept);
                }
                true
            }
            (File::Lane(own, id), Held::Bytes(bytes)) if *own == self.timeline => {
                let read = reading.file(file, bytes, |text, numbers| LaneFile::read_as(text, numbers, Some(*id)))?;
                match read.map(|read| (read.lane, read.kept)) {
                    Some((Some(lane), of_lane)) => {
                        timeline.lanes.insert(*id, lane)?;
                        kept.lanes.insert(*id, of_lane)?;
                        true
                    }
                    // A lane of another sort.
                    Some((None, _)) => false,
                    None => true,
                }
            }
            // What is always there is written anew, with nothing in it.
            (File::Graph | File::Scales | File::Canvas | File::Settings | File::Meta, Held::Missing(_)) => true,
            (File::Guides(own), Held::Missing(_)) => *own == self.timeline,
            _ => false,
        };
        if !is_taken {
            // The graph and the order of the lanes have been read before all lanes.
            let is_told = self.has_lane(file);
            self.others.insert(file.copied()?, Other { held, is_told })?;
        }
        Ok(())
    }

    /// Whether the project tells of a lane that a file of its timeline holds: by its node, or among the others on the screen.
    fn has_lane(&self, file: &File) -> bool {
        let File::Lane(timeline, id) = file else {
            return false;
        };
        let node = self.project.graph.network.nodes.get(id);
        let has_node = node.is_some_and(|node| node.kind == Kind::Lane);
        *timeline == self.timeline && (has_node || self.project.timeline.order.contains(id))
    }

    /// The numbers of what the files may hold that this version does not know. What tells of one of these may be right, though no
    /// such thing is found.
    pub fn unknown(&self) -> impl Iterator<Item = Id> {
        let others = self.others.entries().iter().filter_map(|(file, _)| match file {
            File::Lane(_, id) => Some(*id),
            _ => None,
        });
        self.kept.numbers().chain(others)
    }

    /// The numbers of what the project does not know, and these.
    pub(crate) fn beyond_with(&self, more: impl Iterator<Item = Id>) -> Result<Table<Id, ()>, TryReserveError> {
        let mut all = Vec::new();
        let beyond = self.project.beyond.entries().iter().map(|(id, ())| *id);
        for id in beyond.chain(more) {
            push(&mut all, (id, ()))?;
        }
        all.sort_unstable();
        all.dedup();
        // They are all different now, and in order.
        Ok(Table::of(all).unwrap_or_default())
    }

    /// The next number that is given is none of these.
    pub(crate) fn pass(&mut self, unknown: Option<Id>) -> Result<(), Id> {
        if let Some(last) = unknown.filter(|last| *last >= self.project.next) {
            self.project.next = last.next().ok_or(last)?;
        }
        Ok(())
    }

    /// Writes all files: of the same project always the same bytes.
    ///
    /// # Errors
    ///
    /// Where there is no memory for them.
    pub fn write(&self) -> Result<Written, fmt::Error> {
        let (project, timeline) = (&self.project, &self.project.timeline);
        let mut files = Files::default();
        let writer = graph::Writer {
            names: &project.names,
            kept: &self.kept.graph,
        };
        files.add(File::Graph, writer.file(&project.graph)?.into_bytes())?;
        let kept = &self.kept.scales;
        let scales = scales::Writer { kept }.file(&timeline.scales, &timeline.steps, &timeline.rows)?;
        files.add(File::Scales, scales.into_bytes())?;
        let kept = &self.kept.canvas;
        let canvas = canvas::Writer { kept }.file(&timeline.order, &project.places)?;
        files.add(File::Canvas, canvas.into_bytes())?;
        let kept = &self.kept.settings;
        let settings = settings::Writer { kept }.file(&project.settings)?;
        files.add(File::Settings, settings.into_bytes())?;
        let kept = &self.kept.meta;
        files.add(File::Meta, meta::Writer { kept }.file(&project.work)?.into_bytes())?;
        let kept = &self.kept.guides;
        let guides = guides::Writer { kept }.file(&timeline.goes_by, &timeline.guides, &timeline.statements)?;
        files.add(File::Guides(self.timeline), guides.into_bytes())?;
        let nothing = Kept::default();
        for (id, lane) in timeline.lanes.entries() {
            let kept = self.kept.lanes.get(id).unwrap_or(&nothing);
            let lane = lane::Writer { kept }.file(*id, lane)?;
            files.add(File::Lane(self.timeline, *id), lane.into_bytes())?;
        }
        for (file, other) in self.others.entries() {
            // The user has taken the lane away that it holds, or there is another one of its number.
            let is_there = |id| timeline.lanes.get(id).is_some();
            let is_known = matches!(file, File::Lane(own, id) if *own == self.timeline && is_there(id));
            if is_known || (other.is_told && !self.has_lane(file)) {
                continue;
            }
            let own = file.copied().map_err(memory)?;
            match &other.held {
                Held::Bytes(bytes) => files.add(own, copied(bytes).map_err(memory)?),
                Held::Missing(digest) => files.miss(own, *digest),
            }?;
        }
        let Files {
            texts,
            missing,
            digests,
        } = files;
        let (Ok(texts), Ok(digests)) = (Table::of(texts), Table::of(digests)) else {
            return Err(fmt::Error);
        };
        let kept = &self.kept.manifest;
        let manifest = manifest::Writer { kept }.file(project.next, &digests, &project.media, &project.states)?;
        // What is written is what is read: this is the manifest that whoever opens the project next will find.
        let manifest = Manifest::read(&manifest).map_err(|_| fmt::Error)?.file;
        Ok(Written {
            manifest,
            texts,
            missing,
        })
    }
}

/// Files that are being written, with their digests.
#[derive(Default)]
struct Files {
    texts: Vec<(File, Vec<u8>)>,
    missing: Vec<File>,
    digests: Vec<(File, Digest)>,
}

impl Files {
    fn add(&mut self, file: File, bytes: Vec<u8>) -> fmt::Result {
        let own = file.copied().map_err(memory)?;
        push(&mut self.digests, (own, Digest(sha512(&bytes)))).map_err(memory)?;
        push(&mut self.texts, (file, bytes)).map_err(memory)
    }

    fn miss(&mut self, file: File, digest: Digest) -> fmt::Result {
        push(&mut self.missing, file.copied().map_err(memory)?).map_err(memory)?;
        push(&mut self.digests, (file, digest)).map_err(memory)
    }
}

/// Texts tell in this way that there is no memory for them.
const fn memory(_: TryReserveError) -> fmt::Error {
    fmt::Error
}

fn copied(bytes: &[u8]) -> Result<Vec<u8>, TryReserveError> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(bytes.len())?;
    copy.extend_from_slice(bytes);
    Ok(copy)
}
