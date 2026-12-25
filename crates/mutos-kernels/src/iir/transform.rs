// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! From an analog prototype to digital sections (docs/ALGORITHMS.md §2.3): the transformations of
//! its frequency to a lowpass, a highpass, a bandpass or a bandstop, the bilinear transform with
//! the band's edges prewarped, and the grouping of the digital poles and zeros into sections by
//! fixed rules, all in double-double. A digital root goes with how far it is from z = 1 and from z = −1, which come from the
//! analog one by themselves, as the difference would lose the digits of a root near either.

use core::cmp::Ordering;

use mutos_math::dd::{Complex, DoubleDouble};
use mutos_math::eft::two_sum;
use mutos_math::elementary::cos_sin_2pi_dd;

use super::prototype::Prototype;
use super::{End, Error, Near, Section};

/// A band, its edges in cycles per sample in (0, 1/2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Band {
    /// A lowpass whose prototype's cutoff falls at `edge`.
    Lowpass {
        /// The edge.
        edge: f64,
    },
    /// A highpass whose prototype's cutoff falls at `edge`.
    Highpass {
        /// The edge.
        edge: f64,
    },
    /// A bandpass whose prototype's cutoff falls at `low` and at `high`, `low` below `high`.
    Bandpass {
        /// The lower edge.
        low: f64,
        /// The upper edge.
        high: f64,
    },
    /// A bandstop whose prototype's cutoff falls at `low` and at `high`, `low` below `high`.
    Bandstop {
        /// The lower edge.
        low: f64,
        /// The upper edge.
        high: f64,
    },
}

/// Roots held by their real ones and those of the upper half plane, each of which stands for
/// itself and its conjugate.
#[derive(Clone, Debug, Default)]
struct Roots {
    reals: Vec<DoubleDouble>,
    uppers: Vec<Complex>,
}

impl Roots {
    /// Room for `reals` real roots and `uppers` of the upper half plane.
    fn with_room(reals: usize, uppers: usize) -> Result<Self, Error> {
        let mut out = Self::default();
        out.reals.try_reserve_exact(reals)?;
        out.uppers.try_reserve_exact(uppers)?;
        Ok(out)
    }

    /// The roots of a prototype's list, which holds each complex one with its conjugate, as
    /// [`check`] has found.
    fn of(list: &[Complex]) -> Result<Self, Error> {
        let mut out = Self::with_room(list.len(), list.len())?;
        for root in list {
            match root.im.hi.partial_cmp(&0.0) {
                Some(Ordering::Equal) => out.reals.push(root.re),
                Some(Ordering::Greater) => out.uppers.push(*root),
                _ => {}
            }
        }
        Ok(out)
    }

    /// `count` more real roots, each `root`.
    fn repeat_real(&mut self, root: DoubleDouble, count: usize) -> Result<(), Error> {
        self.reals.try_reserve(count)?;
        self.reals.extend(core::iter::repeat_n(root, count));
        Ok(())
    }

    /// `count` more complex pairs, each `root` and its conjugate.
    fn repeat_pair(&mut self, root: Complex, count: usize) -> Result<(), Error> {
        self.uppers.try_reserve(count)?;
        self.uppers.extend(core::iter::repeat_n(root, count));
        Ok(())
    }

    /// How many roots there are, conjugates counted.
    fn count(&self) -> usize {
        self.reals.len() + 2 * self.uppers.len()
    }

    /// A root, standing for its conjugate too where it is complex: kept as the one of the upper half
    /// plane.
    fn push(&mut self, root: Complex) {
        if root.im.hi == 0.0 {
            self.reals.push(root.re);
        } else if root.im.hi > 0.0 {
            self.uppers.push(root);
        } else {
            self.uppers.push(root.conj());
        }
    }

