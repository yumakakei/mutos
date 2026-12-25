// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The IIR filters run on any signal (`mutos_kernels::iir`), held to what they promise: outputs within their bounds of the
//! exact recursion, at every level, for one signal and for several, however the input is divided and across a snapshot.
//!
//! The exact recursion is that of the sections in the plan's structure, by its coefficients in double-double, and the bounds are
//! a posteriori: each output and each state of a section is a sum of terms, which errs by at most γ(m) of the sum of their
//! magnitudes in whichever order it is taken, m the most roundings that a term goes through, that of its coefficient among
//! them, and the error reaches the cascade's
//! output by a response that the recursion itself gives where it is injected there. The sums are those of the forms in
//! which the sections run (`forms`), and those of the plan's structure where it runs by these.

use mutos_kernels::iir::design::{Kind, Matched, cookbook, matched};
use mutos_kernels::iir::prototype::{
    Normalization, bessel, butterworth, chebyshev_i, chebyshev_ii, elliptic, linkwitz_riley,
};
use mutos_kernels::iir::transform::{self, Band};
use mutos_kernels::iir::{COEFFICIENTS, Filter, Flush, Nonfinite, Plan, Section, Structure};
use mutos_kernels::level::Level;
use mutos_math::dd::DoubleDouble;

use super::errors::{LARGE, Number, Reach, Reference, Reset, TINY, Window, counted, gamma, variance};
use super::forms::{Errors, Space};

/// 2⁻⁵⁰⁰, `engine.flush_below`'s default.
pub const BELOW: f64 = f64::from_bits((1023 - 500) << 52);

/// The places of a section where errors enter: the state-variable structure's x − s₂; the sums that become the states s₁ and
/// s₂; the output; and direct form I's last output as a state alone, which the rule of `engine.flush_below` changes when the
/// output is given.
const PLACES: usize = 5;
const DIFFERENCE: usize = 0;
const FIRST: usize = 1;
const SECOND: usize = 2;
const OUTPUT: usize = 3;
const KEPT: usize = 4;

/// Reads bytes from the front, 0 once they run out.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn byte(&mut self) -> u8 {
        let (&first, rest) = self.0.split_first().unwrap_or((&0, &[]));
        self.0 = rest;
        first
    }

    fn word(&mut self) -> u64 {
        let mut word = [0; 8];
        for byte in &mut word {
            *byte = self.byte();
        }
        u64::from_le_bytes(word)
    }
}

/// The 53 high bits of a word as a number in [0, 1).
fn unit(word: u64) -> f64 {
    let high = u32::try_from(word >> 43).expect("21 bits");
    let low = u32::try_from((word >> 11) & 0xFFFF_FFFF).expect("32 bits");
    f64::from(high).mul_add(4_294_967_296.0, f64::from(low)) * 2.0_f64.powi(-53)
}

/// Sections of the bytes, by the two low bits of their first byte: 1 takes five binary64 of all
/// their bits as one section's coefficients; 2 a design of an order from 1 to 16, of the family of
/// bits 2 to 4 (Butterworth, Chebyshev I and II, Bessel by delay and by magnitude, elliptic,
/// Linkwitz and Riley), the order in the next byte, a ripple or an attenuation and two edges in
/// three words mapped onto [0.01, 120) decibels and [0, 1/2), and for the elliptic one an
/// attenuation above its ripple by a fourth word mapped onto [0.01, 120) decibels, in the band of
/// bits 5 and 6; 3 a matched design
/// of the kind of bits 2 and 3; and else a cookbook design of the kind of bits 2 to 4; each of a
/// frequency, a Q and a gain that three words map onto [0, 1/2), [0.05, 20.05) and [−60, 60)
/// decibels. A design that cannot be made gives none.
fn take(reader: &mut Reader<'_>, sections: &mut Vec<Section>) -> bool {
    let choice = reader.byte();
    match choice & 3 {
        1 => {
            let [b0, b1, b2, a1, a2] = [0; 5].map(|_| f64::from_bits(reader.word()));
            sections.push(Section::given([b0, b1, b2, a1, a2]));
            true
        }
        2 => {
            let order = u32::from(reader.byte() % 16) + 1;
            let parameter = unit(reader.word()).mul_add(120.0, 0.01);
            let (first, second) = (unit(reader.word()) * 0.5, unit(reader.word()) * 0.5);
            let (low, high) = (first.min(second), first.max(second));
            let prototype = match (choice >> 2) & 7 {
                0 => butterworth(order),
                1 => chebyshev_i(order, parameter),
                2 => chebyshev_ii(order, parameter),
                3 => bessel(order, Normalization::Delay),
                4 => bessel(order, Normalization::Magnitude),
                5 => elliptic(order, parameter, parameter + unit(reader.word()).mul_add(120.0, 0.01)),
                _ => linkwitz_riley(2 * order),
            };
            let band = match (choice >> 5) & 3 {
                0 => Band::Lowpass { edge: first },
                1 => Band::Highpass { edge: first },
                2 => Band::Bandpass { low, high },
                _ => Band::Bandstop { low, high },
            };
            match prototype.and_then(|prototype| transform::sections(&prototype, band)) {
                Ok(designed) => {
                    sections.extend_from_slice(&designed);
                    true
                }
                Err(_) => false,
            }
        }
        3 => {
            let kind = [Matched::Lowpass, Matched::Highpass, Matched::Bandpass, Matched::Peaking]
                [usize::from((choice >> 2) & 3)];
            let frequency = unit(reader.word()) * 0.5;
            let quality = unit(reader.word()).mul_add(20.0, 0.05);
            let gain = unit(reader.word()).mul_add(120.0, -60.0);
            match matched(kind, frequency, quality, gain) {
                Ok(design) => {
                    sections.push(design.section);
                    true
                }
                Err(_) => false,
            }
        }
        _ => {
            let kind = [
                Kind::Lowpass,
                Kind::Highpass,
                Kind::Bandpass,
                Kind::Notch,
                Kind::Allpass,
                Kind::Peaking,
                Kind::LowShelf,
                Kind::HighShelf,
            ][usize::from((choice >> 2) & 7)];
            let frequency = unit(reader.word()) * 0.5;
            let quality = unit(reader.word()).mul_add(20.0, 0.05);
            let gain = unit(reader.word()).mul_add(120.0, -60.0);
            match cookbook(kind, frequency, quality, gain) {
                Ok(section) => {
                    sections.push(section);
                    true
                }
                Err(_) => false,
            }
        }
    }
}

