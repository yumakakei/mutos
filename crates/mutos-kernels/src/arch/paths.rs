// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The two allpass paths of the elliptic halfband stages by the kernels.

use super::Small;
use super::set::Kernel;
use crate::cascade::silent;
use crate::flush::Flush;
use crate::level::Level;

/// The most levels that a kernel takes a pair through: with more, a pair is on its way for so long that a
/// processor holds too few of them at once, and two passes take less time.
pub const LEVELS: usize = 6;

/// What a kernel goes by.
#[repr(C)]
pub struct Call {
    pairs: *mut [f64; 2],
    /// A pair of coefficients a level.
    coefficients: *const [f64; 2],
    /// The first level's last input pair, then each level's last output pair, before the samples and after.
    states: *mut [f64; 2],
    /// What tells of small outputs, gathered so far, any of the eight.
    gathered: *mut [u64; 4],
    /// How many pairs run alone, and how many rounds of as many as the levels and two more come after them.
    ones: usize,
    rounds: usize,
    /// [`Small::bias`], in every half.
    bias: [u64; 4],
}

/// The kernels of the two paths, by which path lacks a section in the last level, neither, that of lane 0 or
/// that of lane 1, and by the levels less 1.
pub type Kernels = [[Kernel<Call>; LEVELS]; 3];

/// Both paths of an elliptic stage over pairs of samples in place, lane 0 of a pair a sample of path
/// `first`, 0 or 1, and lane 1 one of the other: path 0 has the coefficients of even place and path 1 those
/// of odd place. `sections` are path 0's and then path 1's, each its last input and its last output.
///
/// It runs without the rules, and where these had work to do on the way or have it at the beginning, or
/// where a section's last input is not the last output of the one before it, as after a rule, or where the
/// level has no kernel, the sections are left as they were, the pairs are not to be used, and the result is
/// `false`.
pub fn paths(
    level: Level,
    coefficients: &[f64],
    first: usize,
    sections: &mut [[f64; 4]],
    pairs: &mut [[f64; 2]],
    flush: Flush,
) -> bool {
    let count = coefficients.len();
    let Some(small) = Small::of(flush.below) else {
        return false;
    };
    let ruled = |&[_, last, _, _]: &[f64; 4]| flush.takes(last);
    let Some(kernels) = level.set().paths() else {
        return false;
    };
    if pairs.is_empty() || count == 0 || sections.iter().any(ruled) {
        return false;
    }
    let silent = silent(sections, pairs.as_flattened());
    // Path 0 has a section more where the coefficients are odd in number.
    let own = count.div_ceil(2);
    let place =
        |step: usize, path: usize| (2 * step + path < count).then_some(if path == 0 { step } else { own + step });
    let mut gathered = [0; 4];
    let mut done = true;
    // As few passes as may be, of as many levels each, but for one.
    let passes = own.div_ceil(LEVELS);
    for pass in 0..passes {
        let (from, next) = (own * pass / passes, own * (pass + 1) / passes);
        let levels = next - from;
        let mut held = [[0.0; 2]; LEVELS + 1];
        let mut taken = [[0.0; 2]; LEVELS];
        for lane in 0..2 {
            let path = first ^ lane;
            for step in 0..levels {
                let Some(section) = place(from + step, path) else {
                    continue;
                };
                let [x1, y1, _, _] = sections[section];
                if step == 0 {
                    held[0][lane] = x1;
                } else if x1.to_bits() != held[step][lane].to_bits() {
                    done = false;
                }
                held[step + 1][lane] = y1;
                taken[step][lane] = coefficients[2 * (from + step) + path];
            }
        }
        if !done {
            break;
        }
        // The path without a section in the last level is path 1.
        let lone = if 2 * next > count { 1 + (first ^ 1) } else { 0 };
        let call = Call {
            pairs: pairs.as_mut_ptr(),
            coefficients: taken.as_ptr(),
            states: held.as_mut_ptr(),
            gathered: &raw mut gathered,
            ones: pairs.len() % (levels + 2),
            rounds: pairs.len() / (levels + 2),
            bias: [small.bias(); 4],
        };
        // SAFETY: this processor has the level; the call's pointers are to as many pairs, coefficients and
        // states as the kernel of this many levels takes.
        unsafe { kernels[lone][levels - 1](&raw const call) };
        // The new states wait beside the old ones until all levels have run.
        for lane in 0..2 {
            for step in 0..levels {
                if let Some(section) = place(from + step, first ^ lane) {
                    [sections[section][2], sections[section][3]] = [held[step][lane], held[step + 1][lane]];
                }
            }
        }
    }
    let small = gathered
        .into_iter()
        .any(|gathered| small.tells(gathered) || small.tells(gathered >> 32));
    done = done && (silent || !(small || flush.takes_any(sections.iter().map(|section| section[3]))));
    for section in sections {
        *section = if done {
            [section[2], section[3], 0.0, 0.0]
        } else {
            [section[0], section[1], 0.0, 0.0]
        };
    }
    done
}
