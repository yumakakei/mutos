// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Running a cascade of recursive sections of one kind over a block of samples in place, shared by the
//! IIR filters and the elliptic halfband stages. The kind gives one section's step ([`Step`]); the
//! cascade takes its sections in groups, of which every sample goes through all sections before the
//! next ([`in_turn`]) or which run side by side, each some samples behind the one before it
//! ([`together`]). Either way every section takes its samples in order with its step's operations, so
//! that the result has the same bits however the sections are grouped and the block is divided.

use crate::flush::Flush;
use crate::scratch::Scratch;

/// How many samples run through the whole cascade before the next: few enough that they stay in the
/// first cache between its groups of sections.
pub(crate) const CHUNK: usize = 512;

/// How many samples run between two looks at the states for the rules.
const BATCH: usize = 64;

/// A kind of section's step: from a section's coefficients, its states and its input, its output and its
/// next states, before the rules. Every way of running a cascade below takes this one step, which
/// adds the products with the section's last output or states at the end, so that the next step
/// waits for as few operations as may be.
pub(crate) trait Step<const C: usize>: Copy {
    /// Which of the four states the rules concern.
    const RULED: &'static [usize];
    /// The numbers of sections that run side by side ([`together`]), from the greatest, each with the
    /// least number of samples for which they take less time than two sections after another
    /// ([`in_turn`]), by the measurements of `mutos-tools bench`.
    const SIDE_BY_SIDE: &'static [(usize, usize)];

    fn step(self, coefficients: [f64; C], states: [f64; 4], x: f64) -> (f64, [f64; 4]);

    /// Whether a section of these coefficients keeps this state at 0, as a first-order one of a structure
    /// for the second order does its second.
    fn rests(_coefficients: [f64; C], _state: usize) -> bool {
        false
    }
}

/// The rules and the count of the states that they set to 0 for not being finite.
pub(crate) struct Rules<'a> {
    pub(crate) flush: Flush,
    pub(crate) resets: &'a mut u64,
}

/// A cascade over at most [`CHUNK`] samples in place, a section for each of its states, the first section's
/// first, of `coefficients` by their place in the cascade, in groups: those of [`Step::SIDE_BY_SIDE`]
/// while there are sections and samples for them, each section LAG samples behind the one before it,
/// where the rules concern no state of theirs, and else two sections and one, [`in_turn`].
pub(crate) fn cascade<K: Step<C>, const C: usize, const LAG: usize>(
    step: K,
    coefficients: impl Fn(usize) -> [f64; C],
    states: &mut [[f64; 4]],
    samples: &mut [f64],
    rules: &mut Rules<'_>,
) {
    let (mut done, mut states) = (0, states);
    while !states.is_empty() {
        let left = states.len();
        let c = |l: usize| coefficients(done + l);
        let size = K::SIDE_BY_SIDE
            .iter()
            .find(|&&(size, least)| size <= left && least <= samples.len())
            .map(|&(size, _)| size);
        let run = match size {
            Some(8) => together::<K, 8, C, LAG>(step, core::array::from_fn(c), &mut states[..8], samples, rules.flush),
            Some(4) => together::<K, 4, C, LAG>(step, core::array::from_fn(c), &mut states[..4], samples, rules.flush),
            Some(_) => together::<K, 2, C, LAG>(step, core::array::from_fn(c), &mut states[..2], samples, rules.flush),
            None => false,
        };
        let size = match size {
            Some(size) if run => size,
            _ if left > 1 => {
                in_turn::<K, 2, C>(step, core::array::from_fn(c), &mut states[..2], samples, rules);
                2
            }
            _ => {
                in_turn::<K, 1, C>(step, core::array::from_fn(c), states, samples, rules);
                1
            }
        };
        done += size;
        states = &mut states[size..];
    }
}

/// The states of these sections that the rules concern.
fn ruled_states<K: Step<C>, const C: usize>(_: K, states: &[[f64; 4]]) -> impl Iterator<Item = f64> + '_ {
    states.iter().flat_map(|state| K::RULED.iter().map(|&k| state[k]))
}

/// Whether the rules may have had work to do on the way, had they been left out: over some samples the
/// states of each section were as small as `low`, and they are now `states`. The least of a state that
/// its section keeps at 0 says nothing.
fn concerned<K: Step<C>, const L: usize, const C: usize>(
    step: K,
    coefficients: &[[f64; C]; L],
    low: impl Fn(usize, usize) -> f64,
    states: &[[f64; 4]],
    flush: Flush,
) -> bool {
    let small = |(l, c): (usize, &[f64; C])| K::RULED.iter().any(|&k| low(l, k) < flush.below && !K::rests(*c, k));
    coefficients.iter().enumerate().any(small) || flush.takes_any(ruled_states(step, states))
}

