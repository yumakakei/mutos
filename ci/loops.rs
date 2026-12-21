// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! Times loops in assembler for x86-64 under Linux, in cycles a step: what an instruction or a form of a
//! kernel takes on a processor, before a kernel is written with it. `ci/measure.sh loops` builds it with
//! a file of loops (ci/loops.s says how one is written), and it takes the place of `mutos-tools bench`
//! in `ci/measure.sh run`, whose options it takes and whose JSON it writes.
//!
//! A cycle is what a chain of multiplications takes, timed right after each loop: some processors run
//! slower for as long as they work on wide vectors, and a little longer. The chain is also timed at the
//! beginning of each round, when nothing wide has run for a while, and beside the cycles stands how
//! many times as long one takes after the loop.

use std::arch::global_asm;
use std::ffi::{CStr, c_char};
use std::fmt::Write as _;
use std::time::Instant;

global_asm!(include_str!("loops.s"), include_str!(env!("LOOPS")), options(raw));

/// A loop as the table has it, which the macro of its beginning writes.
#[repr(C)]
struct Loop {
    name: *const c_char,
    needs: *const c_char,
    run: unsafe extern "sysv64" fn(memory: *mut Memory, passes: usize),
    steps: usize,
}

unsafe extern "C" {
    #[link_name = "__start_loops"]
    static START: Loop;
    #[link_name = "__stop_loops"]
    static STOP: Loop;
}

/// What the loops read and write: 4 KB of their own, 4 KB of coefficients, and the inputs and the outputs of four
/// signals.
#[repr(C, align(4096))]
struct Memory([f64; 4096]);

impl Memory {
    /// Coefficients of 0.2, by which each recursion of second order is stable, and noise for the rest.
    fn new() -> Box<Self> {
        let mut memory = Box::new(Self([0.2; 4096]));
        let mut state = 1_u64;
        for number in &mut memory.0[1024..] {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            *number = f64::from((state >> 32) as u32) / f64::from(u32::MAX) * 2.0 - 1.0;
        }
        memory
    }
}

impl Loop {
    fn name(&self) -> &str {
        // SAFETY: the macro wrote a string there that ends in a zero.
        unsafe { CStr::from_ptr(self.name) }.to_str().unwrap_or("?")
    }

    /// Whether this processor has the level that the loop needs.
    fn has_its_level(&self) -> bool {
        // SAFETY: the macro wrote a string there that ends in a zero.
        match unsafe { CStr::from_ptr(self.needs) }.to_bytes() {
            b"avx2" => is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma"),
            b"avx512" => {
                is_x86_feature_detected!("avx512f")
                    && is_x86_feature_detected!("avx512bw")
                    && is_x86_feature_detected!("avx512cd")
                    && is_x86_feature_detected!("avx512dq")
                    && is_x86_feature_detected!("avx512vl")
            }
            _ => false,
        }
    }

    /// How many steps so many passes make.
    fn steps(&self, passes: usize) -> f64 {
        (256 / self.steps * self.steps * passes) as f64
    }

    /// The nanoseconds that so many passes take.
    fn time(&self, memory: &mut Memory, passes: usize) -> f64 {
        let start = Instant::now();
        // SAFETY: a loop of a level that this processor has, as the callers see to, which keeps to the memory.
        unsafe { (self.run)(memory, passes) };
        start.elapsed().as_secs_f64() * 1e9
    }

    /// The fewest passes, of a power of two, that take this many nanoseconds.
    fn passes(&self, memory: &mut Memory, least: f64) -> usize {
        let mut passes = 1;
        while self.time(memory, passes) < least {
            passes *= 2;
        }
        passes
    }
}

/// The times of one loop: cycles a step, and how many times as long a cycle took after it as at the beginning, a
/// number a round.
struct Times {
    cycles: Vec<f64>,
    clock: Vec<f64>,
}

