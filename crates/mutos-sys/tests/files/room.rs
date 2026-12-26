// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Room that is set aside on Linux for a file that grows, where the file system can do so.

use std::ffi::c_int;
use std::fs::{self, File};
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::MetadataExt as _;

use super::folder;

unsafe extern "C" {
    fn fallocate(file: c_int, mode: c_int, from: i64, length: i64) -> c_int;
}

#[test]
fn there_is_room_for_a_file_before_it_needs_it() {
    let (path, own) = folder("room");
    let other = File::create(path.join("other")).expect("a file");
    // SAFETY: the call takes numbers alone, and the descriptor is that of a file that is open.
    if unsafe { fallocate(other.as_raw_fd(), 0, 0, 4096) } != 0 {
        println!("this file system sets no room aside");
        return;
    }
    let room = 1 << 20;
    let has = |name: &str| {
        let found = fs::metadata(path.join("project").join(name)).expect("a file");
        (found.len(), found.blocks() * 512)
    };
    let mut file = own.grow("1.journal", room).expect("a file");
    file.add(b"a").expect("room");
    let (length, set_aside) = has("1.journal");
    assert!(length == 1 && set_aside > room, "{length}, {set_aside}");
    // What fits is written there, and then there is more.
    let part = vec![1; 100_000];
    for length in 1..40 {
        file.add(&part).expect("room");
        let (own, set_aside) = has("1.journal");
        assert!(own == length * 100_000 + 1 && set_aside >= own, "{own}, {set_aside}");
    }
    // Without room nothing is set aside.
    let mut file = own.grow("2.journal", 0).expect("a file");
    file.add(b"a").expect("room");
    let (length, set_aside) = has("2.journal");
    assert!(length == 1 && set_aside < room, "{length}, {set_aside}");
}
