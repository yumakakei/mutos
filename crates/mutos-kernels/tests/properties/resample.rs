// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The halfband stages run on any signal (`mutos_kernels::halfband`), held to what they promise:
//! the same numbers however the input is divided and across a snapshot; the operations that their
//! documentation states, which a plain implementation here on whole sequences mirrors bit for bit;
//! and each stage within its bound of the same stage in double-double.

use mutos_kernels::dd::DoubleDouble;
use mutos_kernels::halfband::{
    ATTESTED, Decimator, Flush, Interpolator, Kind, Nonfinite, Order, Plan, Specification, Stage, kaiser,
};
use mutos_kernels::level::Level;

use super::same;

/// u = 2⁻⁵³.
const U: f64 = f64::EPSILON / 2.0;

/// 2⁻⁵⁰⁰, `engine.flush_below`'s default.
pub const BELOW: f64 = f64::from_bits((1023 - 500) << 52);

/// The largest half length of a windowed stage that the property designs, of Kaiser's estimate for
/// the design attenuation that [`long`] allows the design to rise to: its bound takes 8d² steps for
/// each design attenuation on its way, and the check of a stage in double-double 2d steps an
/// output, so that much longer ones would take seconds an input; they are the same code at a
/// greater size.
pub const LONGEST: u64 = 500;

/// How far a windowed stage's design rises from an attenuation of 50 dB or more, as [`long`] allows
/// for: it rose by at most 23 dB in the random designs that chose it.
pub const RISE_ABOVE: f64 = 30.0;

/// How far a windowed stage's design rises from an attenuation below 50 dB, as [`long`] allows for:
/// twice the 4 dB that it rose at most.
pub const RISE_BELOW: f64 = 8.0;

/// Whether a windowed stage of these is left out for its length. A design raises its attenuation a
/// decibel at a time until its bound holds, and the length that Kaiser's estimate gives an
/// attenuation below 7.95 dB is 3 taps whatever the transition, so that the length for the
/// attenuation asked says little there: a stage of 5.86 dB whose transition is 4.5·10⁻¹³ of the
/// higher rate starts from 3 taps, and at 8.86 dB its design asks for 557 GB of them. The length
/// taken here is the estimate's at [`RISE_BELOW`] or [`RISE_ABOVE`] decibels more.
pub fn long(passband: f64, attenuation: f64) -> bool {
    let attenuation = attenuation.min(ATTESTED);
    let raised = attenuation + if attenuation < 50.0 { RISE_BELOW } else { RISE_ABOVE };
    kaiser::half_length(raised, 0.5 - 2.0 * passband).is_none_or(|half| half > LONGEST)
}

/// The most coefficients of an elliptic stage whose bound [`check`] computes: the norms of a stage of
/// n coefficients take some n² times the length of its impulse response, and the stages of the
/// orders up to 81 are the same code as those beyond.
pub const LARGEST_CHECKED: usize = 40;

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

/// The bytes from which [`halfband`] reads its stages, its rules, its seed and the `numbers`.
#[must_use]
pub fn halfband_input(flags: u8, stages: &[(u8, u64, u64)], below: f64, seed: u64, numbers: &[f64]) -> Vec<u8> {
    let mut bytes = vec![flags];
    for &(choice, passband, attenuation) in stages {
        bytes.push(choice);
        bytes.extend_from_slice(&passband.to_le_bytes());
        bytes.extend_from_slice(&attenuation.to_le_bytes());
    }
    bytes.extend_from_slice(&below.to_le_bytes());
    bytes.extend_from_slice(&seed.to_le_bytes());
    for number in numbers {
        bytes.extend_from_slice(&number.to_le_bytes());
    }
    bytes
}

