// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The running IIR filters and halfband stages against outputs that mpmath computes from the definitions alone, at 60 digits
//! (tests/data/runs.txt, `scripts/run_references.py`): those of a cascade's sections, whatever structure takes them, and
//! those of a stage's transfer function at the higher rate. The other tests measure errors against references in
//! double-double that follow the crate's own coefficients and recursions; here these have to lie by mpmath's too, so that a
//! mistake that both shared would show.

mod common;
mod properties;

use common::Random;
use mutos_kernels::dd::DoubleDouble;
use mutos_kernels::halfband::{self, Decimator, Interpolator, Kind, Specification, Stage};
use mutos_kernels::iir::Plan;
use mutos_kernels::iir::{Filter, Flush, Nonfinite, Section, Structure};
use mutos_kernels::level::Level;
use properties::errors::Reference;
use properties::{filter, resample};

const NONE: Flush = Flush {
    below: 0.0,
    nonfinite: Nonfinite::Keep,
};

/// One output in so many is in the file, from the first on, as `scripts/run_references.py` writes them.
const STEP: usize = 7;

/// What a case runs.
enum Runs {
    Filter(Vec<Section>),
    Stage(Specification, Option<usize>),
}

/// A case of tests/data/runs.txt: what runs, on which input, and outputs of it by their kind and their place.
struct Case {
    runs: Runs,
    input: Vec<f64>,
    outputs: Vec<(String, usize, DoubleDouble)>,
}

fn cases() -> Vec<Case> {
    let bits = |field: &str| f64::from_bits(u64::from_str_radix(field, 16).expect("hexadecimal bits"));
    let mut cases: Vec<Case> = Vec::new();
    for line in include_str!("data/runs.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
    {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if ["out", "down", "up"].contains(&fields[0]) {
            let value = DoubleDouble {
                hi: bits(fields[2]),
                lo: bits(fields[3]),
            };
            let place = fields[1].parse().expect("a place");
            let case = cases.last_mut().expect("a case before its outputs");
            case.outputs.push((fields[0].to_owned(), place, value));
            continue;
        }
        let mut random = Random::new(fields[1].parse().expect("a seed"));
        let count = fields[2].parse().expect("a count");
        let numbers: Vec<f64> = if fields[0] == "filter" {
            fields[3..].iter().map(|field| bits(field)).collect()
        } else {
            fields[3..5].iter().map(|field| bits(field)).collect()
        };
        let runs = match fields[0] {
            "filter" => Runs::Filter(
                numbers
                    .as_chunks::<5>()
                    .0
                    .iter()
                    .map(|&[b0, b1, b2, a1, a2]| Section { b0, b1, b2, a1, a2 })
                    .collect(),
            ),
            kind => Runs::Stage(
                Specification {
                    kind: if kind == "elliptic" {
                        Kind::Elliptic
                    } else {
                        Kind::Windowed
                    },
                    passband: numbers[0],
                    attenuation: numbers[1],
                },
                fields.get(5).map(|half| half.parse().expect("a half length")),
            ),
        };
        cases.push(Case {
            runs,
            input: (0..count).map(|_| random.signed()).collect(),
            outputs: Vec::new(),
        });
    }
    cases
}

/// Panics unless outputs of a run and those of its reference in double-double lie by mpmath's: the reference by what rounding
/// each coefficient once makes, which is less than the bound of the run's own roundings, and the outputs by both together.
fn hold(what: &str, exact: &[(String, usize, DoubleDouble)], kind: &str, reference: &Reference, outputs: &[f64]) {
    let mut held = 0;
    for (_, place, value) in exact.iter().filter(|(of, ..)| of == kind) {
        let apart = (reference.outputs[*place] - *value).hi.abs();
        assert!(
            apart <= reference.worst,
            "{what}: the reference's output {place} is {apart:e} from mpmath's, beyond {:e}",
            reference.worst
        );
        let error = (DoubleDouble::from_f64(outputs[*place]) - *value).hi.abs();
        assert!(
            error <= 2.0 * reference.worst,
            "{what}: output {place} is {error:e} from mpmath's, beyond {:e}",
            2.0 * reference.worst
        );
        held += 1;
    }
    assert_eq!(
        held,
        outputs.len().div_ceil(STEP),
        "{what}: as many outputs held to mpmath's as it gives"
    );
}

#[test]
fn cascades_give_their_sections_outputs() {
    for case in cases() {
        let Runs::Filter(sections) = &case.runs else { continue };
        for structure in [Structure::DirectI, Structure::TransposedII, Structure::StateVariable] {
            let mut plan = Plan::new(sections, structure).expect("a plan");
            let responses = filter::Responses::new(&plan, case.input.len());
            let reference = filter::reference(&plan, &responses, &case.input, NONE);
            for level in Level::available() {
                plan = plan.at(level).expect("a plan at the level");
                // By itself, and beside three others.
                let mut output = vec![0.0; case.input.len()];
                Filter::new(&plan)
                    .expect("a filter")
                    .run(&plan, &case.input, &mut output, NONE);
                hold(&filter::form(&plan), &case.outputs, "out", &reference, &output);
                let mut filters: Vec<Filter> = (0..4).map(|_| Filter::new(&plan).expect("a filter")).collect();
                let mut outputs = vec![vec![0.0; case.input.len()]; 4];
                let mut places: Vec<&mut [f64]> = outputs.iter_mut().map(Vec::as_mut_slice).collect();
                Filter::run_all(&mut filters, &plan, &[&case.input[..]; 4], &mut places, NONE);
                for output in &outputs {
                    hold(&filter::form(&plan), &case.outputs, "out", &reference, output);
                }
            }
        }
    }
}

#[test]
fn stages_give_their_transfer_functions_outputs() {
    for case in cases() {
        let Runs::Stage(specification, half) = &case.runs else {
            continue;
        };
        let mut plan = halfband::Plan::new(&[*specification]).expect("a plan");
        if let (Stage::Windowed(design), Some(half)) = (&plan.stages()[0], half) {
            assert_eq!(design.taps.len(), half + 1, "the stage that the references are of");
        }
        let [down, up] = [resample::Way::Down, resample::Way::Up].map(|way| {
            let gains = resample::Gains::new(&plan, way, case.input.len());
            resample::reference(&plan, way, &gains, &case.input, NONE)
        });
        for level in Level::available() {
            plan = plan.at(level).expect("a plan at the level");
            let mut decimator = Decimator::new(&plan).expect("a decimator");
            let mut output = vec![0.0; decimator.outputs(case.input.len())];
            decimator.run(&plan, &case.input, &mut output, NONE);
            hold(&resample::form(&plan), &case.outputs, "down", &down, &output);
            let mut output = vec![0.0; 2 * case.input.len()];
            let mut interpolator = Interpolator::new(&plan).expect("an interpolator");
            interpolator.run(&plan, &case.input, &mut output, NONE);
            hold(&resample::form(&plan), &case.outputs, "up", &up, &output);
        }
    }
}
