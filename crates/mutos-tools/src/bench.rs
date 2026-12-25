// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! `mutos-tools bench`: how long the shared computational parts take to run, the measurement that
//! says whether a part gains by a form in assembly (docs/DESIGN.md §7). It is made in the dist
//! profile, that of the distributed builds:
//!
//! ```text
//! cargo run --locked --profile dist -p mutos-tools -- bench
//! ```
//!
//! Only running is measured, as plans are made off the audio thread (docs/ALGORITHMS.md §1). The
//! parts that have kernels in assembly run at the level of instruction set that plans take on this
//! processor, or at each of those asked, beside one another, so that one run compares them. The
//! inputs are noise from a fixed seed, the same in every run. Each part first finds how many calls
//! take the least time asked together; then every part is timed for that many calls, in turn, the
//! number of times asked, and each time divided by the units that it made: the median and the
//! quartiles, which a slow moment of the machine moves little. The parts of each level run together,
//! after scalar work in which a clock lowered for vectors of 512 bits comes back. Each part is made
//! several times over, with its memory at other places each time, and these take turns: where the
//! arrays and the tables of a plan lie can change a time by more than the difference looked for.

use std::f64::consts::{LN_2, LOG2_E, PI, TAU};
use std::fmt::Write as _;
use std::hint::black_box;
use std::mem::MaybeUninit;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mutos_kernels::fft::{ComplexFft, RealFft};
use mutos_kernels::halfband::{self, Decimator, Flush, Interpolator, Kind, Nonfinite};
use mutos_kernels::iir::prototype::butterworth;
use mutos_kernels::iir::transform::{Band, sections};
use mutos_kernels::iir::{self, Filter, Structure};
use mutos_kernels::level::Level;
use mutos_kernels::sum::tree_sum;
use mutos_math::slices;

/// What the command prints of itself.
pub const USAGE: &str = "\
usage: mutos-tools bench [options]

Times the shared computational parts, built with the dist profile:
    cargo run --locked --profile dist -p mutos-tools -- bench

options:
    --filter TEXT   only the parts whose names contain TEXT
    --samples N     how many times each part is timed (31)
    --time MS       the least time of each timed run, in milliseconds (1)
    --settle MS     how long scalar work runs before the parts of each level, in which a
                    clock lowered for vectors of 512 bits comes back, in milliseconds (10)
    --places N      how many times each part is made, its memory at other places of its pages
                    each time; its timed runs take these in turn (8)
    --block N       the samples of a block that the parts running on blocks take (512)
    --level NAMES   the levels at which the parts with kernels run, of those that this
                    processor has: portable, neon, avx2, avx2-zen3, avx512,
                    avx512-intel, avx512-halves and avx512vl, with commas between them,
                    or all (the one that plans take)
    --json PATH     the results as JSON, written to PATH beside the table
    --help          this text";

/// What a measurement is made with.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// Only the parts whose names contain this.
    pub filter: String,
    /// How many times each part is timed.
    pub samples: usize,
    /// The least time of a timed run.
    pub least: Duration,
    /// How long scalar work runs before the parts of each level.
    pub settle: Duration,
    /// How many times each part is made, its memory at other places each time.
    pub places: usize,
    /// The samples of a block.
    pub block: usize,
    /// The levels at which the parts with kernels run.
    pub levels: Vec<Level>,
    /// Where the results go as JSON.
    pub json: Option<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            filter: String::new(),
            samples: 31,
            least: Duration::from_millis(1),
            settle: Duration::from_millis(10),
            places: 8,
            block: 512,
            levels: vec![Level::best()],
            json: None,
        }
    }
}