    /// Every root with its conjugate.
    fn all(&self) -> impl Iterator<Item = Complex> + '_ {
        self.reals
            .iter()
            .map(|&re| Complex::real(re))
            .chain(self.uppers.iter().flat_map(|&z| [z, z.conj()]))
    }

    /// Re Π(c − zᵢ)/Π(c − pᵢ) of these roots zᵢ over `poles` pᵢ, which the conjugate pairs keep
    /// real: a root of each in turn, so that the products do not overflow where their ratio does
    /// not.
    fn ratio_from(&self, c: Complex, poles: &Self) -> DoubleDouble {
        let (mut zeros, mut poles) = (self.all(), poles.all());
        let mut ratio = Complex::real(DoubleDouble::from_f64(1.0));
        loop {
            match (zeros.next(), poles.next()) {
                (None, None) => return ratio.re,
                (zero, pole) => {
                    if let Some(zero) = zero {
                        ratio = ratio * (c - zero);
                    }
                    if let Some(pole) = pole {
                        ratio = ratio / (c - pole);
                    }
                }
            }
        }
    }

    /// Each root through `map`, which may give one root or two for each.
    fn map(&self, map: impl Fn(Complex) -> [Option<Complex>; 2]) -> Result<Self, Error> {
        let room = 2 * (self.reals.len() + self.uppers.len());
        let mut out = Self::with_room(room, room)?;
        for root in self
            .reals
            .iter()
            .map(|&re| Complex::real(re))
            .chain(self.uppers.iter().copied())
        {
            let real = root.im.hi == 0.0;
            for image in map(root).into_iter().flatten() {
                // A real root's two images are real, or each the other's conjugate: one stands for
                // both then.
                if real && image.im.hi < 0.0 {
                    continue;
                }
                out.push(image);
            }
        }
        Ok(out)
    }
}

/// Ω = 2 tan(πf), the analog frequency of f cycles per sample under the bilinear transform
/// s = 2(z − 1)/(z + 1).
fn prewarp(f: f64) -> DoubleDouble {
    let (cosine, sine) = cos_sin_2pi_dd(DoubleDouble::from_f64(0.5 * f));
    (sine / cosine).scaled(1)
}

/// The width of a band between the prewarped edges, 2 tan πh − 2 tan πl = 2 sin π(h − l)/(cos πh cos πl), which keeps its digits
/// however narrow the band is.
fn width(low: f64, high: f64) -> DoubleDouble {
    let (hi, lo) = two_sum(high, -low);
    let sine = cos_sin_2pi_dd(DoubleDouble { hi, lo }.scaled(-1)).1;
    let cosine = |f: f64| cos_sin_2pi_dd(DoubleDouble::from_f64(0.5 * f)).0;
    (sine / (cosine(low) * cosine(high))).scaled(1)
}

/// Whether an edge lies in (0, 1/2).
fn inside(f: f64) -> bool {
    f > 0.0 && f < 0.5
}

