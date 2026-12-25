// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What the tests of mutos-kernels share: random numbers from a seed (SplitMix64); a count of the
//! allocations that each thread makes, through which a test sees that a kernel allocates nothing
//! (docs/DESIGN.md §5); and outputs with marks around them, through which it sees that nothing
//! else is written.

#![allow(dead_code, reason = "each test file takes what it needs")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Whether the longest tests go through all of their cases, as they do in release builds. A debug build, whose steps take some
/// thirty times as long, takes fewer of the same ones: it is to find overflows and broken assertions.
pub const ALL: bool = !cfg!(debug_assertions);

/// SplitMix64 (Steele, Lea and Flood, "Fast Splittable Pseudorandom Number Generators", OOPSLA
/// 2014): the same numbers from the same seed on every machine, so that a test that fails fails
/// again.
#[derive(Debug, Clone)]
pub struct Random(u64);

impl Random {
    /// The generator from `seed`.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// The next 64 bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number below `n`, which is not 0; its slight bias does not matter to the tests.
    pub fn below(&mut self, n: usize) -> usize {
        let n = u64::try_from(n).expect("a count that fits in 64 bits");
        usize::try_from(self.next_u64() % n).expect("a number below a usize")
    }

    /// A number uniform on [0, 1), on the 2⁵² binary64 numbers there spaced by 2⁻⁵².
    pub fn uniform(&mut self) -> f64 {
        f64::from_bits(0x3FF0_0000_0000_0000 | (self.next_u64() >> 12)) - 1.0
    }

    /// A number uniform on [−1, 1).
    pub fn signed(&mut self) -> f64 {
        2.0 * self.uniform() - 1.0
    }

    /// A number of either sign whose binary exponent is uniform on `low..=high`, its significand
    /// uniform: numbers of every size between 2^low and 2^(high + 1), which put cancellation and
    /// numbers of very different sizes into a sum. `low` is at least −1022, so that the numbers are
    /// normal.
    pub fn wide(&mut self, low: i32, high: i32) -> f64 {
        let span = u64::try_from(high - low + 1).expect("a range of exponents");
        let offset = i32::try_from(self.next_u64() % span).expect("an offset within the range");
        let size = (1.0 + self.uniform()) * 2.0f64.powi(low + offset);
        if self.next_u64() & 1 == 0 { size } else { -size }
    }
}

/// Runs `work` on each of the items, on as many threads as the machine has, each taking the next item that none has taken:
/// the tests that go through many lengths or designs take a fraction of their time, under an emulator above all. A panic on
/// one of the threads fails the test, its message written as it comes.
pub fn in_parallel<T: Sync>(items: &[T], work: impl Fn(&T) + Sync) {
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..threads.min(items.len()) {
            scope.spawn(|| {
                while let Some(item) = items.get(next.fetch_add(1, Ordering::Relaxed)) {
                    work(item);
                }
            });
        }
    });
}

thread_local! {
    /// The allocations that this thread has made, which the allocator below counts.
    static ALLOCATIONS: Cell<u64> = const { Cell::new(0) };
}

/// The system's allocator, counting the allocations and reallocations of each thread.
#[derive(Debug)]
struct Counting;

// SAFETY: every method passes its arguments on, unchanged, to the system's allocator, which keeps
// GlobalAlloc's contract; counting only adds to a thread-local Cell, which allocates nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller keeps alloc's contract for `layout`, which System's alloc asks.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: the caller keeps alloc_zeroed's contract for `layout`, which System's asks.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from this allocator, that is from System, with `layout`, as the
        // caller of dealloc keeps.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        // SAFETY: `ptr` came from System with `layout`, and `new_size` keeps realloc's contract,
        // as the caller of realloc keeps.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Counts an allocation of this thread; one made while the thread's locals are being torn down
/// goes uncounted.
fn count() {
    let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
}

/// The allocations and reallocations that this thread has made so far.
#[must_use]
pub fn allocations() -> u64 {
    ALLOCATIONS.with(Cell::get)
}

/// A mark of the memory around a part's outputs, a NaN of bits that no part gives.
const MARK: f64 = f64::from_bits(0x7FF9_5A5A_A5A5_1234);

/// The outputs that `write` puts into a slice of `length`, all else around which has to stay as it was: a
/// form in assembly that wrote beyond its outputs would do so there, unseen by a sanitizer, which
/// looks at what the compiler made alone.
pub fn within(length: usize, write: impl FnOnce(&mut [f64])) -> Vec<f64> {
    let mut memory = vec![MARK; length + 128];
    write(&mut memory[64..64 + length]);
    let around = memory[..64].iter().chain(&memory[64 + length..]);
    assert!(
        around.into_iter().all(|x| x.to_bits() == MARK.to_bits()),
        "a write beyond {length} outputs"
    );
    memory[64..64 + length].to_vec()
}