/// The options of a command line's arguments after `bench`, `None` where they ask for the usage.
pub fn options(arguments: &[String]) -> Result<Option<Options>, String> {
    let mut options = Options::default();
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        let mut value = || {
            arguments
                .next()
                .ok_or_else(|| format!("{argument} takes a value"))
                .map(String::as_str)
        };
        match argument.as_str() {
            "--help" | "-h" => return Ok(None),
            "--filter" => value()?.clone_into(&mut options.filter),
            "--samples" => {
                options.samples = value()?
                    .parse()
                    .ok()
                    .filter(|&samples| samples > 0)
                    .ok_or("--samples takes a whole number of 1 or more")?;
            }
            "--time" => {
                let milliseconds: f64 = value()?.parse().map_err(|_| "--time takes a number of milliseconds")?;
                options.least = Duration::try_from_secs_f64(milliseconds / 1000.0)
                    .map_err(|_| "--time takes a number of milliseconds of 0 or more")?;
            }
            "--settle" => {
                let milliseconds: f64 = value()?
                    .parse()
                    .map_err(|_| "--settle takes a number of milliseconds")?;
                options.settle = Duration::try_from_secs_f64(milliseconds / 1000.0)
                    .map_err(|_| "--settle takes a number of milliseconds of 0 or more")?;
            }
            "--places" => {
                options.places = value()?
                    .parse()
                    .ok()
                    .filter(|&places| places > 0)
                    .ok_or("--places takes a whole number of 1 or more")?;
            }
            "--block" => {
                options.block = value()?
                    .parse()
                    .ok()
                    .filter(|&block| block > 0)
                    .ok_or("--block takes a whole number of 1 or more")?;
            }
            "--level" => {
                options.levels = match value()? {
                    "all" => Level::available().collect(),
                    names => names
                        .split(',')
                        .map(|name| Level::named(name).ok_or_else(|| format!("this processor has no level {name:?}")))
                        .collect::<Result<_, _>>()?,
                };
            }
            "--json" => options.json = Some(PathBuf::from(value()?)),
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(Some(options))
}

/// A part to time, at a level where it has kernels: one call of any of `runs`, the part made several times over at other places
/// of memory ([`Places`]), makes `units` units of `unit`.
struct Part {
    name: String,
    level: Option<Level>,
    unit: &'static str,
    units: usize,
    runs: Vec<Call>,
}

/// A part's times per unit, in nanoseconds: the median and the quartiles.
#[derive(Clone, Debug, PartialEq)]
pub struct Measurement {
    /// The part's name.
    pub name: String,
    /// The level at which it ran, where it has kernels.
    pub level: Option<Level>,
    /// What a unit is.
    pub unit: &'static str,
    /// The median.
    pub median: f64,
    /// The first quartile.
    pub lower: f64,
    /// The third quartile.
    pub upper: f64,
}

/// A count as a binary64: exact below 2⁵³, and rounded once beyond.
fn count(n: usize) -> f64 {
    let n = u64::try_from(n).unwrap_or(u64::MAX);
    let half = |bits: u64| u32::try_from(bits & 0xFFFF_FFFF).map_or(0.0, f64::from);
    half(n >> 32).mul_add(4_294_967_296.0, half(n))
}

/// The quantile p of sorted times, between the two nearest by linear interpolation.
fn quantile(sorted: &[f64], p: f64) -> f64 {
    let place = p * count(sorted.len() - 1);
    let below = place.floor();
    let index = (0..sorted.len())
        .find(|&index| count(index) >= below)
        .unwrap_or(sorted.len() - 1);
    let next = sorted.get(index + 1).unwrap_or(&sorted[index]);
    (place - below).mul_add(next - sorted[index], sorted[index])
}

/// How many calls of a part take the least time asked together: the count doubled from 1 until two
/// timed runs of it in a row do, as one alone may have waited for memory or for another program.
fn calls(part: &mut Part, least: Duration) -> usize {
    let run = &mut part.runs[0];
    let mut calls = 1_usize;
    loop {
        let mut long = || {
            let start = Instant::now();
            for _ in 0..calls {
                run();
            }
            start.elapsed() >= least
        };
        if long() && long() || calls >= usize::MAX / 2 {
            return calls;
        }
        calls *= 2;
    }
}

/// The steps of the reference loop.
const REFERENCE_STEPS: u32 = 20_000;

/// How many times as long the reference loop's slow runs, its ninth decile, may take as its fast
/// ones, the first, before the run is said to be unsteady.
const UNSTEADY: f64 = 1.1;

/// A fixed amount of work that takes no memory, each step waiting for the one before: Marsaglia's
/// xorshift, so that its time follows the processor's speed and what else runs on its core.
fn reference() {
    let mut x = black_box(0x9E37_79B9_7F4A_7C15_u64);
    for _ in 0..REFERENCE_STEPS {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
    }
    black_box(x);
}

/// Runs scalar work, the reference loop, for at least this long. A processor that lowers its clock
/// for vectors of 512 bits keeps it low for a while after the last of them, about 2 ms on Intel's
/// processors for servers before Sapphire Rapids, and brings it back in this time.
fn settle(time: Duration) {
    let start = Instant::now();
    while start.elapsed() < time {
        reference();
    }
}

/// The order in which the parts run: those without kernels, and then the parts of each level
/// together, in the order of the levels asked, each level's in the order in which they were added.
fn order(parts: &[Part], levels: &[Level]) -> Vec<usize> {
    let rank = |part: &Part| {
        part.level.map_or(0, |level| {
            1 + levels.iter().position(|&asked| asked == level).unwrap_or(levels.len())
        })
    };
    let mut order: Vec<usize> = (0..parts.len()).collect();
    order.sort_by_key(|&k| rank(&parts[k]));
    order
}

/// Calls `run` with the stack N bytes further down.
#[inline(never)]
fn below<const N: usize>(run: &mut dyn FnMut()) {
    let room = [MaybeUninit::<u8>::uninit(); N];
    black_box(&room);
    run();
    black_box(&room);
}

/// Calls `run` with the stack at one of the four places that it can have within a cache line, by the `turn`. The compiler
/// aligns it to no more than 16 bytes in most functions, so that whether the vectors of 256 bits that a loop keeps on it lie
/// across two lines is up to the functions that called it. Those of this program are to have no part in the times; those
/// of the kernels' crate have theirs.
fn at_each_place_of_the_stack(turn: usize, run: &mut dyn FnMut()) {
    match turn % 4 {
        0 => below::<16>(run),
        1 => below::<32>(run),
        2 => below::<48>(run),
        _ => below::<64>(run),
    }
}

/// Times the parts, a run of each in turn as many times as asked, so that each part's runs lie
/// spread over the whole time, and a moment when the machine did something else reaches a few of
/// each part's rather than all of one's. The parts of each level run together, after scalar work
/// for the time asked, so that they run at the clock that the processor takes for that level alone,
/// as a graph of nodes at one level does: on Ice Lake, a part whose code is the same at two levels
/// took 1.08 times as long at the one that ran right after parts that took vectors of 512 bits. The
/// runs of a part take what it was made of each time in turn, and the places of the stack. Each run
/// follows a call that is not timed, which brings the part's data back into the caches after the
/// others'. Each turn also times the reference loop, whose times come second, in microseconds.
fn time(parts: &mut [Part], options: &Options) -> (Vec<Measurement>, Vec<f64>) {
    let order = order(parts, &options.levels);
    // The level of the parts that ran last, which scalar work has followed where it is `None`.
    let mut level = None;
    let mut counts = vec![0; parts.len()];
    for &k in &order {
        if level != Some(parts[k].level) {
            settle(options.settle);
            level = Some(parts[k].level);
        }
        counts[k] = calls(&mut parts[k], options.least);
    }
    let mut times: Vec<Vec<f64>> = parts.iter().map(|_| Vec::with_capacity(options.samples)).collect();
    let mut references = Vec::with_capacity(options.samples);
    for turn in 0..options.samples {
        settle(options.settle);
        reference();
        let start = Instant::now();
        reference();
        references.push(start.elapsed().as_secs_f64() * 1e6);
        level = order.first().map(|&k| parts[k].level);
        for &k in &order {
            let part = &mut parts[k];
            if level != Some(part.level) {
                settle(options.settle);
                level = Some(part.level);
            }
            let places = part.runs.len();
            let run = &mut part.runs[turn % places];
            let mut taken = Duration::ZERO;
            at_each_place_of_the_stack(turn, &mut || {
                run();
                let start = Instant::now();
                for _ in 0..counts[k] {
                    run();
                }
                taken = start.elapsed();
            });
            let made = count(counts[k]) * count(part.units);
            times[k].push(taken.as_secs_f64() * 1e9 / made);
        }
    }
    let measurements = parts
        .iter()
        .zip(&mut times)
        .map(|(part, times)| {
            times.sort_by(f64::total_cmp);
            Measurement {
                name: part.name.clone(),
                level: part.level,
                unit: part.unit,
                median: quantile(times, 0.5),
                lower: quantile(times, 0.25),
                upper: quantile(times, 0.75),
            }
        })
        .collect();
    references.sort_by(f64::total_cmp);
    (measurements, references)
}

/// The size of a page of memory: an address's 12 lowest bits are its place in one.
const PAGE: usize = 4096;

/// The size of a cache line.
const LINE: usize = 64;

/// The cache lines of a page.
const LINES: usize = PAGE / LINE;

/// How many cache lines lie within a page from the place of a buffer to that of the next one, going round it: the first five
/// places are twelve lines apart or more, and no two of the first 64 are the same.
const SPREAD: usize = 13;

/// Where a part has its buffers, one of the times that it is made: each at a place of its own within a page ([`SPREAD`]),
/// and all of them further on than the last time, by as much each time as takes them once round the page. So where the
/// system places the allocations, anew for each run of the program, does not reach the times, and nor does where the tables
/// of a plan lie beside the buffers.
///
/// Wide loads and stores that straddle two cache lines take longer, and a processor that compares addresses by their lowest
/// 12 bits first takes a write to one buffer for one to another (4K aliasing), and holds up a read of the other. On AMD's
/// Zen 4, two arrays a line apart in their pages made a real transform of 16,384 numbers take up to 1.3 times as long,
/// and more in some runs of the program than in others.
#[derive(Clone, Copy, Debug)]
struct Places {
    first: usize,
}

impl Places {
    /// Those of one of so many times.
    fn of(time: usize, times: usize) -> Self {
        Self {
            first: time * LINES / times,
        }
    }

    /// `length` copies of `value` at a place.
    fn room<T: Clone>(self, value: T, length: usize, place: usize) -> Buffer<T> {
        Buffer::new(value, length, (self.first + SPREAD * place) % LINES)
    }

    /// A copy of these elements at a place.
    fn buffer<T: Copy + Default>(self, elements: &[T], place: usize) -> Buffer<T> {
        let mut buffer = self.room(T::default(), elements.len(), place);
        buffer.slice_mut().copy_from_slice(elements);
        buffer
    }
}

/// A buffer that starts at a cache line of a page.
struct Buffer<T> {
    memory: Vec<T>,
    start: usize,
    length: usize,
}

impl<T: Clone> Buffer<T> {
    /// `length` copies of `value`, from this line on.
    fn new(value: T, length: usize, line: usize) -> Self {
        let size = size_of::<T>().max(1);
        let lines = LINE / size * line;
        let memory = vec![value; length + PAGE / size + lines];
        // Where no offset aligns it, `usize::MAX`, the buffer stays where it lies.
        let page = memory.as_ptr().align_offset(PAGE);
        let start = if page <= PAGE / size { page + lines } else { 0 };
        Self { memory, start, length }
    }

    fn slice(&self) -> &[T] {
        &self.memory[self.start..self.start + self.length]
    }

    fn slice_mut(&mut self) -> &mut [T] {
        &mut self.memory[self.start..self.start + self.length]
    }
}

/// Noise in [−1, 1), the same in every run, by a linear congruential generator (Knuth's MMIX
/// constants) of which the 53 high bits are taken.
fn noise(length: usize, seed: u64) -> Vec<f64> {
    let mut state = seed;
    (0..length)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let high = u32::try_from(state >> 43).unwrap_or(0);
            let low = u32::try_from((state >> 11) & 0xFFFF_FFFF).unwrap_or(0);
            f64::from(high).mul_add(4_294_967_296.0, f64::from(low)) * 2.0_f64.powi(-52) - 1.0
        })
        .collect()
}

