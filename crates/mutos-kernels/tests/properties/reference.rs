// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The references of the FFT's tests, in double-double: the transform by Cooley and Tukey's
//! recursion over the prime factors of its length, each prime's part a plain sum, with the roots
//! of unity that `fft::turns` computes in double-double, and the plain sum of the whole transform
//! that checks the recursion. They err by some 2⁻¹⁰⁰ of the transform, below what binary64 can show.

use mutos_kernels::fft::Complex;
use mutos_kernels::fft::turns::cos_sin_turns_dd;
use mutos_math::dd::DoubleDouble;

/// The magnitude below which [`Reference::transform`] scales its numbers up, 2⁻⁹⁰⁰, and by how much, 2⁶⁰⁰.
const SMALL: f64 = f64::from_bits((1023 - 900) << 52);
const LARGER: f64 = f64::from_bits((1023 + 600) << 52);

/// A complex number of two double-doubles.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wide {
    /// The real part.
    pub re: DoubleDouble,
    /// The imaginary part.
    pub im: DoubleDouble,
}

impl Wide {
    /// The number of a binary64 complex, exactly.
    #[must_use]
    pub fn of(z: Complex) -> Self {
        Self {
            re: DoubleDouble::from_f64(z.re),
            im: DoubleDouble::from_f64(z.im),
        }
    }

    /// self + other.
    #[must_use]
    pub fn add(self, other: Self) -> Self {
        Self {
            re: self.re + other.re,
            im: self.im + other.im,
        }
    }

    /// self·other.
    #[must_use]
    pub fn mul(self, other: Self) -> Self {
        Self {
            re: self.re * other.re - self.im * other.im,
            im: self.re * other.im + self.im * other.re,
        }
    }

    /// The conjugate.
    #[must_use]
    pub fn conj(self) -> Self {
        Self {
            re: self.re,
            im: -self.im,
        }
    }
}

/// e^(−2πik/n) for k from 0 to n − 1, each the product of two of about 2√n double-doubles that
/// `fft::turns` computes, e^(−2πi·aB/n) and e^(−2πi·b/n), k = aB + b, B = ⌈√n⌉: within some 2⁻¹⁰⁰ of
/// itself absolutely.
#[must_use]
pub fn roots(n: usize) -> Vec<Wide> {
    let n64 = u64::try_from(n).expect("a length that fits in 64 bits");
    let root = |k: u64| {
        let (cosine, sine) = cos_sin_turns_dd(k, n64);
        Wide { re: cosine, im: -sine }
    };
    let block = n64.isqrt() + 1;
    let coarse: Vec<Wide> = (0..=n64 / block).map(|a| root(a * block)).collect();
    let fine: Vec<Wide> = (0..block).map(root).collect();
    (0..n64)
        .map(|k| {
            let a = usize::try_from(k / block).expect("an index");
            let b = usize::try_from(k % block).expect("an index");
            coarse[a].mul(fine[b])
        })
        .collect()
}

/// A reference transform of one length, its roots computed once.
///
/// Its transforms take the recursion where every prime factor of the length is at most
/// [`PLAIN_PRIME`], and Bluestein's algorithm otherwise: the chirp's products, and the convolution by
/// the recursion's transforms of a length whose prime factors are 2 and 3, so that a long prime length
/// costs some n·log n operations of double-double and not n². The tests check both against the plain
/// sum.
#[derive(Debug)]
pub struct Reference {
    /// e^(−2πik/n).
    table: Vec<Wide>,
    /// Where the length has a prime factor above [`PLAIN_PRIME`], Bluestein's chirp e^(−πi·m²/n) for m below n, the
    /// reference of its convolution's length, the least at least 2n − 1 whose prime factors are 2 and 3 (`smooth`), and the
    /// transform of the chirp's conjugates that the convolution takes, which is the same for every input.
    bluestein: Option<Bluestein>,
}

/// What [`Reference`] takes Bluestein's algorithm by.
#[derive(Debug)]
struct Bluestein {
    chirp: Vec<Wide>,
    inner: Box<Reference>,
    conjugates: Vec<Wide>,
}

