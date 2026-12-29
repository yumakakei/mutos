// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The project files of MUTOS (docs/DESIGN.md §11): the folder form and the single-file form, which
//! hold the same files; the manifest, with the hash of every file; saving, made atomic by replacing
//! the manifest last; and the line-oriented formats of the graph and the timeline, which keep what
//! they do not know.
//!
//! Each of the files has a type here, which reads it from a text and writes it. Whatever is not known
//! stays in the file where it stands, with all that belongs to it, and [`Read`] tells of it.
#![forbid(unsafe_code)]

mod canvas;
mod document;
mod edits;
pub mod folder;
mod graph;
mod guides;
pub mod journal;
mod kept;
mod lane;
mod library;
mod manifest;
mod meta;
mod music;
mod reader;
mod rest;
mod scales;
mod settings;
mod values;
mod words;

pub use canvas::CanvasFile;
pub use document::{Document, Found, Unread, Written};
pub use edits::{Deed, Heard};
pub use graph::GraphFile;
pub use guides::GuidesFile;
pub use kept::{Kept, Notice, Read};
pub use lane::LaneFile;
pub use library::{Group, LIBRARY};
pub use manifest::{File, Manifest, Number, Path};
pub use meta::MetaFile;
pub use scales::ScalesFile;
pub use settings::SettingsFile;
pub use words::{Fault, Numbering, Wrong};