/// `engine.flush_below`'s and `engine.nonfinite_state`'s defaults, as the engine runs the parts.
const FLUSH: Flush = Flush {
    below: f64::from_bits((1023 - 500) << 52),
    nonfinite: Nonfinite::Zero,
};

/// A part's call.
type Call = Box<dyn FnMut()>;

/// The parts whose names the filter takes, as they are added.
struct Collection<'a> {
    filter: &'a str,
    levels: &'a [Level],
    places: usize,
    parts: Vec<Part>,
}

impl Collection<'_> {
    /// Adds a part without kernels where the filter takes its name; its plan and buffers are made then.
    fn add(
        &mut self,
        name: String,
        unit: &'static str,
        units: usize,
        make: impl Fn(Places) -> Result<Call, String>,
    ) -> Result<(), String> {
        if name.contains(self.filter) {
            self.push(name, None, unit, units, make)?;
        }
        Ok(())
    }

    /// Adds a part with kernels where the filter takes its name, once for each level asked.
    fn add_at_each_level(
        &mut self,
        name: &str,
        unit: &'static str,
        units: usize,
        make: impl Fn(Level, Places) -> Result<Call, String>,
    ) -> Result<(), String> {
        if name.contains(self.filter) {
            for &level in self.levels {
                self.push(name.to_owned(), Some(level), unit, units, |at| make(level, at))?;
            }
        }
        Ok(())
    }

    /// The part, made as many times as asked.
    fn push(
        &mut self,
        name: String,
        level: Option<Level>,
        unit: &'static str,
        units: usize,
        make: impl Fn(Places) -> Result<Call, String>,
    ) -> Result<(), String> {
        let runs = (0..self.places).map(|time| make(Places::of(time, self.places)));
        let runs = runs
            .collect::<Result<_, _>>()
            .map_err(|error| format!("{name} at {}: {error}", level.map_or("no level", Level::name)))?;
        self.parts.push(Part {
            name,
            level,
            unit,
            units,
            runs,
        });
        Ok(())
    }
}

/// An error of the kernels' as text.
fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// The parts to time whose names the filter takes. A part whose plan cannot be made is an error.
fn parts(options: &Options) -> Result<Vec<Part>, String> {
    let mut parts = Collection {
        filter: &options.filter,
        levels: &options.levels,
        places: options.places,
        parts: Vec::new(),
    };
    functions(&mut parts, options.block)?;
    sums(&mut parts, options.block)?;
    transforms(&mut parts)?;
    halfbands(&mut parts, options.block)?;
    filters(&mut parts, options.block)?;
    chain(&mut parts, options.block)?;
    Ok(parts.parts)
}

