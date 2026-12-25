// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The halfband stages run on any signal (`mutos_kernels::halfband`), held to what they promise: outputs within their bounds
//! of the exact stages, at every level, for one signal and for several, however the input is divided and across a snapshot.
//!
//! The exact stages are those of the plan's designs in double-double, on whole sequences, and the bounds are a posteriori. Each
//! output of a windowed stage and each output of an elliptic stage's section is a sum of terms, which errs by at most γ(m) of
//! the sum of their magnitudes in whichever order it is taken, m the most roundings that a term goes through; the errors of a
//! path's sections reach its output by the responses that its recursion gives, and those of a stage go through the stages
//! after it.

use mutos_kernels::halfband::{
    ATTESTED, Decimator, Error, Flush, Interpolator, Kind, Nonfinite, Plan, Specification, Stage, kaiser,
};
use mutos_kernels::level::Level;
use mutos_math::dd::DoubleDouble;

use super::errors::{LARGE, Reach, Reference, Reset, TINY, counted, gamma, variance};

/// 2⁻⁵⁰⁰, `engine.flush_below`'s default.
pub const BELOW: f64 = f64::from_bits((1023 - 500) << 52);

/// The largest half length of a windowed stage that the property designs, of Kaiser's estimate for
/// the design attenuation that [`long`] allows the design to rise to: its bound takes 8d² steps for
/// each design attenuation on its way, and the exact stage in double-double 2d steps an
/// output, so that much longer ones would take seconds an input; they are the same code at a
/// greater size.
pub const LONGEST: u64 = 500;

/// How far a windowed stage's design rises from an attenuation of 50 dB or more, as [`long`] allows
/// for: it rose by at most 23 dB in the random designs that chose it.
pub const RISE_ABOVE: f64 = 30.0;

/// How far a windowed stage's design rises from an attenuation below 50 dB, as [`long`] allows for:
/// twice the 4 dB that it rose at most.
pub const RISE_BELOW: f64 = 8.0;

/// Whether an edge or a windowed stage of these is left out for its length. A design raises its attenuation a
/// decibel at a time until its bound holds, and the length that Kaiser's estimate gives an
/// attenuation below 7.95 dB is 3 taps whatever the transition, so that the length for the
/// attenuation asked says little there: a stage of 5.86 dB whose transition is 4.5·10⁻¹³ of the
/// higher rate starts from 3 taps, and at 8.86 dB its design asks for 557 GB of them. The length
/// taken here is the estimate's at [`RISE_BELOW`] or [`RISE_ABOVE`] decibels more.
pub fn long(kind: Kind, passband: f64, attenuation: f64) -> bool {
    let attenuation = attenuation.min(ATTESTED);
    let raised = attenuation + if attenuation < 50.0 { RISE_BELOW } else { RISE_ABOVE };
    transition(kind, passband)
        .is_some_and(|transition| kaiser::half_length(raised, transition).is_none_or(|half| half > LONGEST))
}

/// How many cycles per sample a stage under a Kaiser window has to go from its passband over to its stopband.
pub fn transition(kind: Kind, passband: f64) -> Option<f64> {
    match kind {
        Kind::Edge => Some(0.25 - passband),
        Kind::Windowed => Some(0.5 - 2.0 * passband),
        Kind::Elliptic => None,
    }
}

/// The widest band, in cycles per sample of the base rate, onto which stages of these specifications stop all that folds: the
/// whole one, up to 1/2, but no more than each halfband passes of it.
#[must_use]
pub fn widest(specifications: &[Specification]) -> f64 {
    let mut scale = 1.0;
    specifications.iter().fold(0.5_f64, |band, specification| {
        scale *= 2.0;
        match specification.kind {
            Kind::Edge => band,
            Kind::Windowed | Kind::Elliptic => band.min(scale * specification.passband),
        }
    })
}

