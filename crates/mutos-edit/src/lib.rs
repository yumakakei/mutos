// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! How a project is changed (docs/DESIGN.md §3.6): by edits, each of which sets entries of one table or takes them away. Where
//! an edit is made, it gets what stood there before, so that it is its own inverse: made again, it brings back what was there.
//!
//! What the user does at once is a [`Step`] of several edits. [`Project::apply`] makes all of them or none, as a step that leaves
//! something wrong is taken back, and tells which nodes and which part of which lanes it concerns. [`History`] undoes steps and
//! makes them again.
#![forbid(unsafe_code)]

mod edit;
mod history;
mod numbers;
mod project;
mod rest;
mod scope;
mod settings;
mod work;

pub use edit::{Changes, Edit, Frame};
pub use history::{History, Limits, Step};
pub use project::{Problem, Project, ProjectKinds, Refused};
pub use rest::Rest;
pub use scope::{Extent, Parts, Scope};
pub use settings::{Basis, ProjectSetting};
pub use work::{Entry, Moment, Work};