/// An elementary function of signals: the middle of its arguments and how far they spread; the function of a slice; and
/// loops over the function of one number, inlined as it is wherever it is called, and over the like of the system's libm,
/// through the standard library.
struct Function {
    name: &'static str,
    middle: f64,
    spread: f64,
    slice: fn(Level, &mut [f64]),
    one_by_one: fn(&[f64], &mut [f64]),
    by_libm: fn(&[f64], &mut [f64]),
}

/// A function of each input by itself. The compiler does not know the place of an input, or it would take several at once;
/// the inputs and the outputs themselves go through no other memory.
#[inline]
fn one_by_one(input: &[f64], output: &mut [f64], function: impl Fn(f64) -> f64) {
    for place in 0..input.len().min(output.len()) {
        let place = black_box(place);
        output[place] = function(input[place]);
    }
}

/// The functions of one argument, over what a signal holds.
macro_rules! functions {
    ($($name:ident, $middle:expr, $spread:expr, |$x:ident| $libm:expr;)+) => {
        [$(Function {
            name: stringify!($name),
            middle: $middle,
            spread: $spread,
            slice: slices::$name,
            one_by_one: |input, output| one_by_one(input, output, mutos_math::$name),
            by_libm: |input, output| one_by_one(input, output, |$x: f64| $libm),
        }),+]
    };
}
const FUNCTIONS: [Function; 12] = functions! {
    sin2pi, 0.0, 1.0, |x| (TAU * x).sin();
    cos2pi, 0.0, 1.0, |x| (TAU * x).cos();
    tanpi, 0.0, 0.49, |x| (PI * x).tan();
    exp2, 0.0, 10.0, |x| x.exp2();
    exp, 0.0, 10.0, |x| x.exp();
    exp2m1, 0.0, 2.0, |x| (LN_2 * x).exp_m1();
    db_to_gain, -48.0, 72.0, |x| 10.0_f64.powf(x / 20.0);
    log2, 2.0, 1.99, |x| x.log2();
    log2p1, 1.0, 1.5, |x| x.ln_1p() * LOG2_E;
    gain_to_db, 1.0, 0.99, |x| 20.0 * x.log10();
    tanh, 0.0, 4.0, |x| x.tanh();
    ln_cosh, 0.0, 4.0, |x| x.cosh().ln();
};

/// Writes the numbers of a block, by the vectors in which the compiler takes a loop, as whoever computes numbers does: a copy
/// by the system's library may write by others on every processor, and how a kernel reads what was just written depends on
/// that.
fn write(numbers: &[f64], to: &mut [f64]) {
    let factor = black_box(1.0);
    for (to, x) in to.iter_mut().zip(numbers) {
        *to = factor * x;
    }
}

/// The elementary functions of signals (`mutos_math`) of the numbers of a block: of all in one call, written just before, as
/// it works in place, at each level; one by one; and one by one by the system's libm.
fn functions(parts: &mut Collection<'_>, block: usize) -> Result<(), String> {
    for function in &FUNCTIONS {
        let arguments: Vec<f64> = noise(block, 31)
            .iter()
            .map(|x| function.spread.mul_add(*x, function.middle))
            .collect();
        let slice = function.slice;
        parts.add_at_each_level(&format!("math {}", function.name), "value", block, |level, at| {
            let input = at.buffer(&arguments, 0);
            let mut values = at.room(0.0, block, 1);
            Ok(Box::new(move || {
                write(black_box(input.slice()), values.slice_mut());
                slice(level, black_box(values.slice_mut()));
            }))
        })?;
        for (loops, how) in [
            (function.one_by_one, "one by one"),
            (function.by_libm, "one by one by libm"),
        ] {
            parts.add(format!("math {} {how}", function.name), "value", block, |at| {
                let input = at.buffer(&arguments, 0);
                let mut values = at.room(0.0, block, 1);
                Ok(Box::new(move || loops(input.slice(), values.slice_mut())))
            })?;
        }
    }
    parts.add_at_each_level("math sin_cos_2pi", "value", block, |level, at| {
        let input = at.buffer(&noise(block, 31), 0);
        let [mut sines, mut cosines] = [at.room(0.0, block, 1), at.room(0.0, block, 2)];
        Ok(Box::new(move || {
            slices::sin_cos_2pi(
                level,
                black_box(input.slice()),
                black_box(sines.slice_mut()),
                black_box(cosines.slice_mut()),
            );
        }))
    })
}

/// The sum of n inputs of a block by the binary tree of fixed shape.
fn sums(parts: &mut Collection<'_>, block: usize) -> Result<(), String> {
    for n in [2_usize, 4, 8, 16, 32, 64, 128] {
        parts.add(format!("sum {n} inputs"), "output sample", block, |at| {
            let inputs: Vec<Buffer<f64>> = (0..n)
                .map(|index| at.buffer(&noise(block, 100 + u64::try_from(index).unwrap_or(0)), index + 1))
                .collect();
            let mut output = at.room(0.0, block, 0);
            Ok(Box::new(move || {
                let views: Vec<&[f64]> = inputs.iter().map(Buffer::slice).collect();
                tree_sum(black_box(&views), black_box(output.slice_mut()));
            }))
        })?;
    }
    Ok(())
}

