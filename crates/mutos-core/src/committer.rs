// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The thread that waits for the medium.

use std::io;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;

use crate::keeper::{Commit, Committed};
use crate::shelf::{Shelf, Wait};
use crate::work::Work;

/// A thread that waits for the medium, so that whoever works does not have to. It is there from the beginning on, as commits matter
/// most when little memory is left, with which no thread could begin (docs/DESIGN.md §11.11).
#[derive(Debug)]
pub struct Committer<W: Wait> {
    asked: SyncSender<Commit<W>>,
    done: Receiver<Committed<W::Error>>,
    is_waiting: bool,
}

impl<W> Committer<W>
where
    W: Wait + Send + 'static,
    W::Error: Send + 'static,
{
    /// The thread for one work. It ends with this.
    ///
    /// # Errors
    ///
    /// Where the system gives no thread.
    pub fn new() -> io::Result<Self> {
        let (asked, all) = sync_channel::<Commit<W>>(1);
        let (told, done) = sync_channel(1);
        let wait = move || {
            for commit in all {
                if told.send(commit.wait()).is_err() {
                    break;
                }
            }
        };
        thread::Builder::new().name("commit".to_owned()).spawn(wait)?;
        let is_waiting = false;
        Ok(Self {
            asked,
            done,
            is_waiting,
        })
    }

    /// Tells the work what has come of the last commit, and begins the next one if anything has been done since. As long as the
    /// thread still waits, nothing happens. Whoever holds the work calls this once a second, or as often as the user has set, and at once
    /// where memory runs short.
    pub fn go_on<S: Shelf<Wait = W, Error = W::Error>>(&mut self, work: &mut Work<S>) {
        if self.is_waiting {
            let Ok(done) = self.done.try_recv() else { return };
            self.is_waiting = false;
            work.committed(done);
        }
        if let Some(commit) = work.commit() {
            self.is_waiting = self.asked.try_send(commit).is_ok();
        }
    }
}
