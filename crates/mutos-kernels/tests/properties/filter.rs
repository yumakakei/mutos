// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The IIR filters run on any signal (`mutos_kernels::iir`), held to what they promise: the same
//! numbers however the input is divided and across a snapshot; the operations that their
//! documentation states, which a plain implementation here mirrors bit for bit; and each section
//! within an a posteriori bound of the same section in double-double: each rounding of each
//! operation, at most u of what it rounds, reaches the section's output through a linear response
//! whose ℓ₁ norm the impulse response of the section's own recursion, injected at that operation,
//! gives.

use mutos_kernels::dd::DoubleDouble;
use mutos_kernels::iir::design::{Kind, Matched, cookbook, matched};
use mutos_kernels::iir::prototype::{
    Normalization, bessel, butterworth, chebyshev_i, chebyshev_ii, elliptic, linkwitz_riley,
};
use mutos_kernels::iir::transform::{self, Band};
use mutos_kernels::iir::{Filter, Flush, Nonfinite, Plan, Section, StateVariableSection, Structure};

use super::same;

/// u = 2⁻⁵³.
const U: f64 = f64::EPSILON / 2.0;

/// 2⁻⁵⁰⁰, `engine.flush_below`'s default.
pub const BELOW: f64 = f64::from_bits((1023 - 500) << 52);

/// The most operations that a section rounds a sample, the state-variable structure's ten.
const POINTS: usize = 10;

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
            sections.push(Section { b0, b1, b2, a1, a2 });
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
/// bits. A plan that cannot be made ends the property. Then:
///
/// - the output of the input in one call is that of the input divided at points that the seed
///   chooses, and that of a snapshot taken at one of them and restored ([`same`]);
/// - the output is that of the plain implementation of [`mirror`], bit for bit but NaN;
/// - with no rule for the states, where the numbers are finite and below 2⁴⁰⁰ in size, each section
///   within [`check`]'s bound of the same section in double-double on the same input.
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
    let Ok(plan) = Plan::new(&sections, structure) else {
        return;
    };
    let mut filter = Filter::new(&plan).expect("a filter");
    let mut whole = vec![0.0; numbers.len()];
    filter.run(&plan, &numbers, &mut whole, flush);
    // Divided, with a snapshot at the second cut.
    let mut state = seed;
    let mut points = vec![0, numbers.len()];
    for _ in 0..(seed % 7) {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let n = u64::try_from(numbers.len()).expect("a count") + 1;
        points.push(usize::try_from((state >> 33) % n).expect("a point"));
    }
    points.sort_unstable();
    let mut fresh = Filter::new(&plan).expect("a filter");
    let mut parts = vec![0.0; numbers.len()];
    let mut snapshot = None;
    for (index, pair) in points.windows(2).enumerate() {
        if index == 1 {
            snapshot = Some((fresh.try_clone().expect("a snapshot"), pair[0]));
        }
        fresh.run(&plan, &numbers[pair[0]..pair[1]], &mut parts[pair[0]..pair[1]], flush);
    }
    agree("divided", &whole, &parts);
    if let Some((snapshot, at)) = snapshot {
        let mut restored = Filter::new(&plan).expect("a filter");
        restored.copy_from(&snapshot);
        let mut out = vec![0.0; numbers.len() - at];
        restored.run(&plan, &numbers[at..], &mut out, flush);
        agree("from a snapshot", &whole[at..], &out);
    }
    let (mirrored, _) = mirror(&plan, &numbers, flush);
    agree("mirrored", &whole, &mirrored);
    if numbers.iter().all(|x| x.abs() < 2.0_f64.powi(400)) {
        let none = Flush {
            below: 0.0,
            nonfinite: Nonfinite::Keep,
        };
        let (_, runs) = mirror(&plan, &numbers, none);
        for (index, run) in runs.iter().enumerate() {
            check(&plan, index, run);
        }
    }
}

/// Panics unless two outputs are the same numbers ([`same`]).
fn agree(what: &str, a: &[f64], b: &[f64]) {
    assert_eq!(a.len(), b.len(), "{what}: the same count of outputs");
    for (i, (&x, &y)) in a.iter().zip(b).enumerate() {
        assert!(same(x, y), "{what}: output {i} is {x:e} against {y:e}");
    }
}

/// One section's input, its output, and the largest magnitude that each of its roundings rounded.
pub type Run = (Vec<f64>, Vec<f64>, [f64; POINTS]);

/// The filter's output by a plain implementation, a section at a time over the whole input, in the
/// operations that the documentation of `Filter` states, the rules applied alike; and each
/// section's [`Run`].
#[must_use]
pub fn mirror(plan: &Plan, numbers: &[f64], flush: Flush) -> (Vec<f64>, Vec<Run>) {
    let mut signal = numbers.to_vec();
    let mut runs = Vec::new();
    for (index, section) in plan.sections().iter().enumerate() {
        let mut sizes = [0.0_f64; POINTS];
        let mut states = [0.0_f64; 4];
        let output: Vec<f64> = signal
            .iter()
            .map(|&x| {
                let values = step(plan, index, section, &mut states, x, flush);
                for (size, value) in sizes.iter_mut().zip(&values) {
                    *size = size.max(value.abs());
                }
                values[POINTS - 1]
            })
            .collect();
        runs.push((signal, output.clone(), sizes));
        signal = output;
    }
    (signal, runs)
}

