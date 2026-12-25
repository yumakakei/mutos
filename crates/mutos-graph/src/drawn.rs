// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What a user lists or draws for a node (docs/DESIGN.md §3.2): rows of numbers, and curves. Copies share what they hold.

use std::num::NonZeroUsize;
use std::sync::Arc;

use crate::{Real, Table};

/// Rows of finite numbers, all of one length: the coefficients of a filter, a wave of an oscillator, the matrix of a
/// reverberator.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Numbers {
    columns: NonZeroUsize,
    numbers: Arc<Vec<Real>>,
}

impl Numbers {
    /// Rows of so many numbers each, one after the other. None where the last row is not full, or a number is infinite.
    #[must_use]
    pub fn new(columns: NonZeroUsize, numbers: Vec<Real>) -> Option<Self> {
        let right =
            numbers.len().is_multiple_of(columns.get()) && numbers.iter().all(|number| number.get().is_finite());
        let numbers = Arc::new(numbers);
        right.then_some(Self { columns, numbers })
    }

    /// How many numbers a row has.
    #[must_use]
    pub const fn columns(&self) -> NonZeroUsize {
        self.columns
    }

    /// The rows.
    pub fn rows(&self) -> impl ExactSizeIterator<Item = &[Real]> {
        self.numbers.chunks_exact(self.columns.get())
    }
}

/// A function of a number that is drawn through points, in the order of their places: the law of a pan control, the
/// characteristic of a saturation, the way from a velocity to a level. Before the first point it has the value of that, and
/// after the last one the value of this.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Curve(Arc<Table<Real, CurvePoint>>);

/// A point of a curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CurvePoint {
    /// The value from there on.
    pub value: Real,
    /// How it goes on to the next point.
    pub line: Line,
}

/// How a curve goes on from a point to the next. The value that it reaches there is its own: the next point may have another
/// one from there on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Line {
    /// It stays as it is.
    Level,
    /// It goes straight to a value.
    Straight(Real),
    /// It follows a cubic Bézier curve.
    Bezier {
        /// The two handles, each with the part of the way at which it stands, and its value.
        handles: [[Real; 2]; 2],
        /// The value that it reaches.
        to: Real,
    },
}

impl Curve {
    /// The curve through these points. None where there is no point, or a number is infinite.
    ///
    /// Whether a Bézier curve runs back, so that it has several values at one place, is told where it is computed.
    #[must_use]
    pub fn new(points: Table<Real, CurvePoint>) -> Option<Self> {
        let finite = |numbers: &[Real]| numbers.iter().all(|number| number.get().is_finite());
        let is_one = |(at, point): &(Real, CurvePoint)| {
            let line = match &point.line {
                Line::Level => true,
                Line::Straight(to) => finite(&[*to]),
                Line::Bezier { handles, to } => finite(handles.as_flattened()) && finite(&[*to]),
            };
            finite(&[*at, point.value]) && line
        };
        let right = !points.is_empty() && points.entries().iter().all(is_one);
        right.then(|| Self(Arc::new(points)))
    }

    /// The points.
    #[must_use]
    pub fn points(&self) -> &Table<Real, CurvePoint> {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;

    use super::{Curve, CurvePoint, Line, Numbers};
    use crate::{Real, Table};

    fn real(x: f64) -> Real {
        Real::new(x).expect("a number")
    }

    #[test]
    fn rows_are_full_and_finite() {
        let two = NonZeroUsize::MIN.saturating_add(1);
        let numbers = |of: &[f64]| Numbers::new(two, of.iter().copied().map(real).collect());
        let matrix = numbers(&[1.0, 2.0, 3.0, 4.0]).expect("two rows");
        let rows: Vec<&[Real]> = matrix.rows().collect();
        assert_eq!(
            (rows.len(), rows[1], matrix.columns()),
            (2, &[3.0, 4.0].map(real)[..], two)
        );
        assert_eq!(numbers(&[]).map(|none| none.rows().len()), Some(0));
        assert_eq!((numbers(&[1.0]), numbers(&[1.0, f64::INFINITY])), (None, None));
    }

    #[test]
    fn a_curve_has_a_point_and_finite_numbers() {
        let curve = |at: f64, line| {
            let mut points = Table::default();
            points
                .insert(real(at), CurvePoint { value: real(0.0), line })
                .expect("memory for a point");
            Curve::new(points)
        };
        let bezier = |x: f64, to: f64| Line::Bezier {
            handles: [[x, 0.0], [0.5, 1.0]].map(|handle| handle.map(real)),
            to: real(to),
        };
        for line in [Line::Level, Line::Straight(real(1.0)), bezier(0.25, 1.0)] {
            assert_eq!(curve(0.0, line).map(|curve| curve.points().len()), Some(1), "{line:?}");
        }
        for line in [
            Line::Straight(real(f64::INFINITY)),
            bezier(f64::INFINITY, 1.0),
            bezier(0.5, f64::NEG_INFINITY),
        ] {
            assert_eq!(curve(0.0, line), None, "{line:?}");
        }
        assert_eq!(
            (curve(f64::INFINITY, Line::Level), Curve::new(Table::default())),
            (None, None)
        );
    }
}