/// The quantile of these numbers, between two of them where it lies there.
fn quantile(numbers: &mut [f64], p: f64) -> f64 {
    numbers.sort_unstable_by(f64::total_cmp);
    let at = p * (numbers.len() - 1) as f64;
    let (below, above) = (numbers[at.floor() as usize], numbers[at.ceil() as usize]);
    below + (above - below) * at.fract()
}

fn main() -> Result<(), String> {
    let (mut filter, mut json, mut rounds) = (String::new(), None, 15);
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().ok_or(format!("{argument} takes a value"));
        match argument.as_str() {
            "bench" => {}
            "--filter" => filter = value()?,
            "--json" => json = Some(value()?),
            "--samples" => rounds = value()?.parse().map_err(|_| "--samples takes a number")?,
            // Those that the loops have no use for.
            "--level" | "--block" | "--time" => drop(value()?),
            _ => return Err(format!("unknown option {argument}")),
        }
    }
    let (start, stop) = (&raw const START, &raw const STOP);
    // SAFETY: the linker sets the two at the bounds of the section that holds the table.
    let count = unsafe { stop.offset_from_unsigned(start) };
    // SAFETY: the table holds so many loops, which nothing writes to.
    let table = unsafe { std::slice::from_raw_parts(start, count) };
    let clock = &table[0];
    let loops: Vec<&Loop> = table[1..]
        .iter()
        .filter(|one| one.name().contains(&filter) && one.has_its_level())
        .collect();
    let mut memory = Memory::new();
    let ticks = clock.passes(&mut memory, 5e4);
    let passes: Vec<usize> = loops.iter().map(|one| one.passes(&mut memory, 5e5)).collect();
    let mut times: Vec<Times> = loops
        .iter()
        .map(|_| Times {
            cycles: Vec::new(),
            clock: Vec::new(),
        })
        .collect();
    let mut cycle = Vec::new();
    for _ in 0..rounds {
        // Two milliseconds without vectors, after which a processor that ran slower for them is as fast as before.
        clock.time(&mut memory, 40 * ticks);
        let nanoseconds = clock.time(&mut memory, 10 * ticks) / clock.steps(10 * ticks);
        cycle.push(nanoseconds);
        for ((one, &passes), times) in loops.iter().zip(&passes).zip(&mut times) {
            *memory = *Memory::new();
            one.time(&mut memory, passes / 4 + 1);
            let taken = one.time(&mut memory, passes) / one.steps(passes);
            let after = clock.time(&mut memory, ticks) / clock.steps(ticks);
            times.cycles.push(taken / after);
            times.clock.push(after / nanoseconds);
        }
    }
    let width = loops.iter().map(|one| one.name().chars().count()).max().unwrap_or(0);
    println!(
        "{:width$}  {:>8}  {:>10}  {:>6}",
        "cycles a step", "median", "quartiles", "clock"
    );
    let mut measurements = String::new();
    for (index, (one, times)) in loops.iter().zip(&mut times).enumerate() {
        let [median, lower, upper] = [0.5, 0.25, 0.75].map(|p| quantile(&mut times.cycles, p));
        let after = quantile(&mut times.clock, 0.5);
        println!(
            "{:width$}  {median:8.3}  {lower:.2}-{upper:.2}  {after:6.3}",
            one.name()
        );
        let comma = if index == 0 { "" } else { "," };
        let _ = write!(
            measurements,
            "{comma}\n    {{\"name\": {:?}, \"level\": null, \"unit\": \"step\", \"median\": {median}, \"lower\": {lower}, \
             \"upper\": {upper}, \"clock\": {after}}}",
            one.name()
        );
    }
    let gigahertz = 1.0 / quantile(&mut cycle, 0.5);
    println!("{gigahertz:.2} GHz");
    if let Some(path) = json {
        let text = format!(
            "{{\n  \"time\": \"cycles\",\n  \"gigahertz\": {gigahertz},\n  \"measurements\": [{measurements}\n  ]\n}}\n"
        );
        std::fs::write(&path, text).map_err(|error| format!("{path}: {error}"))?;
    }
    Ok(())
}
