// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! A section as a matrix that takes it several samples on at once (docs/ALGORITHMS.md §2.3).
//!
//! In every structure a section is s ← As + Bx, y = Cs + b₀x, with two states s. One sample after another it waits for
//! its own recursion, however many operations a processor makes at a time. M samples on, its states are `Aᴹs +
//! ΣAᴹ⁻¹⁻ⁱBxᵢ`, and its outputs on the way are `CAʲs + Σ_(i<j)CAʲ⁻¹⁻ⁱBxᵢ + b₀xⱼ`: sums of products that wait for
//! nothing but the states before them all.
//!
//! It runs in states of its own, z = Ts: z₁ = Cs is the output less b₀x, and z₂ what the next output takes from the
//! states beside a multiple of z₁, so that the outputs take the fewest operations. In the structure for changing
//! parameters z₂ lies across z₁, and in the direct forms the two are those of the normal form, [[c, 1], [c² − a₂, c]]
//! with c = −a₁/2. Either way neither state is a small difference of large numbers, as the direct forms' are where the
//! poles lie near 1 or −1, and a rounding error goes on as one of the normal form does.
//!
//! Aᴹ rounded to binary64 would leave out as much of the states, block after block, for as long as they last, which
//! adds up to more than all roundings where that is long. So what the rounding leaves out is added too, computed from
//! the states a block or a few steps before, by which nothing waits for it.

use super::{End, Section, Structure};
use crate::arch::ROWS;
use mutos_math::dd::DoubleDouble;

/// A matrix by its rows.
type Square = [[DoubleDouble; 2]; 2];
type Pair = [DoubleDouble; 2];

/// The scale of a state that the output does not go by: so small that adding it to what the output takes of the input
/// changes nothing, and yet as exact as any, for the plan after this one.
const APART: f64 = f64::from_bits((1023 - 520) << 52);

/// The magnitudes between which every coefficient but 0 lies, for the products of a block to be as exact as
/// double-double makes them.
const SMALL: f64 = f64::from_bits((1023 - 300) << 52);
const LARGE: f64 = f64::from_bits((1023 + 300) << 52);

fn number(x: f64) -> DoubleDouble {
    DoubleDouble::from_f64(x)
}

fn times(a: &Square, b: &Square) -> Square {
    core::array::from_fn(|i| core::array::from_fn(|j| a[i][0] * b[0][j] + a[i][1] * b[1][j]))
}

fn applied(a: &Square, [first, second]: Pair) -> Pair {
    a.map(|row| row[0] * first + row[1] * second)
}

fn rounded(a: &Square) -> [[f64; 2]; 2] {
    a.map(|row| row.map(DoubleDouble::to_f64))
}

fn exactly(a: &[[f64; 2]; 2]) -> Square {
    a.map(|row| row.map(number))
}

fn less(a: &Square, b: &Square) -> Square {
    core::array::from_fn(|i| core::array::from_fn(|j| a[i][j] - b[i][j]))
}

/// A section in the states z in which it runs.
#[derive(Clone, Copy, Debug)]
pub struct Space {
    a: Square,
    b: Pair,
    through: f64,
    /// z from the structure's states, and these from z, by rows. In direct form I the states taken here are those of
    /// the transposed form, what the past samples give to the next output and to the one after it.
    pub to: [[f64; 2]; 2],
    pub back: [[f64; 2]; 2],
    /// [`APART`] for a state that the output does not go by, and 1 for the others.
    pub units: [f64; 2],
}