/// The most sections of an elliptic stage whose bounds the property computes: the responses of a stage of n sections take some
/// n²/4 times as many steps as it has samples, and such a stage goes through more passes of the kernels than any needs to show
/// one going wrong.
pub const LARGEST_CHECKED: usize = 100;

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
/// its 53 high bits onto [0, 1/4), its bit 1 the second as the attenuation, or else onto
/// [0, 400) decibels, and its bit 2 makes the stage an edge, whatever the first byte says. Then come the
/// threshold, eight bytes of seed for the divisions of the input,
/// and the numbers, each eight bytes of any bits. The plan is for the [`widest`] band that its stages allow, and is refused for
/// the whole one where that is less. A plan that cannot be made is an error and ends
/// the property; so does a stage that [`long`] leaves out. Then, for the decimator and for
/// the interpolator alike, at each level of instruction set that the processor has, the outputs lie within their bounds of
/// the exact ones ([`Reference::holds`]):
///
/// - of the input in one call, and divided at points that the seed chooses;
/// - from a snapshot taken at one of them and restored;
/// - of each of several signals at once, two to five of them, however their input is divided.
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
        let kind = if choice & 4 == 4 {
            Kind::Edge
        } else if flags >> (4 + level) & 1 == 1 {
            Kind::Elliptic
        } else {
            Kind::Windowed
        };
        if passband > 0.0 && passband < 0.25 && attenuation > 0.0 && long(kind, passband, attenuation) {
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
    let band = widest(&specifications);
    if band > 0.0 && band < 0.5 {
        assert!(
            matches!(Plan::new(&specifications), Err(Error::Band)),
            "a plan for the whole band of stages that stop what folds onto {band} of it alone"
        );
    }
    let Ok(mut plan) = Plan::within(band, &specifications) else {
        return;
    };
    // The numbers, and several signals of them from other places on, some of them negated, so that what the rules concern
    // comes to each signal at another time.
    let count = 2 + usize::try_from(seed >> 8 & 3).expect("a count");
    let signals: Vec<Vec<f64>> = (0..count)
        .map(|w| {
            let mut signal = numbers.clone();
            signal.rotate_left(7 * w % numbers.len().max(1));
            if w % 2 == 1 {
                for x in &mut signal {
                    *x = -*x;
                }
            }
            signal
        })
        .collect();
    let gains = [Way::Down, Way::Up].map(|way| Gains::new(&plan, way, numbers.len()));
    let references = [Way::Down, Way::Up].map(|way| {
        let gains = &gains[usize::from(way == Way::Up)];
        let each = signals.iter().map(|signal| reference(&plan, way, gains, signal, flush));
        each.collect::<Vec<Reference>>()
    });
    for level in Level::available() {
        plan = plan.at(level).expect("a plan at the level");
        decimating(&plan, &numbers, flush, seed, &references[0][0]);
        interpolating(&plan, &numbers, flush, seed, &references[1][0]);
        beside(&plan, &signals, flush, seed, &references);
    }
}

/// What a plan runs, for a message.
pub fn form(plan: &Plan) -> String {
    let stages = plan.stages().iter().map(|stage| match stage {
        Stage::Edge(design) => format!("an edge of {} taps", 2 * design.taps.len() - 1),
        Stage::Windowed(design) => format!("a windowed stage of {} taps", 2 * design.taps.len() - 1),
        Stage::Elliptic(design) => format!("an elliptic stage of {} sections", design.coefficients.len()),
    });
    format!("{:?} at {}", stages.collect::<Vec<_>>(), plan.level().name())
}

/// The promises of several signals at once.
fn beside(plan: &Plan, signals: &[Vec<f64>], flush: Flush, seed: u64, references: &[Vec<Reference>; 2]) {
    let count = signals.len();
    let points = cuts(seed, signals[0].len());
    let factor = 1_usize << plan.stages().len();
    let new = |_| Decimator::new(plan).expect("a decimator");
    let mut decimators: Vec<Decimator> = (0..count).map(new).collect();
    let mut interpolators: Vec<Interpolator> = (0..count)
        .map(|_| Interpolator::new(plan).expect("an interpolator"))
        .collect();
    let mut made = [vec![Vec::new(); count], vec![Vec::new(); count]];
    for pair in points.windows(2) {
        let inputs: Vec<&[f64]> = signals.iter().map(|signal| &signal[pair[0]..pair[1]]).collect();
        let given = decimators[0].outputs(pair[1] - pair[0]);
        let mut out = vec![vec![0.0; given]; count];
        let mut outputs: Vec<&mut [f64]> = out.iter_mut().map(Vec::as_mut_slice).collect();
        let written = Decimator::run_all(&mut decimators, plan, &inputs, &mut outputs, flush);
        assert_eq!(written, given, "the outputs of several signals counted beforehand");
        for (all, out) in made[0].iter_mut().zip(&out) {
            all.extend_from_slice(out);
        }
        let mut out = vec![vec![0.0; (pair[1] - pair[0]) * factor]; count];
        let mut outputs: Vec<&mut [f64]> = out.iter_mut().map(Vec::as_mut_slice).collect();
        Interpolator::run_all(&mut interpolators, plan, &inputs, &mut outputs, flush);
        for (all, out) in made[1].iter_mut().zip(&out) {
            all.extend_from_slice(out);
        }
    }
    for (way, (made, references)) in ["down", "up"].iter().zip(made.iter().zip(references)) {
        for (index, (made, reference)) in made.iter().zip(references).enumerate() {
            reference.holds(
                format_args!("{way}, signal {index} beside others, {}", form(plan)),
                0,
                made,
            );
        }
    }
}