/// The sections of a prototype in a band, by the bilinear transform.
///
/// The band's edges are prewarped to Ω = 2 tan(πf), and the prototype's cutoff of 1 is taken to
/// them: a lowpass by s → s/Ω, a highpass by s → Ω/s, a bandpass by s → (s² + Ω₀²)/(Bs) and a
/// bandstop by s → Bs/(s² + Ω₀²), Ω₀ = √(Ωₗ·Ωₕ) and B = Ωₕ − Ωₗ, each root to its images, the
/// zeros at infinity to 0 or to ±iΩ₀, and the gain to keep the response. Then z = (2 + s)/(2 − s)
/// takes every root, z − 1 = 2s/(2 − s) and z + 1 = 4/(2 − s), the zeros at infinity to −1, and the gain by
/// Re Π(2 − zᵢ)/Π(2 − pᵢ).
///
/// The sections group the roots by fixed rules: a complex pole and its conjugate make a group, and
/// the real poles, from the nearest the unit circle, pair in turn, an odd one left alone; the zeros
/// likewise. The pole groups, from the nearest the unit circle, each take the remaining zero group
/// of their order whose nearest root lies nearest their own. The sections run from the pole group
/// farthest from the unit circle to the nearest, and the first takes the whole gain. Each is held about the end of the band that
/// its poles lie nearer to, and each coefficient is a sum or a product of what its roots are away from there, in double-double.
///
/// # Errors
///
/// [`Error::Specification`] where the prototype's gain or a root is not finite, a complex root is
/// listed without its conjugate, or it has more zeros than poles, whose image would have poles on
/// the unit circle; [`Error::Band`] where an edge does not lie in (0, 1/2), or a bandpass's or a
/// bandstop's do not rise; [`Error::Order`] where a section does not keep its
/// poles inside the unit circle in double-double, or a coefficient is not finite; [`Error::Memory`] where the
/// sections' memory cannot be had.
pub fn sections(prototype: &Prototype, band: Band) -> Result<Vec<Section>, Error> {
    check(prototype)?;
    let zeros = Roots::of(&prototype.zeros)?;
    let poles = Roots::of(&prototype.poles)?;
    let excess = poles.count().saturating_sub(zeros.count());
    let (zeros, poles, gain) = match band {
        Band::Lowpass { edge } => {
            if !inside(edge) {
                return Err(Error::Band);
            }
            let omega = prewarp(edge);
            let scale = |r: Complex| [Some(r.scale(omega)), None];
            let mut gain = prototype.gain;
            for _ in 0..excess {
                gain = gain * omega;
            }
            (zeros.map(scale)?, poles.map(scale)?, gain)
        }
        Band::Highpass { edge } => {
            if !inside(edge) {
                return Err(Error::Band);
            }
            let omega = Complex::real(prewarp(edge));
            let invert = |r: Complex| [Some(omega / r), None];
            let origin = Complex::real(DoubleDouble::from_f64(0.0));
            let gain = prototype.gain * zeros.ratio_from(origin, &poles);
            let mut images = zeros.map(invert)?;
            images.repeat_real(DoubleDouble::from_f64(0.0), excess)?;
            (images, poles.map(invert)?, gain)
        }
        Band::Bandpass { low, high } | Band::Bandstop { low, high } => {
            if !(inside(low) && inside(high) && low < high) {
                return Err(Error::Band);
            }
            let width = width(low, high);
            let centre = Complex::real(prewarp(low) * prewarp(high));
            // The roots of s² − 2hs + Ω₀² = 0: the larger of the two sums h ± √(h² − Ω₀²), and Ω₀² over it, as the smaller one is
            // the difference of nearly equal numbers where the band is wide.
            let both = |half: Complex| {
                let root = (half * half - centre).sqrt();
                let (sum, difference) = (half + root, half - root);
                if sum.norm().hi >= difference.norm().hi {
                    [Some(sum), Some(centre / sum)]
                } else {
                    [Some(centre / difference), Some(difference)]
                }
            };
            if matches!(band, Band::Bandpass { .. }) {
                // s² − rBs + Ω₀² = 0.
                let images = |r: Complex| both(r.scale(width.scaled(-1)));
                let mut gain = prototype.gain;
                for _ in 0..excess {
                    gain = gain * width;
                }
                let mut zeros = zeros.map(images)?;
                zeros.repeat_real(DoubleDouble::from_f64(0.0), excess)?;
                (zeros, poles.map(images)?, gain)
            } else {
                // rs² − Bs + rΩ₀² = 0.
                let images = |r: Complex| both(Complex::real(width.scaled(-1)) / r);
                let origin = Complex::real(DoubleDouble::from_f64(0.0));
                let gain = prototype.gain * zeros.ratio_from(origin, &poles);
                let mut zeros = zeros.map(images)?;
                let notch = Complex::new(DoubleDouble::from_f64(0.0), centre.re.sqrt());
                zeros.repeat_pair(notch, excess)?;
                (zeros, poles.map(images)?, gain)
            }
        }
    };
    // The bilinear transform.
    let two = Complex::real(DoubleDouble::from_f64(2.0));
    let gain = gain * zeros.ratio_from(two, &poles);
    let excess = poles.count().saturating_sub(zeros.count());
    group(&groups(&zeros, excess)?, groups(&poles, 0)?, gain)
}