/// The discrete Fourier transforms: of powers of 2, of lengths with the factors 3, 5 and 7, one of
/// them odd, and of primes, which Bluestein's algorithm takes. The complex one works in place, so
/// that each call copies its input first.
fn transforms(parts: &mut Collection<'_>) -> Result<(), String> {
    for n in [
        64_usize, 256, 1024, 4096, 16_384, 65_536, 480, 1000, 441, 44_100, 1009, 4093,
    ] {
        parts.add_at_each_level(&format!("fft complex {n}"), "sample", n, |level, at| {
            let plan = ComplexFft::new(n).map_err(text)?.at(level);
            let input = [at.buffer(&noise(n, 7), 0), at.buffer(&noise(n, 8), 1)];
            let [mut re, mut im] = [at.room(0.0, n, 2), at.room(0.0, n, 3)];
            let mut scratch = at.room(0.0, plan.scratch_length(), 4);
            Ok(Box::new(move || {
                re.slice_mut().copy_from_slice(black_box(input[0].slice()));
                im.slice_mut().copy_from_slice(black_box(input[1].slice()));
                plan.forward(
                    black_box(re.slice_mut()),
                    black_box(im.slice_mut()),
                    scratch.slice_mut(),
                );
            }))
        })?;
        parts.add_at_each_level(&format!("fft real {n}"), "sample", n, |level, at| {
            let plan = RealFft::new(n).map_err(text)?.at(level);
            let input = at.buffer(&noise(n, 11), 0);
            let [mut re, mut im] = [at.room(0.0, plan.bins(), 1), at.room(0.0, plan.bins(), 2)];
            let mut scratch = at.room(0.0, plan.scratch_length(), 3);
            Ok(Box::new(move || {
                plan.forward(
                    black_box(input.slice()),
                    black_box(re.slice_mut()),
                    black_box(im.slice_mut()),
                    scratch.slice_mut(),
                );
            }))
        })?;
        parts.add_at_each_level(&format!("fft real inverse {n}"), "sample", n, |level, at| {
            let plan = RealFft::new(n).map_err(text)?.at(level);
            let [re, im] = [
                at.buffer(&noise(plan.bins(), 13), 0),
                at.buffer(&noise(plan.bins(), 14), 1),
            ];
            let mut output = at.room(0.0, n, 2);
            let mut scratch = at.room(0.0, plan.scratch_length(), 3);
            Ok(Box::new(move || {
                plan.inverse(
                    black_box(re.slice()),
                    black_box(im.slice()),
                    black_box(output.slice_mut()),
                    scratch.slice_mut(),
                );
            }))
        })?;
    }
    Ok(())
}

/// The stages of resampling, each of 120 dB: the edge beside the base rate, which passes up to 0.49 cycles per sample of it;
/// and the halfbands above that, which pass the whole band of the base rate, by 2, 4 and 8.
fn halfbands(parts: &mut Collection<'_>, block: usize) -> Result<(), String> {
    let of = |kind, passband| halfband::Specification {
        kind,
        passband,
        attenuation: 120.0,
    };
    let above = |kind, stages: usize| {
        [0.125, 0.0625, 0.03125][..stages]
            .iter()
            .map(move |&passband| of(kind, passband))
    };
    let mut cases = vec![("edge".to_owned(), Kind::Edge, vec![of(Kind::Edge, 0.245)])];
    for (kind, name) in [(Kind::Windowed, "windowed"), (Kind::Elliptic, "elliptic")] {
        cases.extend((1..=3).map(|stages| (format!("halfband {name}"), kind, above(kind, stages).collect())));
    }
    for (name, kind, specifications) in cases {
        let stages = u32::try_from(specifications.len()).map_err(text)?;
        let factor = 1_usize << stages;
        // Halfbands by themselves are for the half of the lowest rate's band that they pass, that of the base rate of the edge.
        let band = if kind == Kind::Edge { 0.5 } else { 0.25 };
        let plan = |level| {
            let plan = halfband::Plan::within(band, &specifications).map_err(text)?;
            plan.at(level).map_err(text)
        };
        parts.add_at_each_level(
            &format!("{name} decimate by {factor}"),
            "input sample",
            block,
            |level, at| {
                let plan = plan(level)?;
                let mut decimator = Decimator::new(&plan).map_err(text)?;
                let input = at.buffer(&noise(block, 17), 0);
                let mut output = at.room(0.0, block + 1, 1);
                Ok(Box::new(move || {
                    decimator.run(&plan, black_box(input.slice()), black_box(output.slice_mut()), FLUSH);
                }))
            },
        )?;
        parts.add_at_each_level(
            &format!("{name} interpolate by {factor}"),
            "input sample",
            block,
            |level, at| {
                let plan = plan(level)?;
                let mut interpolator = Interpolator::new(&plan).map_err(text)?;
                let input = at.buffer(&noise(block, 19), 0);
                let mut output = at.room(0.0, block * factor, 1);
                Ok(Box::new(move || {
                    interpolator.run(&plan, black_box(input.slice()), black_box(output.slice_mut()), FLUSH);
                }))
            },
        )?;
        if kind == Kind::Elliptic {
            resampled::<2>(parts, block, stages, plan)?;
            resampled::<4>(parts, block, stages, plan)?;
        }
    }
    Ok(())
}

/// N signals through one plan of elliptic halfbands, side by side.
fn resampled<const N: usize>(
    parts: &mut Collection<'_>,
    block: usize,
    stages: u32,
    plan: impl Fn(Level) -> Result<halfband::Plan, String> + Copy,
) -> Result<(), String> {
    let factor = 1_usize << stages;
    let inputs = |at: Places, seed: u64| -> [Buffer<f64>; N] {
        core::array::from_fn(|w| at.buffer(&noise(block, seed + 100 * u64::try_from(w).unwrap_or(0)), 2 * w))
    };
    let unit = "input sample of a signal";
    let name = format!("halfband elliptic decimate by {factor}, {N} signals");
    parts.add_at_each_level(&name, unit, block * N, |level, at| {
        let plan = plan(level)?;
        let decimators = (0..N).map(|_| Decimator::new(&plan).map_err(text));
        let mut decimators = decimators.collect::<Result<Vec<_>, _>>()?;
        let inputs = inputs(at, 17);
        let mut outputs: [Buffer<f64>; N] = core::array::from_fn(|w| at.room(0.0, block + 1, 2 * w + 1));
        Ok(Box::new(move || {
            let inputs = inputs.each_ref().map(Buffer::slice);
            let mut outputs = outputs.each_mut().map(Buffer::slice_mut);
            Decimator::run_all(
                &mut decimators,
                &plan,
                black_box(&inputs),
                black_box(&mut outputs),
                FLUSH,
            );
        }))
    })?;
    let name = format!("halfband elliptic interpolate by {factor}, {N} signals");
    parts.add_at_each_level(&name, unit, block * N, |level, at| {
        let plan = plan(level)?;
        let interpolators = (0..N).map(|_| Interpolator::new(&plan).map_err(text));
        let mut interpolators = interpolators.collect::<Result<Vec<_>, _>>()?;
        let inputs = inputs(at, 19);
        let mut outputs: [Buffer<f64>; N] = core::array::from_fn(|w| at.room(0.0, block * factor, 2 * w + 1));
        Ok(Box::new(move || {
            let inputs = inputs.each_ref().map(Buffer::slice);
            let mut outputs = outputs.each_mut().map(Buffer::slice_mut);
            Interpolator::run_all(
                &mut interpolators,
                &plan,
                black_box(&inputs),
                black_box(&mut outputs),
                FLUSH,
            );
        }))
    })
}