/// A count as a number of 32 bits.
fn count(of: usize) -> u32 {
    u32::try_from(of).expect("a count")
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

/// The decimator's promises on these numbers.
fn decimating(plan: &Plan, numbers: &[f64], flush: Flush, seed: u64, reference: &Reference) {
    let mut decimator = Decimator::new(plan).expect("a decimator");
    let expected = decimator.outputs(numbers.len());
    let mut whole = vec![0.0; expected];
    assert_eq!(
        decimator.run(plan, numbers, &mut whole, flush),
        expected,
        "the outputs counted beforehand"
    );
    reference.holds(format_args!("down in one call, {}", form(plan)), 0, &whole);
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
    assert_eq!(parts.len(), expected, "as many outputs of the divided input");
    reference.holds(format_args!("down, divided, {}", form(plan)), 0, &parts);
    if let Some((snapshot, written, at)) = snapshot {
        let mut restored = Decimator::new(plan).expect("a decimator");
        restored.copy_from(&snapshot);
        let mut out = vec![0.0; restored.outputs(numbers.len() - at)];
        let count = restored.run(plan, &numbers[at..], &mut out, flush);
        assert_eq!(written + count, expected, "as many outputs from a snapshot");
        reference.holds(
            format_args!("down from a snapshot, {}", form(plan)),
            written,
            &out[..count],
        );
    }
}

/// The interpolator's promises on these numbers.
fn interpolating(plan: &Plan, numbers: &[f64], flush: Flush, seed: u64, reference: &Reference) {
    let factor = 1_usize << plan.stages().len();
    let mut interpolator = Interpolator::new(plan).expect("an interpolator");
    let mut whole = vec![0.0; numbers.len() * factor];
    assert_eq!(
        interpolator.run(plan, numbers, &mut whole, flush),
        whole.len(),
        "2^m outputs an input"
    );
    reference.holds(format_args!("up in one call, {}", form(plan)), 0, &whole);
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
    reference.holds(format_args!("up, divided, {}", form(plan)), 0, &parts);
    if let Some((snapshot, at)) = snapshot {
        let mut restored = Interpolator::new(plan).expect("an interpolator");
        restored.copy_from(&snapshot);
        let mut out = vec![0.0; (numbers.len() - at) * factor];
        restored.run(plan, &numbers[at..], &mut out, flush);
        reference.holds(format_args!("up from a snapshot, {}", form(plan)), at * factor, &out);
    }
}

/// Which way the stages go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Decimating, from the last stage to the first.
    Down,
    /// Interpolating, from the first to the last.
    Up,
}

/// How the errors of a stage reach its outputs, and how those of its inputs do: by the most that any input makes of them, and in
/// the mean of the squares over noise.
#[derive(Debug)]
struct Gain {
    /// Of an elliptic stage, for each section in the order of its coefficients, those of its output, and of its last output as
    /// a state alone, to its path's.
    sections: Vec<[Reach; 2]>,
    inputs: Reach,
}

/// Half of the terms of an output of a stage under a Kaiser window, or all: its older inputs' from the oldest on, its newer
/// ones' from the newest back, and the middle one's. A term is how far its input lies behind the newest one that the output
/// has reached, and its tap.
type Half = [Vec<(usize, f64)>; 3];

