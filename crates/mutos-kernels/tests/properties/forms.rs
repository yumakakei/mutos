// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What the IIR filters' sections may err by in the forms in which they run (docs/ALGORITHMS.md §2.3): one sample at a
//! time or two or eight by the matrix of their states, in states of their own. Everything here is made from the
//! sections and the structures' coefficients by the definitions in that document, in double-double, and from nothing that the
//! filters keep.

use mutos_kernels::iir::{Section, Structure};
use mutos_math::dd::DoubleDouble;

use super::errors::{U, gamma, variance};

type Pair = [DoubleDouble; 2];
type Square = [Pair; 2];

/// How many samples the forms take at a time.
pub const FORMS: [usize; 3] = [1, 2, 8];

fn number(x: f64) -> DoubleDouble {
    DoubleDouble::from_f64(x)
}

fn times(a: &Square, b: &Square) -> Square {
    a.map(|[first, second]| [0, 1].map(|column| first * b[0][column] + second * b[1][column]))
}

fn applied(a: &Square, [first, second]: Pair) -> Pair {
    a.map(|[one, two]| one * first + two * second)
}

/// Whether a coefficient is 1, by which nothing is rounded.
fn is_one(coefficient: DoubleDouble) -> bool {
    (coefficient - number(1.0)).hi == 0.0
}

/// The magnitudes of a matrix's entries.
fn sizes(a: &Square) -> [[f64; 2]; 2] {
    a.map(|row| row.map(|entry| entry.hi.abs()))
}

/// A section in the states z in which it runs: z ← Az + Bx, y = z₁ + b₀x.
#[derive(Clone, Debug)]
pub struct Space {
    structure: Structure,
    /// b₁, b₂, a₁ and a₂.
    section: [DoubleDouble; 4],
    a: Square,
    through: f64,
    /// z from the structure's states, or in direct form I from what the past samples give to the next output and to the
    /// one after it; and these from z.
    to: Square,
    back: Square,
    /// By how much a state that the output does not go by is smaller than it would be, and 1 for the others.
    units: [f64; 2],
    forms: [Form; 3],
}

/// The sums of a form: of an output, what it takes of the states and of the inputs, by how many samples before it these
/// come; and of the next states, what they take of each input and of the states.
#[derive(Clone, Debug)]
struct Form {
    samples: usize,
    outputs: Vec<Pair>,
    response: Vec<DoubleDouble>,
    inputs: Vec<Pair>,
    states: Square,
}

/// What the sums of a form may err by, over a run of a section: at most, and in the mean square, an output's and each
/// state's, the latter for each sample of a block.
#[derive(Clone, Copy, Debug, Default)]
pub struct Errors {
    pub output: f64,
    pub states: [f64; 2],
}