/// A plan of sections and its filter on the numbers that any bytes give, held to what they
/// promise.
///
/// The first byte's two lowest bits choose the structure (direct form I, transposed direct form
/// II, or the state-variable structure for 2 and 3), its bits 2 to 4 the number of sections, at
/// most 4, its bit 5 whether the threshold of `engine.flush_below` is read or is 2⁻⁵⁰⁰, and its
/// bit 6 whether non-finite states are kept. Then come the sections ([`take`]), the threshold,
/// eight bytes of seed for the divisions of the input, and the numbers, each eight bytes of any
/// bits. A plan that cannot be made ends the property. Then, at each level of instruction set that the
/// processor has, the outputs lie within their bounds of the exact ones ([`Reference::holds`]):
///
/// - of the input in one call, and divided at points that the seed chooses;
/// - from a snapshot taken at one of them and restored;
/// - of each of several signals that run side by side, and then go on by themselves.
pub fn filter(bytes: &[u8]) {
    let mut reader = Reader(bytes);
    let flags = reader.byte();
    let structure = match flags & 3 {
        0 => Structure::DirectI,
        1 => Structure::TransposedII,
        _ => Structure::StateVariable,
    };
    let count = usize::from((flags >> 2) & 7) % 5;
    let mut sections = Vec::new();
    for _ in 0..count {
        if !take(&mut reader, &mut sections) {
            return;
        }
    }
    let below = f64::from_bits(reader.word());
    let flush = Flush {
        below: if flags & 32 == 32 { below } else { BELOW },
        nonfinite: if flags & 64 == 64 {
            Nonfinite::Keep
        } else {
            Nonfinite::Zero
        },
    };
    let seed = reader.word();
    let numbers: Vec<f64> = reader
        .0
        .as_chunks::<8>()
        .0
        .iter()
        .map(|chunk| f64::from_le_bytes(*chunk))
        .collect();
    let Ok(mut plan) = Plan::new(&sections, structure) else {
        return;
    };
    // The numbers, and from two to five signals of them, each from another place on and round to it.
    let count = usize::try_from(seed % 4).expect("a small number") + 2;
    let signals: Vec<Vec<f64>> = (0..count)
        .map(|index| {
            let mut signal = numbers.clone();
            signal.rotate_left(numbers.len() * index / count);
            signal
        })
        .collect();
    let responses = Responses::new(&plan, numbers.len());
    let references: Vec<Reference> = signals
        .iter()
        .map(|signal| reference(&plan, &responses, signal, flush))
        .collect();
    for level in Level::available() {
        plan = plan.at(level).expect("a plan at the level");
        running(&plan, &numbers, flush, seed, &references[0]);
        side_by_side(&plan, &signals, flush, seed, &references);
    }
}

/// Where the seed divides so many numbers, from 0 to their end.
fn cuts(seed: u64, length: usize) -> Vec<usize> {
    let mut state = seed;
    let mut points = vec![0, length];
    for _ in 0..(seed % 7) {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let n = u64::try_from(length).expect("a count") + 1;
        points.push(usize::try_from((state >> 33) % n).expect("a point"));
    }
    points.sort_unstable();
    points
}

