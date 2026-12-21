// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The isolation of the processes that host plugins (docs/DESIGN.md §10.2): seccomp and Landlock on
//! Linux, AppContainer or a token of low integrity with job objects on Windows, and the App Sandbox
//! on macOS, each system's code in files of its own.
//!
//! Nothing is here yet: the crate is filled in milestone M6 (docs/DESIGN.md §14).