/// The largest prime factor of a length that the reference's recursion takes by a plain sum.
pub const PLAIN_PRIME: usize = 100;

impl Reference {
    /// The reference of length n.
    #[must_use]
    pub fn new(n: usize) -> Self {
        let largest = largest_prime_factor(n);
        let bluestein = (largest > PLAIN_PRIME).then(|| {
            let twice = u64::try_from(2 * n).expect("a length that fits in 64 bits");
            let chirp: Vec<Wide> = (0..n)
                .map(|m| {
                    let m = u128::try_from(m).expect("an index");
                    let index = u64::try_from((m * m) % u128::from(twice)).expect("an index below 2n");
                    let (cosine, sine) = cos_sin_turns_dd(index, twice);
                    Wide { re: cosine, im: -sine }
                })
                .collect();
            let inner = Box::new(Self::new(smooth(2 * n - 1)));
            let length = inner.table.len();
            let mut conjugates = vec![Wide::default(); length];
            conjugates[0] = chirp[0].conj();
            for m in 1..n {
                conjugates[m] = chirp[m].conj();
                conjugates[length - m] = chirp[m].conj();
            }
            let conjugates = inner.by_recursion(&conjugates, false);
            Bluestein {
                chirp,
                inner,
                conjugates,
            }
        });
        Self {
            table: roots(n),
            bluestein,
        }
    }

    /// The transform of `x`, forward or inverse, not normalized.
    ///
    /// Numbers below 2⁻⁹⁰⁰ make every operation of double-double slow, on processors that take subnormal numbers by
    /// assists and in emulators alike, and it holds no more digits than binary64 does there. The transform is linear, so
    /// that the reference takes such numbers 2⁶⁰⁰ times as large, exactly, and scales its results back, which errs by at
    /// most the least subnormal number in each part, far below the floor of any plan's bound.
    #[must_use]
    pub fn transform(&self, x: &[Complex], inverse: bool) -> Vec<Wide> {
        let small = x.iter().all(|z| z.re.abs() < SMALL && z.im.abs() < SMALL);
        let scaled = |w: Wide, by: f64| Wide {
            re: w.re.mul_f64(by),
            im: w.im.mul_f64(by),
        };
        let up = if small { LARGER } else { 1.0 };
        let wide: Vec<Wide> = x.iter().map(|&z| scaled(Wide::of(z), up)).collect();
        let made = if self.bluestein.is_some() {
            self.by_bluestein(&wide, inverse)
        } else {
            self.by_recursion(&wide, inverse)
        };
        if small {
            made.into_iter().map(|w| scaled(w, 1.0 / LARGER)).collect()
        } else {
            made
        }
    }

    /// The transform by the recursion over the prime factors.
    #[must_use]
    pub fn by_recursion(&self, x: &[Wide], inverse: bool) -> Vec<Wide> {
        assert_eq!(x.len(), self.table.len(), "an input of the reference's length");
        let table: Vec<Wide> = if inverse {
            self.table.iter().map(|w| w.conj()).collect()
        } else {
            self.table.clone()
        };
        recurse(x, &table, 1)
    }

    /// The transform by Bluestein's algorithm, the inverse as the conjugate of the forward transform
    /// of the conjugates.
    ///
    /// # Panics
    ///
    /// If the length has no prime factor above [`PLAIN_PRIME`].
    #[must_use]
    pub fn by_bluestein(&self, values: &[Wide], inverse: bool) -> Vec<Wide> {
        let Bluestein {
            chirp,
            inner,
            conjugates: spectrum_b,
        } = self
            .bluestein
            .as_ref()
            .expect("a length that Bluestein's algorithm takes");
        let count = values.len();
        let length = inner.table.len();
        let mut inputs = vec![Wide::default(); length];
        for ((slot, &value), &w) in inputs.iter_mut().zip(values).zip(chirp) {
            *slot = if inverse { value.conj() } else { value }.mul(w);
        }
        let spectrum_a = inner.by_recursion(&inputs, false);
        let products: Vec<Wide> = spectrum_a.iter().zip(spectrum_b).map(|(p, q)| p.mul(*q)).collect();
        // L, which binary64 holds exactly.
        let divisor = f64::from(u32::try_from(length).expect("a length below 2^32"));
        let convolution = inner.by_recursion(&products, true);
        convolution
            .iter()
            .take(count)
            .zip(chirp)
            .map(|(value, &w)| {
                let y = value.mul(w);
                let y = Wide {
                    re: y.re.div_f64(divisor),
                    im: y.im.div_f64(divisor),
                };
                if inverse { y.conj() } else { y }
            })
            .collect()
    }
}