/// The promises of running several signals side by side, the input divided at points that the seed chooses, the last part of
/// it by each filter alone.
fn side_by_side(plan: &Plan, signals: &[Vec<f64>], flush: Flush, seed: u64, references: &[Reference]) {
    let length = signals[0].len();
    let mut filters: Vec<Filter> = signals.iter().map(|_| Filter::new(plan).expect("a filter")).collect();
    let mut outputs = vec![vec![0.0; length]; signals.len()];
    let points = cuts(seed, length);
    let last = points.len() - 2;
    for (index, pair) in points.windows(2).enumerate() {
        let part = pair[0]..pair[1];
        let inputs: Vec<&[f64]> = signals.iter().map(|signal| &signal[part.clone()]).collect();
        let mut parts: Vec<&mut [f64]> = outputs.iter_mut().map(|output| &mut output[part.clone()]).collect();
        if index < last || last == 0 {
            Filter::run_all(&mut filters, plan, &inputs, &mut parts, flush);
        } else {
            for ((filter, input), output) in filters.iter_mut().zip(inputs).zip(parts) {
                filter.run(plan, input, output, flush);
            }
        }
    }
    for (index, (output, reference)) in outputs.iter().zip(references).enumerate() {
        reference.holds(format_args!("signal {index} beside others, {}", form(plan)), 0, output);
    }
}

/// The promises of running a plan's filter on these numbers.
fn running(plan: &Plan, numbers: &[f64], flush: Flush, seed: u64, reference: &Reference) {
    let mut filter = Filter::new(plan).expect("a filter");
    let mut whole = vec![0.0; numbers.len()];
    filter.run(plan, numbers, &mut whole, flush);
    reference.holds(format_args!("in one call, {}", form(plan)), 0, &whole);
    // Divided, with a snapshot at the second cut.
    let points = cuts(seed, numbers.len());
    let mut fresh = Filter::new(plan).expect("a filter");
    let mut parts = vec![0.0; numbers.len()];
    let mut snapshot = None;
    for (index, pair) in points.windows(2).enumerate() {
        if index == 1 {
            snapshot = Some((fresh.try_clone().expect("a snapshot"), pair[0]));
        }
        fresh.run(plan, &numbers[pair[0]..pair[1]], &mut parts[pair[0]..pair[1]], flush);
    }
    reference.holds(format_args!("divided, {}", form(plan)), 0, &parts);
    if let Some((snapshot, at)) = snapshot {
        let mut restored = Filter::new(plan).expect("a filter");
        restored.copy_from(&snapshot);
        let mut out = vec![0.0; numbers.len() - at];
        restored.run(plan, &numbers[at..], &mut out, flush);
        reference.holds(format_args!("from a snapshot, {}", form(plan)), at, &out);
    }
}

/// What a plan runs, for a message.
pub fn form(plan: &Plan) -> String {
    format!(
        "{:?} of {} sections at {}",
        plan.structure(),
        plan.sections().len(),
        plan.level().name()
    )
}

/// One sample of one section: its output, and the states after it, before the rules. `errors` are added to the sums at their
/// places as they are formed.
#[expect(
    clippy::many_single_char_names,
    reason = "the names of the recursions that the documentation of Filter states"
)]
fn step<N: Number>(
    structure: Structure,
    coefficients: &[N; COEFFICIENTS],
    states: &mut [N; 4],
    x: N,
    errors: &[f64; PLACES],
) -> N {
    let error = |place: usize| N::of(errors[place]);
    match structure {
        Structure::DirectI => {
            let (&[b0, b1, b2, a1, a2, ..], [x1, x2, y1, y2]) = (coefficients, *states);
            let y = x.times(b0) + x1.times(b1) + x2.times(b2) - y1.times(a1) - y2.times(a2) + error(OUTPUT);
            *states = [x, x1, y + error(KEPT), y1];
            y
        }
        Structure::TransposedII => {
            let (&[b0, e1, e2, a1, a2, ..], [s1, s2, ..]) = (coefficients, *states);
            let first = s2 + x.times(e1) - s1.times(a1) + error(FIRST);
            let second = x.times(e2) - s1.times(a2) + error(SECOND);
            *states = [first, second, N::of(0.0), N::of(0.0)];
            s1 + x.times(b0) + error(OUTPUT)
        }
        Structure::StateVariable => {
            let (&[b0, n1, n2, h, q, p, d], [s1, s2, ..]) = (coefficients, *states);
            let v = x - s2 + error(DIFFERENCE);
            let first = s1 - s1.times(d) + v.times(h) + error(FIRST);
            let second = s2 + s1.times(q) + v.times(p) + error(SECOND);
            *states = [first, second, N::of(0.0), N::of(0.0)];
            x.times(b0) + s1.times(n1) + s2.times(n2) + error(OUTPUT)
        }
    }
}