impl Space {
    /// The section in the structure, in the coefficients by which this realizes it, in double-double; `None` where its
    /// poles do not lie inside the unit circle, where a coefficient is so large or so small that the products would not
    /// be exact enough, or where its output is 0 whatever comes in, to which any state, however small, would add: such
    /// a section runs a sample at a time.
    #[expect(
        clippy::many_single_char_names,
        reason = "the names that docs/ALGORITHMS.md gives the structures' coefficients and the matrices"
    )]
    pub fn new(structure: Structure, section: &Section) -> Option<Self> {
        let fits = |x: &DoubleDouble| x.hi == 0.0 || (SMALL..=LARGE).contains(&x.hi.abs());
        if !section.is_stable() {
            return None;
        }
        let (near, coefficients) = (section.about(), structure.realize(section));
        let held = near.numerator.iter().chain(&near.denominator);
        if !section.coefficients().iter().chain(held).chain(&coefficients).all(fits) {
            return None;
        }
        let (zero, one) = (number(0.0), number(1.0));
        let space = if structure == Structure::StateVariable {
            let [b0, n1, n2, h, q, p, d] = coefficients;
            if [b0, n1, n2].iter().all(|c| c.hi == 0.0) {
                return None;
            }
            // v = x − s₂: s₁ ← (1 − d)s₁ − hs₂ + hx and s₂ ← qs₁ + (1 − p)s₂ + px.
            let (a, b) = ([[one - d, -h], [q, one - p]], [h, p]);
            // Turned so that the first state lies along the output, and then each state scaled, the first by the
            // output's coefficients' size and the second so that the next output takes it as it is.
            let length = (n1 * n1 + n2 * n2).sqrt();
            let (cosine, sine, length, unit) = if length.to_f64() > 0.0 {
                (n1 / length, n2 / length, length, 1.0)
            } else {
                (one, zero, number(APART), APART)
            };
            let (turn, turned_back) = ([[cosine, sine], [-sine, cosine]], [[cosine, -sine], [sine, cosine]]);
            let a = times(&times(&turn, &a), &turned_back);
            let b = applied(&turn, b);
            let (across, across_unit) = if a[0][1].to_f64().abs() < APART {
                (number(APART), APART)
            } else {
                (a[0][1], 1.0)
            };
            let second = length * across;
            Self {
                a: [[a[0][0], a[0][1] / across], [a[1][0] * across, a[1][1]]],
                b: [length * b[0], second * b[1]],
                through: b0.to_f64(),
                to: rounded(&[turn[0].map(|t| t * length), turn[1].map(|t| t * second)]),
                back: rounded(&turned_back.map(|[first, last]| [first / length, last / second])),
                units: [unit, unit * across_unit],
            }
        } else {
            // c = −a₁/2 = σ − α₁/2, c² − a₂ = α₁²/4 − α₂ and ce₁ + e₂ = ε − α₁e₁/2; or of the first order, c = (σ − α₁)/2,
            // c² and ce₁.
            let sigma = number(match near.end {
                End::Zero => 1.0,
                End::Nyquist => -1.0,
            });
            let ([a1, a2], (rest, [e1, _])) = (near.denominator, section.less_through(&near));
            let half = a1.scaled(-1);
            let (middle, below, second) = if near.first_order {
                let middle = (sigma - a1).scaled(-1);
                (middle, middle * middle, middle * e1)
            } else {
                (sigma - half, half * half - a2, rest - half * e1)
            };
            Self {
                a: [[middle, one], [below, middle]],
                b: [e1, second],
                through: near.numerator[0].to_f64(),
                to: [[1.0, 0.0], [middle.to_f64(), 1.0]],
                back: [[1.0, 0.0], [-middle.to_f64(), 1.0]],
                units: [1.0; 2],
            }
        };
        let finite = |a: &[[f64; 2]; 2]| a.as_flattened().iter().all(|x| x.is_finite());
        (finite(&space.to) && finite(&space.back)).then_some(space)
    }

    /// The section M samples at a time.
    pub fn block<const M: usize>(&self) -> Block<M> {
        let one: Square = exactly(&[[1.0, 0.0], [0.0, 1.0]]);
        // Aᵏ for k up to M, and AᵏB below it.
        let mut powers = [one; M];
        for k in 1..M {
            powers[k] = times(&self.a, &powers[k - 1]);
        }
        let whole = times(&self.a, &powers[M - 1]);
        let moved = powers.map(|power| applied(&power, self.b));
        let states = rounded(&whole);
        let left = less(&whole, &exactly(&states));
        Block {
            outputs: powers.map(|power| power[0].map(DoubleDouble::to_f64)),
            response: core::array::from_fn(|j| if j == 0 { self.through } else { moved[j - 1][0].to_f64() }),
            inputs: core::array::from_fn(|i| moved[M - 1 - i].map(DoubleDouble::to_f64)),
            states,
            left: rounded(&left),
            late: rounded(&times(&left, &whole)),
        }
    }

    /// The section two samples at a time, as the kernels that run many side by side take it ([`ROWS`]).
    pub fn pairs(&self) -> [f64; ROWS] {
        let pair = self.block::<2>();
        let ([b0, e1], [_, [k1, _]]) = (pair.response, pair.outputs);
        let [[g01, g02], [g11, g12]] = pair.inputs;
        let [[f11, f12], [f21, f22]] = pair.states;
        let ([late, late_second], [four, four_second]) = (pair.late, self.left_by::<2>(4));
        let ([l11, l12], [l21, l22], [m11, m12], [m21, m22]) = (late, late_second, four, four_second);
        [
            g01, g02, g11, g12, f12, f21, f11, f22, k1, e1, l11, l21, l12, l22, m11, m21, m12, m22, b0,
        ]
    }

    /// What `steps` blocks of M samples, each by the rounded matrix alone, leave out of the states after them, of those
    /// before.
    pub fn left_by<const M: usize>(&self, steps: usize) -> [[f64; 2]; 2] {
        let mut whole: Square = exactly(&[[1.0, 0.0], [0.0, 1.0]]);
        for _ in 0..M {
            whole = times(&self.a, &whole);
        }
        let taken = exactly(&rounded(&whole));
        let one: Square = exactly(&[[1.0, 0.0], [0.0, 1.0]]);
        let (mut right, mut made) = (one, one);
        for _ in 0..steps {
            right = times(&whole, &right);
            made = times(&taken, &made);
        }
        rounded(&less(&right, &made))
    }
}