/// The least number at least `target` whose prime factors are 2 and 3 alone: Bluestein's convolution in about half the
/// operations of the next power of two, and of another length than the plans take, whose factors are 2, 3 and 5.
fn smooth(target: usize) -> usize {
    let mut best = target.next_power_of_two();
    let mut three = 1;
    while three < best {
        let mut length = three;
        while length < target {
            length *= 2;
        }
        best = best.min(length);
        three *= 3;
    }
    best
}

/// The largest prime factor of n, and 1 for 1.
fn largest_prime_factor(n: usize) -> usize {
    let mut rest = n;
    let mut largest = 1;
    let mut d = 2;
    while d <= rest / d {
        while rest.is_multiple_of(d) {
            largest = d;
            rest /= d;
        }
        d += 1;
    }
    largest.max(rest)
}

/// The transform of `x`, forward or inverse, not normalized.
#[must_use]
pub fn transform(x: &[Complex], inverse: bool) -> Vec<Wide> {
    Reference::new(x.len()).transform(x, inverse)
}

/// The transform of `x`, of length n = table.len()/step, the n-th roots being every step-th of
/// `table`: the value at k + mr is the sum over s of w^(s(k+mr)) times the value at k of the
/// transform of every p-th value from s, p the least prime factor of n and m = n/p.
fn recurse(values: &[Wide], table: &[Wide], step: usize) -> Vec<Wide> {
    let length = values.len();
    if length == 1 {
        return values.to_vec();
    }
    let prime = (2..=length)
        .find(|&d| length.is_multiple_of(d))
        .expect("a prime factor");
    let rest = length / prime;
    let parts: Vec<Vec<Wide>> = (0..prime)
        .map(|s| {
            let part: Vec<Wide> = values.iter().skip(s).step_by(prime).copied().collect();
            recurse(&part, table, step * prime)
        })
        .collect();
    let big = table.len();
    let mut out = vec![Wide::default(); length];
    for (t, slot) in out.iter_mut().enumerate() {
        let k = t % rest;
        let mut sum = Wide::default();
        for (s, part) in parts.iter().enumerate() {
            sum = sum.add(table[(s * t * step) % big].mul(part[k]));
        }
        *slot = sum;
    }
    out
}

/// The transform of `x` by its plain sum, n² terms: the check of [`transform`].
#[must_use]
pub fn plain(x: &[Complex], inverse: bool) -> Vec<Wide> {
    let n = x.len();
    let table: Vec<Wide> = roots(n)
        .into_iter()
        .map(|w| if inverse { w.conj() } else { w })
        .collect();
    (0..n)
        .map(|k| {
            x.iter().enumerate().fold(Wide::default(), |sum, (j, &z)| {
                sum.add(table[(j * k) % n].mul(Wide::of(z)))
            })
        })
        .collect()
}

/// The 2-norm of `computed − reference`, each difference taken in double-double and the norm scaled
/// so that no square underflows or overflows.
#[must_use]
pub fn distance(computed: &[Complex], reference: &[Wide]) -> f64 {
    let computed: Vec<Wide> = computed.iter().map(|&c| Wide::of(c)).collect();
    apart(&computed, reference)
}

/// The same of two transforms in double-double.
#[must_use]
pub fn apart(one: &[Wide], other: &[Wide]) -> f64 {
    let differences: Vec<Complex> = one
        .iter()
        .zip(other)
        .map(|(a, b)| Complex::new((a.re - b.re).to_f64(), (a.im - b.im).to_f64()))
        .collect();
    super::norm(&differences)
}
