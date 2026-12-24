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

use super::{COEFFICIENTS, Section, Structure};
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
    /// The section in the structure that realizes it by these coefficients, which are taken as exact; `None` where its
    /// poles do not lie inside the unit circle, where a coefficient is so large or so small that the products would not
    /// be exact enough, or where its output is 0 whatever comes in, to which any state, however small, would add: such
    /// a section runs a sample at a time.
    #[expect(
        clippy::many_single_char_names,
        reason = "the names that docs/ALGORITHMS.md gives the structures' coefficients and the matrices"
    )]
    pub fn new(structure: Structure, section: &Section, coefficients: &[f64; COEFFICIENTS]) -> Option<Self> {
        let fits = |x: &f64| *x == 0.0 || (SMALL..=LARGE).contains(&x.abs());
        let given = [section.b0, section.b1, section.b2, section.a1, section.a2];
        if !(section.is_stable() && given.iter().chain(coefficients).all(fits)) {
            return None;
        }
        let (zero, one) = (number(0.0), number(1.0));
        let space = if structure == Structure::StateVariable {
            if coefficients[..3] == [0.0; 3] {
                return None;
            }
            let [b0, n1, n2, h, q, p, d] = coefficients.map(number);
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
            let [b0, c1, c2, a1, a2] = given.map(number);
            let (e1, e2) = if structure == Structure::DirectI {
                (c1 - a1 * b0, c2 - a2 * b0)
            } else {
                (number(coefficients[1]), number(coefficients[2]))
            };
            let middle = -a1.scaled(-1);
            Self {
                a: [[middle, one], [middle * middle - a2, middle]],
                b: [e1, middle * e1 + e2],
                through: b0.to_f64(),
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
    use crate::iir::design::{Kind, cookbook};

    /// Sections of every kind of poles: complex ones near 1, near −1 and between, real ones, a pair of one value, and
    /// those of the first order; and one whose output goes by no state.
    fn sections() -> Vec<Section> {
        let first = Section {
            b0: 0.3,
            b1: 0.3,
            b2: 0.0,
            a1: -0.4,
            a2: 0.0,
        };
        let flat = Section {
            b0: 0.75,
            b1: 0.75 * -1.5,
            b2: 0.75 * 0.625,
            a1: -1.5,
            a2: 0.625,
        };
        let twice = Section {
            b0: 1.0,
            b1: 0.5,
            b2: 0.25,
            a1: -1.0,
            a2: 0.25,
        };
        let mut sections = vec![first, flat, twice];
        for (kind, frequency, quality) in [
            (Kind::Lowpass, 1e-4, 0.7),
            (Kind::Highpass, 0.001, 0.3),
            (Kind::Peaking, 0.02, 10.0),
            (Kind::Bandpass, 0.25, 2.0),
            (Kind::LowShelf, 0.3, 100.0),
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
    fn stepped(structure: Structure, c: &[f64; COEFFICIENTS], [s1, s2]: Pair, x: DoubleDouble) -> (Pair, DoubleDouble) {
        let c = c.map(number);
        if structure == Structure::StateVariable {
            let [b0, n1, n2, h, q, p, d] = c;
            let v = x - s2;
            ([s1 - d * s1 + h * v, s2 + q * s1 + p * v], b0 * x + n1 * s1 + n2 * s2)
        } else {
            // Direct form I in the transposed form's states.
            let [b0, b1, b2, a1, a2, ..] = c;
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

    #[test]
    fn a_block_is_its_structure_s_samples_one_after_another() {
        for structure in [Structure::DirectI, Structure::TransposedII, Structure::StateVariable] {
            for section in sections() {
                let c = structure.coefficients(&section);
                let space = Space::new(structure, &section, &c).expect("a section that fits");
                let block = space.block::<8>();
                let x = [0.7, -0.3, 0.9, 0.1, -0.8, 0.5, 0.2, -0.6];
                let first = structure == Structure::StateVariable && section.is_first_order();
                let begin = [0.4, if first { 0.0 } else { -0.55 }];
                let z = space.to.map(|[one, two]| one * begin[0] + two * begin[1]);
                let (mut states, mut outputs) = (begin.map(number), Vec::new());
                for x in x {
                    let (next, y) = stepped(structure, &c, states, number(x));
                    states = next;
                    outputs.push(y.to_f64());
                }
                for (j, want) in outputs.into_iter().enumerate() {
                    let [one, two] = block.outputs[j];
                    let past: f64 = (0..=j).map(|i| block.response[j - i] * x[i]).sum();
                    let got = one * z[0] + two * z[1] + past;
                    assert!(
                        (got - want).abs() < 1e-14 * want.abs().max(1.0),
                        "{structure:?} of {section:?}: output {j} is {got}, for {want}"
                    );
                }
                let next: [f64; 2] = core::array::from_fn(|r| {
                    let inputs: f64 = block.inputs.iter().zip(x).map(|(moved, x)| moved[r] * x).sum();
                    inputs + block.states[r][0] * z[0] + block.states[r][1] * z[1]
                });
                let made = space.back.map(|[one, two]| one * next[0] + two * next[1]);
                for (got, want) in made.into_iter().zip(states.map(DoubleDouble::to_f64)) {
                    assert!(
                        (got - want).abs() < 1e-14 * want.abs().max(1.0),
                        "{structure:?} of {section:?}: a state of {got}, for {want}"
                    );
                }
            }
        }
    }

    /// Whether this is the number rounded once: no farther from it than half a unit of its last place, but for what
    /// double-double errs by.
    fn is_rounded(rounded: f64, exact: DoubleDouble) -> bool {
        let unit = f64::from_bits(rounded.to_bits() & (0x7FF << 52)) * f64::EPSILON;
        (exact - number(rounded)).hi.abs() <= 0.500_001 * unit
    }

    #[test]
    fn every_number_of_a_block_is_rounded_once() {
        // Each is what the states of the section, or its output, have become of 1 in one of its states or as an input,
        // some samples on, taken sample by sample.
        for structure in [Structure::DirectI, Structure::TransposedII, Structure::StateVariable] {
            for section in sections() {
                let coefficients = structure.coefficients(&section);
                let space = Space::new(structure, &section, &coefficients).expect("a section that fits");
                let block = space.block::<8>();
                let what = format!("{structure:?} of {section:?}");
                for state in 0..2 {
                    let mut z = [0, 1].map(|row| number(if row == state { 1.0 } else { 0.0 }));
                    for (j, output) in block.outputs.iter().enumerate() {
                        assert!(is_rounded(output[state], z[0]), "{what}: state {state} in output {j}");
                        z = applied(&space.a, z);
                    }
                    for (row, left) in z.into_iter().enumerate() {
                        let taken = block.states[row][state];
                        assert!(is_rounded(taken, left), "{what}: state {state} in state {row}");
                        let left = left - number(taken);
                        assert!(is_rounded(block.left[row][state], left), "{what}: what that leaves out");
                    }
                }
                // Of an input, the states after it, and from them the outputs, or the states at the end of the block.
                assert_eq!(block.response[0].to_bits(), section.b0.to_bits(), "{what}: b0");
                let mut z = space.b;
                for (later, &response) in block.response[1..].iter().enumerate() {
                    let entered = block.inputs[7 - later];
                    assert!(
                        (0..2).all(|row| is_rounded(entered[row], z[row])),
                        "{what}: an input {later} before the end"
                    );
                    assert!(
                        is_rounded(response, z[0]),
                        "{what}: an input {} before an output",
                        later + 1
                    );
                    z = applied(&space.a, z);
                }
                assert!(
                    (0..2).all(|row| is_rounded(block.inputs[0][row], z[row])),
                    "{what}: the first input"
                );
            }
        }
    }

    #[test]
    fn what_the_rounding_leaves_out_is_made_up_for() {
        // Free runs over 512 blocks of sections that ring for longer: the matrix with what it leaves out has the exact
        // one's states within some units of the last place, where the matrix alone is as many times as far from them.
        for (frequency, quality) in [(0.003, 100.0), (0.2, 100.0), (0.3, 300.0)] {
            let section = cookbook(Kind::Bandpass, frequency, quality, 0.0).expect("a design");
            let structure = Structure::StateVariable;
            let space =
                Space::new(structure, &section, &structure.coefficients(&section)).expect("a section that fits");
            let block = space.block::<2>();
            let group = space.left_by::<2>(4);
            let begin = [number(1.0), number(0.5)];
            let (mut exact, mut late, mut grouped, mut alone) = (begin, begin, begin, begin);
            let (mut before, mut from) = (None::<Pair>, begin);
            let (states, whole) = (exactly(&block.states), {
                let square = times(&space.a, &space.a);
                move |z: Pair| applied(&square, z)
            });
            let plus = |[a, b]: Pair, [c, d]: Pair| [a + c, b + d];
            for step in 0..512 {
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
            let off = |z: Pair| (z[0] - exact[0]).to_f64().abs() + (z[1] - exact[1]).to_f64().abs();
            let size = exact[0].to_f64().abs() + exact[1].to_f64().abs();
            for (name, made) in [("late", late), ("in groups", grouped)] {
                assert!(
                    off(made) < 1e-28 * size && off(made) < 1e-6 * off(alone),
                    "{name}, {frequency} and Q {quality}: {:e} off, the matrix alone {:e}, of {size:e}",
                    off(made),
                    off(alone)
                );
            }
        }
    }

    #[test]
    fn a_section_that_does_not_fit_runs_a_sample_at_a_time() {
        let stable = cookbook(Kind::Lowpass, 0.1, 1.0, 0.0).expect("a design");
        let structure = Structure::TransposedII;
        let fits = |section: Section| Space::new(structure, &section, &structure.coefficients(&section)).is_some();
        assert!(fits(stable));
        assert!(!fits(Section { a2: 1.0, ..stable }), "poles on the unit circle");
        assert!(!fits(Section { b1: 1e-200, ..stable }), "a coefficient too small");
        assert!(!fits(Section { b1: 1e200, ..stable }), "and one too large");
    }
}