/// What the outputs of a stage under a Kaiser window are the sums of: of a decimator each one, and of an interpolator the
/// even ones and the odd ones. An edge's decimator adds the sum of its odd taps and that of its even ones, and its
/// interpolator gives them in turn; a halfband has no even tap but the middle one, which a decimator takes last, and of
/// which an interpolator makes a copy of an input.
fn sums(stage: &Stage, way: Way) -> Vec<Vec<Half>> {
    let (taps, edge) = match stage {
        Stage::Edge(design) => (&design.taps, true),
        Stage::Windowed(design) => (&design.taps, false),
        Stage::Elliptic(_) => return Vec::new(),
    };
    let half = taps.len() - 1;
    // The terms of the taps at these distances from the middle, the first the furthest, by how far the output's
    // newest input is from the middle, in samples of the higher rate, where an interpolator has every second one.
    let of = |furthest: usize, middle: Option<usize>, step: usize, scale: f64, newest: usize| -> Half {
        let distances = || (1..=furthest).rev().step_by(2);
        [
            distances().map(|j| ((newest + j) / step, scale * taps[j])).collect(),
            distances().map(|j| ((newest - j) / step, scale * taps[j])).collect(),
            middle.iter().map(|&at| (at / step, scale * taps[0])).collect(),
        ]
    };
    match (way, edge) {
        (Way::Down, false) => vec![vec![of(half, Some(half), 1, 1.0, half)]],
        (Way::Down, true) => vec![vec![
            of(half, None, 1, 1.0, half),
            of(half - 1, Some(half), 1, 1.0, half),
        ]],
        (Way::Up, false) => vec![
            vec![of(half, None, 2, 2.0, half)],
            vec![of(0, Some(half - 1), 2, 2.0, 0)],
        ],
        (Way::Up, true) => vec![
            vec![of(half, None, 2, 2.0, half)],
            vec![of(half - 1, Some(half - 1), 2, 2.0, half - 1)],
        ],
    }
}

/// The gains of a plan's stages one way, in the order in which the stages run, for a run of some length.
#[derive(Debug)]
pub struct Gains(Option<Vec<Gain>>);

/// The places of a plan's stages in the order in which they run.
fn places(plan: &Plan, way: Way) -> Vec<usize> {
    let places = 0..plan.stages().len();
    match way {
        Way::Down => places.rev().collect(),
        Way::Up => places.collect(),
    }
}

impl Gains {
    /// None are known where an elliptic stage has more than [`LARGEST_CHECKED`] sections.
    #[must_use]
    pub fn new(plan: &Plan, way: Way, length: usize) -> Self {
        let mut length = length;
        let of = |place: usize| {
            let samples = length;
            length = match way {
                Way::Down => length.div_ceil(2),
                Way::Up => 2 * length,
            };
            match &plan.stages()[place] {
                stage @ (Stage::Edge(_) | Stage::Windowed(_)) => {
                    let outputs = sums(stage, way);
                    let mut inputs = Reach::default();
                    for output in &outputs {
                        let taps = || output.iter().flatten().flatten().map(|&(_, tap)| tap);
                        inputs.worst = taps().map(f64::abs).sum::<f64>().max(inputs.worst);
                        inputs.squares += taps().map(|tap| tap * tap).sum::<f64>() / f64::from(count(outputs.len()));
                    }
                    Some(Gain {
                        sections: Vec::new(),
                        inputs,
                    })
                }
                Stage::Elliptic(design) => {
                    let coefficients = &design.coefficients;
                    if coefficients.len() > LARGEST_CHECKED {
                        return None;
                    }
                    let samples = if way == Way::Down { samples.div_ceil(2) } else { samples };
                    let sections = (0..coefficients.len())
                        .map(|c| [false, true].map(|kept| reach(coefficients, c, kept, samples)));
                    let paths = [0, 1].map(|path| through(coefficients, path, samples));
                    let inputs = match way {
                        Way::Down => Reach {
                            worst: f64::midpoint(paths[0].worst, paths[1].worst),
                            squares: f64::midpoint(paths[0].squares, paths[1].squares) / 2.0,
                            ..Reach::default()
                        },
                        Way::Up => Reach {
                            worst: paths[0].worst.max(paths[1].worst),
                            squares: f64::midpoint(paths[0].squares, paths[1].squares),
                            ..Reach::default()
                        },
                    };
                    Some(Gain {
                        sections: sections.collect(),
                        inputs,
                    })
                }
            }
        };
        Self(places(plan, way).into_iter().map(of).collect())
    }