/// Cascades of sections in each structure: Butterworth's lowpasses at a tenth of the rate.
fn filters(parts: &mut Collection<'_>, block: usize) -> Result<(), String> {
    for (structure, name) in [
        (Structure::DirectI, "direct form I"),
        (Structure::TransposedII, "transposed direct form II"),
        (Structure::StateVariable, "state variable"),
    ] {
        for count in [1_u32, 2, 4, 8] {
            parts.add_at_each_level(&format!("iir {name} {count} sections"), "sample", block, |level, at| {
                let prototype = butterworth(2 * count).map_err(text)?;
                let sections = sections(&prototype, Band::Lowpass { edge: 0.1 }).map_err(text)?;
                let plan = iir::Plan::new(&sections, structure).map_err(text)?;
                let plan = plan.at(level).map_err(text)?;
                let mut filter = Filter::new(&plan).map_err(text)?;
                let input = at.buffer(&noise(block, 23), 0);
                let mut output = at.room(0.0, block, 1);
                Ok(Box::new(move || {
                    filter.run(&plan, black_box(input.slice()), black_box(output.slice_mut()), FLUSH);
                }))
            })?;
            several::<2>(parts, block, structure, name, count)?;
            several::<4>(parts, block, structure, name, count)?;
        }
    }
    Ok(())
}

/// N signals through one plan of `count` sections, side by side.
fn several<const N: usize>(
    parts: &mut Collection<'_>,
    block: usize,
    structure: Structure,
    name: &str,
    count: u32,
) -> Result<(), String> {
    let name = format!("iir {name} {count} sections, {N} signals");
    parts.add_at_each_level(&name, "sample of a signal", block * N, |level, at| {
        let prototype = butterworth(2 * count).map_err(text)?;
        let sections = sections(&prototype, Band::Lowpass { edge: 0.1 }).map_err(text)?;
        let plan = iir::Plan::new(&sections, structure).map_err(text)?;
        let plan = plan.at(level).map_err(text)?;
        let filters = (0..N).map(|_| Filter::new(&plan).map_err(text));
        let mut filters = filters.collect::<Result<Vec<_>, _>>()?;
        let inputs: [Buffer<f64>; N] =
            core::array::from_fn(|w| at.buffer(&noise(block, 23 + u64::try_from(w).unwrap_or(0)), 2 * w));
        let mut outputs: [Buffer<f64>; N] = core::array::from_fn(|w| at.room(0.0, block, 2 * w + 1));
        Ok(Box::new(move || {
            let inputs = inputs.each_ref().map(Buffer::slice);
            let mut outputs = outputs.each_mut().map(Buffer::slice_mut);
            Filter::run_all(&mut filters, &plan, black_box(&inputs), black_box(&mut outputs), FLUSH);
        }))
    })
}

/// Parts in turn, a block at a time, as one thread of a graph of nodes runs them, at one level: two signals through eight
/// sections of a filter, up by 2 and down again by an edge, and each convolved with a partition of a response of
/// 2·block numbers through the real transform. Where a processor's clock falls for vectors of 512 bits, the clock falls for
/// all of them, so that it tells whether what one part gains by such vectors the others lose.
fn chain(parts: &mut Collection<'_>, block: usize) -> Result<(), String> {
    let name = "chain of a filter, oversampling and a convolution, 2 signals";
    parts.add_at_each_level(name, "sample of a signal", 2 * block, |level, at| {
        let prototype = butterworth(16).map_err(text)?;
        let sections = sections(&prototype, Band::Lowpass { edge: 0.1 }).map_err(text)?;
        let filter = iir::Plan::new(&sections, Structure::TransposedII).map_err(text)?;
        let filter = filter.at(level).map_err(text)?;
        let filters = (0..2).map(|_| Filter::new(&filter).map_err(text));
        let mut filters = filters.collect::<Result<Vec<_>, _>>()?;
        let edge = halfband::Specification {
            kind: Kind::Edge,
            passband: 0.2,
            attenuation: 120.0,
        };
        let halfbands = halfband::Plan::new(&[edge]).map_err(text)?.at(level).map_err(text)?;
        let ups = (0..2).map(|_| Interpolator::new(&halfbands).map_err(text));
        let mut ups = ups.collect::<Result<Vec<_>, _>>()?;
        let downs = (0..2).map(|_| Decimator::new(&halfbands).map_err(text));
        let mut downs = downs.collect::<Result<Vec<_>, _>>()?;
        let transform = RealFft::new(2 * block).map_err(text)?.at(level);
        let bins = transform.bins();
        // A partition of the response's spectrum for each signal.
        let responses = [at.buffer(&noise(bins, 41), 0), at.buffer(&noise(bins, 43), 1)];
        let inputs = [at.buffer(&noise(block, 23), 2), at.buffer(&noise(block, 29), 3)];
        let mut filtered = [at.room(0.0, block, 4), at.room(0.0, block, 5)];
        let mut up = [at.room(0.0, 2 * block, 6), at.room(0.0, 2 * block, 7)];
        let mut down = [at.room(0.0, block + 1, 8), at.room(0.0, block + 1, 9)];
        let mut padded = at.room(0.0, 2 * block, 10);
        let [mut re, mut im] = [at.room(0.0, bins, 11), at.room(0.0, bins, 12)];
        let mut scratch = at.room(0.0, transform.scratch_length(), 13);
        let mut convolved = at.room(0.0, 2 * block, 14);
        Ok(Box::new(move || {
            let from = inputs.each_ref().map(Buffer::slice);
            let mut to = filtered.each_mut().map(Buffer::slice_mut);
            Filter::run_all(&mut filters, &filter, black_box(&from), &mut to, FLUSH);
            let from = filtered.each_ref().map(Buffer::slice);
            let mut to = up.each_mut().map(Buffer::slice_mut);
            Interpolator::run_all(&mut ups, &halfbands, &from, &mut to, FLUSH);
            let from = up.each_ref().map(Buffer::slice);
            let mut to = down.each_mut().map(Buffer::slice_mut);
            Decimator::run_all(&mut downs, &halfbands, &from, &mut to, FLUSH);
            for (signal, response) in down.iter().zip(&responses) {
                let input = padded.slice_mut();
                input[..block].copy_from_slice(&signal.slice()[..block]);
                input[block..].fill(0.0);
                transform.forward(input, re.slice_mut(), im.slice_mut(), scratch.slice_mut());
                for ((re, im), &gain) in re.slice_mut().iter_mut().zip(im.slice_mut()).zip(response.slice()) {
                    (*re, *im) = (*re * gain, *im * gain);
                }
                transform.inverse(re.slice(), im.slice(), convolved.slice_mut(), scratch.slice_mut());
            }
            black_box(convolved.slice());
        }))
    })
}

