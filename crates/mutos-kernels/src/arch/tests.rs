// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! That the kernels take what they are for: where they leave the samples to the portable form for nothing, the
//! results are the same and the time alone tells, so that the tests of the results do not. And that they
//! leave them where a rule for the states has work to do.

use super::{Cascade, paths};
use crate::flush::{Flush, Nonfinite};
use crate::iir::{Section, Structure};
use crate::level::Level;

const USUAL: Flush = Flush {
    below: f64::from_bits((1023 - 500) << 52),
    nonfinite: Nonfinite::Zero,
};

/// Noise of magnitudes from 1 to 2, whose states do not come near 0 by chance.
fn noise(length: usize) -> Vec<f64> {
    let mut state = 3_u64;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        f64::from_bits(1023 << 52 | state >> 12).copysign(if state >> 11 & 1 == 1 { 1.0 } else { -1.0 })
    };
    (0..length).map(|_| next()).collect()
}

/// A second-order section, or a first-order one, whose poles are well inside the unit circle.
fn section(index: usize) -> Section {
    let first_order = index % 3 == 2;
    Section {
        b0: 0.5,
        b1: 0.25,
        b2: if first_order { 0.0 } else { 0.125 },
        a1: -0.3,
        a2: if first_order { 0.0 } else { 0.4 },
    }
}

/// The outputs of a cascade's groups one after another, and how many of them the kernels took.
fn cascade(kernels: &Cascade, states: &mut [[f64; 4]], inputs: &[f64], flush: Flush) -> (Vec<f64>, usize) {
    let (mut signal, mut taken) = (inputs.to_vec(), 0);
    for group in 0..kernels.groups() {
        let mut out = vec![0.0; signal.len()];
        let states = &mut states[kernels.sections(group)];
        taken += usize::from(kernels.run(group, states, &signal, &mut out, flush));
        signal = out;
    }
    (signal, taken)
}

#[test]
fn the_kernels_of_the_cascades_take_noise_and_silence() {
    for level in Level::available() {
        for structure in [Structure::DirectI, Structure::TransposedII, Structure::StateVariable] {
            for count in 1..=17 {
                let sections: Vec<Section> = (0..count).map(section).collect();
                let coefficients: Vec<_> = sections.iter().map(|section| structure.coefficients(section)).collect();
                let what = format!("{structure:?} of {count} sections at {}", level.name());
                let Some(kernels) = Cascade::new(level, structure, &coefficients).expect("a layout") else {
                    assert!(level == Level::PORTABLE || count == 1, "{what}: no kernels");
                    continue;
                };
                // Only a section alone may have none, or one for more samples than these.
                let mut groups = 0..kernels.groups();
                assert!(
                    groups.all(|group| kernels.kernel(group, 64).is_some() || kernels.sections(group).len() == 1),
                    "{what}: no kernel for 64 samples"
                );
                let wanted = |samples| {
                    (0..kernels.groups())
                        .filter(|&group| kernels.kernel(group, samples).is_some())
                        .count()
                };
                let mut states = vec![[0.0; 4]; count];
                // From rest, on, and into silence, whose first samples find states that are not small.
                for inputs in [noise(64), noise(511), vec![0.0; 64]] {
                    let (_, taken) = cascade(&kernels, &mut states, &inputs, USUAL);
                    assert_eq!(taken, wanted(inputs.len()), "{what} on {} samples", inputs.len());
                }
                // Silence, from rest.
                let mut rest = vec![[0.0; 4]; count];
                let (out, taken) = cascade(&kernels, &mut rest, &[0.0; 100], USUAL);
                assert_eq!(taken, wanted(100), "{what} on silence");
                assert!(
                    out.iter().chain(rest.iter().flatten()).all(|&x| x == 0.0),
                    "{what} on silence"
                );
                // A state that the rules concern: the kernels leave the samples and the states.
                for (index, value) in [(count / 2, f64::NAN), (count - 1, 1e-200)] {
                    let mut states = vec![[1.0; 4]; count];
                    // The one of direct form I's states that the rules concern is the last output.
                    states[index][if structure == Structure::DirectI { 2 } else { 0 }] = value;
                    let before = states.clone();
                    let (_, taken) = cascade(&kernels, &mut states, &noise(64), USUAL);
                    let group = (0..kernels.groups()).find(|&group| kernels.sections(group).contains(&index));
                    let group = group.expect("its group");
                    let others = wanted(64) - usize::from(kernels.kernel(group, 64).is_some());
                    assert_eq!(taken, others, "{what} from a state of {value:e}");
                    for section in kernels.sections(group) {
                        let same = |a: &[f64; 4], b: &[f64; 4]| a.map(f64::to_bits) == b.map(f64::to_bits);
                        assert!(
                            same(&states[section], &before[section]),
                            "{what}: states left as they were"
                        );
                    }
                }
            }
        }
    }
}

/// Both paths over the pairs by one section after another, the first lane's path `first`.
fn plain(coefficients: &[f64], first: usize, states: &mut [[f64; 2]], pairs: &mut [[f64; 2]]) {
    for (index, (&a, [x1, y1])) in coefficients.iter().zip(states).enumerate() {
        for pair in &mut *pairs {
            let x = pair[(index % 2) ^ first];
            let y = (-a).mul_add(*y1, a.mul_add(x, *x1));
            (*x1, *y1, pair[(index % 2) ^ first]) = (x, y, y);
        }
    }
}

#[test]
fn the_kernels_of_the_paths_take_noise_and_silence() {
    for level in Level::available() {
        for count in 1..=17_u32 {
            let coefficients: Vec<f64> = (1..=count).map(|c| f64::from(c) / f64::from(count + 1)).collect();
            for first in 0..2 {
                let what = format!("{count} sections, path {first} first, at {}", level.name());
                let mut sections = vec![[0.0; 4]; coefficients.len()];
                let mut states = vec![[0.0; 2]; coefficients.len()];
                let kernels = level != Level::PORTABLE;
                for length in [2, 63, 256] {
                    let mut pairs = noise(2 * length);
                    let pairs = pairs.as_chunks_mut::<2>().0;
                    let mut wanted = pairs.to_vec();
                    plain(&coefficients, first, &mut states, &mut wanted);
                    let taken = paths(level, &coefficients, first, &mut sections, pairs, USUAL);
                    assert_eq!(taken, kernels, "{what} on {length} pairs");
                    assert!(
                        !taken || pairs == wanted,
                        "{what} on {length} pairs is the plain recursion"
                    );
                    if taken {
                        // The sections are path 0's, those of even place, and then path 1's.
                        let order = (0..sections.len()).step_by(2).chain((1..sections.len()).step_by(2));
                        let held = sections.iter().map(|&[x1, y1, ..]| [x1, y1]);
                        assert!(held.eq(order.map(|index| states[index])), "{what}: the states");
                    }
                }
                let mut silence = [[0.0; 2]; 100];
                sections.fill([0.0; 4]);
                let taken = paths(level, &coefficients, first, &mut sections, &mut silence, USUAL);
                assert_eq!(taken, kernels, "{what} on silence");
                assert!(silence.as_flattened().iter().all(|&x| x == 0.0), "{what} on silence");
                // A state below the threshold.
                sections[0][1] = 1e-200;
                let before = sections.clone();
                let mut pairs = noise(128);
                let taken = paths(
                    level,
                    &coefficients,
                    first,
                    &mut sections,
                    pairs.as_chunks_mut().0,
                    USUAL,
                );
                assert!(!taken && sections == before, "{what} from a small state");
            }
        }
    }
}
