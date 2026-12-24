// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What Kani proves of the arithmetic in integers (ci/kani.sh, docs/DESIGN.md §13.4): for all fractions and all
//! double-doubles that there are, nothing overflows and nothing panics.
//!
//! The search for the nearest fraction takes as many steps as a continued fraction has terms, more than can be gone through
//! for numbers of 128 bits. One step is proved by itself, from any state that the one before may leave, and for limits of 8
//! bits: with more, solvers take too long to find that a quotient times its divisor is not above the dividend. The tests go
//! on from there.
//!
//! In the other proofs, any fraction within the limit takes the place of what the search finds, and any double-double that
//! of a quotient, as nothing there depends on which it is.

use mutos_math::dd::DoubleDouble;

use super::{Rational, Search, leading, product, rounded};
use crate::{Beats, Metre, MetreMap, MetrePoint};

impl kani::Arbitrary for Rational {
    /// Any fraction, in lowest terms or not.
    fn any() -> Self {
        let (numerator, denominator) = (kani::any(), kani::any());
        kani::assume(numerator > i64::MIN && denominator > 0);
        Self { numerator, denominator }
    }
}

/// Whether the results, where there are any, are fractions such as [`kani::any`] gives, so that what is proved of one
/// operation holds of a chain of them.
fn are_fractions(results: &[Option<Rational>]) -> bool {
    results
        .iter()
        .flatten()
        .all(|result| result.numerator > i64::MIN && result.denominator > 0)
}

fn any_double_double() -> DoubleDouble {
    DoubleDouble {
        hi: kani::any(),
        lo: kani::any(),
    }
}

/// In place of [`super::nearest`]: any fraction within the limit, or none.
fn any_nearest(_: u128, _: u128, limit: u64) -> Option<(u64, u64)> {
    let (numerator, denominator) = (kani::any(), kani::any());
    kani::assume(numerator <= limit && 0 < denominator && denominator <= limit);
    kani::any::<bool>().then_some((numerator, denominator))
}

/// The same, but none only where the quotient is beyond the limit, as the search has it.
fn any_nearest_within(p: u128, q: u128, limit: u64) -> Option<(u64, u64)> {
    let beyond = q == 0 || p > u128::from(limit).saturating_mul(q);
    let any = any_nearest(p, q, limit);
    kani::assume(any.is_none() == beyond);
    any
}

/// In place of [`super::quotient`].
fn any_quotient(_: i128, _: i128) -> DoubleDouble {
    any_double_double()
}

#[kani::proof]
#[kani::unwind(4)]
#[kani::stub(super::nearest, any_nearest)]
fn sums_have_room() {
    let (x, y): (Rational, Rational) = (kani::any(), kani::any());
    assert!(are_fractions(&[x.checked_add(y), x.checked_sub(y), Some(-x)]));
}

#[kani::proof]
#[kani::unwind(4)]
#[kani::stub(super::nearest, any_nearest)]
fn products_have_room() {
    let (x, y): (Rational, Rational) = (kani::any(), kani::any());
    assert!(are_fractions(&[x.checked_mul(y), x.checked_div(y)]));
    let _ = x.cmp(&y);
}

#[kani::proof]
#[kani::unwind(4)]
#[kani::stub(super::nearest, any_nearest)]
fn divisions_have_room() {
    let (x, y): (Rational, Rational) = (kani::any(), kani::any());
    assert!(are_fractions(&[x.divided(y).map(|(_, rest)| rest)]));
}

#[kani::proof]
#[kani::stub(super::quotient, any_quotient)]
fn rounded_products_have_room() {
    let (x, y): (Rational, Rational) = (kani::any(), kani::any());
    let _ = x.rounded_product(y);
}

#[kani::proof]
#[kani::stub(super::quotient, any_quotient)]
fn differences_have_room() {
    let (x, y): (Rational, Rational) = (kani::any(), kani::any());
    let _ = x.minus(y);
}

#[kani::proof]
fn integers_become_double_doubles() {
    let _ = leading(kani::any());
}

#[kani::proof]
#[kani::unwind(4)]
#[kani::stub(super::nearest, any_nearest)]
fn double_doubles_become_fractions() {
    assert!(are_fractions(&[Rational::nearest(any_double_double())]));
}

#[kani::proof]
#[kani::unwind(4)]
#[kani::stub(super::nearest, any_nearest)]
fn quotients_of_integers_have_room() {
    assert!(are_fractions(&[Rational::new(kani::any(), kani::any())]));
}

#[kani::proof]
#[kani::stub(super::quotient, any_quotient)]
fn double_doubles_are_rounded() {
    let _ = rounded(any_double_double());
}

/// The state of the search between two steps: the last two convergents within the limit, and neither of them 0/0.
fn is_on_its_way(search: &Search, limit: u128) -> bool {
    [search.before, search.last]
        .iter()
        .all(|&[numerator, denominator]| numerator <= limit && denominator <= limit && numerator + denominator > 0)
}

/// The numbers of the limit have 8 bits from the start: what is only assumed of them, a solver has to find out.
#[kani::proof]
#[kani::unwind(4)]
fn a_step_of_the_search_stays_within_the_limit() {
    let part = || u128::from(kani::any::<u8>());
    let limit = part();
    let mut search = Search {
        before: [part(), part()],
        last: [part(), part()],
        rest: kani::any(),
        unit: kani::any(),
    };
    kani::assume(is_on_its_way(&search, limit));
    let next = kani::any();
    kani::assume(next < search.unit);
    search.take(kani::any(), next, limit);
    assert!(is_on_its_way(&search, limit));
}

#[kani::proof]
fn products_of_three_words_have_room() {
    let _ = product(kani::any(), kani::any::<u64>().into());
}

#[kani::proof]
#[kani::stub(super::nearest, any_nearest_within)]
fn bars_have_a_length() {
    let metre = Metre {
        notes: kani::any(),
        unit: kani::any(),
    };
    let _ = (metre.note(), metre.bar());
}

/// Of any point and any beat.
#[kani::proof]
#[kani::unwind(4)]
#[kani::stub(super::nearest, any_nearest_within)]
fn beats_have_their_bars() {
    let metre = Metre {
        notes: kani::any(),
        unit: kani::any(),
    };
    let point = MetrePoint {
        at: Beats(kani::any()),
        metre,
    };
    let map = MetreMap::new(&[point]).expect("a map of one point");
    if let Some(position) = map.position_at(Beats(kani::any())) {
        assert!((0..i64::from(metre.notes.get())).contains(&position.note));
    }
}