    /// How many times as much an error of each input, of one size at most, makes of an output at most, where it is known.
    #[must_use]
    pub fn of_inputs(&self) -> f64 {
        let each = self.0.iter().flatten().map(|gain| gain.inputs.worst);
        self.0.as_ref().map_or(f64::INFINITY, |_| each.product())
    }
}

/// One sample through these sections of a path, each y = a(x − y₁) + x₁ of its last input and its last output.
fn along<'a>(coefficients: impl Iterator<Item = &'a f64>, states: &mut [[f64; 2]], x: f64) -> f64 {
    let mut value = x;
    for (&a, state) in coefficients.zip(states) {
        let y = a.mul_add(value - state[1], state[0]);
        *state = [value, y];
        value = y;
    }
    value
}

/// The largest magnitude of these states.
fn largest(states: &[[f64; 2]]) -> f64 {
    states
        .as_flattened()
        .iter()
        .fold(0.0, |most, state| most.max(state.abs()))
}

/// How an error of the output of section `section` reaches its path's output, or one of that output as a state alone,
/// which is the next section's last input too: by 1/(1 + az⁻¹) of the section's a, and the sections of the path after
/// it.
fn reach(coefficients: &[f64], section: usize, kept: bool, length: usize) -> Reach {
    let later = || coefficients.iter().skip(section + 2).step_by(2);
    let (a, mut last, mut states) = (coefficients[section], 0.0_f64, vec![[0.0_f64; 2]; later().count()]);
    Reach::of(length, |n| {
        let mut y = -a * last;
        last = y;
        if n == 0 {
            last = 1.0;
            y = if kept { 0.0 } else { 1.0 };
        }
        let out = along(later(), &mut states, y);
        if let (true, 0, Some(state)) = (kept, n, states.first_mut()) {
            state[0] = 1.0;
        }
        (out, last.abs().max(largest(&states)))
    })
}

/// The response of path `path`.
fn through(coefficients: &[f64], path: usize, length: usize) -> Reach {
    let own = || coefficients.iter().skip(path).step_by(2);
    let mut states = vec![[0.0_f64; 2]; own().count()];
    Reach::of(length, |n| {
        let out = along(own(), &mut states, if n == 0 { 1.0 } else { 0.0 });
        // As much is still to come as the states hold; a path of no section keeps nothing.
        (out, largest(&states))
    })
}

/// The exact run of a plan's stages from rest over this input, and the bounds of the error of any form of it, by the plan's
/// `gains` that way over at least as many samples.
///
/// The rule for states that are not finite applies as the plan's stages apply it, and that of `engine.flush_below` does
/// not: what it takes away is an error of theirs, of less than the threshold wherever and whenever it sets a state to
/// 0. Numbers so small that binary64 holds few of their digits are taken 2⁶⁰⁰ times as large, exactly.
#[must_use]
pub fn reference(plan: &Plan, way: Way, gains: &Gains, input: &[f64], flush: Flush) -> Reference {
    let largest = input
        .iter()
        .filter(|x| x.is_finite())
        .fold(0.0_f64, |most, x| most.max(x.abs()));
    let unknown = Reference {
        outputs: Vec::new(),
        worst: f64::INFINITY,
        usual: f64::INFINITY,
        reset: None,
    };
    // No stage makes more than some hundred times as much of its input, nor needs to be known where it takes the largest
    // numbers of binary64.
    let Some(gains) = gains.0.as_ref().filter(|_| largest <= LARGE) else {
        return unknown;
    };
    let up = if largest > 0.0 && largest < 2.0_f64.powi(-600) {
        600
    } else {
        0
    };
    let scale = 2.0_f64.powi(up);
    let mut run = Exact {
        way,
        flush,
        least: TINY * scale,
        // A state that it sets to 0 is a number of binary64, however large the threshold.
        below: if flush.below > 0.0 {
            (flush.below * scale).min(f64::MAX)
        } else {
            0.0
        },
        signal: input.iter().map(|&x| DoubleDouble::from_f64(x * scale)).collect(),
        worst: 0.0,
        squares: 0.0,
        // Only a number that is not finite sets a state to 0.
        passages: (flush.nonfinite == Nonfinite::Zero && !input.iter().all(|x| x.is_finite())).then(Vec::new),
    };
    for (place, gain) in places(plan, way).into_iter().zip(gains) {
        run.worst *= gain.inputs.worst;
        run.squares *= gain.inputs.squares;
        match &plan.stages()[place] {
            stage @ (Stage::Edge(design) | Stage::Windowed(design)) => {
                run.windowed(design.taps.len() - 1, sums(stage, way));
            }
            Stage::Elliptic(design) => run.elliptic(&design.coefficients, gain),
        }
    }
    let worst = if run.worst.is_nan() { f64::INFINITY } else { run.worst };
    Reference {
        outputs: run.signal.iter().map(|y| y.scaled(-up)).collect(),
        // The magnitudes are those of the exact terms, the double-double's own roundings some u² of them, and what is scaled
        // back is rounded.
        worst: worst / scale * (1.0 + 2.0_f64.powi(-20)) + TINY,
        usual: run.squares.sqrt() / scale,
        reset: run.passages.map(|stages| -> Box<dyn Reset> {
            Box::new(Passages {
                way,
                below: run.below,
                scale,
                stages,
            })
        }),
    }
}