impl Space {
    /// The section in these states; `None` where it runs by its structure alone: where its poles do not lie inside the
    /// unit circle, a coefficient but 0 is of a magnitude below 2⁻³⁰⁰ or above 2³⁰⁰, or it is one of the state-variable
    /// structure whose output is 0 whatever comes in.
    #[expect(
        clippy::many_single_char_names,
        reason = "the names that docs/ALGORITHMS.md gives the structures' coefficients and the matrices"
    )]
    pub fn new(structure: Structure, section: &Section) -> Option<Self> {
        if !section.is_stable() {
            return None;
        }
        let (given, near, coefficients) = (section.coefficients(), section.about(), structure.realize(section));
        let fits = |c: &DoubleDouble| c.hi == 0.0 || (2.0_f64.powi(-300)..=2.0_f64.powi(300)).contains(&c.hi.abs());
        let all = || {
            given
                .iter()
                .chain(&near.numerator)
                .chain(&near.denominator)
                .chain(&coefficients)
        };
        let nothing = coefficients[..3].iter().all(|c| c.hi == 0.0);
        if !all().all(fits) || (structure == Structure::StateVariable && nothing) {
            return None;
        }
        let (zero, one) = (number(0.0), number(1.0));
        let apart = number(2.0_f64.powi(-520));
        let (a, b, to, back, units) = if structure == Structure::StateVariable {
            let [_, n1, n2, h, q, p, d] = coefficients;
            // The states' sums with v = x − s₂ put in, turned by the angle of (n₁, n₂) and scaled.
            let size = (n1 * n1 + n2 * n2).sqrt();
            let (c, s, size, unit) = if size.hi > 0.0 {
                (n1 / size, n2 / size, size, 1.0)
            } else {
                (one, zero, apart, apart.hi)
            };
            let (turn, turned) = ([[c, s], [-s, c]], [[c, -s], [s, c]]);
            let a = times(&times(&turn, &[[one - d, -h], [q, one - p]]), &turned);
            let b = applied(&turn, [h, p]);
            let (across, across_unit) = if a[0][1].hi.abs() < apart.hi {
                (apart, apart.hi)
            } else {
                (a[0][1], 1.0)
            };
            let scales = [size, size * across];
            let entry = |row: usize, column: usize| a[row][column] * scales[row] / scales[column];
            (
                [0, 1].map(|row| [0, 1].map(|column| entry(row, column))),
                [b[0] * scales[0], b[1] * scales[1]],
                [0, 1].map(|row| turn[row].map(|entry| entry * scales[row])),
                turned.map(|[first, second]| [first / scales[0], second / scales[1]]),
                [unit, unit * across_unit],
            )
        } else {
            let [_, e1, e2, a1, _, ..] = Structure::TransposedII.realize(section);
            let c = -a1.scaled(-1);
            // c² − a₂, the square of half the poles' difference, by which z is from the end of the band that they lie nearer to.
            let below = if near.first_order {
                c * c
            } else {
                let [sum, product] = near.denominator;
                (sum * sum).scaled(-2) - product
            };
            (
                [[c, one], [below, c]],
                [e1, c * e1 + e2],
                [[one, zero], [c, one]],
                [[one, zero], [-c, one]],
                [1.0; 2],
            )
        };
        let forms = FORMS.map(|samples| {
            let mut powers = vec![[[one, zero], [zero, one]]];
            for k in 0..samples {
                powers.push(times(&a, &powers[k]));
            }
            let moved: Vec<Pair> = powers.iter().map(|power| applied(power, b)).collect();
            Form {
                samples,
                outputs: powers[..samples].iter().map(|power| power[0]).collect(),
                response: (0..samples)
                    .map(|k| if k == 0 { given[0] } else { moved[k - 1][0] })
                    .collect(),
                inputs: (0..samples).map(|k| moved[samples - 1 - k]).collect(),
                states: powers[samples],
            }
        });
        Some(Self {
            structure,
            section: [given[1], given[2], given[3], given[4]],
            a,
            through: given[0].hi,
            to,
            back,
            units,
            forms,
        })
    }

    /// A step of the section in binary64, for the responses to an error.
    pub fn step(&self, [first, second]: &mut [f64; 2], x: f64) -> f64 {
        let y = self.through.mul_add(x, *first);
        let input = &self.forms[0].inputs[0];
        let next = |row: usize| self.a[row][0].hi * *first + self.a[row][1].hi * *second + input[row].hi * x;
        (*first, *second) = (next(0), next(1));
        y
    }

    /// The states in which the section runs, from those of its structure.
    pub fn of(&self, [s1, s2, s3, s4]: &[DoubleDouble; 4]) -> [f64; 2] {
        let from = if self.structure == Structure::DirectI {
            let [b1, b2, a1, a2] = self.section;
            [*s1 * b1 + *s2 * b2 - *s3 * a1 - *s4 * a2, *s1 * b2 - *s3 * a2]
        } else {
            [*s1, *s2]
        };
        applied(&self.to, from).map(|state| state.hi)
    }

    /// What the next two outputs take of these states, where nothing more comes in.
    pub fn next_two(&self, [first, second]: [f64; 2]) -> [f64; 2] {
        [first, self.a[0][0].hi * first + self.a[0][1].hi * second]
    }

    /// What going over from the states in which the section runs to those of its structure and back errs by at most, in
    /// the former: of these states of the structure, whose last outputs err by `output` each.
    pub fn passage(&self, states: &[DoubleDouble; 4], output: f64) -> [f64; 2] {
        let sizes_of = states.map(|state| state.hi.abs());
        let running = self.of(states).map(f64::abs);
        let (to, back) = (sizes(&self.to), sizes(&self.back));
        let (from, more) = if self.structure == Structure::DirectI {
            let ([b1, b2, a1, a2], [x1, x2, y1, y2]) = (self.section.map(|c| c.hi.abs()), sizes_of);
            (
                [b1 * x1 + b2 * x2 + a1 * y1 + a2 * y2, b2 * x1 + a2 * y1],
                [(a1 + a2) * output, a2 * output],
            )
        } else {
            let own = back.map(|[one, two]| one * running[0] + two * running[1]);
            ([sizes_of[0] + own[0], sizes_of[1] + own[1]], [0.0; 2])
        };
        // Of what goes over, a term goes through five roundings on the way to the first two sums, its coefficient's among them, and
        // through three more by `to`.
        to.map(|[one, two]| {
            gamma(8).mul_add(
                one * from[0] + two * from[1],
                (1.0 + gamma(8)) * (one * more[0] + two * more[1]),
            )
        })
    }

    /// What the rule for states below a threshold takes away of each of these states at most.
    pub fn small(&self, below: f64) -> [f64; 2] {
        self.units.map(|unit| below * unit)
    }

    /// How an error of each of these states, before a sample, is one of the output at that sample and at the next one;
    /// the rest follows from these by direct form I's recursion.
    pub fn as_outputs(&self) -> [[f64; 2]; 2] {
        let back = sizes(&self.back);
        [0, 1].map(|state| [back[0][state], back[1][state]])
    }

    /// The same as errors of the structure's own two states.
    pub fn as_states(&self) -> [[f64; 2]; 2] {
        [0, 1].map(|state| [self.back[0][state].hi, self.back[1][state].hi])
    }

    /// What the sums of any form err by at most, wherever its blocks begin among these samples: `states` before each
    /// sample, and its `inputs`. No unit of a last place is below `least`.
    ///
    /// An output is a sum of M + 2 terms at most, of which each goes through as many roundings as there are, and
    /// through that of its coefficient; a state is one of M + 4 terms, with the two by which the rounding of the matrix
    /// is made up for. These leave out of the inputs of up to eight samples before what the rounding of the matrix does
    /// of the states.
    ///
    /// Also the largest sum of the magnitudes of a form's terms: where it passes binary64's numbers, the samples go
    /// through the section's structure.
    pub fn worst(&self, states: &[[f64; 2]], inputs: &[f64], least: f64) -> (Errors, f64) {
        let mut most = [([0.0_f64; 2], 0.0_f64); 3];
        for (form, (most_states, most_output)) in self.forms.iter().zip(&mut most) {
            let outputs: Vec<[f64; 2]> = form.outputs.iter().map(|row| row.map(|c| c.hi.abs())).collect();
            let response: Vec<f64> = form.response.iter().map(|c| c.hi.abs()).collect();
            let entering: Vec<[f64; 2]> = form.inputs.iter().map(|row| row.map(|c| c.hi.abs())).collect();
            let matrix = sizes(&form.states);
            for (states, inputs) in states.iter().zip(inputs.windows(form.samples)) {
                let [first, second] = states.map(f64::abs);
                if !(first.is_finite() && second.is_finite() && inputs.iter().all(|x| x.is_finite())) {
                    continue;
                }
                for (j, [one, two]) in outputs.iter().enumerate() {
                    let past: f64 = (0..=j).map(|i| response[j - i] * inputs[i].abs()).sum();
                    *most_output = most_output.max(one * first + two * second + past);
                }
                for (row, most) in most_states.iter_mut().enumerate() {
                    let past: f64 = entering.iter().zip(inputs).map(|(entry, x)| entry[row] * x.abs()).sum();
                    *most = most.max(matrix[row][0] * first + matrix[row][1] * second + past);
                }
            }
        }
        let any = most.iter().fold([0.0_f64; 2], |any, (states, _)| {
            [any[0].max(states[0]), any[1].max(states[1])]
        });
        let largest = most.iter().fold(0.0_f64, |most, ([first, second], output)| {
            most.max(*first).max(*second).max(*output)
        });
        let mut errors = Errors::default();
        for (form, (most_states, most_output)) in self.forms.iter().zip(most) {
            let count = u32::try_from(form.samples).expect("a few samples");
            let (samples, matrix) = (f64::from(count), sizes(&form.states));
            let output = gamma(count + 3).mul_add(most_output, (samples + 3.0) * least);
            errors.output = errors.output.max(output);
            for row in 0..2 {
                let left = U * (matrix[row][0] * any[0] + matrix[row][1] * any[1]);
                let state = gamma(count + 5).mul_add(most_states[row], (samples + 5.0) * least) + left;
                errors.states[row] = errors.states[row].max(state / samples);
            }
        }
        (errors, largest)
    }

    /// The variance of what a form of so many samples at a time rounds over these samples, taken as independent
    /// roundings in the order of its sums: an output's, and each state's for each sample. What the rounding of its
    /// coefficients adds to the outputs is no chance, and may add up where the inputs change slowly: `carried`, the
    /// errors of the inputs that came about so in the sections before, becomes those of the outputs.
    pub fn usual(
        &self,
        samples: usize,
        states: &[[f64; 2]],
        inputs: &[f64],
        carried: &mut [f64],
        least: f64,
    ) -> Errors {
        let form = self.forms.iter().find(|form| form.samples == samples).expect("a form");
        let left = |c: DoubleDouble| (number(c.to_f64()) - c).hi;
        let outputs: Vec<[f64; 2]> = form.outputs.iter().map(|row| row.map(left)).collect();
        let response: Vec<f64> = form.response.iter().map(|c| left(*c)).collect();
        let entering: Vec<[f64; 2]> = form.inputs.iter().map(|row| row.map(left)).collect();
        let matrix = form.states.map(|row| row.map(left));
        // A product after a sum, and what is rounded: that by itself, where it is one, and every sum.
        let rounded = |sum: &mut f64, variances: &mut f64, coefficient: DoubleDouble, x: f64, first: bool| {
            *sum = coefficient.hi.mul_add(x, *sum);
            if coefficient.hi != 0.0 && x != 0.0 && !(first && is_one(coefficient)) {
                *variances += variance(*sum, least);
            }
        };
        let mut errors = Errors::default();
        let (mut own, mut before) = ([0.0_f64; 2], [0.0_f64; 2]);
        let blocks = states.iter().step_by(samples).zip(inputs.chunks_exact(samples));
        let count = blocks.len();
        for ((states, inputs), carried) in blocks.zip(carried.chunks_exact_mut(samples)) {
            let given: Vec<f64> = carried.to_vec();
            for (j, carried) in carried.iter_mut().enumerate() {
                let (taken, mut sum, mut variances) = (form.outputs[j], 0.0, 0.0);
                // The older inputs from the oldest on go before the states where eight samples go together, and behind
                // them where fewer do, and the output's own comes last; of the states the one that comes as it is,
                // where there is one, goes first.
                let of_states = [1, 0].map(|state| (taken[state], states[state]));
                let of_inputs = (0..=j).map(|i| (form.response[j - i], inputs[i]));
                let (before, behind) = if samples == 8 { (j, j) } else { (0, 0) };
                let terms = of_inputs
                    .clone()
                    .take(before)
                    .chain(of_states)
                    .chain(of_inputs.skip(behind));
                for (turn, (coefficient, x)) in terms.enumerate() {
                    rounded(&mut sum, &mut variances, coefficient, x, turn == 0);
                }
                let mut error = 0.0;
                for state in 0..2 {
                    error += taken[state].hi * own[state] + outputs[j][state] * states[state];
                }
                for i in 0..=j {
                    error += form.response[j - i].hi * given[i] + response[j - i] * inputs[i];
                }
                *carried = error;
                errors.output += variances;
            }
            let (mut next, mut entered) = ([0.0; 2], [0.0; 2]);
            for row in 0..2 {
                let (mut sum, mut variances) = (0.0, 0.0);
                for (index, x) in inputs.iter().enumerate() {
                    rounded(&mut sum, &mut variances, form.inputs[index][row], *x, index == 0);
                    next[row] += form.inputs[index][row].hi * given[index] + entering[index][row] * x;
                }
                entered[row] = sum;
                // What makes up for the rounding of the matrix is small, and its two sums are of the size of the last;
                // it leaves out what the rounding does of the inputs of the block before.
                variances += 2.0 * variance(sum, least);
                for state in [1 - row, row] {
                    rounded(&mut sum, &mut variances, form.states[row][state], states[state], false);
                    next[row] += form.states[row][state].hi * own[state] + matrix[row][state] * before[state];
                }
                errors.states[row] += variances;
            }
            (own, before) = (next, entered);
        }
        let all = f64::from(u32::try_from((count * samples).max(1)).expect("a count of samples"));
        Errors {
            output: errors.output / all,
            states: errors.states.map(|state| state / all),
        }
    }
}