/// A digital root: z, z − 1 and z + 1.
#[derive(Clone, Copy, Debug)]
struct Digital {
    z: Complex,
    from: [Complex; 2],
}

impl Digital {
    /// That of the analog root s, z = (2 + s)/(2 − s).
    fn of(root: Complex) -> Self {
        let two = Complex::real(DoubleDouble::from_f64(2.0));
        let below = two - root;
        let twice = Complex::new(root.re.scaled(1), root.im.scaled(1));
        Self {
            z: (two + root) / below,
            from: [twice / below, Complex::real(DoubleDouble::from_f64(4.0)) / below],
        }
    }

    /// That of a zero at infinity, z = −1.
    fn of_infinity() -> Self {
        let real = |x: f64| Complex::real(DoubleDouble::from_f64(x));
        Self {
            z: real(-1.0),
            from: [real(-2.0), real(0.0)],
        }
    }

    /// z − σ.
    fn about(&self, end: End) -> Complex {
        match end {
            End::Zero => self.from[0],
            End::Nyquist => self.from[1],
        }
    }
}

/// Checks a prototype: its gain and roots finite, each complex root listed with its conjugate, its
/// exact mirror, as many times as itself, and no more zeros than poles.
fn check(prototype: &Prototype) -> Result<(), Error> {
    let finite = |x: DoubleDouble| x.hi.is_finite() && x.lo.is_finite();
    let mut roots = prototype.zeros.iter().chain(&prototype.poles);
    if !finite(prototype.gain)
        || !roots.all(|r| finite(r.re) && finite(r.im))
        || prototype.zeros.len() > prototype.poles.len()
    {
        return Err(Error::Specification);
    }
    let bits = |z: Complex| [z.re.hi, z.re.lo, z.im.hi, z.im.lo].map(f64::to_bits);
    for list in [&prototype.zeros, &prototype.poles] {
        let mut upper = Vec::new();
        let mut lower = Vec::new();
        upper.try_reserve_exact(list.len())?;
        lower.try_reserve_exact(list.len())?;
        for &root in list {
            if root.im.hi > 0.0 {
                upper.push(bits(root));
            } else if root.im.hi < 0.0 {
                lower.push(bits(root.conj()));
            }
        }
        upper.sort_unstable();
        lower.sort_unstable();
        if upper != lower {
            return Err(Error::Specification);
        }
    }
    Ok(())
}

/// A group of digital roots: one root, or two, real or a complex pair.
#[derive(Clone, Copy, Debug)]
enum Group {
    /// One real root.
    One(Digital),
    /// Two real roots.
    Two(Digital, Digital),
    /// A complex root and its conjugate.
    Pair(Digital),
}

impl Group {
    /// The group's largest distance from the origin, as binary64.
    fn radius(&self) -> f64 {
        match self {
            Self::One(r) => r.z.re.hi.abs(),
            Self::Two(a, b) => a.z.re.hi.abs().max(b.z.re.hi.abs()),
            Self::Pair(pair) => pair.z.abs().hi,
        }
    }

    /// The group's root that stands for it: the farthest from the origin, of the upper half plane.
    fn root(&self) -> Complex {
        match self {
            Self::One(r) | Self::Pair(r) => r.z,
            Self::Two(a, b) => {
                if a.z.re.hi.abs() >= b.z.re.hi.abs() {
                    a.z
                } else {
                    b.z
                }
            }
        }
    }

    /// Whether the group holds one root.
    fn single(&self) -> bool {
        matches!(self, Self::One(_))
    }