/// Whether these states and inputs are all 0, so that the sections give nothing but zeros and their states
/// stay 0, which the rules leave as they are.
pub(crate) fn silent(states: &[[f64; 4]], inputs: &[f64]) -> bool {
    states.iter().flatten().all(|&state| state == 0.0)
        && inputs.iter().fold(0, |bits, input| bits | input.to_bits()) << 1 == 0
}

/// L sections over the samples in place, every sample through all of them before the next:
/// [`BATCH`] samples at a time without the rules, and again from where they began with the rules
/// after each sample where these had work to do on the way; with the rules at once where they have it
/// at the beginning.
fn in_turn<K: Step<C>, const L: usize, const C: usize>(
    step: K,
    coefficients: [[f64; C]; L],
    states: &mut [[f64; 4]],
    samples: &mut [f64],
    rules: &mut Rules<'_>,
) {
    let mut held: [[f64; 4]; L] = core::array::from_fn(|l| states[l]);
    let mut held_input = Scratch::<BATCH>::new();
    for samples in samples.chunks_mut(BATCH) {
        let begin = held;
        if !ruled_states(step, &begin).any(|state| rules.flush.takes(state)) {
            let input = held_input.copy_of(samples);
            let mut low = [[f64::INFINITY; 4]; L];
            for sample in samples.iter_mut() {
                for ((coefficients, state), low) in coefficients.iter().zip(&mut held).zip(&mut low) {
                    let (y, next) = step.step(*coefficients, *state, *sample);
                    *state = next;
                    for &k in K::RULED {
                        let size = next[k].abs();
                        low[k] = if size < low[k] { size } else { low[k] };
                    }
                    *sample = y;
                }
            }
            if !concerned(step, &coefficients, |l, k| low[l][k], &held, rules.flush) || silent(&begin, input) {
                continue;
            }
            samples.copy_from_slice(input);
            held = begin;
        }
        for sample in samples {
            for (coefficients, state) in coefficients.iter().zip(&mut held) {
                *sample = ruled(step, *coefficients, state, *sample, rules);
            }
        }
    }
    states.copy_from_slice(&held);
}

/// One section's step, then the rules on its states.
fn ruled<K: Step<C>, const C: usize>(
    step: K,
    coefficients: [f64; C],
    state: &mut [f64; 4],
    x: f64,
    rules: &mut Rules<'_>,
) -> f64 {
    let (y, next) = step.step(coefficients, *state, x);
    *state = next;
    for &k in K::RULED {
        rules.flush.apply(&mut state[k], rules.resets);
    }
    y
}

/// A number for each of L sections, at the start of a cache line. Where rows of 2 or 4 numbers followed
/// one another without a gap, the compiler would hold several of them in one vector of AVX-512, and
/// take it apart at every step, which the next step would wait for.
#[derive(Clone, Copy)]
#[repr(align(64))]
struct Row<const L: usize>([f64; L]);

impl<const L: usize> Row<L> {
    const ZERO: Self = Self([0.0; L]);
}

/// L sections side by side, each LAG samples behind the one before it.
struct Lanes<const L: usize, const LAG: usize> {
    /// Each of the four states, side by side over the sections.
    states: [Row<L>; 4],
    /// The sections' outputs of the last LAG steps, the last step's first: each section takes the one
    /// that the section before it gave LAG steps ago.
    past: [Row<L>; LAG],
}

impl<const L: usize, const LAG: usize> Lanes<L, LAG> {
    /// Makes `state` section l's; the states that it had.
    fn exchange(&mut self, l: usize, state: [f64; 4]) -> [f64; 4] {
        let had = self.states.map(|Row(states)| states[l]);
        for (Row(states), state) in self.states.iter_mut().zip(state) {
            states[l] = state;
        }
        had
    }
}