/// The most roundings that a term of the sum at each place goes through, in whichever order it is taken and whether or not its
/// product is rounded by itself: as many as it has terms, the state-variable structure's x − s₂ taken apart, and one of its
/// coefficient.
fn roundings(structure: Structure) -> [u32; PLACES] {
    match structure {
        Structure::DirectI => [0, 0, 0, 6, 0],
        Structure::TransposedII => [0, 4, 3, 3, 0],
        Structure::StateVariable => [0, 5, 5, 4, 0],
    }
}

/// Of one sample of a section, before it is taken: the sum of the magnitudes of the terms at each place, and the variance of
/// what is rounded there in the order that the documentation of `Filter` states, no unit of a last place being below `least`;
/// `None` where a sum of finite numbers passes [`LARGE`].
#[expect(
    clippy::many_single_char_names,
    reason = "the names of the recursions that the documentation of Filter states"
)]
fn sizes(
    structure: Structure,
    coefficients: &[f64; COEFFICIENTS],
    states: &[DoubleDouble; 4],
    x: DoubleDouble,
    least: f64,
) -> Option<([f64; PLACES], [f64; PLACES])> {
    let x = x.hi;
    let states = states.map(|state| state.hi);
    // The terms of a sum, each a coefficient and what it is multiplied by, and what is rounded as they are added in turn: the
    // first product, where it is one, and every sum.
    let of = |terms: &[(f64, f64)]| {
        let (mut most, mut sum, mut variances) = (0.0_f64, 0.0_f64, 0.0_f64);
        for &(coefficient, number) in terms {
            let term = coefficient * number;
            most += term.abs();
            sum += term;
            if sum - number != 0.0 {
                variances += variance(sum, least);
            }
        }
        let finite = terms.iter().all(|(_, number)| number.is_finite());
        (!finite || most <= LARGE).then_some((most, variances))
    };
    let nothing = (0.0, 0.0);
    let places = match structure {
        Structure::DirectI => {
            let (&[b0, b1, b2, a1, a2, ..], [x1, x2, y1, y2]) = (coefficients, states);
            let y = of(&[(b2, x2), (b1, x1), (b0, x), (-a2, y2), (-a1, y1)])?;
            [nothing, nothing, nothing, y, nothing]
        }
        Structure::TransposedII => {
            let (&[b0, e1, e2, a1, a2, ..], [s1, s2, ..]) = (coefficients, states);
            let first = of(&[(1.0, s2), (e1, x), (-a1, s1)])?;
            [
                nothing,
                first,
                of(&[(e2, x), (-a2, s1)])?,
                of(&[(1.0, s1), (b0, x)])?,
                nothing,
            ]
        }
        Structure::StateVariable => {
            let (&[b0, n1, n2, h, q, p, d], [s1, s2, ..]) = (coefficients, states);
            let v = of(&[(1.0, x), (-1.0, s2)])?;
            // The magnitudes for any order, x − s₂ taken apart, and the roundings of that of the documentation.
            let state = |own: f64, by: f64, factor: f64| {
                let (most, _) = of(&[(1.0, own), (by, s1), (factor, x), (-factor, s2)])?;
                Some((most, of(&[(1.0, own), (by, s1), (factor, x - s2)])?.1))
            };
            let y = of(&[(n2, s2), (n1, s1), (b0, x)])?;
            [v, state(s1, -d, h)?, state(s2, q, p)?, y, nothing]
        }
    };
    Some((places.map(|(most, _)| most), places.map(|(_, variances)| variances)))
}

/// How an error at each place of each section of a plan reaches the cascade's output within a run of some length.
#[derive(Debug)]
pub struct Responses {
    /// At those of the plan's structure.
    own: Vec<[Reach; PLACES]>,
    /// Where the sections run in states of their own.
    running: Option<Vec<Running>>,
}

/// A section that runs in states of its own.
#[derive(Debug)]
struct Running {
    space: Space,
    /// How an error of an output reaches the cascade's, which no state takes, and one of each state.
    output: Reach,
    states: [Reach; 2],
}