    /// The coefficients of Π(w − wᵢ) of w = z − σ, below the first, which is 1: −Σwᵢ and Πwᵢ, or −w₁ and 0 of one root.
    fn polynomial(&self, end: End) -> [DoubleDouble; 2] {
        match self {
            Self::One(r) => [-r.about(end).re, DoubleDouble::from_f64(0.0)],
            Self::Two(a, b) => {
                let (a, b) = (a.about(end).re, b.about(end).re);
                [-(a + b), a * b]
            }
            Self::Pair(pair) => {
                let w = pair.about(end);
                [-w.re.scaled(1), w.norm()]
            }
        }
    }
}

/// The groups of the digital roots of these analog ones and of so many at infinity: each complex pair, and the real roots from the
/// farthest from the origin paired in turn, an odd one left alone.
fn groups(roots: &Roots, at_infinity: usize) -> Result<Vec<Group>, Error> {
    let mut reals: Vec<Digital> = Vec::new();
    reals.try_reserve_exact(roots.reals.len() + at_infinity)?;
    reals.extend(roots.reals.iter().map(|&r| Digital::of(Complex::real(r))));
    reals.extend(core::iter::repeat_n(Digital::of_infinity(), at_infinity));
    reals.sort_by(|a, b| {
        let (a, b) = (a.z.re.hi, b.z.re.hi);
        b.abs().total_cmp(&a.abs()).then(b.total_cmp(&a))
    });
    let mut out = Vec::new();
    out.try_reserve_exact(roots.uppers.len() + reals.len().div_ceil(2))?;
    out.extend(roots.uppers.iter().map(|&r| Group::Pair(Digital::of(r))));
    for pair in reals.chunks(2) {
        out.push(match *pair {
            [a, b] => Group::Two(a, b),
            [a] => Group::One(a),
            _ => unreachable!("chunks of one or two"),
        });
    }
    Ok(out)
}

/// The bits of a complex double-double, which tell its copies.
fn bits(z: Complex) -> [u64; 4] {
    [z.re.hi, z.re.lo, z.im.hi, z.im.lo].map(f64::to_bits)
}

/// The zero groups of one class, single roots or not, for the search of [`group`]: the distinct
/// roots that stand for them, sorted by their real parts, each with the indices of the groups that
/// it stands for, in order, and links that skip the spent ones. A search sweeps out from its
/// target's real part both ways until the real parts alone lie farther than the nearest found, so
/// that it passes over copies at once and over most of the rest, where a scan of every group for
/// every pole would take time in the square of the order.
struct Nearest {
    /// The distinct standing roots, by their real parts.
    roots: Vec<Complex>,
    /// Where each root's groups start in `indices`, and the end after the last.
    starts: Vec<usize>,
    /// The groups' indices, each root's in order.
    indices: Vec<usize>,
    /// The next of each root's groups to take.
    cursors: Vec<usize>,
    /// For each root, the nearest remaining one at it or after it, the count for none: links,
    /// halved as they are followed.
    right: Vec<usize>,
    /// For each root, one more than the nearest remaining one at it or before it, 0 for none, at
    /// one more than its own place.
    left: Vec<usize>,
}

impl Nearest {
    /// The search over the groups of `groups` that hold one root, or that do not.
    fn new(groups: &[Group], single: bool) -> Result<Self, Error> {
        let mut indices = Vec::new();
        indices.try_reserve_exact(groups.len())?;
        indices.extend((0..groups.len()).filter(|&index| groups[index].single() == single));
        indices.sort_by(|&a, &b| {
            let (x, y) = (groups[a].root(), groups[b].root());
            x.re.hi
                .total_cmp(&y.re.hi)
                .then_with(|| bits(x).cmp(&bits(y)))
                .then(a.cmp(&b))
        });
        let mut roots: Vec<Complex> = Vec::new();
        let mut starts = Vec::new();
        roots.try_reserve_exact(indices.len())?;
        starts.try_reserve_exact(indices.len() + 1)?;
        for (place, &index) in indices.iter().enumerate() {
            let root = groups[index].root();
            if roots.last().is_none_or(|&last| bits(last) != bits(root)) {
                roots.push(root);
                starts.push(place);
            }
        }
        starts.push(indices.len());
        let count = roots.len();
        let mut cursors = Vec::new();
        let mut right = Vec::new();
        let mut left = Vec::new();
        cursors.try_reserve_exact(count)?;
        right.try_reserve_exact(count + 1)?;
        left.try_reserve_exact(count + 1)?;
        cursors.extend_from_slice(&starts[..count]);
        right.extend(0..=count);
        left.extend(0..=count);
        Ok(Self {
            roots,
            starts,
            indices,
            cursors,
            right,
            left,
        })
    }