/// A plan of halfband stages and its decimator and interpolator on the numbers that any bytes give,
/// held to what they promise.
///
/// The first byte's two lowest bits are the number of stages m, from 0 to 3, its bit 2 whether the
/// threshold of `engine.flush_below` is read or is 2⁻⁵⁰⁰, its bit 3 whether non-finite states are
/// kept, and its bits 4 to 6 each stage's kind, elliptic where set. Each stage then reads a byte and
/// two binary64: the byte's bit 0 takes the first as the passband with all its bits, or else maps
/// its 53 high bits onto [0, 1/4), and its bit 1 the second as the attenuation, or else onto
/// [0, 400) decibels. Then come the threshold, eight bytes of seed for the divisions of the input,
/// and the numbers, each eight bytes of any bits. A plan that cannot be made is an error and ends
/// the property; so does a windowed stage that [`long`] leaves out. Then, for the decimator and for
/// the interpolator alike:
///
/// - the output of the input in one call is that of the input divided at points that the seed
///   chooses, and that of a snapshot taken at one of them and restored ([`same`]);
/// - several signals at once, two to five of them, each have the output that they have alone, however their input is
///   divided;
/// - the output is that of [`mirror`]'s plain implementation, bit for bit but NaN;
/// - with no rule for the states, where the numbers are finite and below 2⁵⁰⁰ in size, each stage's
///   output lies within [`check`]'s bound of the same stage in double-double on the same input.
pub fn halfband(bytes: &[u8]) {
    let mut reader = Reader(bytes);
    let flags = reader.byte();
    let count = usize::from(flags & 3);
    let mut specifications = Vec::new();
    for level in 0..count {
        let choice = reader.byte();
        let (passband, attenuation) = (reader.word(), reader.word());
        let passband = if choice & 1 == 1 {
            f64::from_bits(passband)
        } else {
            unit(passband) * 0.25
        };
        let attenuation = if choice & 2 == 2 {
            f64::from_bits(attenuation)
        } else {
            unit(attenuation) * 400.0
        };
        let kind = if flags >> (4 + level) & 1 == 1 {
            Kind::Elliptic
        } else {
            Kind::Windowed
        };
        if kind == Kind::Windowed
            && passband > 0.0
            && passband < 0.25
            && attenuation > 0.0
            && long(passband, attenuation)
        {
            return;
        }
        specifications.push(Specification {
            kind,
            passband,
            attenuation,
        });
    }
    let below = f64::from_bits(reader.word());
    let flush = Flush {
        below: if flags & 4 == 4 { below } else { BELOW },
        nonfinite: if flags & 8 == 8 {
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
    let Ok(mut plan) = Plan::new(&specifications) else {
        return;
    };
    for level in Level::available() {
        plan = plan.at(level).expect("a plan at the level");
        decimating(&plan, &numbers, flush, seed);
        interpolating(&plan, &numbers, flush, seed);
        beside(&plan, &numbers, flush, seed);
    }
}

/// The promises of several signals at once: the numbers from other places on, some of them negated, so that what the rules
/// concern comes to each signal at another time.
fn beside(plan: &Plan, numbers: &[f64], flush: Flush, seed: u64) {
    let count = 2 + usize::try_from(seed >> 8 & 3).expect("a count");
    let signals: Vec<Vec<f64>> = (0..count)
        .map(|w| {
            let mut signal = numbers.to_vec();
            signal.rotate_left(7 * w % numbers.len().max(1));
            if w % 2 == 1 {
                for x in &mut signal {
                    *x = -*x;
                }
            }
            signal
        })
        .collect();
    let points = cuts(seed, numbers.len());
    let factor = 1_usize << plan.stages().len();
    let new = |_| Decimator::new(plan).expect("a decimator");
    let mut decimators: Vec<Decimator> = (0..count).map(new).collect();
    let mut interpolators: Vec<Interpolator> = (0..count)
        .map(|_| Interpolator::new(plan).expect("an interpolator"))
        .collect();
    let (mut down, mut up) = (vec![Vec::new(); count], vec![Vec::new(); count]);
    for pair in points.windows(2) {
        let inputs: Vec<&[f64]> = signals.iter().map(|signal| &signal[pair[0]..pair[1]]).collect();
        let given = decimators[0].outputs(pair[1] - pair[0]);
        let mut out = vec![vec![0.0; given]; count];
        let mut outputs: Vec<&mut [f64]> = out.iter_mut().map(Vec::as_mut_slice).collect();
        let written = Decimator::run_all(&mut decimators, plan, &inputs, &mut outputs, flush);
        assert_eq!(written, given, "the outputs of several signals counted beforehand");
        down.iter_mut()
            .zip(&out)
            .for_each(|(all, out)| all.extend_from_slice(out));
        let mut out = vec![vec![0.0; (pair[1] - pair[0]) * factor]; count];
        let mut outputs: Vec<&mut [f64]> = out.iter_mut().map(Vec::as_mut_slice).collect();
        Interpolator::run_all(&mut interpolators, plan, &inputs, &mut outputs, flush);
        up.iter_mut()
            .zip(&out)
            .for_each(|(all, out)| all.extend_from_slice(out));
    }
    for (signal, (down, up)) in signals.iter().zip(down.iter().zip(&up)) {
        let mut decimator = Decimator::new(plan).expect("a decimator");
        let mut alone = vec![0.0; decimator.outputs(signal.len())];
        decimator.run(plan, signal, &mut alone, flush);
        agree("decimation beside others", &alone, down);
        let mut interpolator = Interpolator::new(plan).expect("an interpolator");
        let mut alone = vec![0.0; signal.len() * factor];
        interpolator.run(plan, signal, &mut alone, flush);
        agree("interpolation beside others", &alone, up);
    }
}

/// The 53 high bits of a word as a number in [0, 1).
fn unit(word: u64) -> f64 {
    let mantissa = u32::try_from(word >> 43).expect("21 bits");
    let rest = u32::try_from((word >> 11) & 0xFFFF_FFFF).expect("32 bits");
    (f64::from(mantissa) * 4_294_967_296.0 + f64::from(rest)) * 2.0_f64.powi(-53)
}

/// The points at which the seed divides n inputs, in order, the ends included.
fn cuts(seed: u64, n: usize) -> Vec<usize> {
    let mut state = seed;
    let mut points = vec![0, n];
    for _ in 0..(seed % 7) {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let n64 = u64::try_from(n).expect("a count") + 1;
        points.push(usize::try_from((state >> 33) % n64).expect("a point"));
    }
    points.sort_unstable();
    points
}

/// Panics unless two outputs are the same numbers ([`same`]).
fn agree(what: &str, a: &[f64], b: &[f64]) {
    assert_eq!(a.len(), b.len(), "{what}: the same count of outputs");
    for (i, (&x, &y)) in a.iter().zip(b).enumerate() {
        assert!(same(x, y), "{what}: output {i} is {x:e} against {y:e}");
    }
}

/// The decimator's promises on these numbers.
fn decimating(plan: &Plan, numbers: &[f64], flush: Flush, seed: u64) {
    let mut decimator = Decimator::new(plan).expect("a decimator");
    let expected = decimator.outputs(numbers.len());
    let mut whole = vec![0.0; expected];
    assert_eq!(
        decimator.run(plan, numbers, &mut whole, flush),
        expected,
        "the outputs counted beforehand"
    );
    let points = cuts(seed, numbers.len());
    let mut parts = Vec::new();
    let mut fresh = Decimator::new(plan).expect("a decimator");
    let mut snapshot = None;
    for (index, pair) in points.windows(2).enumerate() {
        if index == 1 {
            snapshot = Some((fresh.try_clone().expect("a snapshot"), parts.len(), pair[0]));
        }
        let mut out = vec![0.0; fresh.outputs(pair[1] - pair[0])];
        let written = fresh.run(plan, &numbers[pair[0]..pair[1]], &mut out, flush);
        parts.extend_from_slice(&out[..written]);
    }
    agree("decimation divided", &whole, &parts);
    if let Some((snapshot, written, at)) = snapshot {
        let mut restored = Decimator::new(plan).expect("a decimator");
        restored.copy_from(&snapshot);
        let mut out = vec![0.0; restored.outputs(numbers.len() - at)];
        let count = restored.run(plan, &numbers[at..], &mut out, flush);
        agree("decimation from a snapshot", &whole[written..], &out[..count]);
    }
    let (mirrored, _) = mirror_decimate(plan, numbers, flush);
    agree("decimation mirrored", &whole, &mirrored);
    if tame(numbers) {
        let none = Flush {
            below: 0.0,
            nonfinite: Nonfinite::Keep,
        };
        let (_, stages) = mirror_decimate(plan, numbers, none);
        for (stage, run) in (0..plan.stages().len()).rev().zip(&stages) {
            check(plan, stage, run, true);
        }
    }
}

/// The interpolator's promises on these numbers.
fn interpolating(plan: &Plan, numbers: &[f64], flush: Flush, seed: u64) {
    let factor = 1_usize << plan.stages().len();
    let mut interpolator = Interpolator::new(plan).expect("an interpolator");
    let mut whole = vec![0.0; numbers.len() * factor];
    assert_eq!(
        interpolator.run(plan, numbers, &mut whole, flush),
        whole.len(),
        "2^m outputs an input"
    );
    let points = cuts(seed, numbers.len());
    let mut parts = Vec::new();
    let mut fresh = Interpolator::new(plan).expect("an interpolator");
    let mut snapshot = None;
    for (index, pair) in points.windows(2).enumerate() {
        if index == 1 {
            snapshot = Some((fresh.try_clone().expect("a snapshot"), pair[0]));
        }
        let mut out = vec![0.0; (pair[1] - pair[0]) * factor];
        fresh.run(plan, &numbers[pair[0]..pair[1]], &mut out, flush);
        parts.extend_from_slice(&out);
    }
    agree("interpolation divided", &whole, &parts);
    if let Some((snapshot, at)) = snapshot {
        let mut restored = Interpolator::new(plan).expect("an interpolator");
        restored.copy_from(&snapshot);
        let mut out = vec![0.0; (numbers.len() - at) * factor];
        restored.run(plan, &numbers[at..], &mut out, flush);
        agree("interpolation from a snapshot", &whole[at * factor..], &out);
    }
    let (mirrored, _) = mirror_interpolate(plan, numbers, flush);
    agree("interpolation mirrored", &whole, &mirrored);
    if tame(numbers) {
        let none = Flush {
            below: 0.0,
            nonfinite: Nonfinite::Keep,
        };
        let (_, stages) = mirror_interpolate(plan, numbers, none);
        for (stage, run) in stages.iter().enumerate() {
            check(plan, stage, run, false);
        }
    }
}

/// Whether the numbers are finite and below 2⁵⁰⁰ in size, so that no stage's sum overflows.
fn tame(numbers: &[f64]) -> bool {
    numbers.iter().all(|x| x.abs() < 2.0_f64.powi(500))
}

/// One stage's input, its output, and for an elliptic stage, each section's largest |a(x − y₁)| and
/// |y| over the run, of path 0's then path 1's sections, in the order of the coefficients.
pub type Run = (Vec<f64>, Vec<f64>, Vec<[f64; 2]>);

/// The decimator's output by whole sequences, a stage at a time from stage m down, each in the
/// operations its documentation states, and each stage's [`Run`], from stage m down.
#[must_use]
pub fn mirror_decimate(plan: &Plan, numbers: &[f64], flush: Flush) -> (Vec<f64>, Vec<Run>) {
    let mut signal = numbers.to_vec();
    let mut runs = Vec::new();
    for (place, stage) in plan.stages().iter().enumerate().rev() {
        let (output, sizes) = match stage {
            Stage::Windowed(design) => (decimate_windowed(&design.taps, plan.order(place), &signal), Vec::new()),
            Stage::Elliptic(design) => decimate_elliptic(&design.coefficients, &signal, flush),
        };
        runs.push((signal, output.clone(), sizes));
        signal = output;
    }
    (signal, runs)
}

/// The interpolator's output by whole sequences, a stage at a time from stage 1 up, and each
/// stage's [`Run`], from stage 1 up.
#[must_use]
pub fn mirror_interpolate(plan: &Plan, numbers: &[f64], flush: Flush) -> (Vec<f64>, Vec<Run>) {
    let mut signal = numbers.to_vec();
    let mut runs = Vec::new();
    for (place, stage) in plan.stages().iter().enumerate() {
        let (output, sizes) = match stage {
            Stage::Windowed(design) => (
                interpolate_windowed(&design.taps, plan.order(place), &signal),
                Vec::new(),
            ),
            Stage::Elliptic(design) => interpolate_elliptic(&design.coefficients, &signal, flush),
        };
        runs.push((signal, output.clone(), sizes));
        signal = output;
    }
    (signal, runs)
}

/// x[i], 0 before the first.
fn at(x: &[f64], i: isize) -> f64 {
    usize::try_from(i).ok().and_then(|i| x.get(i)).copied().unwrap_or(0.0)
}

/// A signed index.
fn signed(i: usize) -> isize {
    isize::try_from(i).expect("an index")
}

/// yₖ = Σⱼ hⱼ(x₂ₖ₋d₊ⱼ + x₂ₖ₋d₋ⱼ) over odd j from d down, or Σⱼ h_|j|x₂ₖ₋d₊ⱼ over odd j from −d up, then
/// h₀x₂ₖ₋d, at each even input.
fn decimate_windowed(taps: &[f64], order: Order, x: &[f64]) -> Vec<f64> {
    let half = signed(taps.len() - 1);
    (0..x.len().div_ceil(2))
        .map(|k| {
            let n = 2 * signed(k);
            let mut sum = 0.0_f64;
            match order {
                Order::Pairs => {
                    for j in (1..=half).rev().step_by(2) {
                        sum = taps[j.unsigned_abs()].mul_add(at(x, n - half + j) + at(x, n - half - j), sum);
                    }
                }
                Order::Inputs => {
                    for j in (-half..=half).step_by(2) {
                        sum = taps[j.unsigned_abs()].mul_add(at(x, n - half + j), sum);
                    }
                }
            }
            taps[0].mul_add(at(x, n - half), sum)
        })
        .collect()
}

/// y₂ₖ = Σⱼ 2hⱼ(xₖ₋₍d₋ⱼ₎/₂ + xₖ₋₍d₊ⱼ₎/₂) over odd j from d down, or twice Σⱼ h_|j|xₖ₋₍d₋ⱼ₎/₂ over odd j from −d up,
/// and y₂ₖ₊₁ = xₖ₋₍d₋₁₎/₂.
fn interpolate_windowed(taps: &[f64], order: Order, x: &[f64]) -> Vec<f64> {
    let half = signed(taps.len() - 1);
    let mut out = Vec::with_capacity(2 * x.len());
    for k in 0..signed(x.len()) {
        let mut sum = 0.0_f64;
        match order {
            Order::Pairs => {
                for j in (1..=half).rev().step_by(2) {
                    sum = (2.0 * taps[j.unsigned_abs()])
                        .mul_add(at(x, k - (half - j) / 2) + at(x, k - isize::midpoint(half, j)), sum);
                }
            }
            Order::Inputs => {
                for j in (-half..=half).step_by(2) {
                    sum = taps[j.unsigned_abs()].mul_add(at(x, k - (half - j) / 2), sum);
                }
                sum += sum;
            }
        }
        out.push(sum);
        out.push(at(x, k - (half - 1) / 2));
    }
    out
}

/// The rules applied to one state, which leave a 0 of either sign as it is.
fn apply(flush: Flush, state: f64) -> f64 {
    if !state.is_finite() {
        if flush.nonfinite == Nonfinite::Zero { 0.0 } else { state }
    } else if state.abs() < flush.below && state != 0.0 {
        0.0
    } else {
        state
    }
}

/// One path of sections run over a whole sequence: each y = a(x − y₁) + x₁, then the rules on its
/// states; and each section's largest |a(x − y₁)| and |y|.
fn run_path(coefficients: &[f64], which: usize, x: &[f64], flush: Flush, sizes: &mut [[f64; 2]]) -> Vec<f64> {
    let count = coefficients.len();
    let mut states = vec![[0.0_f64; 2]; count];
    x.iter()
        .map(|&input| {
            let mut value = input;
            for c in (which..count).step_by(2) {
                let a = coefficients[c];
                let inputs = a.mul_add(value, states[c][0]);
                let y = (-a).mul_add(states[c][1], inputs);
                sizes[c][0] = sizes[c][0].max(inputs.abs());
                sizes[c][1] = sizes[c][1].max(y.abs());
                states[c] = [value, apply(flush, y)];
                value = y;
            }
            value
        })
        .collect()
}

/// (A₀e)ₖ/2 + (A₁o)ₖ/2 by whole sequences, the half of the second added to that of the first in one
/// fused step, e the even inputs and o the odd ones, (A₁o) taken as 0 before the first odd input.
fn decimate_elliptic(coefficients: &[f64], x: &[f64], flush: Flush) -> (Vec<f64>, Vec<[f64; 2]>) {
    let mut sizes = vec![[0.0; 2]; coefficients.len()];
    let even: Vec<f64> = x.iter().step_by(2).copied().collect();
    let odd: Vec<f64> = x.iter().skip(1).step_by(2).copied().collect();
    let first = run_path(coefficients, 0, &even, flush, &mut sizes);
    let second = run_path(coefficients, 1, &odd, flush, &mut sizes);
    let out = first
        .iter()
        .enumerate()
        .map(|(k, &e)| 0.5_f64.mul_add(e, 0.5 * if k == 0 { 0.0 } else { second[k - 1] }))
        .collect();
    (out, sizes)
}

/// y₂ₖ = (A₀x)ₖ and y₂ₖ₊₁ = (A₁x)ₖ by whole sequences.
fn interpolate_elliptic(coefficients: &[f64], x: &[f64], flush: Flush) -> (Vec<f64>, Vec<[f64; 2]>) {
    let mut sizes = vec![[0.0; 2]; coefficients.len()];
    let first = run_path(coefficients, 0, x, flush, &mut sizes);
    let second = run_path(coefficients, 1, x, flush, &mut sizes);
    let out = first.iter().zip(&second).flat_map(|(&a, &b)| [a, b]).collect();
    (out, sizes)
}

/// The ℓ₁ norm of the response from an error at the output of section `from` of a path to the
/// path's output, at the path's rate: 1/(1 + a z⁻¹) of that section's a, then each later section
/// (a + z⁻¹)/(1 + az⁻¹) of the path, by its impulse response until it has fallen below 2⁻⁸⁰ for a
/// thousand samples, raised by 2 % for what that leaves and the sum's roundings; `None` where it
/// has not fallen so within 2¹⁷ samples.
fn norm(coefficients: &[f64], which: usize, from: usize) -> Option<f64> {
    let later: Vec<f64> = coefficients
        .iter()
        .copied()
        .skip(which)
        .step_by(2)
        .skip(from + 1)
        .collect();
    let a0 = coefficients[which + 2 * from];
    let mut states = vec![[0.0_f64; 2]; later.len()];
    let mut feedback = 0.0_f64;
    let (mut total, mut quiet) = (0.0_f64, 0);
    for n in 0..(1 << 17) {
        // 1/(1 + a₀z⁻¹): g = e − a₀g₁.
        let impulse = if n == 0 { 1.0 } else { 0.0 };
        let mut value = (-a0).mul_add(feedback, impulse);
        feedback = value;
        for (&a, state) in later.iter().zip(&mut states) {
            let y = a.mul_add(value - state[1], state[0]);
            *state = [value, y];
            value = y;
        }
        total += value.abs();
        quiet = if value.abs() < 2.0_f64.powi(-80) && feedback.abs() < 2.0_f64.powi(-80) {
            quiet + 1
        } else {
            0
        };
        if quiet > 1000 {
            return Some(total * 1.02);
        }
    }
    None
}

/// Panics unless the output of a plan's stage, by its place, on its input lies within its bound of the same
/// stage in double-double on the same input (`decimating` or not). A windowed stage's output is a sum of
/// at most K roundings along each term's way, (d + 1)/2 + 2 by pairs and d + 2 by inputs, so that it lies
/// within γ(K)·Σ|hₘ||xₘ| of its value, and (K + 1)·2⁻¹⁰⁷⁴ more for the roundings below the normal numbers.
/// An elliptic stage's sections round ax + x₁ within u|ax + x₁| and y within u|y|, which reach
/// the path's output through the norms of [`norm`]; a decimator's mean of its paths rounds once
/// more. The double-double sums add a few u² of what they sum, and the bound is raised by 2⁻²⁰ of
/// itself.
pub fn check(plan: &Plan, stage: usize, (input, output, sizes): &Run, decimating: bool) {
    let tiny = f64::from_bits(1);
    match &plan.stages()[stage] {
        Stage::Windowed(design) => {
            let taps = &design.taps;
            let half = signed(taps.len() - 1);
            let rounds = match plan.order(stage) {
                Order::Pairs => half / 2 + 3,
                Order::Inputs => half + 2,
            };
            let rounds = f64::from(u32::try_from(rounds).unwrap_or(u32::MAX));
            let gamma = rounds * U / (1.0 - rounds * U);
            for (k, &got) in output.iter().enumerate() {
                let mut exact = DoubleDouble::from_f64(0.0);
                let mut magnitude = 0.0_f64;
                let mut add = |weight: f64, x: f64| {
                    exact = exact + DoubleDouble::from_f64(x).mul_f64(weight);
                    magnitude = weight.abs().mul_add(x.abs(), magnitude);
                };
                if decimating {
                    let n = 2 * signed(k);
                    // The taps at the even distances from the middle but its own are 0.
                    for j in (1..=half).step_by(2) {
                        let tap = taps[j.unsigned_abs()];
                        add(tap, at(input, n - half + j));
                        add(tap, at(input, n - half - j));
                    }
                    add(taps[0], at(input, n - half));
                } else if k % 2 == 1 {
                    add(1.0, at(input, signed(k / 2) - (half - 1) / 2));
                } else {
                    let k = signed(k / 2);
                    for j in (1..=half).step_by(2) {
                        let tap = 2.0 * taps[j.unsigned_abs()];
                        add(tap, at(input, k - (half - j) / 2));
                        add(tap, at(input, k - isize::midpoint(half, j)));
                    }
                }
                let bound =
                    (gamma * magnitude * (1.0 + 2.0_f64.powi(-40)) + (rounds + 1.0) * tiny) * (1.0 + 2.0_f64.powi(-20));
                let error = (DoubleDouble::from_f64(got) - exact).hi.abs();
                assert!(
                    error <= bound,
                    "a windowed stage's output {k}: {got:e} errs by {error:e} beyond {bound:e}"
                );
            }
        }
        Stage::Elliptic(design) => {
            let coefficients = &design.coefficients;
            let mut paths = [0.0_f64; 2];
            if coefficients.len() > LARGEST_CHECKED {
                return;
            }
            for (c, size) in sizes.iter().enumerate() {
                let Some(gain) = norm(coefficients, c % 2, c / 2) else {
                    return;
                };
                paths[c % 2] = (gain * U).mul_add(size[0] + size[1], paths[c % 2]);
            }
            let exact = elliptic_exact(coefficients, input, decimating);
            let largest = output.iter().fold(0.0_f64, |m, y| m.max(y.abs()));
            for (k, (&got, want)) in output.iter().zip(&exact).enumerate() {
                let bound = if decimating {
                    f64::midpoint(paths[0], paths[1]) + U * largest + tiny
                } else {
                    paths[k % 2]
                };
                let bound = (bound + 16.0 * tiny) * (1.0 + 2.0_f64.powi(-20)) + 1e-25 * largest;
                let error = (DoubleDouble::from_f64(got) - *want).hi.abs();
                assert!(
                    error <= bound,
                    "an elliptic stage's output {k}: {got:e} errs by {error:e} beyond {bound:e}"
                );
            }
        }
    }
}

/// An elliptic stage's output in double-double, with no rule.
fn elliptic_exact(coefficients: &[f64], x: &[f64], decimating: bool) -> Vec<DoubleDouble> {
    let run = |which: usize, x: &[f64]| -> Vec<DoubleDouble> {
        let count = coefficients.len();
        let zero = DoubleDouble::from_f64(0.0);
        let mut states = vec![[zero; 2]; count];
        x.iter()
            .map(|&input| {
                let mut value = DoubleDouble::from_f64(input);
                for c in (which..count).step_by(2) {
                    let y = (value - states[c][1]).mul_f64(coefficients[c]) + states[c][0];
                    states[c] = [value, y];
                    value = y;
                }
                value
            })
            .collect()
    };
    if decimating {
        let even: Vec<f64> = x.iter().step_by(2).copied().collect();
        let odd: Vec<f64> = x.iter().skip(1).step_by(2).copied().collect();
        let first = run(0, &even);
        let second = run(1, &odd);
        first
            .iter()
            .enumerate()
            .map(|(k, &e)| {
                (e + if k == 0 {
                    DoubleDouble::from_f64(0.0)
                } else {
                    second[k - 1]
                })
                .scaled(-1)
            })
            .collect()
    } else {
        let first = run(0, x);
        let second = run(1, x);
        first.iter().zip(&second).flat_map(|(&a, &b)| [a, b]).collect()
    }
}