impl Responses {
    #[must_use]
    pub fn new(plan: &Plan, length: usize) -> Self {
        let count = plan.sections().len();
        let taken: &[usize] = match plan.structure() {
            Structure::DirectI => &[OUTPUT, KEPT],
            Structure::TransposedII => &[FIRST, SECOND, OUTPUT],
            Structure::StateVariable => &[DIFFERENCE, FIRST, SECOND, OUTPUT],
        };
        let of = |section: usize| {
            let mut reaches = [Reach::default(); PLACES];
            for &place in taken {
                reaches[place] = Reach::through(|size| {
                    let mut states = vec![[0.0; 4]; count - section];
                    let mut most = vec![0.0_f64; count - section];
                    let reach = Reach::of_size(length, size, |n| {
                        let mut value = 0.0;
                        for (index, (states, most)) in states.iter_mut().zip(&mut most).enumerate() {
                            let mut errors = [0.0; PLACES];
                            if n == 0 && index == 0 {
                                errors[place] = size;
                            }
                            let coefficients = &plan.coefficients()[section + index];
                            value = step(plan.structure(), coefficients, states, value, &errors);
                            *most = value.abs().max(*most);
                        }
                        (value, largest(&states))
                    });
                    (reach, least(&most))
                });
            }
            reaches
        };
        let spaces: Option<Vec<Space>> = plan
            .sections()
            .iter()
            .map(|section| Space::new(plan.structure(), section))
            .collect();
        let running = spaces.map(|spaces| {
            // From an output of the section, or from its states before a sample.
            let reach = |section: usize, begin: [f64; 2], output: f64| {
                Reach::through(|size| {
                    let mut states = vec![[0.0; 2]; count - section];
                    let mut most = vec![0.0_f64; count - section];
                    states[0] = begin.map(|state| state * size);
                    let reach = Reach::of_size(length, size, |n| {
                        let mut value = spaces[section].step(&mut states[0], 0.0);
                        if n == 0 {
                            value += output * size;
                        }
                        most[0] = value.abs().max(most[0]);
                        let after = spaces[section + 1..].iter().zip(&mut states[1..]);
                        for ((space, states), most) in after.zip(&mut most[1..]) {
                            value = space.step(states, value);
                            *most = value.abs().max(*most);
                        }
                        (value, largest(&states))
                    });
                    (reach, least(&most))
                })
            };
            let each = spaces.iter().enumerate().map(|(section, space)| Running {
                space: space.clone(),
                output: reach(section, [0.0; 2], 1.0),
                states: [reach(section, [1.0, 0.0], 0.0), reach(section, [0.0, 1.0], 0.0)],
            });
            each.collect()
        });
        Self {
            own: (0..count).map(of).collect(),
            running,
        }
    }
}

/// The least of these numbers.
fn least(numbers: &[f64]) -> f64 {
    numbers.iter().copied().fold(f64::INFINITY, f64::min)
}

/// The largest magnitude among these states.
fn largest<const N: usize>(states: &[[f64; N]]) -> f64 {
    states.iter().flatten().fold(0.0, |most, state| state.abs().max(most))
}

/// The exact run of a plan's cascade from rest over this input, and the bounds of the error of any form of it, by the plan's
/// `responses` over at least as many samples.
///
/// The rule for states that are not finite applies as the plan's filter applies it. That of `engine.flush_below` does not, as
/// what it takes away is an error of the filter's, of less than the threshold wherever and whenever it sets a state to 0.
/// Numbers so small that binary64 holds few of their digits are taken 2⁶⁰⁰ times as large, exactly.
#[must_use]
pub fn reference(plan: &Plan, responses: &Responses, input: &[f64], flush: Flush) -> Reference {
    let mut states = vec![[DoubleDouble::from_f64(0.0); 4]; plan.sections().len()];
    let largest = input
        .iter()
        .filter(|x| x.is_finite())
        .fold(0.0_f64, |most, x| most.max(x.abs()));
    let up = if largest > 0.0 && largest < 2.0_f64.powi(-600) {
        600
    } else {
        0
    };
    let scale = 2.0_f64.powi(up);
    let input: Vec<DoubleDouble> = input.iter().map(|&x| DoubleDouble::from_f64(x * scale)).collect();
    let mut made = from_states(plan, responses, &mut states, input, flush, scale);
    if up > 0 {
        for y in &mut made.outputs {
            *y = y.scaled(-up);
        }
        (made.worst, made.usual) = (made.worst / scale, made.usual / scale);
    }
    // What the scaling back rounds.
    made.worst += TINY;
    made
}