/// The rules applied to one state.
fn apply(flush: Flush, state: f64) -> f64 {
    if !state.is_finite() {
        if flush.nonfinite == Nonfinite::Zero { 0.0 } else { state }
    } else if state.abs() < flush.below {
        0.0
    } else {
        state
    }
}

/// One sample of one section in binary64: the values that its roundings round, in order, the output
/// last, 0 for those its structure does not have.
#[expect(
    clippy::many_single_char_names,
    reason = "the names of the operations that the documentation of Filter states"
)]
fn step(plan: &Plan, index: usize, section: &Section, states: &mut [f64; 4], x: f64, flush: Flush) -> [f64; POINTS] {
    let mut values = [0.0; POINTS];
    match plan.structure() {
        Structure::DirectI => {
            let [x1, x2, y1, y2] = *states;
            let s1 = section.b2 * x2;
            let s2 = section.b1.mul_add(x1, s1);
            let s3 = section.b0.mul_add(x, s2);
            let s4 = (-section.a2).mul_add(y2, s3);
            let y = (-section.a1).mul_add(y1, s4);
            *states = [x, x1, apply(flush, y), y1];
            values[..4].copy_from_slice(&[s1, s2, s3, s4]);
            values[POINTS - 1] = y;
        }
        Structure::TransposedII => {
            let y = section.b0.mul_add(x, states[0]);
            let inner = section.b1.mul_add(x, states[1]);
            let s1 = (-section.a1).mul_add(y, inner);
            let c = section.b2 * x;
            let s2 = (-section.a2).mul_add(y, c);
            *states = [apply(flush, s1), apply(flush, s2), 0.0, 0.0];
            values[..4].copy_from_slice(&[inner, s1, c, s2]);
            values[POINTS - 1] = y;
        }
        Structure::StateVariable => match plan.state_variable_sections()[index] {
            StateVariableSection::Second { c1, c2, c3, m0, m1, m2 } => {
                let v3 = x - states[1];
                let t = c1 * states[0];
                let v1 = c2.mul_add(v3, t);
                let w = c2.mul_add(states[0], states[1]);
                let v2 = c3.mul_add(v3, w);
                let i1 = 2.0_f64.mul_add(v1, -states[0]);
                let i2 = 2.0_f64.mul_add(v2, -states[1]);
                let p = m2 * v2;
                let q = m1.mul_add(v1, p);
                let y = m0.mul_add(x, q);
                *states = [apply(flush, i1), apply(flush, i2), 0.0, 0.0];
                values = [v3, t, v1, w, v2, i1, i2, p, q, y];
            }
            StateVariableSection::First { gain, m0, m1 } => {
                let d = x - states[0];
                let v = gain * d;
                let low = v + states[0];
                let s = low + v;
                let p = m1 * low;
                let y = m0.mul_add(x, p);
                *states = [apply(flush, s), 0.0, 0.0, 0.0];
                values[..5].copy_from_slice(&[d, v, low, s, p]);
                values[POINTS - 1] = y;
            }
        },
    }
    values
}

/// One sample of one section in double-double with no rounding but the double-double's, with
/// `inject` added to the value of each rounding point as it is formed; the output.
#[expect(
    clippy::many_single_char_names,
    reason = "the names of the operations that the documentation of Filter states"
)]
fn exact(
    plan: &Plan,
    index: usize,
    section: &Section,
    states: &mut [DoubleDouble; 4],
    x: DoubleDouble,
    inject: &[f64; POINTS],
) -> DoubleDouble {
    let at = |i: usize, v: DoubleDouble| v + DoubleDouble::from_f64(inject[i]);
    match plan.structure() {
        Structure::DirectI => {
            let [x1, x2, y1, y2] = *states;
            let s1 = at(0, x2.mul_f64(section.b2));
            let s2 = at(1, s1 + x1.mul_f64(section.b1));
            let s3 = at(2, s2 + x.mul_f64(section.b0));
            let s4 = at(3, s3 - y2.mul_f64(section.a2));
            let y = at(POINTS - 1, s4 - y1.mul_f64(section.a1));
            *states = [x, x1, y, y1];
            y
        }
        Structure::TransposedII => {
            let y = at(POINTS - 1, states[0] + x.mul_f64(section.b0));
            let inner = at(0, states[1] + x.mul_f64(section.b1));
            let s1 = at(1, inner - y.mul_f64(section.a1));
            let c = at(2, x.mul_f64(section.b2));
            let s2 = at(3, c - y.mul_f64(section.a2));
            *states = [s1, s2, states[2], states[3]];
            y
        }
        Structure::StateVariable => match plan.state_variable_sections()[index] {
            StateVariableSection::Second { c1, c2, c3, m0, m1, m2 } => {
                let v3 = at(0, x - states[1]);
                let t = at(1, states[0].mul_f64(c1));
                let v1 = at(2, v3.mul_f64(c2) + t);
                let w = at(3, states[0].mul_f64(c2) + states[1]);
                let v2 = at(4, v3.mul_f64(c3) + w);
                let i1 = at(5, v1.scaled(1) - states[0]);
                let i2 = at(6, v2.scaled(1) - states[1]);
                let p = at(7, v2.mul_f64(m2));
                let q = at(8, v1.mul_f64(m1) + p);
                let y = at(POINTS - 1, x.mul_f64(m0) + q);
                *states = [i1, i2, states[2], states[3]];
                y
            }
            StateVariableSection::First { gain, m0, m1 } => {
                let d = at(0, x - states[0]);
                let v = at(1, d.mul_f64(gain));
                let low = at(2, v + states[0]);
                let s = at(3, low + v);
                let p = at(4, low.mul_f64(m1));
                let y = at(POINTS - 1, x.mul_f64(m0) + p);
                *states = [s, states[1], states[2], states[3]];
                y
            }
        },
    }
}