/// A section's outputs of M samples and its states after them, each number rounded once.
#[derive(Clone, Copy, Debug)]
pub struct Block<const M: usize> {
    /// What each output takes of the two states, `CAʲ`.
    pub outputs: [[f64; 2]; M],
    /// What each output takes of the input as many samples before it: b₀, and `CAʲ⁻¹B`.
    pub response: [f64; M],
    /// What the next states take of each input, `Aᴹ⁻¹⁻ⁱB`.
    pub inputs: [[f64; 2]; M],
    /// What they take of the states, Aᴹ, by rows; and what this leaves out for being rounded, of the states themselves
    /// and of those a block before.
    pub states: [[f64; 2]; 2],
    pub left: [[f64; 2]; 2],
    pub late: [[f64; 2]; 2],
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::iir::COEFFICIENTS;
    use crate::iir::design::{Kind, cookbook};

    /// u = 2⁻⁵³.
    const U: f64 = f64::EPSILON / 2.0;

    /// Sections of every kind of poles: complex ones near 1, near −1 and between, as near as filters of any use have them and
    /// nearer, real ones, a pair of one value, and those of the first order; and one whose output goes by no state.
    fn sections() -> Vec<Section> {
        let first = Section::given([0.3, 0.3, 0.0, -0.4, 0.0]);
        let flat = Section::given([0.75, 0.75 * -1.5, 0.75 * 0.625, -1.5, 0.625]);
        let twice = Section::given([1.0, 0.5, 0.25, -1.0, 0.25]);
        let mut sections = vec![first, flat, twice];
        for (kind, frequency, quality) in [
            (Kind::Lowpass, 1e-4, 0.7),
            (Kind::Lowpass, 1e-9, 0.7),
            (Kind::Highpass, 0.001, 0.3),
            (Kind::Highpass, 0.5 - 1e-9, 0.7),
            (Kind::Peaking, 0.02, 10.0),
            (Kind::Bandpass, 0.25, 2.0),
            (Kind::LowShelf, 0.3, 100.0),
            (Kind::LowShelf, 1e-7, 0.5),
            (Kind::Notch, 0.49, 0.5),
        ] {
            sections.push(cookbook(kind, frequency, quality, 6.0).expect("a design"));
        }
        sections
    }