/// [`reference`] from these states on, which are those after the input then, all numbers `scale` times as large.
pub fn from_states(
    plan: &Plan,
    responses: &Responses,
    states: &mut [[DoubleDouble; 4]],
    input: Vec<DoubleDouble>,
    flush: Flush,
    scale: f64,
) -> Reference {
    let structure = plan.structure();
    // Only a number that is not finite sets a state to 0. It has samples run by the plan's structure where others do not,
    // and so may one that is finite, but so large that a state in which a section runs passes binary64's numbers.
    let finite = input.iter().chain(states.as_flattened()).all(|x| x.hi.is_finite());
    let exact = Exact {
        structure,
        least: TINY * scale,
        // A state that it sets to 0 is a number of binary64, however large the threshold.
        below: if flush.below > 0.0 {
            (flush.below * scale).min(f64::MAX)
        } else {
            0.0
        },
        nonfinite: flush.nonfinite,
        keeps: !finite && flush.nonfinite == Nonfinite::Zero,
    };
    let mut passages = Vec::new();
    let mut reset = vec![false; input.len()];
    // What the errors of the plan's structure add to the bound, where samples go through it that the sections would
    // otherwise run in states of their own; and whether some may.
    let (mut again, mut over_again) = (0.0_f64, !finite);
    let (mut signal, mut worst, mut squares) = (input, 0.0_f64, 0.0_f64);
    for (index, states) in states.iter_mut().enumerate() {
        let coefficients = &structure.realize(&plan.sections()[index]);
        let running = responses.running.as_ref().map(|running| &running[index]);
        let begin = running.map_or([0.0; 2], |running| running.space.passage(states, 0.0).map(counted));
        let walk = exact.walk(
            coefficients,
            states,
            &mut signal,
            &mut reset,
            running.map(|running| &running.space),
        );
        let reaches = &responses.own[index];
        let mut allowed = Errors::default();
        over_again |= walk.large;
        if let Some(running) = running {
            let (errors, most) = running.space.worst(&walk.before, &walk.inputs, exact.least);
            allowed = errors;
            over_again |= most > LARGE;
            worst += running.output.worst_of(allowed.output);
            let small = running.space.small(exact.below);
            for (state, reach) in running.states.iter().enumerate() {
                worst += reach.spread_of(allowed.states[state] + begin[state]) + reach.worst_of(small[state]);
                again += reach.worst_of(walk.over[state]);
                allowed.states[state] += small[state] + walk.over[state];
            }
        }
        let count = f64::from(u32::try_from(signal.len().max(1)).expect("a count of samples"));
        for (place, reach) in reaches.iter().enumerate() {
            let sum = if running.is_none() { &mut worst } else { &mut again };
            *sum += reach.worst_of(exact.error(place, walk.most[place]));
            if running.is_none() || !finite {
                squares = reach.squares.mul_add(walk.variances[place] / count, squares);
            }
        }
        if running.is_none() {
            for &(_, place) in exact.ruled() {
                worst += reaches[place].worst_of(exact.below);
            }
        }
        passages.push(Passage {
            coefficients: plan.coefficients()[index],
            samples: walk.samples,
            space: running.map(|running| running.space.clone()),
            allowed,
        });
    }
    if over_again {
        worst += again;
    }
    // An infinite threshold, or a response beyond binary64, bounds nothing, whatever it is multiplied by.
    let worst = if worst.is_nan() { f64::INFINITY } else { worst };
    Reference {
        outputs: signal,
        // The magnitudes are those of the exact terms, and the double-double's own roundings some u² of them.
        worst: worst * (1.0 + 2.0_f64.powi(-20)),
        usual: squares.sqrt(),
        reset: exact.keeps.then(|| -> Box<dyn Reset> {
            Box::new(Passages {
                structure,
                sections: passages,
                scale,
            })
        }),
    }
}

/// Panics unless the states of section `index` that a filter leaves after a run, `got`, lie near those of the exact run, `want`,
/// by the bounds of an output of the cascade up to the section before it and up to it, `outputs`.
///
/// Direct form I's states are the last outputs of both themselves. Of another structure's, the next two outputs of the section
/// tell, where nothing more comes in, and neither errs by more than any other output does, but for what going over from the
/// states in which the section runs to these rounds.
///
/// # Panics
///
/// As that says, or if the plan's sections run by its structure.
pub fn left_near(
    what: impl std::fmt::Display,
    (plan, responses): (&Plan, &Responses),
    index: usize,
    (got, want): (&[f64; 4], &[DoubleDouble; 4]),
    [before, own]: [f64; 2],
) {
    let differences: [DoubleDouble; 4] = std::array::from_fn(|at| DoubleDouble::from_f64(got[at]) - want[at]);
    let running = responses
        .running
        .as_ref()
        .expect("sections that run in states of their own");
    let space = &running[index].space;
    let (errors, bounds) = if plan.structure() == Structure::DirectI {
        (
            differences.map(|difference| difference.hi.abs()).to_vec(),
            vec![before, before, own, own],
        )
    } else {
        let passage = space.next_two(space.passage(want, 0.0));
        let next = space.next_two(space.of(&differences)).map(f64::abs);
        // The second state of the state-variable structure stays 0 in a section of the first order.
        let first = plan.structure() == Structure::StateVariable && plan.sections()[index].is_first_order();
        let count = if first { 1 } else { 2 };
        (next[..count].to_vec(), passage.map(|over| own + over.abs()).to_vec())
    };
    for (state, (error, bound)) in errors.iter().zip(bounds).enumerate() {
        assert!(
            *error <= bound,
            "{what}: state {state} of section {index} left {error:e} off, beyond {bound:e}"
        );
    }
}

/// How the exact runs of a plan's sections go, on numbers some times as large as the signal's.
struct Exact {
    structure: Structure,
    /// The least unit of a last place, and the threshold of `engine.flush_below`, as many times as large.
    least: f64,
    below: f64,
    nonfinite: Nonfinite,
    /// Whether what each sample errs by is kept, as a state may be set to 0.
    keeps: bool,
}

/// An exact run of a section.
struct Walk {
    /// The largest sum of the magnitudes of the terms at each place, and the variances of what is rounded there, all
    /// samples'.
    most: [f64; PLACES],
    variances: [f64; PLACES],
    samples: Vec<Sample>,
    /// The states in which the section runs, before each sample, and what goes in; and what going over to them from
    /// those of its structure errs by, at most.
    before: Vec<[f64; 2]>,
    inputs: Vec<f64>,
    over: [f64; 2],
    /// Whether a sum passes [`LARGE`], or a state in which the section runs does.
    large: bool,
}