/// The profile that this program was built with, from the name of its directory: `target/dist`
/// where cargo built it with the dist profile. `None` where the program lies elsewhere than in one
/// of cargo's directories, which a file CACHEDIR.TAG beside the profiles' own marks, as a copy does.
fn profile() -> Option<String> {
    let program = std::env::current_exe().ok()?;
    let directory = program.parent()?;
    let directory = if directory.file_name()? == "deps" {
        directory.parent()?
    } else {
        directory
    };
    let built = directory.parent()?.join("CACHEDIR.TAG").exists();
    directory.file_name()?.to_str().filter(|_| built).map(str::to_owned)
}

/// Times the parts, prints the table on standard output and writes the JSON where it was asked for.
pub fn bench(options: &Options) -> Result<(), String> {
    let mut parts: Vec<Part> = parts(options)?;
    if parts.is_empty() {
        return Err(format!("no part's name contains {:?}", options.filter));
    }
    let profile = profile();
    println!(
        "{} {}, {}, {} times of at least {} ms each, at {} places in turn, blocks of {}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        profile
            .as_ref()
            .map_or("a profile unknown".to_owned(), |name| format!("the {name} profile")),
        options.samples,
        options.least.as_secs_f64() * 1e3,
        options.places,
        options.block,
    );
    if cfg!(debug_assertions) {
        eprintln!("note: a build with debug assertions, not one to decide by: build with --profile dist");
    }
    let width = parts.iter().map(|part| part.name.chars().count()).max().unwrap_or(0);
    println!(
        "{:width$}  {:8}  {:>10}  {:>10}  {:>10}  per",
        "ns", "level", "median", "quartile 1", "quartile 3"
    );
    let (measurements, references) = time(&mut parts, options);
    for m in &measurements {
        println!(
            "{:width$}  {:8}  {:>10.3}  {:>10.3}  {:>10.3}  {}",
            m.name,
            m.level.map_or("-", Level::name),
            m.median,
            m.lower,
            m.upper,
            m.unit
        );
    }
    let reference = [0.5, 0.25, 0.75].map(|p| quantile(&references, p));
    println!(
        "reference loop: {:.2} µs, quartiles {:.2} and {:.2}; runs whose loops took as long compare",
        reference[0], reference[1], reference[2]
    );
    let (fast, slow) = (quantile(&references, 0.1), quantile(&references, 0.9));
    if slow > UNSTEADY * fast {
        eprintln!(
            "note: the reference loop took from {fast:.2} to {slow:.2} µs over the run: the processor's speed changed, or \
             something else ran on its core; time again when the machine is idle"
        );
    }
    if let Some(path) = &options.json {
        write_json(path, options, profile.as_deref(), reference, &measurements)?;
        println!("written to {}", path.display());
    }
    Ok(())
}