/// L sections over at most [`CHUNK`] samples in place, each LAG samples behind the one before it, so that
/// their steps wait for none of one another's and run side by side ([`swift`]): each section's
/// recursion, which its own next step waits for, then serves L sections. Every section takes its
/// samples in order and with the same operations as it would alone, so that the result has the same
/// bits.
///
/// Section l has its samples at the steps from LAG·l on; before them and after them its states are 0,
/// and it makes zeros of zeros. The sections run without the rules, and where these had work to do on
/// the way, or have it at the beginning, the samples and the states are left as they were, and the
/// result is `false`.
fn together<K: Step<C>, const L: usize, const C: usize, const LAG: usize>(
    step: K,
    coefficients: [[f64; C]; L],
    states: &mut [[f64; 4]],
    samples: &mut [f64],
    flush: Flush,
) -> bool {
    if ruled_states(step, states).any(|state| flush.takes(state)) {
        return false;
    }
    let side_by_side = core::array::from_fn(|k| core::array::from_fn(|l| coefficients[l][k]));
    let mut lanes = Lanes::<L, LAG> {
        states: [Row::ZERO; 4],
        past: [Row::ZERO; LAG],
    };
    // The least magnitudes of each of the four states, side by side over the sections, and of the
    // sections that have ended.
    let mut low = [Row([f64::INFINITY; L]); 4];
    let mut least = [[f64::INFINITY; 4]; L];
    let mut now = [[0.0; 4]; L];
    let mut held = Scratch::<CHUNK>::new();
    let held = held.copy_of(samples);
    let length = held.len();
    // The sections from `ended` below `begun` have a sample at step t.
    let (mut begun, mut ended, mut t) = (0, 0, 0);
    loop {
        if begun < L && t == LAG * begun {
            lanes.exchange(begun, states[begun]);
            for Row(low) in &mut low {
                low[begun] = f64::INFINITY;
            }
            begun += 1;
        }
        if t == length + LAG * ended {
            now[ended] = lanes.exchange(ended, [0.0; 4]);
            least[ended] = low.map(|Row(low)| low[ended]);
            ended += 1;
            if ended == L {
                break;
            }
        }
        let begins = if begun < L { LAG * begun } else { usize::MAX };
        let steps = begins.min(length + LAG * ended) - t;
        // The last section gives its first output LAG·(L − 1) steps after the first takes its input.
        let mut none = [0.0; LAG];
        let output = match t.checked_sub(LAG * (L - 1)) {
            Some(from) if from < length => &mut samples[from..from + steps],
            _ => &mut none[..steps],
        };
        let input = if t < length {
            &held[t..t + steps]
        } else {
            &[0.0; LAG][..steps]
        };
        swift(step, &side_by_side, &mut lanes, &mut low, input, output);
        t += steps;
    }
    if concerned(step, &coefficients, |l, k| least[l][k], &now, flush) && !silent(states, held) {
        samples.copy_from_slice(held);
        return false;
    }
    states.copy_from_slice(&now);
    true
}

/// Steps of all L sections, without the rules, each coefficient and each state side by side over the
/// sections; `low` takes the least magnitudes of each section's states that the rules concern.
///
/// The compiler makes vectors of L numbers of the loop over the sections, whatever their size on the
/// processor, and keeps the states in registers from one step to the next, on two conditions. The
/// output of the section before goes from one section to the next in a variable, not by reading the
/// outputs one place further on, which would read a vector across two that were just written and
/// wait for them; and the outputs of the last steps move along by one place at each step, so that
/// every place is fixed. The states stay behind a reference: compiled into its caller, which would
/// hold them apart, the loop is not one of vectors.
#[inline(never)]
fn swift<K: Step<C>, const L: usize, const C: usize, const LAG: usize>(
    step: K,
    coefficients: &[[f64; L]; C],
    lanes: &mut Lanes<L, LAG>,
    low: &mut [Row<L>; 4],
    input: &[f64],
    output: &mut [f64],
) {
    let (c, Lanes { states: s, past }) = (coefficients, lanes);
    for (&first, last) in input.iter().zip(output) {
        let (mut before, mut out) = (first, 0.0);
        for l in 0..L {
            let x = before;
            before = past[LAG - 1].0[l];
            let states = [s[0].0[l], s[1].0[l], s[2].0[l], s[3].0[l]];
            let (y, next) = step.step(core::array::from_fn(|k| c[k][l]), states, x);
            for d in (1..LAG).rev() {
                past[d].0[l] = past[d - 1].0[l];
            }
            past[0].0[l] = y;
            for k in 0..4 {
                s[k].0[l] = next[k];
            }
            for &k in K::RULED {
                let (size, low) = (next[k].abs(), &mut low[k].0[l]);
                *low = if size < *low { size } else { *low };
            }
            out = y;
        }
        *last = out;
    }
}