impl Exact {
    /// The states that the rules concern, and the places where the rule of `engine.flush_below` changes them.
    fn ruled(&self) -> &'static [(usize, usize)] {
        match self.structure {
            Structure::DirectI => &[(2, KEPT)],
            Structure::TransposedII | Structure::StateVariable => &[(0, FIRST), (1, SECOND)],
        }
    }

    /// What a sum at a place errs by at most, by the magnitudes of its terms.
    fn error(&self, place: usize, terms: f64) -> f64 {
        let roundings = roundings(self.structure)[place];
        gamma(roundings).mul_add(terms, f64::from(roundings) * self.least)
    }

    /// A section over a signal, which becomes that of its outputs, as far as they are known, and its states those after
    /// it. `reset` tells of each input whether the rule set it to 0 as the last output of the section before, and then
    /// the same of the outputs, in direct form I, where these are states.
    fn walk(
        &self,
        coefficients: &[DoubleDouble; COEFFICIENTS],
        states: &mut [DoubleDouble; 4],
        signal: &mut Vec<DoubleDouble>,
        reset: &mut [bool],
        space: Option<&Space>,
    ) -> Walk {
        let mut walk = Walk {
            most: [0.0; PLACES],
            variances: [0.0; PLACES],
            samples: Vec::new(),
            before: Vec::new(),
            inputs: Vec::new(),
            over: [0.0; 2],
            large: false,
        };
        let mut known = signal.len();
        let rounded_once = coefficients.map(DoubleDouble::to_f64);
        for (n, value) in signal.iter_mut().enumerate() {
            let Some((terms, rounded)) = sizes(self.structure, &rounded_once, states, *value, self.least) else {
                known = n;
                walk.large = true;
                break;
            };
            for place in 0..PLACES {
                walk.most[place] = walk.most[place].max(counted(terms[place]));
                if rounded[place].is_finite() {
                    walk.variances[place] += rounded[place];
                }
            }
            if let Some(space) = space {
                walk.before.push(space.of(states));
                walk.inputs.push(value.hi);
                let over = space.passage(states, self.error(OUTPUT, counted(terms[OUTPUT])));
                for (most, over) in walk.over.iter_mut().zip(over) {
                    *most = most.max(counted(over));
                }
            }
            *value = step(self.structure, coefficients, states, *value, &[0.0; PLACES]);
            // In direct form I the last input is the last output of the section before, which may have been set to 0.
            let mut zeroed = [self.structure == Structure::DirectI && reset[n], false, false, false];
            for &(state, _) in self.ruled() {
                zeroed[state] = self.nonfinite == Nonfinite::Zero && !states[state].hi.is_finite();
            }
            for (state, zeroed) in states.iter_mut().zip(zeroed) {
                if zeroed {
                    *state = DoubleDouble::from_f64(0.0);
                }
            }
            reset[n] = zeroed[2];
            if let Some(space) = space {
                walk.large |= !space.of(states).iter().all(|state| state.abs() <= LARGE);
            }
            if self.keeps {
                let mut errors = std::array::from_fn(|place| self.error(place, counted(terms[place])));
                for &(_, place) in self.ruled() {
                    errors[place] += self.below;
                }
                walk.samples.push(Sample { errors, zeroed });
            }
        }
        signal.truncate(known);
        walk
    }
}

/// The root mean square of what a run of a plan's filter over this input errs by, from rest and without rules, in the
/// form that takes so many samples at a time: that of its roundings, taken as independent, and what the rounding of its
/// coefficients makes of this very input.
///
/// # Panics
///
/// If the plan's sections run by its structure, for which [`reference`] tells it.
#[must_use]
pub fn usual(plan: &Plan, responses: &Responses, input: &[f64], samples: usize) -> f64 {
    let running = responses
        .running
        .as_ref()
        .expect("sections that run in states of their own");
    // The numbers over the power of 2 that is nearest the largest, so that no square leaves binary64's.
    let largest = input.iter().fold(f64::MIN_POSITIVE, |most, x| most.max(x.abs()));
    let size = f64::from_bits(largest.to_bits() & (0x7FF << 52));
    let mut signal: Vec<DoubleDouble> = input.iter().map(|&x| DoubleDouble::from_f64(x / size)).collect();
    let least = TINY / size;
    let (mut carried, mut squares) = (vec![0.0; input.len()], 0.0_f64);
    for (running, section) in running.iter().zip(plan.sections()) {
        let coefficients = &plan.structure().realize(section);
        let mut states = [DoubleDouble::from_f64(0.0); 4];
        let inputs: Vec<f64> = signal.iter().map(|x| x.hi).collect();
        let before: Vec<[f64; 2]> = signal
            .iter_mut()
            .map(|value| {
                let before = running.space.of(&states);
                *value = step(plan.structure(), coefficients, &mut states, *value, &[0.0; PLACES]);
                before
            })
            .collect();
        let made = running.space.usual(samples, &before, &inputs, &mut carried, least);
        squares = running.output.squares.mul_add(made.output, squares);
        for (reach, state) in running.states.iter().zip(made.states) {
            squares = reach.squares.mul_add(state, squares);
        }
    }
    let count = f64::from(u32::try_from(input.len().max(1)).expect("a count of samples"));
    let known = carried.iter().map(|error| error * error).sum::<f64>() / count;
    (squares + known).sqrt() * size
}