/// An exact run on its way through the stages: what one gives to the next, and what its errors have come to.
struct Exact {
    way: Way,
    flush: Flush,
    /// The least unit of a last place, and the threshold of `engine.flush_below`, times what the numbers are.
    least: f64,
    below: f64,
    signal: Vec<DoubleDouble>,
    worst: f64,
    squares: f64,
    /// The stages passed, where a state may be set to 0.
    passages: Option<Vec<Passage>>,
}

/// A stage of a run: what each of its sums errs by at most.
#[derive(Debug)]
enum Passage {
    Windowed {
        /// The terms of an output, or of the even ones and of the odd ones.
        sums: Vec<Vec<Half>>,
        errors: Vec<f64>,
    },
    Elliptic {
        coefficients: Vec<f64>,
        /// Of each section's samples, with whether the rule of `engine.nonfinite_state` set the state after it to 0.
        sections: Vec<Vec<(f64, bool)>>,
        /// Of a decimator's means of its paths.
        means: Vec<f64>,
    },
}

/// The stages of a run some of whose states were set to 0, on numbers `scale` times as large as its signal's.
#[derive(Debug)]
struct Passages {
    way: Way,
    below: f64,
    scale: f64,
    stages: Vec<Passage>,
}

impl Reset for Passages {
    /// Goes back in time through the stages from the last one on, with the weights that an error of each number has in the output
    /// asked for.
    fn bound(&self, output: usize) -> f64 {
        let mut weights = vec![0.0_f64; output + 1];
        weights[output] = 1.0;
        let mut worst = 0.0_f64;
        for stage in self.stages.iter().rev() {
            // The inputs that these outputs go by.
            let last = weights.len() - 1;
            let mut inputs = vec![
                0.0_f64;
                match self.way {
                    Way::Down => 2 * last + 1,
                    Way::Up => last / 2 + 1,
                }
            ];
            match stage {
                Passage::Windowed { sums, errors } => {
                    for (place, &weight) in weights.iter().enumerate().filter(|(_, weight)| **weight != 0.0) {
                        let newest = match self.way {
                            Way::Down => 2 * place,
                            Way::Up => place / 2,
                        };
                        worst = errors[place].mul_add(weight.abs(), worst);
                        for &(back, tap) in sums[place % sums.len()].iter().flatten().flatten() {
                            if let Some(input) = newest.checked_sub(back) {
                                inputs[input] += tap * weight;
                            }
                        }
                    }
                }
                Passage::Elliptic {
                    coefficients,
                    sections,
                    means,
                } => {
                    for path in [0, 1] {
                        let mut own: Vec<f64> = match self.way {
                            Way::Down => weights.iter().skip(path).map(|weight| weight / 2.0).collect(),
                            Way::Up => weights.iter().skip(path).step_by(2).copied().collect(),
                        };
                        let steps = coefficients.iter().zip(sections).skip(path).step_by(2);
                        let steps: Vec<(&f64, &Vec<(f64, bool)>)> = steps.collect();
                        for (index, &(&a, samples)) in steps.iter().enumerate().rev() {
                            // y = a(x − y₁) + x₁: an output is the state of the next sample, and an input its x₁, which
                            // is the state of the section before.
                            let before = index.checked_sub(1).map(|before| steps[before].1);
                            let mut next = 0.0;
                            for (n, (weight, &(error, zeroed))) in own.iter_mut().zip(samples).enumerate().rev() {
                                let state = if zeroed { 0.0 } else { -a * next };
                                let made = *weight + state;
                                // What the threshold takes away of the state, for this section and for the next one.
                                worst = (a * next).abs().mul_add(self.below, worst);
                                // An output that is finite goes by no number that is not.
                                if made != 0.0 {
                                    worst = made.abs().mul_add(error, worst);
                                }
                                let as_state = if before.is_some_and(|before| before[n].1) {
                                    0.0
                                } else {
                                    next
                                };
                                worst = if before.is_some() {
                                    next.abs().mul_add(self.below, worst)
                                } else {
                                    worst
                                };
                                *weight = a.mul_add(made, as_state);
                                next = made;
                            }
                        }
                        for (sample, weight) in own.into_iter().enumerate() {
                            match self.way {
                                Way::Down => inputs[2 * sample + path] += weight,
                                Way::Up => inputs[sample] += weight,
                            }
                        }
                    }
                    for (&weight, &error) in weights.iter().zip(means).filter(|(weight, _)| **weight != 0.0) {
                        worst = weight.abs().mul_add(error, worst);
                    }
                }
            }
            weights = inputs;
        }
        worst / self.scale * (1.0 + 2.0_f64.powi(-20)) + TINY
    }
}