/// Writes the results as JSON.
fn write_json(
    path: &Path,
    options: &Options,
    profile: Option<&str>,
    reference: [f64; 3],
    measurements: &[Measurement],
) -> Result<(), String> {
    let mut text = String::new();
    // Writing into a string does not fail.
    let _ = write!(
        text,
        "{{\n  \"os\": {},\n  \"arch\": {},\n  \"profile\": {},\n  \"samples\": {},\n  \"milliseconds\": {},\n  \"places\": {},\n  \"block\": {},\n  \"reference_microseconds\": {{\"median\": {}, \"lower\": {}, \"upper\": {}}},\n  \"measurements\": [",
        json_string(std::env::consts::OS),
        json_string(std::env::consts::ARCH),
        profile.map_or("null".to_owned(), json_string),
        options.samples,
        json_number(options.least.as_secs_f64() * 1e3),
        options.places,
        options.block,
        json_number(reference[0]),
        json_number(reference[1]),
        json_number(reference[2]),
    );
    for (index, m) in measurements.iter().enumerate() {
        let _ = write!(
            text,
            "{}\n    {{\"name\": {}, \"level\": {}, \"unit\": {}, \"median\": {}, \"lower\": {}, \"upper\": {}}}",
            if index == 0 { "" } else { "," },
            json_string(&m.name),
            m.level.map_or("null".to_owned(), |level| json_string(level.name())),
            json_string(m.unit),
            json_number(m.median),
            json_number(m.lower),
            json_number(m.upper),
        );
    }
    text.push_str("\n  ]\n}\n");
    std::fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

/// A string as JSON.
fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A number as JSON: its shortest decimal that reads back as it, `null` where it is not finite,
/// which JSON cannot hold.
fn json_number(value: f64) -> String {
    if value.is_finite() {
        format!("{value:?}")
    } else {
        "null".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Collection, LINE, LINES, Options, PAGE, Part, Places, SPREAD, at_each_place_of_the_stack, count, json_number,
        json_string, options, order, quantile, time,
    };
    use mutos_kernels::level::Level;
    use std::cell::RefCell;
    use std::hint::black_box;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::time::Duration;

    fn read(arguments: &[&str]) -> Result<Option<Options>, String> {
        options(&arguments.iter().map(|&a| a.to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn the_parts_of_each_level_run_together() {
        let levels: Vec<Level> = Level::available().collect();
        let part = |name: &str, level| Part {
            name: name.to_owned(),
            level,
            unit: "call",
            units: 1,
            runs: vec![Box::new(|| ())],
        };
        // As they are added: each part at each level asked, in turn, and parts without kernels between them.
        let mut parts = vec![part("sum", None)];
        for name in ["a", "b"] {
            parts.extend(levels.iter().map(|&level| part(name, Some(level))));
            parts.push(part("between", None));
        }
        let ran: Vec<(&str, Option<Level>)> = order(&parts, &levels)
            .into_iter()
            .map(|k| (parts[k].name.as_str(), parts[k].level))
            .collect();
        let mut expected = vec![("sum", None), ("between", None), ("between", None)];
        for &level in &levels {
            expected.extend([("a", Some(level)), ("b", Some(level))]);
        }
        assert_eq!(ran, expected);
    }

    #[test]
    fn the_runs_of_a_part_take_the_places_where_it_was_made_in_turn() {
        let options = Options {
            samples: 7,
            least: Duration::ZERO,
            settle: Duration::ZERO,
            places: 3,
            ..Options::default()
        };
        let mut parts = Collection {
            filter: "",
            levels: &[],
            places: options.places,
            parts: Vec::new(),
        };
        let taken = Rc::new(RefCell::new(Vec::new()));
        parts
            .add("part".to_owned(), "call", 1, |at| {
                let taken = Rc::clone(&taken);
                Ok(Box::new(move || taken.borrow_mut().push(at.first)))
            })
            .expect("a part");
        let (measurements, references) = time(&mut parts.parts, &options);
        assert_eq!((measurements.len(), references.len()), (1, 7));
        // First the calls that find how many take the least time, of the first place alone; and then for each run a call that is
        // not timed and those that are.
        let taken = taken.borrow();
        let timed = &taken[taken.len() - 14..];
        let expected: Vec<usize> = [0, 21, 42, 0, 21, 42, 0]
            .iter()
            .flat_map(|&line| [line, line])
            .collect();
        assert_eq!(timed, expected);
        assert!(taken[..taken.len() - 14].iter().all(|&line| line == 0));
    }

    #[test]
    fn the_stack_takes_every_place_within_a_line() {
        let mut places = [0; 4];
        for (turn, place) in places.iter_mut().enumerate() {
            at_each_place_of_the_stack(turn, &mut || {
                let here = 0_u128;
                *place = std::ptr::from_ref(black_box(&here)).addr() % LINE;
            });
        }
        places.sort_unstable();
        assert_eq!(places.map(|place| place - places[0]), [0, 16, 32, 48]);
    }

    #[test]
    fn the_options_are_read() {
        assert_eq!(read(&[]), Ok(Some(Options::default())));
        assert_eq!(read(&["--filter", "sum", "--help"]), Ok(None));
        let given = read(&[
            "--filter",
            "iir",
            "--samples",
            "5",
            "--time",
            "0.5",
            "--settle",
            "2.5",
            "--places",
            "3",
            "--block",
            "64",
            "--level",
            "portable",
            "--json",
            "a.json",
        ]);
        assert_eq!(
            given,
            Ok(Some(Options {
                filter: "iir".to_owned(),
                samples: 5,
                least: Duration::from_micros(500),
                settle: Duration::from_micros(2500),
                places: 3,
                block: 64,
                levels: vec![Level::PORTABLE],
                json: Some(PathBuf::from("a.json")),
            }))
        );
        let all = read(&["--level", "all"]).expect("the levels").expect("options");
        assert_eq!(all.levels, Level::available().collect::<Vec<_>>());
        let names: Vec<&str> = all.levels.iter().map(|level| level.name()).collect();
        assert_eq!(read(&["--level", &names.join(",")]), Ok(Some(all)));
        for wrong in [
            &["--samples", "0"][..],
            &["--samples", "x"],
            &["--samples"],
            &["--time", "-1"],
            &["--time", "nan"],
            &["--settle", "-1"],
            &["--settle"],
            &["--places", "0"],
            &["--places"],
            &["--block", "0"],
            &["--level", "mmx"],
            &["--level", ""],
            &["--level"],
            &["--fast"],
        ] {
            assert!(read(wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn quantiles_lie_between_the_nearest_times() {
        let times = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(
            [0.0, 0.25, 0.5, 0.75, 1.0].map(|p| quantile(&times, p)),
            [1.0, 2.0, 3.0, 4.0, 5.0]
        );
        assert_eq!(quantile(&[1.0, 2.0], 0.25), 1.25);
        assert_eq!(quantile(&[7.0], 0.75), 7.0);
        assert_eq!(count(usize::MAX), 18_446_744_073_709_551_616.0);
        assert_eq!(count(6_000_000_001), 6_000_000_001.0);
    }

    #[test]
    fn buffers_start_at_their_lines_within_a_page() {
        for (time, times, place, line) in [
            (0, 1, 0, 0),
            (0, 1, 1, 13),
            (0, 8, 5, 1),
            (1, 8, 0, 8),
            (7, 8, 4, 44),
            (2, 3, 1, 55),
            (99, 100, 0, 63),
        ] {
            let at = Places::of(time, times);
            let mut numbers = at.room(1.5_f64, 100, place);
            assert_eq!(numbers.slice().as_ptr().addr() % PAGE, LINE * line);
            assert_eq!(numbers.slice(), [1.5; 100]);
            numbers.slice_mut()[99] = 2.0;
            assert_eq!(numbers.slice()[99].to_bits(), 2.0_f64.to_bits());
            let copied = at.buffer(&[1.0, 2.0, 3.0], place);
            assert_eq!(copied.slice().as_ptr().addr() % PAGE, LINE * line);
            assert_eq!(copied.slice(), [1.0, 2.0, 3.0]);
        }
        // Whichever two of the first five, and whichever way round the page.
        for (one, other) in (0..5).flat_map(|one| (0..one).map(move |other| (one, other))) {
            let apart = (SPREAD * one % LINES).abs_diff(SPREAD * other % LINES);
            assert!(apart.min(LINES - apart) >= 12, "places {one} and {other}");
        }
    }

    #[test]
    fn json_escapes_and_keeps_numbers() {
        assert_eq!(json_string("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
        assert_eq!(json_number(0.1), "0.1");
        assert_eq!(json_number(f64::NAN), "null");
    }
}