    /// The nearest remaining root at `place` or after it, the count for none.
    fn after(&mut self, mut place: usize) -> usize {
        while self.right[place] != place {
            self.right[place] = self.right[self.right[place]];
            place = self.right[place];
        }
        place
    }

    /// One more than the nearest remaining root before `place`, 0 for none.
    fn before(&mut self, mut place: usize) -> usize {
        while self.left[place] != place {
            self.left[place] = self.left[self.left[place]];
            place = self.left[place];
        }
        place
    }

    /// Whether the root at `place`, and every one beyond it from `target`, lies farther than
    /// `nearest`: its real part's distance less 2⁻⁵⁰ of the parts' sizes, which the parts' low
    /// words and the rounding of binary64 do not reach, squared and less 2⁻⁴⁰ of itself, exceeds
    /// the squared distance found.
    fn beyond(&self, place: usize, target: Complex, nearest: Option<(f64, usize, usize)>) -> bool {
        nearest.is_some_and(|(distance, _, _)| {
            let x = self.roots[place].re.hi;
            let slack = f64::from_bits((1023 - 50) << 52) * (x.abs() + target.re.hi.abs());
            let lower = ((x - target.re.hi).abs() - slack).max(0.0);
            lower * lower * (1.0 - f64::from_bits((1023 - 40) << 52)) > distance
        })
    }

    /// The nearest found so far, with the root at `place` weighed against it: the squared distance
    /// of the roots, and among equals the group first in order.
    fn weigh(
        &self,
        place: usize,
        target: Complex,
        nearest: Option<(f64, usize, usize)>,
    ) -> Option<(f64, usize, usize)> {
        let distance = (self.roots[place] - target).norm().hi;
        let index = self.indices[self.cursors[place]];
        match nearest {
            Some((best, first, _)) if distance.total_cmp(&best).then(index.cmp(&first)).is_ge() => nearest,
            _ => Some((distance, index, place)),
        }
    }

    /// Takes the remaining group whose root lies nearest `target`, the first in order of those that
    /// lie equally near: its index.
    fn take(&mut self, target: Complex) -> Option<usize> {
        let count = self.roots.len();
        let start = self
            .roots
            .partition_point(|root| root.re.hi.total_cmp(&target.re.hi).is_lt());
        let mut nearest = None;
        let mut place = self.after(start);
        while place < count && !self.beyond(place, target, nearest) {
            nearest = self.weigh(place, target, nearest);
            place = self.after(place + 1);
        }
        let mut above = self.before(start);
        while above > 0 && !self.beyond(above - 1, target, nearest) {
            nearest = self.weigh(above - 1, target, nearest);
            above = self.before(above - 1);
        }
        let (_, index, place) = nearest?;
        self.cursors[place] += 1;
        if self.cursors[place] == self.starts[place + 1] {
            self.right[place] = place + 1;
            self.left[place + 1] = place;
        }
        Some(index)
    }
}