impl Exact {
    /// The outputs of a stage under a Kaiser window of 2d + 1 taps, d = `half`: the sums of [`sums`], yₖ = Σⱼ h_|j|x₂ₖ₋d₊ⱼ over
    /// the j from −d to d at each even input, or yₙ = 2Σⱼ h_|j|x₍ₙ₋d₊ⱼ₎/₂ over the j of which n − d + j is even.
    fn windowed(&mut self, half: usize, sums: Vec<Vec<Half>>) {
        let input = std::mem::take(&mut self.signal);
        let zero = DoubleDouble::from_f64(0.0);
        let (mut most, mut variances) = (0.0_f64, 0.0_f64);
        let roundings = count(half + 2);
        let error = |terms: f64| gamma(roundings).mul_add(terms, f64::from(roundings) * self.least);
        let mut errors = Vec::new();
        let outputs = match self.way {
            Way::Down => input.len().div_ceil(2),
            Way::Up => 2 * input.len(),
        };
        for place in 0..outputs {
            let newest = match self.way {
                Way::Down => 2 * place,
                Way::Up => place / 2,
            };
            let halves = &sums[place % sums.len()];
            // A sum of no more than one term by a tap of 1 is a copy.
            let copies = matches!(&halves[..], [[older, newer, middle]]
                if older.is_empty() && newer.is_empty() && matches!(middle[..], [(_, 1.0)]));
            let (mut y, mut terms) = (zero, 0.0);
            for (index, [older, newer, middle]) in halves.iter().enumerate() {
                // The two sums from both ends, each rounded as it grows, and theirs, and with the middle.
                let mut both = [zero; 2];
                for (sum, taken) in both.iter_mut().zip([older, newer]) {
                    for &(back, tap) in taken {
                        let x = newest.checked_sub(back).map_or(zero, |at| input[at]);
                        *sum = *sum + x.mul_f64(tap);
                        terms += (tap * x.hi).abs();
                        variances += variance(sum.hi, self.least);
                    }
                }
                let mut sum = both[0] + both[1];
                if !older.is_empty() {
                    variances += variance(sum.hi, self.least);
                }
                for &(back, tap) in middle {
                    let x = newest.checked_sub(back).map_or(zero, |at| input[at]);
                    sum = sum + x.mul_f64(tap);
                    terms += (tap * x.hi).abs();
                    if !copies {
                        variances += variance(sum.hi, self.least);
                    }
                }
                y = y + sum;
                if index > 0 {
                    variances += variance(y.hi, self.least);
                }
            }
            self.signal.push(y);
            if copies {
                errors.push(0.0);
            } else {
                let terms = counted(terms);
                errors.push(error(terms));
                most = most.max(terms);
            }
        }
        self.worst += error(most);
        self.squares += variances / f64::from(count(outputs)).max(1.0);
        if let Some(passages) = &mut self.passages {
            passages.push(Passage::Windowed { sums, errors });
        }
    }