/// One sample of one section of a run: what the sum at each place errs by at most, with what the rule of `engine.flush_below`
/// takes away there, and the states that the rule of `engine.nonfinite_state` sets to 0 after it.
#[derive(Debug)]
struct Sample {
    errors: [f64; PLACES],
    zeroed: [bool; 4],
}

/// The samples of one section of a run; and where it runs in states of its own, these, with what an output and each of
/// them, for each sample, errs by at most besides.
#[derive(Debug)]
struct Passage {
    coefficients: [f64; COEFFICIENTS],
    samples: Vec<Sample>,
    space: Option<Space>,
    allowed: Errors,
}

/// The sections of a run some of whose states were set to 0, on numbers `scale` times as large as its signal's.
#[derive(Debug)]
struct Passages {
    structure: Structure,
    sections: Vec<Passage>,
    scale: f64,
}

impl Reset for Passages {
    fn bound(&self, output: usize) -> f64 {
        // A weight of 1 may fall below binary64's normal numbers on the way through the sections, where errors do not.
        let sizes = [900, 450, 0].map(|exponent| 2.0_f64.powi(exponent));
        let bounds = sizes.map(|size| self.weighed(output, size) / size);
        let worst = bounds
            .into_iter()
            .find(|worst| worst.is_finite())
            .unwrap_or(f64::INFINITY);
        worst / self.scale * (1.0 + 2.0_f64.powi(-20)) + TINY
    }
}

impl Passages {
    /// Goes back in time through the sections from the last one on, with the weights that an error of each output, of each state
    /// and at each place has in the output asked for, of which one of its own weighs `size`: those of a step's results, times
    /// the step's matrix.
    fn weighed(&self, output: usize, size: f64) -> f64 {
        let mut weights = vec![0.0_f64; output + 1];
        weights[output] = size;
        let mut worst = 0.0_f64;
        for section in self.sections.iter().rev() {
            // What a step makes of 1 as each of its states, as its input and as the error at each place: its states and its output.
            let columns: [[f64; 5]; 5 + PLACES] = std::array::from_fn(|from| {
                let one = |place: usize| if place == from { 1.0 } else { 0.0 };
                let (mut states, errors) = (std::array::from_fn(one), std::array::from_fn(|place| one(5 + place)));
                let y = step(self.structure, &section.coefficients, &mut states, one(4), &errors);
                let [first, second, third, fourth] = states;
                [first, second, third, fourth, y]
            });
            let mut later = [0.0; 4];
            // The weights of errors of the states in which the section runs, before the samples to come, and those of
            // an error of direct form I's sum at the next one.
            let (mut windows, mut next) = ([Window::default(); 2], 0.0);
            for (weight, sample) in weights.iter_mut().zip(&section.samples).rev() {
                worst = weight.abs().mul_add(section.allowed.output, worst);
                for (window, allowed) in windows.iter().zip(section.allowed.states) {
                    worst = window.greatest().mul_add(allowed, worst);
                }
                for (state, zeroed) in later.iter_mut().zip(sample.zeroed) {
                    if zeroed {
                        *state = 0.0;
                    }
                }
                let [first, second, third, fourth] = later;
                let made = [first, second, third, fourth, *weight];
                let of = |from: usize| -> f64 {
                    columns[from]
                        .iter()
                        .zip(made)
                        .map(|(entry, weight)| entry * weight)
                        .sum()
                };
                for (place, &error) in sample.errors.iter().enumerate() {
                    let reach = of(5 + place).abs();
                    // An output that is finite goes by no number that is not.
                    if reach > 0.0 {
                        worst = reach.mul_add(error, worst);
                    }
                }
                if let Some(space) = &section.space {
                    let output = of(5 + OUTPUT).abs();
                    let into = if self.structure == Structure::DirectI {
                        space.as_outputs().map(|[now, then]| now * output + then * next)
                    } else {
                        space
                            .as_states()
                            .map(|[first, second]| (first * of(0) + second * of(1)).abs())
                    };
                    for (window, weight) in windows.iter_mut().zip(into) {
                        window.take(weight);
                    }
                    next = output;
                }
                *weight = of(4);
                later = std::array::from_fn(of);
            }
        }
        worst
    }
}