    /// The recursion of a structure in double-double, on numbers that it takes as exact: its states and its output.
    #[expect(
        clippy::many_single_char_names,
        reason = "the names that docs/ALGORITHMS.md gives the structures' coefficients"
    )]
    fn stepped(
        structure: Structure,
        c: &[DoubleDouble; COEFFICIENTS],
        [s1, s2]: Pair,
        x: DoubleDouble,
    ) -> (Pair, DoubleDouble) {
        if structure == Structure::StateVariable {
            let [b0, n1, n2, h, q, p, d] = *c;
            let v = x - s2;
            ([s1 - d * s1 + h * v, s2 + q * s1 + p * v], b0 * x + n1 * s1 + n2 * s2)
        } else {
            // Direct form I in the transposed form's states.
            let [b0, b1, b2, a1, a2, ..] = *c;
            let y = b0 * x + s1;
            let of = |b: DoubleDouble, a: DoubleDouble| {
                if structure == Structure::DirectI {
                    b * x - a * y
                } else {
                    b * x - a * s1
                }
            };
            ([s2 + of(b1, a1), of(b2, a2)], y)
        }
    }

    /// A sum of products in binary64, with the sum of their magnitudes.
    fn sum(terms: impl Iterator<Item = (f64, f64)>) -> (f64, f64) {
        terms.fold((0.0, 0.0), |(sum, size), (a, b)| (sum + a * b, size + (a * b).abs()))
    }

    #[test]
    fn a_block_is_its_structure_s_samples_one_after_another() {
        for structure in [Structure::DirectI, Structure::TransposedII, Structure::StateVariable] {
            for section in sections() {
                let c = structure.realize(&section);
                let space = Space::new(structure, &section).expect("a section that fits");
                let block = space.block::<8>();
                let x = [0.7, -0.3, 0.9, 0.1, -0.8, 0.5, 0.2, -0.6];
                let first = structure == Structure::StateVariable && section.is_first_order();
                let begin = [0.4, if first { 0.0 } else { -0.55 }];
                // What a sum over the states goes by goes through the rounding of `to`, its products and its sum before.
                let z = space.to.map(|row| sum(row.into_iter().zip(begin)));
                let (mut states, mut outputs) = (begin.map(number), Vec::new());
                for x in x {
                    let (next, y) = stepped(structure, &c, states, number(x));
                    states = next;
                    outputs.push(y);
                }
                let near = |what: &str, got: f64, want: DoubleDouble, roundings: f64, size: f64| {
                    let (error, bound) = ((number(got) - want).hi.abs(), 1.01 * roundings * U * size);
                    assert!(
                        error <= bound,
                        "{structure:?} of {section:?}: {what} is {got}, {error:e} off, beyond {bound:e}"
                    );
                };
                for (j, want) in outputs.into_iter().enumerate() {
                    // Each term goes through the rounding of its number, its product and j + 2 sums at most.
                    let past = || (0..=j).map(|i| (block.response[j - i], x[i]));
                    let row = block.outputs[j];
                    let (got, _) = sum(row.into_iter().zip(z.map(|(z, _)| z)).chain(past()));
                    let (_, size) = sum(row.into_iter().zip(z.map(|(_, size)| size)).chain(past()));
                    let roundings = f64::from(u32::try_from(j).expect("a place")) + 8.0;
                    near(&format!("output {j}"), got, want, roundings, size);
                }
                let next = [0, 1].map(|row| {
                    let inputs = || block.inputs.iter().map(|moved| moved[row]).zip(x);
                    let (got, _) = sum(block.states[row].into_iter().zip(z.map(|(z, _)| z)).chain(inputs()));
                    let (_, size) = sum(block.states[row]
                        .into_iter()
                        .zip(z.map(|(_, size)| size))
                        .chain(inputs()));
                    (got, size)
                });
                for (row, want) in space.back.into_iter().zip(states) {
                    let (got, _) = sum(row.into_iter().zip(next.map(|(z, _)| z)));
                    let (_, size) = sum(row.into_iter().zip(next.map(|(_, size)| size)));
                    near("a state", got, want, 20.0, size);
                }
            }
        }
    }

    /// Whether this is the number rounded once: no farther from it than half a unit of its last place, but for what
    /// double-double errs by on the way there: in eight steps, each of a few operations within 11u² of terms that no
    /// more than double from one to the next, by 2¹⁴u² of the largest number.
    fn is_rounded(rounded: f64, exact: DoubleDouble, largest: f64) -> bool {
        let unit = f64::from_bits(rounded.to_bits() & (0x7FF << 52)) * f64::EPSILON;
        (exact - number(rounded)).hi.abs() <= 0.5 * unit + 2.0_f64.powi(14 - 106) * largest
    }

    #[test]
    fn every_number_of_a_block_is_rounded_once() {
        // Each is what the states of the section, or its output, have become of 1 in one of its states or as an input,
        // some samples on, taken sample by sample.
        for structure in [Structure::DirectI, Structure::TransposedII, Structure::StateVariable] {
            for section in sections() {
                let space = Space::new(structure, &section).expect("a section that fits");
                let block = space.block::<8>();
                let what = format!("{structure:?} of {section:?}");
                for state in 0..2 {
                    let mut z = [0, 1].map(|row| number(if row == state { 1.0 } else { 0.0 }));
                    for (j, output) in block.outputs.iter().enumerate() {
                        assert!(
                            is_rounded(output[state], z[0], 1.0),
                            "{what}: state {state} in output {j}"
                        );
                        z = applied(&space.a, z);
                    }
                    for (row, left) in z.into_iter().enumerate() {
                        let taken = block.states[row][state];
                        assert!(is_rounded(taken, left, 1.0), "{what}: state {state} in state {row}");
                        let left = left - number(taken);
                        assert!(
                            is_rounded(block.left[row][state], left, 1.0),
                            "{what}: what that leaves out"
                        );
                    }
                }
                // Of an input, the states after it, and from them the outputs, or the states at the end of the block.
                let own = section.coefficients()[0].to_f64();
                assert_eq!(block.response[0].to_bits(), own.to_bits(), "{what}: b0");
                let mut z = space.b;
                let largest = z.iter().fold(0.0_f64, |most, z| most.max(z.hi.abs()));
                for (later, &response) in block.response[1..].iter().enumerate() {
                    let entered = block.inputs[7 - later];
                    assert!(
                        (0..2).all(|row| is_rounded(entered[row], z[row], largest)),
                        "{what}: an input {later} before the end"
                    );
                    assert!(
                        is_rounded(response, z[0], largest),
                        "{what}: an input {} before an output",
                        later + 1
                    );
                    z = applied(&space.a, z);
                }
                assert!(
                    (0..2).all(|row| is_rounded(block.inputs[0][row], z[row], largest)),
                    "{what}: the first input"
                );
            }
        }
    }

    #[test]
    fn what_the_rounding_leaves_out_is_made_up_for() {
        // Free runs over 512 blocks of sections that ring for longer: the matrix with what it leaves out has the exact
        // one's states but for numbers of the second order. In each step the parts that are rounded again, the products and
        // the sums of double-doubles leave 40u² of the states at most, which the later steps make no larger than the powers
        // of the matrix do. The matrix alone is as many times as far from them as it is rounded to fewer digits.
        for (frequency, quality) in [(0.003, 100.0), (0.2, 100.0), (0.3, 300.0), (1e-6, 0.7)] {
            let section = cookbook(Kind::Bandpass, frequency, quality, 0.0).expect("a design");
            let space = Space::new(Structure::StateVariable, &section).expect("a section that fits");
            let block = space.block::<2>();
            let group = space.left_by::<2>(4);
            let begin = [number(1.0), number(0.5)];
            let (mut exact, mut late, mut grouped, mut alone) = (begin, begin, begin, begin);
            let (mut before, mut from) = (None::<Pair>, begin);
            let square = times(&space.a, &space.a);
            let (states, whole) = (exactly(&block.states), move |z: Pair| applied(&square, z));
            let plus = |[a, b]: Pair, [c, d]: Pair| [a + c, b + d];
            let mut power = exactly(&[[1.0, 0.0], [0.0, 1.0]]);
            let mut growth = 1.0_f64;
            for step in 0..512 {
                power = times(&square, &power);
                growth = power
                    .iter()
                    .fold(growth, |most, [a, b]| most.max(a.hi.abs() + b.hi.abs()));
                exact = whole(exact);
                let low = before.map_or_else(
                    || applied(&exactly(&block.left), late),
                    |before| applied(&exactly(&block.late), before),
                );
                before = Some(late);
                late = plus(applied(&states, late), low);
                if step % 4 == 0 {
                    from = grouped;
                }
                grouped = applied(&states, grouped);
                if step % 4 == 3 {
                    grouped = plus(grouped, applied(&exactly(&group), from));
                }
                alone = applied(&states, alone);
            }
            let off = |z: Pair| (z[0] - exact[0]).hi.abs() + (z[1] - exact[1]).hi.abs();
            // The states are never larger than the growth makes of those at the beginning.
            let bound = 512.0 * 40.0 * U * U * 2.0 * growth * growth * 1.5;
            for (name, made) in [("late", late), ("in groups", grouped)] {
                assert!(
                    off(made) <= bound && off(made) < off(alone) / 1000.0,
                    "{name}, {frequency} and Q {quality}: {:e} off, beyond {bound:e}, or the matrix alone {:e}",
                    off(made),
                    off(alone)
                );
            }
        }
    }

    #[test]
    fn a_section_that_does_not_fit_runs_a_sample_at_a_time() {
        let structure = Structure::TransposedII;
        let stable = [0.1, 0.2, 0.1, -0.9, 0.5];
        let fits = |section: Section| Space::new(structure, &section).is_some();
        let but = |place: usize, c: f64| {
            let mut coefficients = stable;
            coefficients[place] = c;
            Section::given(coefficients)
        };
        assert!(fits(Section::given(stable)));
        assert!(fits(cookbook(Kind::Lowpass, 0.1, 1.0, 0.0).expect("a design")));
        assert!(!fits(but(4, 1.0)), "poles on the unit circle");
        assert!(!fits(but(1, 1e-200)), "a coefficient too small");
        assert!(!fits(but(1, 1e200)), "a coefficient too large");
        // Where nothing comes out, any state would add to it.
        let nothing = Section::given([0.0, 0.0, 0.0, -0.9, 0.5]);
        assert!(Space::new(Structure::StateVariable, &nothing).is_none());
        assert!(fits(nothing), "the direct forms' states are then 0");
    }
}
