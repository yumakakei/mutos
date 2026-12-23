// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The sections of an elliptic halfband stage's two paths, (a + z⁻¹)/(1 + az⁻¹) each, at half the stage's higher rate:
//! their states, and running them where no kernel does ([`arch::Paths`]).
//!
//! Both paths run side by side, a level a section of each: y = (ax + x₁) − ay₁, each of the two in one fused step, that
//! with the section's own last output the last, which the next sample waits for. A section's last input x₁ is the last
//! output of the one before it, so that a path has one state for each section, and its own last input.

use std::collections::TryReserveError;

use crate::arch;
use crate::flush::Flush;

/// The states of a stage's sections, in rows of a number for each path: the last inputs, then each level's last
/// outputs. The number of a path that has no section in the last level tells of no state, and is 0 where it goes by
/// nothing.
#[derive(Clone, Debug)]
pub struct Sections {
    /// Twice over, for those before some samples and those after them.
    rows: Vec<[f64; 2]>,
    /// Whether they are in the second half of `rows` or in the first.
    later: bool,
    /// The path of a row's first number: 1 of a decimator, and 0 of an interpolator.
    first: usize,
    count: usize,
}

impl Sections {
    /// So many sections at rest.
    pub fn new(count: usize, decimating: bool) -> Result<Self, TryReserveError> {
        let mut rows = Vec::new();
        let twice = 2 * (count.div_ceil(2) + 1);
        rows.try_reserve_exact(twice)?;
        rows.resize(twice, [0.0; 2]);
        Ok(Self {
            rows,
            later: false,
            first: usize::from(decimating),
            count,
        })
    }

    /// How many they are.
    pub fn count(&self) -> usize {
        self.count
    }

    /// The states as they are now.
    fn now(&self) -> &[[f64; 2]] {
        let half = self.rows.len() / 2;
        &self.rows[usize::from(self.later) * half..][..half]
    }

    fn now_mut(&mut self) -> &mut [[f64; 2]] {
        let half = self.rows.len() / 2;
        &mut self.rows[usize::from(self.later) * half..][..half]
    }