    /// The paths of an elliptic stage, y = a(x − y₁) + x₁ in each section: half the sum of path 0 over the even inputs and
    /// path 1 over the odd ones, each even input with the odd one before it; or the two over all inputs, in turn.
    fn elliptic(&mut self, coefficients: &[f64], gain: &Gain) {
        let input = std::mem::take(&mut self.signal);
        let zero = DoubleDouble::from_f64(0.0);
        let mut paths = [0, 1].map(|path| match self.way {
            Way::Down => input.iter().skip(path).step_by(2).copied().collect::<Vec<_>>(),
            Way::Up => input.clone(),
        });
        let (mut worst, mut squares) = ([0.0_f64; 2], [0.0_f64; 2]);
        let error = |roundings: u32, terms: f64| gamma(roundings).mul_add(terms, f64::from(roundings) * self.least);
        let (mut sections, mut means) = (vec![Vec::new(); coefficients.len()], Vec::new());
        for (path, signal) in paths.iter_mut().enumerate() {
            let own = coefficients.iter().zip(&gain.sections).zip(&mut sections);
            // Of the section before, whether each of its last outputs was set to 0; the inputs of the path are no such
            // state.
            let mut zeroed = vec![false; signal.len()];
            for ((&a, [output, kept]), samples) in own.skip(path).step_by(2) {
                let (mut last, mut most, mut variances) = ([zero; 2], 0.0_f64, 0.0_f64);
                for (value, before) in signal.iter_mut().zip(&mut zeroed) {
                    let (x, [x1, y1]) = (*value, last);
                    let (ax, ay1) = (a * x.hi, a * y1.hi);
                    let terms = counted(x1.hi.abs() + ax.abs() + ay1.abs());
                    most = most.max(terms);
                    variances += variance(x1.hi + ax, self.least) + variance(x1.hi + ax - ay1, self.least);
                    *value = (x - y1).mul_f64(a) + x1;
                    let resets = self.flush.nonfinite == Nonfinite::Zero && !value.hi.is_finite();
                    // The input is the last output of the section before, which the rule may have set to 0 as well.
                    last = [if *before { zero } else { x }, if resets { zero } else { *value }];
                    *before = resets;
                    if self.passages.is_some() {
                        samples.push((error(3, terms), resets));
                    }
                }
                let count = f64::from(u32::try_from(signal.len().max(1)).expect("a count of samples"));
                worst[path] = output.worst.mul_add(error(3, most), worst[path]);
                worst[path] = kept.worst.mul_add(self.below, worst[path]);
                squares[path] = output.squares.mul_add(variances / count, squares[path]);
            }
        }
        let [first, second] = &paths;
        match self.way {
            Way::Down => {
                let (mut most, mut variances) = (0.0_f64, 0.0_f64);
                for (k, &even) in first.iter().enumerate() {
                    let odd = k.checked_sub(1).map_or(zero, |k| second[k]);
                    let mean = (even + odd).scaled(-1);
                    let terms = counted(f64::midpoint(even.hi.abs(), odd.hi.abs()));
                    means.push(error(2, terms));
                    most = most.max(terms);
                    variances += variance(mean.hi, self.least);
                    self.signal.push(mean);
                }
                let samples = f64::from(u32::try_from(first.len().max(1)).expect("a count of samples"));
                self.worst += f64::midpoint(worst[0], worst[1]) + error(2, most);
                self.squares += (squares[0] + squares[1]) / 4.0 + variances / samples;
            }
            Way::Up => {
                self.signal = first.iter().zip(second).flat_map(|(&a, &b)| [a, b]).collect();
                // A bound that is no number bounds nothing.
                self.worst += if worst.iter().any(|worst| worst.is_nan()) {
                    f64::INFINITY
                } else {
                    worst[0].max(worst[1])
                };
                self.squares += f64::midpoint(squares[0], squares[1]);
            }
        }
        if let Some(passages) = &mut self.passages {
            passages.push(Passage::Elliptic {
                coefficients: coefficients.to_vec(),
                sections,
                means,
            });
        }
    }
}