/// The ℓ₁ norm of the response of a section's output to a unit injected at its rounding point
/// `point` at the first sample, its input 0: its impulse response, until it has stayed below 2⁻⁸⁰
/// for a thousand samples, raised by 2 % for what that leaves and the sum's roundings; `None` where
/// it has not within 2¹⁴ samples.
fn norm(plan: &Plan, index: usize, section: &Section, point: usize) -> Option<f64> {
    let zero = DoubleDouble::from_f64(0.0);
    let mut states = [zero; 4];
    let (mut total, mut quiet) = (0.0_f64, 0);
    for n in 0..(1 << 14) {
        let mut inject = [0.0; POINTS];
        if n == 0 {
            inject[point] = 1.0;
        }
        let y = exact(plan, index, section, &mut states, zero, &inject).hi;
        total += y.abs();
        let settled = y.abs() < 2.0_f64.powi(-80) && states.iter().all(|s| s.hi.abs() < 2.0_f64.powi(-80));
        quiet = if settled { quiet + 1 } else { 0 };
        if quiet > 1000 {
            return Some(total * 1.02);
        }
    }
    None
}

/// Panics unless section `index`'s output on its input lies within its bound of the same section in
/// double-double: the sum over its rounding points of the ℓ₁ norm ([`norm`]) times u times the
/// largest magnitude rounded there and 2⁻¹⁰⁷⁴ for a rounding below the normal numbers (in the direct
/// forms, where each rounding adds to the output or to a state that the next output takes, the
/// output's own norm for every point), raised by
/// 2⁻²⁰ of itself and by 2⁻⁸⁰ of the largest output for the double-double's own roundings. Sections
/// whose norms do not settle within 2¹⁴ samples, poles that near the unit circle or beyond it, and
/// those whose values pass binary64, are left out.
pub fn check(plan: &Plan, index: usize, run: &Run) {
    let section = &plan.sections()[index];
    let (input, output, sizes) = run;
    // An earlier section of coefficients of any bits may have carried the signal beyond binary64,
    // where no bound holds; f64::max would pass over a NaN among the magnitudes.
    if !input.iter().chain(output).chain(sizes).all(|v| v.is_finite()) {
        return;
    }
    let used: &[usize] = match plan.structure() {
        Structure::StateVariable if section.is_first_order() => &[0, 1, 2, 3, 4, 9],
        Structure::StateVariable => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        _ => &[0, 1, 2, 3, 9],
    };
    let mut bound = 0.0_f64;
    if plan.structure() == Structure::StateVariable {
        for &point in used {
            let Some(gain) = norm(plan, index, section, point) else {
                return;
            };
            bound = gain.mul_add(U.mul_add(sizes[point], f64::from_bits(1)), bound);
        }
    } else {
        // In the direct forms every rounding reaches the output through the recursion 1/A(z), at
        // most two samples late: the output's own norm serves them all.
        let Some(gain) = norm(plan, index, section, POINTS - 1) else {
            return;
        };
        for &point in used {
            bound = gain.mul_add(U.mul_add(sizes[point], f64::from_bits(1)), bound);
        }
    }
    let zero = DoubleDouble::from_f64(0.0);
    let mut states = [zero; 4];
    let largest = output.iter().fold(0.0_f64, |m, y| m.max(y.abs()));
    let bound = bound * (1.0 + 2.0_f64.powi(-20)) + 2.0_f64.powi(-80) * largest;
    // Coefficients of any bits may carry a section's values beyond binary64, where it has no bound.
    if !bound.is_finite() || !largest.is_finite() {
        return;
    }
    for (n, (&x, &got)) in input.iter().zip(output).enumerate() {
        let want = exact(
            plan,
            index,
            section,
            &mut states,
            DoubleDouble::from_f64(x),
            &[0.0; POINTS],
        );
        let error = (DoubleDouble::from_f64(got) - want).hi.abs();
        assert!(
            error <= bound,
            "section {index} ({:?}) output {n}: {got:e} errs by {error:e} beyond {bound:e}",
            plan.structure()
        );
    }
}