    /// The states as they are now, and room for those after some samples, which [`Sections::turn`] then makes the
    /// former.
    pub fn both(&mut self) -> arch::Rows<'_> {
        let half = self.rows.len() / 2;
        let (one, other) = self.rows.split_at_mut(half);
        let (now, next) = if self.later { (&*other, one) } else { (&*one, other) };
        arch::Rows { now, next }
    }

    pub fn turn(&mut self) {
        self.later = !self.later;
    }

    /// The last output of each section.
    pub fn outputs(&self) -> impl Iterator<Item = f64> + '_ {
        // In the order of the stage's coefficients, of which path 0 takes those of even places and path 1 the others.
        (0..self.count).map(|section| self.now()[section / 2 + 1][self.first ^ (section % 2)])
    }

    /// The rule for small states, for the sections' last outputs.
    pub fn settle(&mut self, flush: Flush) {
        for output in self.now_mut()[1..].as_flattened_mut() {
            flush.settle(output);
        }
    }

    /// Every state set to 0.
    pub fn zero(&mut self) {
        self.rows.fill([0.0; 2]);
        self.later = false;
    }

    /// Made the same as another of the same stage's.
    pub fn copy_from(&mut self, other: &Self) {
        self.rows.copy_from_slice(&other.rows);
        self.later = other.later;
    }

    pub fn try_clone(&self) -> Result<Self, TryReserveError> {
        let mut copy = Self::new(self.count, self.first == 1)?;
        copy.copy_from(self);
        Ok(copy)
    }

    /// The sections of these coefficients over pairs in place, a number for each path, which `lay` puts there: again a
    /// pair at a time with the rule for states that are not finite where one was, which counts those that it sets to 0
    /// in `resets`, and so at once where a kernel has `tried` before.
    pub fn take(
        &mut self,
        coefficients: &[f64],
        pairs: &mut [[f64; 2]],
        lay: impl Fn(&mut [[f64; 2]]),
        tried: bool,
        flush: Flush,
        resets: &mut u64,
    ) {
        lay(pairs);
        if !tried && self.run(coefficients, pairs, flush) {
            return;
        }
        if !tried {
            lay(pairs);
        }
        self.run_with_rule(coefficients, pairs, flush, resets);
    }

    /// The sections over the pairs in place, without the rule; and whether the states after them are finite, or what is
    /// not so stays: only then are they kept.
    fn run(&mut self, coefficients: &[f64], pairs: &mut [[f64; 2]], flush: Flush) -> bool {
        let (first, count) = (self.first, self.count);
        let coefficient = |level: usize| [0, 1].map(|lane| coefficients[2 * level + (first ^ lane)]);
        let arch::Rows { now, next } = self.both();
        next.copy_from_slice(now);
        let (mut level, levels) = (0, count / 2);
        while level < levels {
            let (now, next) = (&now[level..], &mut next[level..]);
            level += match levels - level {
                1 => through::<1>(core::array::from_fn(|l| coefficient(level + l)), now, next, pairs),
                2 => through::<2>(core::array::from_fn(|l| coefficient(level + l)), now, next, pairs),
                3 => through::<3>(core::array::from_fn(|l| coefficient(level + l)), now, next, pairs),
                _ => through::<4>(core::array::from_fn(|l| coefficient(level + l)), now, next, pairs),
            };
        }
        // Path 0 may have a section more.
        if count % 2 == 1 {
            let (a, lane) = (coefficients[count - 1], first);
            let (mut x1, mut y1) = (now[levels][lane], now[levels + 1][lane]);
            for pair in pairs {
                let x = pair[lane];
                y1 = (-a).mul_add(y1, a.mul_add(x, x1));
                (x1, pair[lane]) = (x, y1);
            }
            (next[levels][lane], next[levels + 1][lane]) = (x1, y1);
        }
        let stands = !flush.takes_any(next[1..].as_flattened().iter().copied());
        if stands {
            self.turn();
        }
        stands
    }

    /// The same with the rule after each pair.
    fn run_with_rule(&mut self, coefficients: &[f64], pairs: &mut [[f64; 2]], flush: Flush, resets: &mut u64) {
        let (first, count) = (self.first, self.count);
        let rows = self.now_mut();
        for pair in pairs {
            for (lane, value) in pair.iter_mut().enumerate() {
                let path = first ^ lane;
                let mut last = std::mem::replace(&mut rows[0][lane], *value);
                for (level, a) in coefficients[path.min(count)..].iter().step_by(2).enumerate() {
                    let output = &mut rows[level + 1][lane];
                    *value = (-a).mul_add(*output, a.mul_add(*value, last));
                    last = std::mem::replace(output, *value);
                    flush.reset(output, resets);
                }
            }
        }
        // No state, but the kernels look at it.
        if count % 2 == 1 {
            rows[count / 2 + 1][first ^ 1] = 0.0;
        }
    }
}

/// The same states are the same in either half.
impl PartialEq for Sections {
    fn eq(&self, other: &Self) -> bool {
        let state = |sections: &Self, section: usize| {
            [0, 1].map(|row| sections.now()[section / 2 + row][sections.first ^ (section % 2)])
        };
        self.count == other.count && (0..self.count).all(|section| state(self, section) == state(other, section))
    }
}

/// L levels over the pairs in place, each pair through all of them before the next, from their states `now` to the
/// `next` ones: how many levels they are.
fn through<const L: usize>(
    coefficients: [[f64; 2]; L],
    now: &[[f64; 2]],
    next: &mut [[f64; 2]],
    pairs: &mut [[f64; 2]],
) -> usize {
    let mut input = now[0];
    let mut outputs: [[f64; 2]; L] = core::array::from_fn(|level| now[level + 1]);
    for pair in pairs {
        let mut last = core::mem::replace(&mut input, *pair);
        for (a, output) in coefficients.iter().zip(&mut outputs) {
            let before = *output;
            for lane in 0..2 {
                output[lane] = (-a[lane]).mul_add(before[lane], a[lane].mul_add(pair[lane], last[lane]));
            }
            (*pair, last) = (*output, before);
        }
    }
    next[0] = input;
    next[1..=L].copy_from_slice(&outputs);
    L
}