/// The sections of these groups of digital zeros and poles and gain, by the rules of [`sections`].
fn group(zero_groups: &[Group], mut pole_groups: Vec<Group>, gain: DoubleDouble) -> Result<Vec<Section>, Error> {
    pole_groups.sort_by(|a, b| b.radius().total_cmp(&a.radius()));
    let mut singles = Nearest::new(zero_groups, true)?;
    let mut others = Nearest::new(zero_groups, false)?;
    let mut pairs = Vec::new();
    pairs.try_reserve_exact(pole_groups.len())?;
    for pole in pole_groups {
        let search = if pole.single() { &mut singles } else { &mut others };
        let zero = search.take(pole.root()).map(|index| zero_groups[index]);
        pairs.push((pole, zero));
    }
    // From the pole group farthest from the unit circle, its radius the least, to the nearest.
    pairs.reverse();
    let mut out = Vec::new();
    out.try_reserve_exact(pairs.len())?;
    for (index, (pole, zero)) in pairs.iter().enumerate() {
        let end = if pole.root().re.hi < 0.0 {
            End::Nyquist
        } else {
            End::Zero
        };
        let (nothing, one) = (DoubleDouble::from_f64(0.0), DoubleDouble::from_f64(1.0));
        let sigma = DoubleDouble::from_f64(end.sigma());
        let [first, second] = zero.map_or_else(
            // No zero, or two, at z = 0, w = −σ.
            || {
                if pole.single() {
                    [sigma, nothing]
                } else {
                    [sigma.scaled(1), one]
                }
            },
            |zero| zero.polynomial(end),
        );
        let mut numerator = [one, first, second];
        if index == 0 {
            numerator = numerator.map(|c| c * gain);
        }
        let section = Section::near(Near {
            end,
            first_order: pole.single(),
            numerator,
            denominator: pole.polynomial(end),
        });
        if !section.is_finite() || !section.is_stable() {
            return Err(Error::Order);
        }
        out.push(section);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{Digital, Group, Nearest};
    use mutos_math::dd::{Complex, DoubleDouble};

    /// The search of every group for every pole that `Nearest` stands for: the nearest of the class,
    /// the first in order among equals, taken out.
    fn scan(groups: &[Group], targets: &[Group]) -> Vec<Option<usize>> {
        let mut remaining: Vec<usize> = (0..groups.len()).collect();
        targets
            .iter()
            .map(|pole| {
                let target = pole.root();
                let chosen = remaining
                    .iter()
                    .enumerate()
                    .filter(|&(_, &index)| groups[index].single() == pole.single())
                    .min_by(|&(_, &a), &(_, &b)| {
                        (groups[a].root() - target)
                            .norm()
                            .hi
                            .total_cmp(&(groups[b].root() - target).norm().hi)
                    })
                    .map(|(place, _)| place);
                chosen.map(|place| remaining.remove(place))
            })
            .collect()
    }

    #[test]
    fn the_search_takes_what_a_scan_of_every_group_takes() {
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = move |n: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % n
        };
        for round in 0..400 {
            // Small whole coordinates, so that copies and equal distances abound, or fine ones.
            let scale = if round % 2 == 0 { 1.0 } else { 1e-3 };
            let at = |z: Complex| Digital { z, from: [z; 2] };
            let coordinate = |value: u64, n: u64| {
                let whole = i32::try_from(value).expect("small") - i32::try_from(n / 2).expect("small");
                DoubleDouble::from_f64(f64::from(whole) * scale)
            };
            let mut groups = Vec::new();
            let mut targets = Vec::new();
            for list in [&mut groups, &mut targets] {
                for _ in 0..(round % 37) {
                    list.push(match next(3) {
                        0 => Group::One(at(Complex::real(coordinate(next(7), 7)))),
                        1 => {
                            let [a, b] = [next(7), next(7)].map(|value| at(Complex::real(coordinate(value, 7))));
                            Group::Two(a, b)
                        }
                        _ => Group::Pair(at(Complex::new(coordinate(next(7), 7), coordinate(next(5), 5).abs()))),
                    });
                }
            }
            let mut singles = Nearest::new(&groups, true).expect("memory");
            let mut others = Nearest::new(&groups, false).expect("memory");
            let found: Vec<Option<usize>> = targets
                .iter()
                .map(|pole| {
                    let search = if pole.single() { &mut singles } else { &mut others };
                    search.take(pole.root())
                })
                .collect();
            assert_eq!(found, scan(&groups, &targets), "round {round}");
        }
    }
}
