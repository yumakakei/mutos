// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Memory that runs out, for the tests of what asks for as much of it as its input makes it: each request is refused in turn.
//! Where that is not told, but taken for something else, what comes out is not what it should be; and where a request cannot
//! fail, the process ends.

#![allow(dead_code, reason = "each file of tests takes what it needs")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::fmt::Debug;
use std::ptr::null_mut;

/// What a thread is given.
#[derive(Clone, Copy)]
enum Supply {
    /// All that it asks for.
    All,
    /// So many more requests are met. Then one is refused, or all from there on.
    Of { more: usize, for_good: bool },
    /// The same once something has been refused.
    Refused { for_good: bool },
    /// So many requests are refused, and then all are met.
    Late(usize),
}

thread_local! {
    static SUPPLY: Cell<Supply> = const { Cell::new(Supply::All) };
}

/// The size of what holds a shared list or text: two counts, and the list or the text itself. That is the same however long it
/// is, and Rust has no way yet to ask for it that can fail. So it is always met.
const SHARED: usize = size_of::<[usize; 2]>() + size_of::<Vec<u8>>();

/// The allocator of the system, as far as a thread is given anything.
struct Scarce;

fn is_refused(size: usize) -> bool {
    if size == SHARED {
        return false;
    }
    let (supply, is_refused) = match SUPPLY.get() {
        Supply::All => (Supply::All, false),
        Supply::Of { more: 0, for_good } => (Supply::Refused { for_good }, true),
        Supply::Of { more, for_good } => (
            Supply::Of {
                more: more - 1,
                for_good,
            },
            false,
        ),
        Supply::Refused { for_good } => (Supply::Refused { for_good }, for_good),
        Supply::Late(0) => (Supply::Late(0), false),
        Supply::Late(more) => (Supply::Late(more - 1), true),
    };
    SUPPLY.set(supply);
    is_refused
}

// SAFETY: Every request goes to the allocator of the system as it is, or is refused by a null pointer.
unsafe impl GlobalAlloc for Scarce {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if is_refused(layout.size()) {
            return null_mut();
        }
        // SAFETY: The caller promises what the system's allocator asks for.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if is_refused(layout.size()) {
            return null_mut();
        }
        // SAFETY: Likewise.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if is_refused(size) {
            return null_mut();
        }
        // SAFETY: Likewise, and the block is one of the system's allocator, as all are.
        unsafe { System.realloc(block, layout, size) }
    }

    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        // SAFETY: Likewise.
        unsafe { System.dealloc(block, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Scarce = Scarce;

/// Does something of the test's own, which gets all the memory that it asks for.
pub fn with_all<T>(what: impl FnOnce() -> T) -> T {
    let supply = SUPPLY.replace(Supply::All);
    let done = what();
    SUPPLY.set(supply);
    done
}

/// Does something that gets no memory at all.
pub fn with_none<T>(what: impl FnOnce() -> T) -> T {
    let supply = SUPPLY.replace(Supply::Refused { for_good: true });
    let done = what();
    SUPPLY.set(supply);
    done
}

/// Does something of which the first so many requests are refused.
pub fn with_refused<T>(many: usize, what: impl FnOnce() -> T) -> T {
    let supply = SUPPLY.replace(Supply::Late(many));
    let done = what();
    SUPPLY.set(supply);
    done
}

/// What comes of something that tells by none that there is no memory. Whichever of its requests is refused, alone or with all
/// after it, it tells that, or else comes to the same.
pub fn whatever_is_refused<T: PartialEq + Debug>(what: &str, ask: impl Fn() -> Option<T>) -> T {
    let expected = ask().unwrap_or_else(|| panic!("there is memory for\n{what}"));
    for for_good in [false, true] {
        for more in 0.. {
            SUPPLY.set(Supply::Of { more, for_good });
            let answer = ask();
            let was_refused = matches!(SUPPLY.replace(Supply::All), Supply::Refused { .. });
            match answer {
                Some(answer) => assert_eq!(
                    answer, expected,
                    "without request {more}, which is not told, of\n{what}"
                ),
                None => assert!(was_refused, "all requests are met of\n{what}"),
            }
            if !was_refused {
                break;
            }
        }
    }
    expected
}

/// Fewer than so many words of 8 bytes, drawn by `SplitMix64`.
pub fn drawn(state: &mut u64, most: u64) -> Vec<u8> {
    let mut next = || {
        *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (*state ^ (*state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let words = next() % most;
    (0..words).flat_map(|_| next().to_le_bytes()).collect()
}
