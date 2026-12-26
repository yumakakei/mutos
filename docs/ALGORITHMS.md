<!--
SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
SPDX-License-Identifier: AGPL-3.0-or-later

This file is part of MUTOS. The SPDX lines name its copyright holder and its license, in the machine-readable form of the REUSE specification: the GNU Affero General Public License, version 3 or any later version (LICENSES/AGPL-3.0-or-later.txt).
-->

# The shared computational parts of MUTOS

English | [日本語](ALGORITHMS.ja.md)

This document designs the algorithms used across several nodes (transforms, convolution, sample-rate conversion, filters, optimization and so on), and gives the sources that they rest on. The nodes of [docs/NODES.md](NODES.md) are implemented as combinations of the parts set here.

It assumes every principle of [docs/DESIGN.md](DESIGN.md): principle 5 (no constant is hard-coded), the accuracy of DESIGN §6, and the rules of assembly of DESIGN §7 above all.

## 1. Policies

- **Sharing:** an algorithm used by several nodes is implemented in one place and shared. The same processing is not written again in different nodes.
- **Planning apart from execution:** the preparatory computations that parameters decide, such as the length of an FFT, the coefficients of a filter and the arrangement of the partitions of a convolution, are made as **plans**, off the audio thread (the preparation of NODES §1.1). The audio thread only executes plans, and does nothing for which memory has to be allocated (DESIGN §5). While a parameter moves, it computes the coefficients of every sample (§2.3). This follows FFTW's separation of planning and execution.
  - Where several nodes use the same plan (FFTs of the same length and the like), the compilation of the schedule makes them share one read-only plan. Plans are freed off the audio thread (DESIGN §5).
  - **A plan is a function of its parameters** and of the level of the instruction set (DESIGN §7.3) alone. Algorithms are never chosen by measuring execution time, as FFTW's measure mode does: the load on the machine would then decide what runs, and the tests would not know which algorithms to measure the error of.
  - Heavy plans (the design of a long FIR by optimization and the like) are made on worker threads. In playback in real time, the old plan sounds until the new plan is published. Export and prerendering wait for the plan before computing, and never compute with an old one.
- **Portable and optimized forms:** each part first has a form in portable Rust. A form in assembly is added only where a measurement shows it faster (DESIGN §7). The tests measure each form against the reference (below), and none against another form (DESIGN §6.1).
- **The division of the work:** how an input is divided into blocks, which signals run side by side and how the threads are timed change the rounding alone. The output lies within the part's bounds whatever they are (DESIGN §6.2).
- **What changes behaviour is a setting; the choice of implementation is the plan's:**
  - **What changes behaviour** (windows, the lengths and characteristics of filters, delay, the characteristics of phase, the delay that the partitions of a convolution make and so on) is a parameter that users can set (DESIGN principle 5).
  - **Choices of implementation that in theory do not change the result** (the radices of an FFT and the order of its factorization, SIMD paths, the division of loops and so on) are not settings of users: they change only the rounding of the last bits and the speed, not the meaning of the sound. The plan chooses them, from the parameters and the level of the instruction set.
  - For benchmarks and verification, developers have a means to override the choice of implementation (an environment variable and the like, after Keptone's `KEPTONE_ISA`), which is not saved in projects.
- Accuracy: computations inside are made in f64 (DESIGN §3.1).
- **Accuracy promised:** each part states the bound of its error in the worst case, for any order of its operations, derived from an analysis of its errors: those of rounding, and those of the method, such as what a finite filter leaves of its stopband (DESIGN §6.3).
  - The bound holds from 0 Hz to the Nyquist frequency at any sample rate. The tests measure every form of a part against a reference (DESIGN §6.1), with signals and designs at both ends of the band among the rest. The bounds are given with each part in §2.
  - The root mean square of the error over noise is given beside it, and tested. It is what independent roundings add up to, a model by which a form that loses digits without need is found, and no promise.
- **References:** for running sums, FFTs, IIR filters and halfband stages, the tests compute the same definitions again, exactly or in double-double arithmetic built on the error-free transformations of Dekker and Knuth: precise enough to measure binary64 against, with no files of data, and for inputs of any length. These references are held themselves to values that mpmath computes from the definitions alone (`scripts/twiddle_references.py`, `scripts/run_references.py`), by which a mistake that they shared with the code would show. Designs that involve transcendental functions (the poles of Bessel and elliptic filters, the Bessel function $`I_0`$ of the Kaiser window, the coefficients of elliptic halfbands and the like) are checked against values that mpmath computes at high precision, kept as the tests' data.
- **State:** a part with state can be reset, and its state can be taken as a snapshot and restored (NODES §1.1). The rules of `engine.flush_below` and `engine.nonfinite_state`, given to it as arguments, apply to its recursive states (NODES §1.4); the delay lines of FIR filters, which only hold past inputs, are left as they are.
- **No allocation in execution:** running a plan allocates nothing, which the tests check by counting the allocations of the thread that runs it.
- **Fuzzing:** every part is fuzzed over the whole space of its settings and over any signal, NaN, infinities, subnormal numbers, huge values, and lengths of 0 and extreme lengths included (DESIGN §13). It must not panic, a failed allocation must be an error, and its output must lie within its bounds however its input is divided.
- **Values that are not finite:** an output is not finite where a number that is not finite goes into it, an input or a state. Whether it is an infinity or a NaN is not promised, as this goes by the order of the operations.

## 2. The parts

The parts of §2.1, §2.3, §2.7 to §2.9 and §2.20 to §2.23 are in the code, and state the bounds of their errors here. The others are designs. Each gets its bounds in its section when it is made.

### 2.1 Resampling by powers of 2: multistage filters

- Conversion by a ratio that is a power of 2 is made by **filters in stages, each of which converts by 2**. Most oversampling is of this kind.
- **Stage 1, beside the base rate, is an edge:** a linear-phase FIR filter that stops everything from that rate's Nyquist frequency on.
  - It is the most costly stage. One of 1579 taps, which passes 98 % of the band and stops 120 dB, takes from 24 to 131 µs each way for 512 samples of the base rate on the processors measured (DESIGN §7.3). At 48 kHz, these last 10.7 ms.
- **The stages above it are halfbands,** which take half as many coefficients. FIR halfbands (linear phase) and IIR ones (low latency, light) can be chosen (principle 5).
  - The default is FIR for the reading of clips and for device output. Inside nodes, it is FIR where the sound itself is oversampled, and IIR for detection alone and for monitoring with low latency (NODES §1.3).
  - On every processor measured (DESIGN §7.3), a halfband of either form takes less than 4 µs for 512 samples, so that the phase and the delay decide, not the speed.

#### The stages

- A plan (`mutos_kernels::halfband`) of $`m`$ stages resamples by $`2^m`$. Stage $`\ell`$, from 1 beside the base rate $`f_{\mathrm{s}}`$ to $`m`$ beside the highest, runs between $`2^{\ell-1}f_{\mathrm{s}}`$ and $`2^{\ell}f_{\mathrm{s}}`$. Its passband $`p`$ is in cycles per sample of its higher rate. Each stage has a kind, a passband and an attenuation of its own, which a plan takes as they are or changed stage by stage.
- **What folds.** A decimating stage keeps every second sample, by which the upper half of its band folds onto the lower. An interpolating stage inserts a zero after each sample, which puts images of the lower half there.
- **The edge** passes $`[0, p_0/2]`$ for a passband of $`p_0`$ cycles per sample of the base rate, and stops $`[1/4, 1/2]`$, the whole of what folds.
- **A halfband** stops $`[1/2 - p, 1/2]`$, which folds onto its passband $`[0, p]`$. That of stage $`\ell`$ is the whole band of the base rate, $`p = 1/2^{\ell+1}`$. What folds beyond it is stopped by the stages below. The higher a stage, the wider its transition, and the fewer its coefficients (Crochiere and Rabiner 1976).
- **Why no halfband stands beside the base rate.** The responses of a windowed halfband at $`t`$ and at $`1/2 - t`$ sum to 1, and the powers of an elliptic one. At the Nyquist frequency the response is therefore $`1/2`$ or $`1/\sqrt{2}`$, whatever the attenuation of the stopband. In plans of halfbands alone, all that folds onto that frequency comes to 0.50 of its size with windowed ones and to 0.71 with elliptic ones.
- **A plan is for a band.** `Plan::new` makes one for the whole band of the base rate, and refuses stages that do not stop all that folds onto it. Halfbands alone serve where another filter stops what lies about the Nyquist frequency, as the polyphase stage of §2.11 does. `Plan::within` makes a plan of them for the part of the band that they pass, and its bounds hold for that part.
- **The transition band.** Only between $`p_0`$ and the Nyquist frequency does the response fall from 1 to 0. No filter of finite length can do without this band, and its width in hertz goes by the filter's length in seconds (DESIGN §6.3).

#### All that folds together

- Onto each frequency of the base band fold $`2^m - 1`$ others, and an interpolator leaves as many images of it. What counts is the sum of the magnitudes of the response at all of them. `Plan::aliasing` bounds this sum over the whole band, from 0 Hz to the Nyquist frequency, by

```math
\sum_{j=1}^{m}\left(\prod_{i \lt j} g_i\right)\delta_j\left(\prod_{i \gt j} r_i\right)
```

- Of the response of stage $`i`$, $`\delta_i`$ is the largest magnitude in $`[1/2 - 1/2^{i+1}, 1/2]`$, $`g_i`$ the largest one in $`[0, 1/4]`$, and $`r_i`$ the largest sum of the magnitudes at two frequencies half a turn apart. A frequency that folds is stopped by one stage $`j`$. The stages below take it for a part of the base band, and each of those above folds two such frequencies together.
- In a windowed stage, the bound below serves all three. In an elliptic one, $`g_i = 1`$ and $`r_i = \sqrt{2}`$, as no response is greater than 1 and the powers at two such frequencies sum to 1.
- **The attenuation that is asked of a plan is that of this sum.** `specifications` gives each stage as much more as the formula makes of stages alike, 10 to 13 dB for three stages. `Plan::passed` gives the least passband of all stages, and how far from 1 the response is there at most.
- Plans that pass 0.49 cycles per sample of the base rate, for 150 dB, with half lengths $`d`$ and orders $`N`$ from stage 1 on:

| Stages | Halfbands | Attenuation of each stage, dB | Half lengths and orders | Bound of all that folds, dB | Largest sum found, dB |
| --- | --- | --- | --- | --- | --- |
| 1 | none | 150.00 | $`d = 1005`$ | 150.3 | 150.5 |
| 2 | windowed | 156.20 | $`d = 1055, 23`$ | 151.0 | 156.5 |
| 2 | elliptic | 157.73 | $`d = 1073`$; $`N = 13`$ | 154.8 | 159.4 |
| 3 | windowed | 159.89 | $`d = 1081, 23, 15`$ | 150.4 | 155.3 |
| 3 | elliptic | 163.04 | $`d = 1103`$; $`N = 13, 9`$ | 154.0 | 163.2 |
| 4 | windowed | 162.56 | $`d = 1113, 23, 17, 13`$ | 152.2 | 156.2 |
| 4 | elliptic | 167.39 | $`d = 1147`$; $`N = 13, 9, 7`$ | 153.6 | 162.6 |

#### Kaiser-windowed stages

- They are of linear phase and have $`2d + 1`$ taps, $`d`$ odd: those of the ideal lowpass at $`t`$ cycles per sample, under a Kaiser window (Kaiser 1974). $`h_0 = 2t`$, $`h_{-n} = h_n`$, and

```math
h_n = \frac{\sin(2\pi nt)}{\pi n}\,\frac{I_0\left(\beta\sqrt{1 - (n/d)^2}\right)}{I_0(\beta)}
```

- An edge's $`t`$ lies in the middle of its transition, at $`(p + 1/4)/2`$. A halfband's is $`1/4`$, so that $`h_0 = 1/2`$ and $`h_n = 0`$ at every other even $`n`$.
- $`I_0`$ is its power series $`\sum_j q^j/(j!)^2`$, $`q = x^2/4`$ (DLMF 10.25.2), summed in double-double; a tap's $`q`$ is $`(\beta/(2d))^2(d - n)(d + n)`$, which never forms $`1 - (n/d)^2`$. As the terms' index averages less than $`x/2`$ (DLMF 10.37), each tap, rounded once, is within $`u\,(1 + 2^{-38})`$ of itself for every $`\beta`$ for which binary64 holds $`I_0(\beta)`$, up to about 713.99, $`u = 2^{-53}`$.
- Kaiser's estimates give $`\beta`$ and $`d`$ for a design attenuation. It starts at the attenuation $`A`$ asked, and rises by 1 dB at a time until the bound of the stopband, and in an edge that of the passband too, is at most $`10^{-A/20}`$, or its floor where that is larger. The floor is four times the bound's own rounding and what the taps' rounding can change of the response, over the bound's divisor: the least that the bound attests of the taps as they are. Raising the design attenuation raises $`\beta`$ with the length, which meets $`A`$ with fewer taps than lengthening at the $`\beta`$ of $`A`$.
- **The bound of a stopband** (Szegő's inequality, as Totik 2012 states it). The stopband reaches $`w`$ cycles per sample down from $`1/2`$: a halfband's $`w`$ is its $`p`$, and an edge's $`1/4`$. With $`\theta = \pi - \omega`$ it is $`\theta \in [0, 2\pi w]`$, where the response is $`\sum_k c_k\cos\,k\theta`$, $`c_0 = h_0`$ and $`c_k = 2(-1)^k h_k`$; $`\sin(\theta/2) = \sin(\psi/2)\,\sin\,\pi w`$ makes it a cosine polynomial $`\tilde{H}(\psi)`$ of degree $`d`$ on $`[0, \pi]`$, whose largest magnitude $`\delta`$ is the stopband's.
  - By Szegő's inequality $`\tilde{H}'^2 + d^2\tilde{H}^2 \le d^2\delta^2`$, so that $`\lvert\tilde{H}\rvert`$ is at least $`\delta\cos\,d\rho`$ within $`\rho \lt \pi/(2d)`$ of where it reaches $`\delta`$.
  - It is taken at the points $`\psi_i = i\pi/J`$, $`i = 0, \ldots, J = 8d`$, each placed within $`1.001u`$ of itself through double-double. Reinsch's modification of Clenshaw's recurrence sums it there in binary64, within $`E`$ of itself. The largest magnitude $`M`$ of these sums gives the bound below, with $`S_1 = \sum_k k\lvert c_k\rvert`$, $`S_0 = \sum_k\lvert c_k\rvert`$ and $`v = (6d + 8)u \le 1/2`$.
  - It is at least $`\delta`$ for the taps as they are, between the points too, and at most 2 % above it but for $`E`$. It takes $`8d^2`$ steps.

```math
\delta \le \frac{M + E}{\cos(\pi/16 + 1.01ud)}, \qquad E = (u\,(4.9S_1 + 4.5S_0) + (d + 1)\,2^{-1073})(1 + 2v)
```

- **The same bound serves the other bands,** with $`\theta = \omega`$: the passband's ripple, for which the response is taken less 1; $`g`$; and $`r`$, the larger one of twice what the even taps and twice what the odd ones give of the response, as half a turn changes the sign of the odd ones alone.

#### Elliptic stages

- They are halfbands of two allpass paths (Valenzuela and Constantinides 1983), designed by the formulas of de Soras's HIIR with the nome computed exactly, in double-double. The coefficients alternate between the paths, the odd-numbered in $`A_0`$ and the even-numbered in $`A_1`$, each $`a_c`$ in $`(0, 1)`$:

```math
H(z) = \frac{A_0(z^2) + z^{-1}A_1(z^2)}{2}, \qquad A_i(z) = \prod_c \frac{a_c + z^{-1}}{1 + a_c z^{-1}}
```

- The selectivity is $`k = \tan^2\,\pi p`$, and $`k' = \sqrt{\sin\,\pi\Delta}/\cos^2\,\pi p`$, $`\Delta = 1/2 - 2p`$, equals $`\sqrt{1 - k^2}`$ without its cancellation as $`\Delta`$ falls. The nome $`q = \mathrm{e}^{-\pi K(k')/K(k)}`$ (DLMF 22.2.1) and the complement's $`q'`$ have $`\ln\,q\,\ln\,q' = \pi^2`$, so that the smaller is at most $`\mathrm{e}^{-\pi}`$. It comes from Jacobi's $`\lambda = (1 - \sqrt{k'})/(2(1 + \sqrt{k'}))`$, or the complement's, by seven steps of the equation below (DLMF 20.2, 22.2.2), each contracting by at most $`8q^4 \le 2^{-15}`$, which leave $`2^{-123}`$ of $`q`$; below $`p = 2^{-100}`$ the nome is $`(\pi p)^4/16`$.

```math
q \leftarrow \lambda\,\frac{1 + 2q^4 + 2q^{16}}{1 + q^8 + q^{24}}
```

- The order $`N`$ is the least odd number for which $`4q^{N/2}/(1 + 4q^{N/2}) \le 10^{-A/10}`$, which bounds the stopband's peak power (DLMF 20.2, 22.2.2): the least odd number at least $`2(\log_2\,\varepsilon - 2 - \log_2(1 - \varepsilon))/\log_2\,q`$, $`\varepsilon = 10^{-A/10}`$.
- The coefficients are $`a_c = (1 - x_c)/(1 + x_c)`$, $`c = 1, \ldots, (N - 1)/2`$, where $`x_c = \mathrm{dn}\,\mathrm{cn}/(1 + w_c^2)`$ of $`w_c = \sqrt{k}\,\mathrm{sn}(2cK/N, k)`$ is taken through the theta functions of the smaller nome (DLMF 20.2, 22.2), through Jacobi's imaginary transformation where that is $`q'`$ (DLMF 20.7), so that $`1 - kw^2`$ and $`1 - w^2/k`$, which cancel as sn nears 1, are never formed. Every angle is a whole number over $`4N`$ of a turn, reduced exactly, and every sum of terms of both signs falls from its first term to its second by a factor of at most $`3\mathrm{e}^{-\pi} \lt 0.13`$, so that none cancels. Each coefficient is within $`u\lvert a\rvert + 2^{-90}`$ of its exact value, and is taken within $`[0, 1 - u]`$, so that no section's poles reach the unit circle.
- **The bound of its stopband** counts the rounding of the coefficients too. The exact ones leave a power of at most $`P/(1 + P)`$, $`P = 4q^{N/2}`$. A coefficient that is $`e_c \le ua_c + 2^{-90}`$ off turns the phase of its section by at most $`2e_c/((1 - a_c - e_c)(1 + a_c))`$, while its magnitude stays 1. The response is the mean of the two paths, and moves by at most half of what all sections turn:

```math
\delta \le \sqrt{\frac{P}{1 + P}} + \sum_c \frac{e_c}{(1 - a_c - e_c)(1 + a_c)}
```

- The sum lies far below what the attenuation asked leaves, unless the passband comes extremely near to $`1/4`$, where the coefficients come near to 1. At 150 dB, the bound is 156 dB for $`p = 1/4 - 2^{-10}`$, 140 dB for $`1/4 - 2^{-30}`$ and 83 dB for $`1/4 - 2^{-40}`$. Each design holds its bound, and a plan reckons with it.

#### Delays, limits and responses

- A stage's group delay at 0 Hz, in samples of its higher rate, is half the sum of its sections' $`2(1 - a_c)/(1 + a_c)`$ and of 1; a Kaiser-windowed stage delays by $`d`$ at every frequency. A plan's delay in samples of the base rate is the sum of its stages', each over $`2^{\ell}`$.
- **An attenuation above** $`20\,\log_{10}\,2^{53} \approx 319.09`$ dB, that of $`u`$, which binary64 attests of no stopband, is taken as that by both kinds of stage.
- **Responses.** Each stage's response, and a plan's, the product of its stages', stage $`\ell`$ at $`t\,2^{m-\ell}`$ cycles per sample of its higher rate for $`t`$ cycles per sample of the highest rate, are computed in double-double and rounded once, each part within $`u`$ of itself and a bound of the double-double's error more.

#### Running

- A decimator and an interpolator hold the state of one channel and run with a read-only plan, which every channel and node that takes it shares. Each stage takes its samples in order, however the input is divided, and the state can be reset, taken as a snapshot and restored without allocating.
  - A decimating stage gives its output at each even input $`n = 2k`$:
    - a windowed halfband $`\sum_j h_j(x_{2k-d+j} + x_{2k-d-j})`$ over the odd $`j`$ from $`d`$ down to 1, then $`h_0 x_{2k-d}`$;
    - an edge the same sum over the odd $`j`$ and, by itself, that over the even ones from $`d - 1`$ down with $`h_0 x_{2k-d}`$ last, and then the sum of the two;
    - an elliptic one $`((A_0e)_k + (A_1o)_k)/2`$ of the even inputs $`e_k = x_{2k}`$ and the odd ones $`o_k = x_{2k-1}`$, each path at half the input rate, the half of the second added to that of the first in one fused operation.
  - An interpolating stage gives two outputs an input, twice its filter's response to its input with zeros inserted, so that its passband's gain is 1:
    - a windowed halfband $`y_{2k} = \sum_j 2h_j(x_{k-(d-j)/2} + x_{k-(d+j)/2})`$ over the odd $`j`$ and $`y_{2k+1} = x_{k-(d-1)/2}`$;
    - an edge the same $`y_{2k}`$, and $`y_{2k+1} = \sum_j 2h_j(x_{k-(d-1-j)/2} + x_{k-(d-1+j)/2})`$ over the even $`j`$ from $`d - 1`$ down, then $`2h_0 x_{k-(d-1)/2}`$;
    - an elliptic one $`y_{2k} = (A_0x)_k`$ and $`y_{2k+1} = (A_1x)_k`$.
  - **A Kaiser-windowed stage's sum** goes from the outermost inputs to the middle one, as the taps grow that way: the partial sums stay small, and so do the units that they are rounded in, until the last terms. A sum from the oldest input to the newest takes half of its terms once it is as large as the output, and errs some four times as much.
    - The portable form rounds the sum of each pair of inputs and takes it by one fused operation.
    - The kernels in assembly take each input by a fused operation of its own, in two sums, one from the oldest input on and one from the newest back, which meet within half a vector of the middle. An input is handed to all lanes of a vector, each of which multiplies it by the tap of its own output, so that the only vectors read are those of the taps, laid out within cache lines. The sums of pairs read vectors of inputs from every place, of which most cross two lines at 512 bits.
    - Where many vectors of outputs take many inputs, they run in two groups, the first as many inputs ahead of the other as a vector has lanes. A vector of each group then takes the same input at the same time, and one reading of it serves both.
  - **A section of an elliptic stage** computes $`y = (x_1 + ax) - ay_1`$, each product added by a fused operation, the one with the section's own last output last, as the section's next step waits for it alone. A decimating stage's odd input waits for the even one after it.
    - **Side by side.** Both paths run side by side: a section of each in two lanes of a vector, and two signals or four of one plan beside one another in the other lanes. A processor starts a sample while those before it are still on their way through the sections, so that the time for which a section's recursion makes its next step wait serves them all.
    - **The lag.** In the kernels, each two sections take the outputs that those before them gave a step ago, so that no operation of a step waits for another one of it. Where a sample went through all sections in one step, the operations that wait would fill the processor's window.
    - **The rules** apply to each section's last output, which is the next section's last input too (NODES §1.4): that of `engine.flush_below` after each stretch of samples, of 512 at most, and that of `engine.nonfinite_state` after each sample. The first section's last input and a Kaiser-windowed stage's delay line, which only hold past inputs, are left as they are. The kernels run without the latter rule. A signal whose last outputs are not finite after a stretch, as one that is not finite stays so, goes through it again a sample at a time with the rule.
    - **Short blocks.** In blocks of some 64 samples, what stands around the call of a kernel can take more than the kernel itself. The kernels are therefore chosen when the plan is made, and read and write the states of each signal where they lie. The room for the numbers that one stage gives to the next is used without being set to 0 first.

#### Bounds of running

- The worst case, which the tests compute for each input, holds for any order of a stage's sums:
  - A Kaiser-windowed stage's output is within $`\gamma(d + 2)\sum_m\lvert h_m\rvert\lvert x_m\rvert`$ of its exact value on the same input.
  - An elliptic section's $`y`$ errs by at most $`\gamma(3)\,T_s`$, $`T_s`$ the largest $`\lvert x_1\rvert + \lvert a_sx\rvert + \lvert a_sy_1\rvert`$ of section $`s`$, and a state that the rule of `engine.flush_below` sets to 0 by less than that threshold.
  - These errors reach the path's output through $`G_s(z) = (1 + a_s z^{-1})^{-1}`$ and the path's later sections, by at most $`\lVert G_s\rVert_1`$ times as much. A decimator's mean of its paths adds $`\gamma(2)`$ of its terms, and the errors of a stage pass through those after it.
  - Where the rule of `engine.nonfinite_state` has set a state to 0, the responses are those of the recursion with this change, as in §2.3.
- **The root mean square** of the error over noise is checked beside it (§1): it is at most 1.25 times what the roundings of the operations above add up to where they are independent, and 1.5 times with a Kaiser-windowed stage. Each rounding has a variance of a twelfth of the square of its result's last place, and reaches the output by the sum of the squares of its response.

#### What is tested

- Against mpmath (`scripts/halfband_references.py`):
  - of elliptic stages, the nomes, every one the nearest binary64 to its value, the orders, the coefficients, the delays, the responses, and the largest magnitudes of their stopbands, which the bound holds;
  - of Kaiser-windowed ones, the taps, the responses, the bound's points, and the largest magnitudes of their stopbands and of an edge's passband less 1, which the bounds hold within 3 %;
  - of plans of up to three stages, the largest sum of all that folds together, sought over the whole band from 0 Hz to the Nyquist frequency.
- That every design meets its condition, and every plan stops all that folds by the attenuation asked.
- Of the running stages, at every level of the instruction set that the processor has, for one signal and for several, however their input is divided and across snapshots:
  - that they lie within the bounds of the same stages in double-double, and near what mpmath makes of their transfer functions;
  - that sinusoids at the ends of every band come out as the response says: at 0 Hz, right above it, at a quarter of the rate, right below the Nyquist frequency and at it, and at each frequency that folds onto one of these;
  - that they flush their states by the rules and allocate nothing.
- The fuzz target checks the same on plans of up to three stages of any parameters and on any signal.

### 2.2 Partitioned convolution

- The arrangement of the partitions (the sequence of block lengths) can be set (principle 5): the partitions decide the delay, so they are among what changes behaviour (§1). The default is found from the required delay and the length of the FIR, by an optimization over a model of the cost (an estimate of the number of operations). Execution time is not measured.
- **Short filters,** of some dozens of taps, are convolved directly. The length from which the FFT is faster is measured during development, and fixed in the code (§1).
- **Partitions of equal length** use a delay line in the frequency domain. Their length sets the delay. The best length of the FFT is not always twice that of a block (Wefers and Vorländer 2011).
- **Partitions of unequal lengths,** short ones first and longer ones behind, have the delay of the short ones and come near the efficiency of the long ones (Gardner 1995). The work of a long block is spread over the time until it is due.
- **Sparse filters,** whose coefficients are mostly 0 and otherwise ±1 (velvet noise), take additions and subtractions alone, without the delay of a block (Belloch and others 2024).

### 2.3 IIR filters

- A filter of high order is always represented as **a cascade of second-order sections** (with one first-order section for an odd order). Direct forms of high order are not used: where poles lie close to the unit circle (low cutoff frequencies, high Q), the rounding of the coefficients makes them unstable.
- The states are held in f64. A design holds its coefficients in twice that precision, by how far $`z`$ is from an end of the band (below).
- The low-pass, high-pass and other filters **have orders that can be set**.
- **Where parameters change in time, the state variable filter (SVF) is the default.** An SVF by trapezoidal integration (TPT, zero-delay feedback) stays stable even when its parameters move fast, which suits automation and modulation (Zavalishin, Simper).
- **While a parameter moves, every sample has coefficients of its own** (NODES §1.2), computed from the parameter's value there as the SVF's $`g`$ and $`k`$. The states of the SVF keep their meaning as these move. Those of a direct form go with its coefficients, and give transients where they change.
- **Evaluating frequency responses:** every linear time-invariant (LTI) node has a function that returns its complex frequency response at any frequency. A second-order section evaluates it in closed form.
- **Sections** (`mutos_kernels::iir`). A section is the transfer function below, a first-order one with $`b_2 = a_2 = 0`$. A plan holds the sections of a cascade, in their order, and the structure that runs them. It takes only finite coefficients, and the SVF only sections whose poles lie inside the unit circle: $`\lvert a_2\rvert \lt 1`$ and $`\lvert a_1\rvert \lt 1 + a_2`$, or $`\lvert a_1\rvert \lt 1`$ in the first order, each compared exactly.

```math
H(z) = \frac{b_0 + b_1 z^{-1} + b_2 z^{-2}}{1 + a_1 z^{-1} + a_2 z^{-2}}
```

- **Held about an end of the band** (`iir::Near`). As a cutoff frequency falls toward 0 Hz, the poles crowd at $`z = 1`$, and as it rises toward the Nyquist frequency, they can crowd at $`z = -1`$. There $`1 + a_1 + a_2`$, or $`1 - a_1 + a_2`$, is as small as the square of the distance, and hardly a digit of it is left once $`a_1`$ and $`a_2`$ are rounded to binary64. A design therefore holds its section by $`w = z - \sigma`$, $`\sigma`$ the one of $`1`$ and $`-1`$ that its poles lie nearer to, in double-double:

```math
H = \frac{\beta_0w^2 + \beta_1w + \beta_2}{w^2 + \alpha_1w + \alpha_2}, \qquad \alpha_2 = 1 + \sigma a_1 + a_2
```

- There, $`a_1 = \alpha_1 - 2\sigma`$, $`a_2 = 1 - \sigma\alpha_1 + \alpha_2`$, $`b_0 = \beta_0`$, $`b_1 = \beta_1 - 2\sigma\beta_0`$ and $`b_2 = \beta_0 - \sigma\beta_1 + \beta_2`$. A first-order section is $`(\beta_0w + \beta_1)/(w + \alpha_1)`$.
- What the errors of these coefficients make of the response stays below a quarter of one rounding, however near 0 Hz or the Nyquist frequency a cutoff frequency lies, for qualities up to $`10^{11}`$ and bands no narrower than $`10^{-8}`$ of their frequency. DESIGN §6.3 has the errors of rounded ones.
- A section can also be given by $`b_0`$ to $`a_2`$ in binary64. It is then the section of just these numbers.
- **The structures**, each with coefficients that it takes from the section's in double-double. Direct form I computes $`y = b_2x_2 + b_1x_1 + b_0x - a_2y_2 - a_1y_1`$. The states of the transposed direct form II are what the past samples give to the next output and to the one after it: $`y = s_1 + b_0x`$, $`s_1 \leftarrow s_2 + b_1x - a_1y`$ and $`s_2 \leftarrow b_2x - a_2y`$. MUTOS puts the output into the states' sums as $`s_1 + b_0x`$, so that no rounding of an output enters the recursion, with $`e_1 = b_1 - a_1b_0`$ and $`e_2 = b_2 - a_2b_0`$:

```math
y = s_1 + b_0x, \qquad s_1 \leftarrow s_2 + e_1x - a_1s_1, \qquad s_2 \leftarrow e_2x - a_2s_1
```

- The SVF is Simper's form by trapezoidal integration, which realizes the section's transfer function with $`c_1 = (1 - a_1 + a_2)/4`$, $`c_3 = (1 + a_1 + a_2)/4`$ and $`c_2 = \sqrt{c_1c_3}`$, his $`1/(1 + g(g + k))`$ and its products by $`g^2`$ and by $`g`$. His $`v = x - s_2`$, $`v_1 = c_1s_1 + c_2v`$, $`v_2 = s_2 + c_2s_1 + c_3v`$, $`s_1 \leftarrow 2v_1 - s_1`$ and $`s_2 \leftarrow 2v_2 - s_2`$ are written as what a sample adds to each integrator's state, with $`h = 2c_2`$, $`p = 2c_3`$ and $`d = 2(1 - c_1) = (3 + a_1 - a_2)/2`$, which keep all their digits as they fall with the cutoff frequency:

```math
v = x - s_2, \qquad s_1 \leftarrow s_1 - ds_1 + hv, \qquad s_2 \leftarrow s_2 + hs_1 + pv, \qquad y = n_2s_2 + n_1s_1 + b_0x
```

- Its output's coefficients are $`n_1 = (e_1 - e_2)/(2h)`$ and $`n_2 = (e_1 + e_2)/(2p)`$, the latter the response at 0 Hz less $`b_0`$. A first-order section has the one state $`s_1 \leftarrow s_1 - ds_1 + hx`$, $`d = h = 1 + a_1`$, and $`y = n_1s_1 + b_0x`$, $`n_1 = e_1/(1 + a_1)`$.
- **Where these coefficients come from.** All are taken from the section about its end, so that what is small there is not a difference of what is not. With $`\varepsilon = \beta_2 - \alpha_2\beta_0`$, they are $`e_1 = \beta_1 - \alpha_1\beta_0`$ and $`e_2 = \varepsilon - \sigma e_1`$. The SVF's $`1 + a_1 + a_2`$, $`1 - a_1 + a_2`$ and $`d`$ are

| | $`1 + a_1 + a_2`$ | $`1 - a_1 + a_2`$ | $`d`$ |
| --- | --- | --- | --- |
| About 0 Hz | $`\alpha_2`$ | $`4 - 2\alpha_1 + \alpha_2`$ | $`\alpha_1 - \alpha_2/2`$ |
| About the Nyquist frequency | $`4 + 2\alpha_1 + \alpha_2`$ | $`\alpha_2`$ | $`2 - \alpha_2/2`$ |

- **The structure is what the states mean, not how they are computed.** The recursions above, with exact coefficients, define what a plan computes, and what its states mean when another plan goes on with them. The sections run by another form of the same recursion, which errs less and waits less: several samples at once, in states of its own.
- **Several samples at once.** In every structure, a section is $`s \leftarrow As + Bx`$ and $`y = Cs + b_0x`$ with two states. $`M`$ samples on, its states and its outputs on the way are

```math
s_{n+M} = A^M s_n + \sum_{i=0}^{M-1} A^{M-1-i}Bx_{n+i}, \qquad y_{n+j} = CA^j s_n + \sum_{i=0}^{j-1} CA^{j-1-i}Bx_{n+i} + b_0x_{n+j}
```

- These sums wait for nothing but the states before all of them. Taken a sample at a time, a section waits for its own recursion at every sample, however much arithmetic the processor could do meanwhile. Taking several at once, it waits but once in $`M`$ samples.
- **The states in which the sections run.** They are $`z = Ts`$ with $`z_1 = Cs`$, the output less $`b_0x`$, and $`z_2`$ which the next output takes as it is beside a multiple of $`z_1`$.
  - The direct forms run in the states of the normal form, with $`c = -a_1/2`$. From those of the transposed form they are $`z_1 = s_1`$ and $`z_2 = cs_1 + s_2`$. Then $`z_1 \leftarrow cz_1 + z_2 + e_1x`$ and $`z_2 \leftarrow (c^2 - a_2)z_1 + cz_2 + (ce_1 + e_2)x`$.
  - The SVF's states are turned by the angle of $`(n_1, n_2)`$, so that $`z_1`$ lies along the output. Each is then scaled.
  - **Why not the structure's own.** Where the poles lie near 1, as at low cutoff frequencies, the next output is a small difference of the direct forms' large states. Each rounding of these comes out magnified, by about $`1/\omega_0`$, and the rounding of the coefficients moves the response itself. In the states $`z`$ nothing cancels: $`z_2`$ is as small as what the output changes by from one sample to the next, and is rounded in units as small.
- **What the rounding of the matrix leaves out is made up for.** $`A^M`$ rounded to binary64 errs by the same amount at every step. In a filter that rings for long, these errors add up to more than all other roundings. The difference between the exact power and the rounded one is therefore kept too, and applied to the states of one step before, for which nothing waits.
- **The states stay as they are while the plan goes on.** Going over from $`z`$ to the direct forms' states and back brings the large roundings back. A filter does so only where another plan takes its place, and goes on with $`z`$ from one call to the next. For a plan in direct form I to go on from, it keeps the last two inputs and each section's last two outputs besides.
- **The errors of one section** against the design's own output, in the root mean square over white noise of up to 1 (the highpass of RBJ's Cookbook with $`Q = 0.707`$, over $`2^{21}`$ samples in calls of 512). Taken a sample at a time, a structure runs by its coefficients rounded to binary64:

| Cutoff frequency (cycles per sample) | Direct form I, a sample at a time | The transposed form II, a sample at a time | The SVF, a sample at a time | Any structure as it runs |
| --- | --- | --- | --- | --- |
| $`10^{-8}`$ | $`4.7 \times 10^{-8}`$ | $`1.2 \times 10^{-10}`$ | $`2.4 \times 10^{-17}`$ | $`2.4 \times 10^{-17}`$ |
| $`10^{-6}`$ | $`4.8 \times 10^{-9}`$ | $`6.6 \times 10^{-10}`$ | $`3.7 \times 10^{-17}`$ | $`2.6 \times 10^{-17}`$ to $`2.7 \times 10^{-17}`$ |
| 0.0001 | $`4.3 \times 10^{-12}`$ | $`1.0 \times 10^{-12}`$ | $`3.7 \times 10^{-17}`$ | $`2.7 \times 10^{-17}`$ |
| 0.001 | $`1.5 \times 10^{-13}`$ | $`1.2 \times 10^{-13}`$ | $`3.9 \times 10^{-17}`$ | $`2.9 \times 10^{-17}`$ |
| 0.01 | $`4.4 \times 10^{-15}`$ | $`1.6 \times 10^{-15}`$ | $`4.8 \times 10^{-17}`$ | $`4.3 \times 10^{-17}`$ to $`4.4 \times 10^{-17}`$ |
| 0.1 | $`1.4 \times 10^{-16}`$ | $`7.2 \times 10^{-17}`$ | $`5.6 \times 10^{-17}`$ | $`4.7 \times 10^{-17}`$ to $`4.8 \times 10^{-17}`$ |
| 0.3 | $`3.6 \times 10^{-17}`$ | $`3.1 \times 10^{-17}`$ | $`5.1 \times 10^{-17}`$ | $`3.9 \times 10^{-17}`$ to $`4.0 \times 10^{-17}`$ |
| 0.499 | $`9.1 \times 10^{-14}`$ | $`9.1 \times 10^{-14}`$ | $`5.4 \times 10^{-16}`$ | $`9.1 \times 10^{-18}`$ to $`1.0 \times 10^{-17}`$ |
| $`0.5 - 10^{-6}`$ | $`4.2 \times 10^{-10}`$ | $`4.2 \times 10^{-10}`$ | $`2.4 \times 10^{-15}`$ | $`2.9 \times 10^{-18}`$ |

- Rounding this input once errs by $`2.4 \times 10^{-17}`$. As it runs, a section errs by about twice that at most, at any cutoff frequency and in any structure.
- **How many samples at once.** It goes by whether sections run by themselves or side by side:

| What runs | $`M`$ | How |
| --- | --- | --- |
| A section by itself | 8 | The outputs in vectors, a section after another and a signal after another |
| Sections and signals side by side | 2 | A lane for each section of each signal, by the kernels in assembly |
| The samples that are left of a call | 1 | One after another |

- Two sections of one signal, or one of two signals, would leave most lanes of a vector empty. They run by themselves, which took less time than forms of their own did on every processor that both were timed on.

- **Sections and signals side by side.** Up to eight sections of a cascade, and two signals or four of one plan, share the lanes of the kernels' vectors.
  - **Sections.** Each takes what the one before it gave one step earlier, or a few, so that none waits for another in the same step. Where they fill more than one vector, they lie in them in turn, so that all but the last vector hand their outputs on without a shuffle.
  - **Signals.** No signal waits for another. The samples of each stay in their own places in memory, and the kernels bring them together as they read them. This takes less time than interleaving them before and after.
  - **The shape of the kernels.** The groups are filled with as many sections as a kernel takes, since its time goes by its vectors more than by its sections. The sections that are left run by themselves.
  - **Short calls.** A section begins some steps after the one before it. Eight sections of one signal in a vector of 512 bits need a call of 58 samples for all to run. Shorter calls take kernels on 256 bits, whose sections begin sooner, and in calls of a few samples every section runs by itself.
  - The kernels do not know what the signals are. The channels of stereo, components of Ambisonics, loudspeakers at any position and objects all run alike (DESIGN §2.4), and no number of channels has a form of its own.
- **The order of the sums.** Where a section runs by itself, an output's sum goes from the oldest input to the one before its own. Then come the two states, and its own input last. What an old input gives has faded, so that most roundings are of small numbers, and only the last three operations wait for the states. The orders that were compared, over filters of every kind of the Cookbook:

| Order | Error on white noise, in units of $`u`$ of the output's root mean square | Cycles a sample on Zen 4 and on Apple's M1 |
| --- | --- | --- |
| The states, then all inputs from the oldest on | 0.64 | 2.29, 1.70 |
| All inputs, then the states | 0.87 | 1.85, 1.38 |
| The older inputs, the states, the output's own input | 0.64 | 1.85, 1.38 |

- Side by side, an output has one older input at most, which comes behind the states. The sums of the next states begin with the inputs and end with the states, so that the next step waits for two operations of this one, whatever $`M`$ is.
- **Where the structure's own recursion runs.** Two cases alone take the samples one by one by the recursions above:
  - a plan with a section whose poles do not lie inside the unit circle, with a coefficient but 0 whose magnitude is below $`2^{-300}`$ or above $`2^{300}`$, or of the SVF whose output is 0 whatever comes in;
  - a stretch of samples in which a state is not finite. The last states tell of it, as one that is not finite stays so. A filter keeps the states from before the stretch until all sections have taken it. The signal concerned goes through it again from there, while the results of the others stand.
- **The rules on the states** (NODES §1.4). A filter holds the states of one channel and runs with a read-only plan, which every channel and node that takes it shares. Its state can be reset, taken as a snapshot and restored without allocating.
  - `engine.flush_below` applies after each stretch of samples, of 512 at most, to the two states in which a section runs, by what an output takes of them. Where the structure's own recursion runs, it applies to the structure's recursive states: direct form I's last two outputs, the transposed direct form II's two states and the SVF's two, or one.
  - `engine.nonfinite_state` applies to the structure's recursive states after each sample. In direct form I a section's last outputs are the last inputs of the one after it. The rule takes them as one, so that the whole cascade is finite again two samples after its input is.
- **Bounds of running.** The worst case, which the tests compute for each input in double-double, holds for any order of a sum:
  - Each output and each state is a sum of terms, which errs by at most $`\gamma(m)\,T`$, $`T`$ the sum of its terms' magnitudes. With the rounding of the coefficients, $`m`$ is $`M + 3`$ for an output and $`M + 5`$ for a state. A state errs by $`u\lvert A^M\rvert\,T'`$ besides, $`T'`$ the largest such sum of a state, for the inputs of up to eight samples before: what makes up for the rounding of the matrix leaves them out.
  - The errors reach the cascade's output through the response from where they enter, so that the output lies within $`\sum_p\lVert h_p\rVert_1\,E_p`$ of that of the exact recursion on the same input, $`h_p`$ the impulse response from the point $`p`$ to the output and $`E_p`$ the error there.
  - Where the structure's own recursion runs, its sums take the place of these. With the rounding of the coefficients, $`m`$ is then 6 in direct form I; 4 for $`s_1`$ and 3 for $`s_2`$ and $`y`$ in the transposed direct form II; and 5 for the states and 4 for $`y`$ in the SVF.
  - A state that the rule of `engine.flush_below` sets to 0 errs by less than that threshold.
  - Where the rule of `engine.nonfinite_state` has set a state to 0, an error that is on its way through the section goes on by its other states alone. The response from $`p`$ is then that of the recursion with this change, which depends on when the error arises, and may be larger.
- **The root mean square** of the error over noise is checked beside it (§1). It goes by two things:
  - the roundings of the sums above, taken as independent: $`\sum_p\lVert h_p\rVert_2^2\,\sigma_p^2`$ in square, $`\sigma_p^2`$ a twelfth of the mean square of the last place of what is rounded at $`p`$;
  - what the rounding of the coefficients makes of the same input.
  - Over many filters together, the errors are at most 1.1 times as much. One filter alone may err by up to twice as much where it is narrow, as few of the errors in a run are then independent.
- **Responses.** A section's response at $`t`$ cycles per sample is computed in double-double about its end. With $`S = \sin^2\,\pi t`$ about 0 Hz, or $`\cos^2\,\pi t`$ about the Nyquist frequency, its denominator over $`z`$ is the following, and its numerator over $`z`$ the same of its own coefficients:

```math
\sigma\,(\alpha_2 - 2(1 + a_2)S) + \mathrm{j}\,(1 - a_2)\,\sin\,2\pi t
```

- Nothing cancels in it but where the response itself is small or resonates, at any $`t`$. The computation gives a bound of its error. Rounded once, each part lies within $`u`$ of itself and that bound. A plan's response is the product of its sections'.
- **Second-order designs of RBJ's Cookbook** (`mutos_kernels::iir::design::cookbook`): the lowpass, the highpass, the bandpass of 0 dB at its peak, the notch, the allpass, the peaking filter and the two shelves, with $`\omega_0 = 2\pi f_0`$, $`\alpha = \sin\,\omega_0/(2Q)`$ and $`A = 10^{G/40}`$ for a gain of $`G`$ dB. They are held about 0 Hz where $`f_0`$ is below $`1/4`$, and else about the Nyquist frequency.
  - Their coefficients come from $`\kappa = 1 - \sigma\,\cos\,\omega_0`$, which is $`2\,\sin^2(\omega_0/2)`$ or $`2\,\cos^2(\omega_0/2)`$, by sums that cancel nowhere. The poles, for one, have $`a_0 = 1 + \alpha`$, $`\alpha_1 = 2\sigma(\kappa + \alpha)/a_0`$ and $`\alpha_2 = 2\kappa/a_0`$.
  - Each coefficient is within $`(420 + 10{\lvert x\rvert})\,u^2`$ of itself, $`x = G\,\log_2\,10/40`$, however near $`f_0`$ lies to 0 or to $`1/2`$. The one difference is $`\beta_1 = 2\sigma(\kappa - \alpha)/a_0`$ of the allpass, which is within as much of $`2(\kappa + \alpha)/a_0`$.
- **Matched designs** (`design::matched`; Vicanek 2016): second-order lowpass, highpass, bandpass and peaking filters whose poles are the analog filter's mapped by impulse invariance, $`a_2 = \mathrm{e}^{-2q\omega_0}`$ and $`a_1 = -2\mathrm{e}^{-q\omega_0}\,\cos(\sqrt{1 - q^2}\,\omega_0)`$, the cosine a hyperbolic one where $`q \gt 1`$, of $`q = 1/(2Q)`$, or $`1/(2Q\sqrt{G})`$ for the peaking filter of gain $`G`$. Their numerators match the analog filter's magnitude at chosen frequencies, so that the response does not cramp near the Nyquist frequency.
  - **The numerators.** Vicanek's closed forms lose the more digits the lower $`f_0`$ is. They come to the ones below, in which nothing is lost. There $`\varphi_1 = \sin^2(\omega_0/2)`$, $`\varphi_0 = 1 - \varphi_1`$, $`D = 1 + a_1 + a_2`$ and $`\Delta = 1 - a_2`$. $`r = (1 + a_2)\,\cos\,\omega_0 + a_1`$ is the real part of the denominator over $`z`$ at $`f_0`$, and $`R = r^2 + 4\Delta^2\varphi_0\varphi_1`$ its squared magnitude. $`N`$ is the numerator at the Nyquist frequency, $`s = b_0 - b_2`$, $`\rho = r/\varphi_1`$ and $`P = \varphi_0D/\varphi_1`$.

| Filter | $`N^2`$ | $`s^2`$ | The coefficients |
| --- | --- | --- | --- |
| Lowpass | $`(Q^2R - D^2\varphi_0)/\varphi_1`$ | | $`b_0 = (D + N)/2`$, $`b_1 = (D - N)/2`$, $`b_2 = 0`$ |
| Highpass | | | $`b_0 = b_2 = -b_1/2 = Q\sqrt{R}/(4\varphi_1)`$ |
| Bandpass | $`\rho(\rho - 2P)`$ | $`\Delta^2 + \rho D/2`$ | $`b_1 = -N/2`$, $`b_0 = (s + N/2)/2`$, $`b_2 = b_0 - s`$ |
| Peaking | $`P^2 + G^2\rho(\rho - 2P)`$ | $`G^2(\Delta^2 + \rho D/2 + D\rho(\rho - 2P)/(2(N + P)))`$ | $`b_1 = (D - N)/2`$, $`b_0 = ((D + N)/2 + s)/2`$, $`b_2 = b_0 - s`$ |

- **Two differences are smaller still:** $`r`$ is about $`-q^2\omega_0^4/3`$, and $`Q^2R - D^2\varphi_0`$ about $`\omega_0^6/12`$. Where $`\omega_0`$ and $`q\omega_0`$ are 1 at most, both come from power series whose larger terms cancel beforehand, in the formula and not in the computation.
- **The poles of a matched design** come from what makes their distances from the end small: $`\alpha_1`$ and $`\alpha_2`$ of $`1 - \mathrm{e}^{-q\omega_0}`$ and of 1 less the cosine about 0 Hz, or 1 more about the Nyquist frequency. Where $`(1 - q^2)\,\omega_0^2`$ is small, the latter is taken by its series, which the square root's slope at $`q = 1`$ does not reach.
- Each of its values is computed in double-double with a running bound of its error (Higham 2002, §3.3), and the design gives each coefficient's bound with the section. The bounds hold however near $`f_0`$ lies to 0 or to $`1/2`$. They grow only as a design nears the edge of what it can match.
- **Analog prototypes** (`mutos_kernels::iir::prototype`), of any order up to $`2^{20}`$, as zeros, poles and gain in double-double, $`H(s) = k\prod_i(s - z_i)/\prod_i(s - p_i)`$, each with its cutoff at 1 rad/s. Each complex root comes with its conjugate, its exact mirror. With $`\theta_k = \pi(2k - 1)/(2N)`$:
  - Butterworth's poles are $`-\sin\,\theta_k \pm \mathrm{j}\cos\,\theta_k`$. Linkwitz and Riley's of an even order $`N`$ (Linkwitz 1976) has each pole of Butterworth's of order $`N/2`$ twice, so that its lowpass and its highpass sum to an allpass.
  - Chebyshev's of type I of a ripple of $`R`$ dB has the poles $`-\sinh\,\mu\,\sin\,\theta_k \pm \mathrm{j}\cosh\,\mu\,\cos\,\theta_k`$, $`\mu = \mathrm{asinh}(1/\varepsilon)/N`$ and $`\varepsilon = \sqrt{10^{R/10} - 1}`$. That of type II of an attenuation of $`A`$ dB has the zeros $`\pm\mathrm{j}/\cos\,\theta_k`$ and the reciprocals of type I's poles of $`\varepsilon = 1/\sqrt{10^{A/10} - 1}`$.
  - The elliptic one of a ripple of $`A_\mathrm{p}`$ dB in $`[0, 1]`$ and an attenuation of $`A_\mathrm{s}`$ dB from $`1/k`$ on is Orfanidis's (2006). The degree equation $`NK'/K = K_1'/K_1`$ of $`k_1 = \varepsilon_\mathrm{p}/\varepsilon_\mathrm{s}`$ gives the selectivity $`k`$ through the nomes, $`\log\,q = (\log\,q_1)/N`$: $`q_1`$ comes from Jacobi's $`\lambda`$ as the halfbands' nome does (§2.1), and $`k`$ from $`q`$ by the theta functions (DLMF 22.2.2). With $`u_i = (2i - 1)/N`$, the zeros are $`\pm\mathrm{j}/(k\,\mathrm{cd}(u_iK, k))`$, the poles $`\mathrm{j}\,\mathrm{cd}((u_i - \mathrm{j}v_0)K, k)`$ and their conjugates, and for an odd $`N`$ the pole $`\mathrm{j}\,\mathrm{sn}(\mathrm{j}v_0K, k)`$, where $`v_0 = 2\,\mathrm{asinh}(y)/(\pi N)`$, $`y`$ the image of $`1/\varepsilon_\mathrm{p}`$ under $`k_1`$'s Landen transformations. cd and sn come from their circular values by the descending Landen transformation (DLMF 22.7), each modulus $`k_{n+1} = k_n^2/(1 + k_n')^2`$, which is $`(1 - k_n')/(1 + k_n')`$ without its cancellation.
  - Bessel's poles (Thomson 1949) are the roots of the reverse Bessel polynomial $`\theta`$ of order $`N`$ (DLMF 18.34), found by Aberth's iteration (Aberth 1973) in double-double, the polynomial taken by its recurrence $`\theta_k = (2k - 1)\,\theta_{k-1} + s^2\theta_{k-2}`$, whose terms do not cancel near a root as the sum of its monomials does. The prototype is normalized for a group delay of 1 s at 0 Hz, or for a magnitude of $`1/\sqrt{2}`$ at 1 rad/s by Newton's method. Its order is at most 25: the roots grow ill-conditioned with the order. The iteration settles them within $`2^{2N - 112}`$ of themselves, or $`2^{-100}`$ up to order 6, which is $`2^{-62}`$ at order 25.
  - The gain $`k = \prod_i(-p_i)/\prod_i(-z_i)`$ makes the response 1 at 0 Hz, times $`10^{-R/20}`$, the passband's least, for an even order of type I or of the elliptic one, $`R`$ its ripple. The products are taken a pole and a zero in turn, so that they do not overflow where their ratio does not.
  - Ripples and attenuations are taken through $`\log_2(10^{x/10} - 1)`$, so that every finite specification whose roots and gain binary64 holds has them. Others are refused, as are orders so high for an elliptic specification that its selectivity rounds to 1.
- **Bands and the bilinear transform** (`mutos_kernels::iir::transform::sections`). The band's edges are prewarped to $`\Omega = 2\,\tan\,\pi f`$, and the prototype's cutoff is taken to them: a lowpass by $`s \to s/\Omega`$, a highpass by $`s \to \Omega/s`$, a bandpass by $`s \to (s^2 + \Omega_0^2)/(Bs)`$ and a bandstop by $`s \to Bs/(s^2 + \Omega_0^2)`$, $`\Omega_0 = \sqrt{\Omega_\mathrm{l}\Omega_\mathrm{h}}`$ and $`B = \Omega_\mathrm{h} - \Omega_\mathrm{l}`$, taken as $`2\,\sin\,\pi(f_\mathrm{h} - f_\mathrm{l})/(\cos\,\pi f_\mathrm{h}\,\cos\,\pi f_\mathrm{l})`$ so that a narrow band keeps its digits, the zeros at infinity to 0 or to $`\pm\mathrm{j}\Omega_0`$. Then $`z = (2 + s)/(2 - s)`$ takes every root, the zeros at infinity to $`-1`$, and the gain keeps the response. How far each root is from the ends, $`z - 1 = 2s/(2 - s)`$ and $`z + 1 = 4/(2 - s)`$, is computed by itself, as a difference from $`z`$ would lose the digits of a root near one. The transform takes only prototypes of finite roots and gain, each complex root with its conjugate and no more zeros than poles.
- **Sections from roots**, by fixed rules. A complex pole and its conjugate make a group, and the real poles, from the farthest from the origin, pair in turn, an odd one left alone; the zeros likewise. The pole groups, from the nearest the unit circle, each take the remaining zero group of their kind, a single root or not, whose root lies nearest their own, the first in order of those that lie equally near. A search sweeps the zero groups by their roots' real parts, each distinct root once, so that for the prototypes' designs its time grows about as $`N\,\log\,N`$, not as $`N^2`$. The sections run from the pole group farthest from the unit circle to the nearest, and the first takes the whole gain. Each section is held about the end that its poles lie nearer to, its coefficients the sums and the products, in double-double, of how far its roots are from there. A design is refused where a section does not keep its poles inside the unit circle in double-double, or a coefficient is not finite.
- The tests check, against mpmath (`scripts/iir_references.py`):
  - the coefficients of the cookbook's sections and of the matched ones, about the ends of the band, and the prototypes' roots and gains, every one of Bessel's among them, each within its bound;
  - the designs' responses from 0 Hz to the Nyquist frequency, for $`f_0`$ from $`2^{-450}`$ to $`1/2 - 2^{-40}`$, qualities up to $`10^{12}`$ and bands as narrow as $`10^{-8}`$ of their frequency, each part within one rounding of the exact design's and what the coefficients' errors make of it;
  - that each design meets its definition: the half-power points of Butterworth's and of Bessel's normalized for magnitude, Linkwitz and Riley's half amplitude at the crossover, Chebyshev's passband and stopband, the elliptic ones' equal ripples in both, and the cookbook's values at $`f_0`$ and at both ends of the band;
  - that the coefficients of each structure realize the section's transfer function, and that stability is told exactly, one unit of the last place on either side of the unit circle.
- The tests check of the running filters, at every level of the instruction set that the processor has, for one signal and for several, however their input is divided, across snapshots and where a plan of another structure goes on:
  - that they lie within their bounds of the exact recursion of the design in double-double, and near what mpmath makes of the design itself (`scripts/run_references.py`), over up to 200 000 samples;
  - that the states that they leave lie within their bounds of the exact recursion's;
  - that sinusoids from 0 Hz to the Nyquist frequency, those right beside both among them, come out as the response says, and that filters right beside either end lie within their bounds;
  - that they flush their states by the rules and allocate nothing.
- The fuzz target checks the same on cascades of any coefficients and of designs of any parameters, and on any signal.
- **Peaking and shelving filters of high order** are still to be made, in two designs to choose from: that of Orfanidis (2005), from the prototypes of Butterworth, Chebyshev and elliptic filters, and that of Holters and Zölzer (2006). In the latter, the gain changes without the other coefficients being computed again, which suits automation of the gain.

### 2.4 The aliasing of nonlinear functions

A nonlinear function makes components above the Nyquist frequency, which fold into the band. The exact result is the function of the band-limited signal, without what lies above the Nyquist frequency (DESIGN §6.3). Oversampling (§2.1) and antiderivative antialiasing keep down what folds, and can be combined.

#### The bound of what folds

- It is computed from the function, the largest magnitude of the input and its band, for each factor of oversampling, and holds at every frequency of the band. The factor that a given attenuation needs follows from it (NODES §1.3).

| Function | How it is bounded |
| --- | --- |
| A polynomial of degree $`N`$ | It makes the band at most $`N`$ times as wide. With a factor of $`(N + 1)/2`$ or more, nothing of it folds into the base band, and only what the filters on the way down leave remains (§2.1) |
| A smooth function, such as $`\tanh`$ | A polynomial takes its place: the first terms of its Chebyshev series over the range of the input. That part is bounded as above. The whole of the rest counts as an error, and falls geometrically with the degree, by the ellipse on which the function is analytic (Trefethen 2008) |
| A function with corners, such as hard clipping | The rest falls as $`1/N`$ alone, so that oversampling by itself does not reach a high attenuation. The corners are added in a band-limited form, as polyBLAMP does (Esqueda and others 2016), but as long as a windowed sinc. What its truncation leaves is bounded |

#### Antiderivative antialiasing by tables

- Antiderivative antialiasing (ADAA) applies a nonlinear function to the discrete-time signal interpolated in continuous time, convolves the result in continuous time and samples it again. In its first order, the output is the difference of the antiderivative $`F`$ of the nonlinear function $`f`$ between two consecutive input samples, divided by the difference of the inputs (Parker and others 2016, Bilbao and others 2017):

```math
y[n] = \frac{F(x[n]) - F(x[n-1])}{x[n] - x[n-1]}, \qquad F(x) = \int_{0}^{x} f(u) \, \mathrm{d}u
```

- MUTOS holds the nonlinear function as a table, and obtains its antiderivative by numerical integration of the table (ADAA-LUT, Gabrielli and Squartini 2025). No analytic antiderivative is needed, so ADAA applies as it is to **any transfer function that a user draws**, which suits principle 5. It also takes less time to compute than analytic ADAA.
- **ADAA enters the bound by the response of its kernel,** by which it convolves in continuous time. The kernel of the first order is a box of one sample. It lowers what lies right above the Nyquist frequency by 3.9 dB only, and the band itself as the mean of two samples does, down to 0 at the Nyquist frequency of the rate that it runs at. ADAA is therefore always combined with oversampling, and the bound taken of both together.
- In the comparison of Zheleznov and Bilbao (2024), a cubic kernel of interpolation reduced aliasing about as much as oversampling by 3, for fewer operations.
- Its first order adds a delay of half a sample, which the node reports (NODES §1.1).
- Where two consecutive inputs are close, the quotient is ill-conditioned. Below a threshold, which is a setting, the value of $`f`$ at their midpoint takes its place. For inputs $`\Delta`$ apart, that errs by at most $`\Delta^2/24`$ times the largest $`{\lvert f''\rvert}`$ between them, which counts in the bound.
- For systems with states of their own, there is an extension (Holters 2019). Linear interpolation is used there, for the sake of stability.

### 2.5 LTI analysis: the frequency responses of subgraphs

- The frequency response of a subgraph made of LTI nodes alone (DESIGN §3.4) is composed from the frequency responses of the nodes inside (§2.3).
  - Series make a product, and parallel paths (branching and joining) a sum.
  - The delay $`D`$ that delay compensation (DESIGN §3.5) inserts before a join is included too, as the factor $`\mathrm{e}^{-\mathrm{j} \omega D}`$. Left out, the response shown would differ from the actual one, where a linear-phase filter and an IIR filter are in parallel, for instance.
- Uses:
  - **The curve of the whole frequency response is drawn on the screen of an EQ made as a subgraph** (NODES §2.4). A settings screen is the settings of a node (DESIGN principle 4), so users see the same curve as with a conventional EQ, though the EQ is a subgraph.
  - The evaluation of the objective functions of automatic optimization (NODES §3).
- This analysis is not applied to subgraphs that contain nonlinear or time-varying nodes, and the screen says so.

### 2.6 Fusion at the compilation of the schedule

- When subgraphs are expanded flat (DESIGN §3.4), an EQ of 8 bands, for instance, becomes 8 filter nodes in a row. Executed as they are, each node reads and writes the whole block, so memory makes 8 round trips.
- At the compilation of the schedule, the parts of chains in series without branches that can be fused (cascades of second-order sections, gains and the like) are **fused into one kernel that processes them with one read and one write**. This is the idea of the fusion of operations of stable-diffusion.assembly ([`sources/fusion.cc`](https://github.com/yumakakei/stable-diffusion.assembly/blob/main/sources/fusion.cc)).
- **A fused kernel is held to the bounds of the parts that it fuses.** Fusion removes the round trips through memory, and may take the operations in another order. Fused chains are measured against references of their own (DESIGN §6.1).
- Fusion is a choice of implementation (§1), so it is not a setting of users. Developers have a means to turn fusion off for investigation, which is not saved in projects.

### 2.7 The sum by a binary tree of fixed shape

- Mixers sum their inputs element by element by a binary tree whose shape the number of inputs alone decides, not in the order in which the threads that compute the inputs finish (DESIGN §6.2). The tree over $`n \ge 2`$ inputs, in their order, sums the first $`\lceil n/2\rceil`$ in its left subtree and the rest in its right, each subtree shaped by the same rule, and each node adds its right subtree's sum to its left's.
- Each node is one addition, which the engine makes a step that any thread can take once its two children are done (`mutos_kernels::sum`).
- The depth of the tree is $`d = \lceil \log_2\,n\rceil`$, so that the computed sum $`\hat{s}`$ of $`x_1, \ldots, x_n`$ is within the bound below of the exact sum $`s`$, where adding one input after another would be within $`\gamma(n - 1)\sum_i \lvert x_i\rvert`$ (Higham 2002, §4.2).

```math
\lvert \hat{s} - s\rvert \le \gamma(d) \sum_{i=1}^{n} \lvert x_i\rvert, \qquad \gamma(d) = \frac{du}{1 - du}, \qquad u = 2^{-53}
```

- An addition whose result is subnormal is exact, so the bound has no term for underflow; it holds wherever no partial sum overflows. With no input the sum is +0, and with one it is a copy of that input.
- Over noise, the root mean square of the error, as a check beside the bound (§1), is at most $`0.5\,u\sqrt{d}`$ of that of the sum.
- The tests measure the sum against exact ones by Shewchuk's expansions, within the bound and by the check, on numbers of every size, on pairs that cancel, on 50 000 inputs and on bytes at random (the property that the fuzz target checks). One input far greater than the others errs by as much as the additions that it goes through, which the tests count so for every input: at most $`d`$.

### 2.8 The discrete Fourier transform

- The forward transform of $`n`$ complex numbers is $`X_k = \sum_{m=0}^{n-1} x_m\,\mathrm{e}^{-2\pi\mathrm{j}\,km/n}`$, and the inverse is the same with $`+2\pi\mathrm{j}`$. Neither is normalized, as in FFTW: the inverse of the forward transform is $`n`$ times the input. The transform of $`n`$ real numbers gives the bins 0 to $`\lfloor n/2\rfloor`$, and its inverse takes the real parts of bin 0 and of bin $`n/2`$ alone (`mutos_kernels::fft`).
- **The plan's choice** is a function of the length alone (§1). The length is split into radices in a fixed order: of its factors 2, as many 8s as leave a power of 4 over, and then the 4s, at most two, but for one or four factors 2, which take a 2 last; then its other prime factors from the least. Where the length has fewer than two factors 2, the greatest of its factors 7, 5 and 3 comes before all others, as the first radix is how many numbers lie in a block (below). The stages run in Stockham's self-sorting form, each reading and writing its buffers in order, with no bit-reversed permutation.
- **Butterflies.** Those of radices 2, 4 and 8 are written out. One serves every odd radix $`p`$ and takes its inputs in pairs, which halves the products of the plain sum: its outputs $`r`$ and $`p - r`$ are $`t_r - \mathrm{j}u_r`$ and $`t_r + \mathrm{j}u_r`$, where $`t_r = v_0 + \sum_k\cos(2\pi rk/p)\,(v_k + v_{p-k})`$ and $`u_r = \sum_k\sin(2\pi rk/p)\,(v_k - v_{p-k})`$ over $`k`$ from 1 to $`(p - 1)/2`$.
- **Layout.** Complex numbers come and go as an array of real parts and one of imaginary parts, so that the inverse transform is the forward one with the two exchanged before and after it. Between the stages the numbers lie in blocks of $`W`$ real parts and then $`W`$ imaginary parts: 8 wherever 8 divides the length, which fills one vector of AVX-512, two of AVX2 or four of NEON. A butterfly runs over the places of its blocks alike, so that vectors of any length serve it without rearranging a number. The first stage, whose twiddles are 1, makes a block of the outputs of each of its butterflies. $`W`$ is 8 for a first radix of 8, 7 or 5 and 4 for one of 4 or 3, and the places that 7, 5 or 3 outputs leave hold zeros, so that lengths with few factors 2 take the same vectors as the others; it is 2 for a first radix of 2, and 1 for a prime above 7.
- **Kernels in assembly** (docs/DESIGN.md §7) serve the stages of blocks of 8 on x86-64: the first one, of radix 8, and the later ones of radices 2, 3, 4, 5 and 8; and, with AVX-512, the real transform's steps around the complex one. They are held to the plan's bounds (below), as the portable forms are. The units of the processor decide what time they take, so they are arranged for these as follows.
  - **How often memory is read.** Each vector in memory, the twiddles' among them, is read once, as the reading takes as much of the time as the arithmetic. A butterfly of radix 8 keeps all its numbers in the 32 registers of AVX-512, and in the 16 of AVX2 all but two of them.
  - **The sums of the first stage.** The first stage has few products and many shuffles, which exchange the outputs of four or eight butterflies for as many blocks. A part of its sums are therefore fused steps with a factor of 1, which go to the units for products and round as additions do. On AMD's Zen 3, and with vectors of 512 bits on Intel's processors, the units share the work in other ways, and the stage takes other forms (docs/DESIGN.md §7.3).
  - **The input of a real transform.** The first stage takes it as it lies, in pairs of a real and an imaginary part, with no pass before it that takes these apart.
  - **Short transforms.** In transforms of up to some hundred numbers, what stands around the calls of the kernels counts as well. Each stage's kernel, and where its numbers lie, are therefore found when the plan is made, and transforms of fewer than 32 or 48 numbers, by the level, take the portable forms.
  - **Buffers.** Where the caller's arrays begin at a cache line, the stages between the first and the last one take them in turn with one buffer, where they would take two buffers. More of a transform of some thousand numbers then stays in the first cache.
  - **Where the arrays lie.** A transform is fastest where each array begins at a cache line, and where no two of them begin within about 1 KB of one another, counted within a page of 4 KB. Processors compare addresses by their last 12 bits first. A read can therefore wait for a write to another array, of which these bits are the same. On AMD's Zen 4, this made a real transform of 16,384 numbers take up to 1.3 times as long.
- **Bluestein's algorithm** takes a length with a prime factor above 7 where a fixed count of operations finds it cheaper (Rabiner, Schafer and Rader 1969). The count is of vectors of 4, whose operations cost the same whether or not all their places hold numbers: a prime from 23 on goes this way, whose butterfly by itself would have one number in each block. With the chirp $`w_m = \mathrm{e}^{-\pi\mathrm{j}\,m^2/n}`$, the transform becomes a convolution, which transforms of the least length $`L \ge 2n - 1`$ that is a multiple of 8 and has no prime factors but 2, 3 and 5 take circularly. Each $`w_m`$ takes its phase from the integer $`m^2 \bmod 2n`$, exactly.
- **The real transform** of an even length $`n = 2h`$ takes the complex transform of $`z_m = x_{2m} + \mathrm{j}\,x_{2m+1}`$, of length $`h`$, and one pass that separates its even and odd parts; that of an odd length takes the complex transform of the same length.
- **Twiddles** are computed when the plan is made, in double-double. The angle of $`k/n`$ of a turn is reduced to its octant with integers alone, and its distance from the octant's start or end, at most $`\pi/4`$, goes through the Taylor series of the cosine and the sine; a table of $`n`$ of them comes from about $`2\sqrt{n}`$ such values and their products. Rounded once, each twiddle is the binary64 nearest to its exact value unless that lies within $`2^{-100}`$ of itself of a midpoint, and errs by at most $`\mu = u\,(1 + 2^{-40})`$ of itself, $`u = 2^{-53}`$. libm takes no part, as its accuracy is not specified.
- **The bound:** each plan bounds its own error. The computed transform $`\hat{y}`$ of $`x`$ lies within $`s\,\lVert x\rVert_2 + f`$ of the exact transform $`y`$ in the 2-norm wherever nothing overflows, $`f`$ bounding what roundings below the normal numbers add. So each of its bins does too, from 0 Hz to the Nyquist frequency. A stage of radix $`R`$ errs by at most $`\eta`$ of its output's norm: its twiddles' products, each within $`2u`$ (Jeannerod et al. 2017), and its butterfly, within $`c(R)\,u`$; the first stage, whose twiddles are 1, by the latter alone. As each stage is $`\sqrt{R}`$ times a unitary map, the stages' errors compound to $`\varepsilon`$ of the transform's norm, $`\sqrt{n}\,\lVert x\rVert_2`$ (Higham 2002, §24.1).

```math
\eta = 2u + \mu\,(1 + 2u) + c(R)\,u\,(1 + 2u + \mu\,(1 + 2u)), \qquad \varepsilon = \prod_i (1 + \eta_i) - 1, \qquad s = \varepsilon\,\sqrt{n}
```

- $`c(R)`$, which `scripts/fft_constants.py` derives, is 1, 2 and 4.615715 for radices 2, 4 and 8, the sums of the errors of their levels of additions. A level is $`\sqrt{2}`$ times a unitary map and rounds each part of its output once, so that it errs by at most $`u`$ of its output. The last level of radix 8 takes half of its additions with a sum, rounded before, times $`\sqrt{1/2}`$, which binary64 holds within $`0.615715u`$ of itself: it errs by at most $`2.615715u`$.
- For the odd radices 3, 5 and 7, $`c(p)`$ is 4.163332, 5.774946 and 7.399778, derived from the operations of the butterfly: with $`W`$ the matrix of the values that its roundings round and $`G`$ that of the ways by which their errors reach its outputs, $`c(p) = \lVert G\rVert_2\,\lVert W\rVert_2/\sqrt{p}`$. For a greater prime the plans take the bounds of the two norms below, which come from Parseval's identity. $`\eta`$ is raised by $`2^{-30}`$ of itself for the terms of second order.

```math
\lVert G\rVert_2^2 \le \frac{5p}{2} - 1, \qquad \lVert W\rVert_2^2 \le 2 + \frac{1}{2\,\sin^2(\pi/(2p + 4))} + \frac{p(p - 1)}{4} + \frac{3p}{2}
```

- **Bluestein's bound** adds the chirp's products and the errors of the transforms of length $`L`$, carried through the convolution. It bounds the transform of $`x_m w_m`$ by $`\lVert x\rVert_1 \le \sqrt{n}\,\lVert x\rVert_2`$, so that it holds for every input, at the price of growing as $`\sqrt{n}`$ against the transform. **The real transform's bound** adds the pass over its even and odd parts to the bound of its complex transform.
- Examples of $`s/(\sqrt{n}\,u)`$: 22.2 for $`n = 1024`$, 37.5 for 65536, 30.9 for 1000 and 22.4 for the prime 19; through Bluestein's algorithm, 1412 for 1009 and 23624 for 65537.
- **The root mean square** of the error over noise, as a check beside the bound (§1), is at most $`c\,u\sqrt{\log_2\,n}`$ of that of the transform: $`c = 0.8`$ where no prime factor of the length is above 7, 1.3 with one of up to 19, and 1.7 through Bluestein's algorithm.
- Running a plan allocates nothing: the caller hands it a scratch buffer, so that one read-only plan can serve several nodes.
- The tests check the twiddles against mpmath at 300 bits (`scripts/twiddle_references.py`), and the transforms against references in double-double, themselves checked against plain sums: at every length up to 300 and at longer ones, primes that Bluestein's algorithm takes among them, on numbers of every size and on subnormal ones, within the bounds. The kernels of every level are measured so at every length up to 1100 that they serve and at longer ones.
- **Both ends of the spectrum** are tested by sinusoids whose transforms are geometric series in closed form: right beside 0 Hz and right beside the Nyquist frequency ($`2^{-30}`$ cycles per sample away), between two bins, and of 0, 1, 2, about $`n/2`$ and $`n - 1`$ whole cycles, at lengths up to 65,537. Every bin lies within the bound, and the inverse transform gives a sinusoid back from each of these bins alone.

### 2.9 Elementary functions

- The elementary functions are a crate of their own, `mutos-math`, the lowest layer of the computing, which depends on nothing. It has functions of signals, which nodes and kernels call for every sample, and functions of plans.
- libm takes no part in either. Its results and its speed differ from one system to the next, and its accuracy is not specified.

#### Functions of signals

Each errs by little more than half a unit in the last place (ulp) of the exact value, the least that one rounding can. Beside the bounds stand the largest errors known of the systems' own functions (Gladman and others 2026: GNU libc 2.44, macOS 26.5.2 and Visual Studio 2026), where a system has the function or one like it, $`10^x`$ and $`\log_{10}\,x`$ for those in dB.

| Function | Value | Error at most, ulp | GNU | Apple | Microsoft |
| --- | --- | --- | --- | --- | --- |
| `sin2pi`, `cos2pi`, `sin_cos_2pi` | $`\sin\,2\pi x`$, $`\cos\,2\pi x`$, and both | 0.503 | 1.86 | 1.53 | |
| `tanpi` | $`\tan\,\pi x`$ | 0.506 | 2.85 | 3.96 | |
| `exp2` | $`2^x`$ | 0.505 | 0.511 | 0.521 | 0.505 |
| `exp` | $`\mathrm{e}^x`$ | 0.506 | 0.511 | 0.521 | 1.50 |
| `db_to_gain` | $`10^{x/20}`$ | 0.507 | 0.513 | 0.521 | |
| `exp2m1` | $`2^x - 1`$ | 0.504 | 1.93 | | |
| `log2` | $`\log_2\,x`$ | 0.504 | 0.548 | 0.515 | 0.812 |
| `gain_to_db` | $`20\,\log_{10}\,x`$ | 0.506 | 1.62 | 0.514 | 0.633 |
| `log2p1` | $`\log_2(1 + x)`$ | 0.507 | 1.88 | | |
| `tanh` | $`\tanh\,x`$ | 0.504 | 0.500 | 0.613 | 1.33 |
| `ln_cosh` | $`\ln\,\cosh\,x`$ | 0.504 | | | |

- **Two forms:** a function of one number, which is inlined where it is called, and one of a slice of any length, in place (`mutos_math::slices`), by the kernels of a level (DESIGN §7.3) or in portable loops. The sine and the cosine of a slice of phases come into two. All of these keep the bounds.
- **The root mean square** of the errors, over arguments spread evenly, is that of one rounding, $`1/\sqrt{12} \approx 0.289`$ ulp.
- **A table and a polynomial:** each function looks up its value at a number close to the argument, and a polynomial gives the little that is left (Tang 1989, 1990; Muller 2016).
  - The powers take $`2^{i/128}`$ from the table, and a polynomial of four terms for what lies within half a step of it. $`2^x - 1`$ takes the 1 away before the small terms are added.
  - The logarithms have, for each of 128 intervals of the mantissa $`z`$, a number $`c`$ of few bits close to $`1/z`$, and its logarithm. $`r = zc - 1`$ is then exact and at most 0.0053 in size, and a polynomial of seven terms gives $`\log_2(1 + r)`$. In the interval about 1, $`c`$ is 1, so that a logarithm near 0 keeps its relative accuracy.
  - The sine and the cosine take both at a 128th of a turn from the table, and polynomials of three terms for the angle that is left, by the addition theorem. The phase is in turns, as only then its reduction is exact. The tangent is their quotient.
  - $`\tanh\,x`$ and $`\ln\,\cosh\,x`$ have a row of the table for each interval of $`\lvert x\rvert`$: a number $`c`$ of it, the function and its derivative there, and a polynomial of eight terms of its own for the rest. So they take neither a division nor a logarithm, and one number by itself takes a quarter to half of the time that it would by way of $`\mathrm{e}^x`$. $`c`$ is a number at which the function lies within about a thousandth of an ulp of a binary64, and its derivative close to one too (Gal 1986), so that no second parts are needed. The intervals of $`\ln\,\cosh\,x`$ are as wide as $`x`$ is large, as the function is about $`x^2/2`$ where $`x`$ is small.
- **One rounding that counts:** the two largest terms are summed by a fused operation, and a second one gives what its rounding left. The other terms, some thousandths of these, are added to that, and the last addition alone rounds at the size of the result.
- **The kernels take a slice in batches,** and a batch in two or three loops, one after the other:
  - The first loop reduces the arguments, and leaves in the first cache what the next one takes: what is left beside a row of the table, and where that row is. In a single loop, the operations that wait for a row fill the processor's schedulers, and its units stand idle.
  - Where a row is goes to the registers of addresses through memory. Moving it there directly would take the units that compute.
  - One test a batch finds the arguments that take another way, such as NaN, the infinities and the subnormal numbers. The function of one number then takes the whole batch.
  - Vectors of 512 bits serve slices of 32 numbers and more on AMD's processors, and of 64 and more on Intel's. Shorter slices, and what whole vectors leave of a longer one, take vectors of 256 bits. The fixed part of a call takes less time with these. And the numbers of a slice have often just been written by such vectors, as the phases that a node computes: a read of 512 bits cannot take its value from two writes on their way to the cache, and has to wait for them.
  - Intel's processors take every shuffle of 512 bits at one port. There, the polynomials of $`\tanh\,x`$ and $`\ln\,\cosh\,x`$ have a loop of their own, which takes what is left of the arguments, and its square, from the first cache in the order in which it needs them, in place of shuffling them. AMD's processors have two units for shuffles, and lose by this.
- **The order of a polynomial's operations:** a function of one number adds the terms in pairs, so that fewer operations wait for one another. The kernels, which always have other numbers to go on with, take Horner's scheme. In $`\tanh\,x`$ and $`\ln\,\cosh\,x`$, where each number has a polynomial of its own, they too take pairs: all those of a row at once, before the numbers of several rows are put side by side, which takes fewer shuffles. In vectors of 512 bits, the terms two powers apart are summed first: two rows can then go side by side by shuffles within lanes of 128 bits, which cost the least.
- **The polynomials** are nearly the best ones by the largest error, found by Lawson's method (Rice and Usow 1968), their coefficients rounded one after another. Those of $`\tanh\,x`$ and $`\ln\,\cosh\,x`$, one a row, meet the functions at the points where the errors of the best ones would be 0. `scripts/math_tables.py` writes them and the tables. What they leave out is below 0.0003 ulp, and below 0.003 ulp for these two.
- **The bounds** come from an analysis, not from measurements: in every row of the tables, `scripts/math_bounds.py` takes the function's formula in high precision, for what it leaves out, and then goes through the operations in their order, and adds what each rounding can do to the result at the worst. Where the forms take a polynomial's operations in two orders, it counts the one that may err by more. The table above has its results, rounded up.
- **At the ends:** a pole gives an infinity, and NaN gives NaN. A power below the normal numbers is still rounded once, to a multiple of $`2^{-1074}`$. The other functions may err by up to 2 ulp, or by $`4 \times 2^{-1074}`$, where their results are below $`2^{-900}`$ in size, as only results of arguments as small are. The sign of a zero is not promised.
- **The tests** hold the function of one number, and that of slices at every level, to the bounds at some 18 million drawn arguments, over whole domains, near the zeros and at the ends, and on the values of mpmath, and the root mean square within 1 % of that of one rounding. The exact values come from the functions of plans.

#### The time of one number

In the geometric mean, a function of one number takes from 0.46 to 0.67 of the time that the system's own takes. Only `tanpi`, on three systems, and `exp2m1`, on one, take longer than these. The table has these ratios, less being faster: medians on GitHub's runners, over the kinds of processors that each system has there. Where a system has no such function, what takes its place is timed, such as its sine of $`2\pi x`$.

| Function | GNU, x86-64 | GNU, AArch64 | Microsoft, x86-64 | Microsoft, AArch64 | Apple |
| --- | --- | --- | --- | --- | --- |
| `sin2pi` | 0.32 | 0.53 | 0.47 | 0.53 | 0.53 |
| `cos2pi` | 0.32 | 0.51 | 0.48 | 0.69 | 0.51 |
| `tanpi` | 0.79 | 1.08 | 0.98 | 1.10 | 1.02 |
| `exp2` | 0.59 | 0.95 | 0.50 | 0.93 | 0.50 |
| `exp` | 0.69 | 0.87 | 0.48 | 0.90 | 0.47 |
| `db_to_gain` | 0.21 | 0.24 | 0.14 | 0.23 | 0.37 |
| `exp2m1` | 0.61 | 0.82 | 0.73 | 1.28 | 0.83 |
| `log2` | 0.88 | 0.88 | 0.45 | 0.85 | 0.62 |
| `gain_to_db` | 0.53 | 0.66 | 0.67 | 0.59 | 0.66 |
| `log2p1` | 0.70 | 0.73 | 0.65 | 0.84 | 0.64 |
| `tanh` | 0.36 | 0.38 | 0.38 | 0.58 | 0.81 |
| `ln_cosh` | 0.33 | 0.40 | 0.21 | 0.36 | 0.39 |
| Geometric mean | 0.49 | 0.62 | 0.46 | 0.67 | 0.59 |

#### The time of slices

The table has how many cycles a number takes in slices of 512: medians on GitHub's runners, each processor at the level that it takes (DESIGN §7.3). A chain of operations on integers, timed beside the functions, tells the clock.

| Function | Zen 5 | Zen 4 | Zen 3 | Granite Rapids | Emerald Rapids | Ice Lake | Neoverse V3 | Neoverse N2 | Apple M1 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `sin2pi` | 1.8 | 3.0 | 3.8 | 2.7 | 2.8 | 3.8 | 7.9 | 8.6 | 3.8 |
| `cos2pi` | 1.8 | 3.0 | 3.9 | 2.7 | 2.8 | 3.7 | 7.9 | 8.6 | 3.7 |
| `sin_cos_2pi` | 2.6 | 4.3 | 5.4 | 3.9 | 3.9 | 5.1 | 12.0 | 12.5 | 5.2 |
| `tanpi` | 3.4 | 5.7 | 7.2 | 5.9 | 6.4 | 7.0 | 16.6 | 18.2 | 7.4 |
| `exp2` | 1.6 | 2.1 | 2.8 | 1.9 | 2.0 | 2.3 | 5.4 | 6.1 | 3.0 |
| `exp` | 1.6 | 2.2 | 2.8 | 1.9 | 2.0 | 2.4 | 6.1 | 6.8 | 3.1 |
| `db_to_gain` | 1.7 | 2.2 | 2.9 | 1.9 | 2.0 | 2.4 | 6.0 | 6.8 | 3.0 |
| `exp2m1` | 1.9 | 3.1 | 4.1 | 2.8 | 2.9 | 3.7 | 10.0 | 10.9 | 4.5 |
| `log2` | 2.2 | 3.5 | 4.9 | 3.1 | 3.1 | 4.1 | 9.3 | 11.6 | 4.6 |
| `gain_to_db` | 2.4 | 3.8 | 5.5 | 3.4 | 3.5 | 4.7 | 10.8 | 13.0 | 5.2 |
| `log2p1` | 2.7 | 4.7 | 6.2 | 3.7 | 3.8 | 5.3 | 12.5 | 15.4 | 6.2 |
| `tanh` | 3.0 | 5.1 | 6.2 | 4.5 | 4.4 | 5.5 | 9.5 | 10.7 | 4.7 |
| `ln_cosh` | 3.0 | 5.2 | 6.1 | 4.3 | 4.3 | 5.4 | 9.8 | 10.7 | 4.6 |

The kernels take from 0.44 to 0.68 of the time of the portable loops there, in the geometric mean over the functions.

On short slices, vectors of 512 bits may take longer than those of 256. The next table has their time where that of 256 bits is 1, in the geometric mean over $`\sin\,2\pi x`$ and $`2^x`$, by the length of the slice and the vectors that wrote it just before. The loops of the default build write by vectors of 256 bits (DESIGN §7.3).

| Slice, written by vectors of | Granite Rapids | Emerald Rapids | Zen 4 | Zen 5 |
| --- | --- | --- | --- | --- |
| 16 numbers, 256 bits | 1.62 | 1.70 | 0.98 | 1.33 |
| 16 numbers, 512 bits | 1.17 | 1.22 | 0.93 | 0.84 |
| 32 numbers, 256 bits | 1.21 | 1.35 | 0.92 | 1.11 |
| 32 numbers, 512 bits | 0.90 | 0.95 | 0.95 | 0.86 |
| 64 numbers, 256 bits | 0.94 | 0.98 | 0.92 | 0.79 |
| 64 numbers, 512 bits | 0.70 | 0.69 | 0.91 | 0.70 |

#### Functions of plans

- Plans that take elementary functions compute them in double-double (`mutos_math::elementary`): $`2^x`$, $`2^x - 1`$, $`\log_2\,x`$, $`\log_2(1 + x)`$ and the cosine and the sine of $`x`$ turns, of binary64 arguments and of double-double ones.
- Each function reduces its argument exactly and sums a series in double-double by Horner's scheme: $`2^x`$ takes $`\mathrm{e}^t`$ of $`t = f\,\ln\,2`$, $`f = x - \mathrm{round}(x)`$, by its Taylor series to $`t^{23}/23!`$, and $`2^x - 1`$ the same series less its first term where $`\lvert x\rvert \le 1/2`$, without the cancellation of $`2^x`$ and 1; $`\log_2\,x`$ takes the exponent of $`x`$ and $`2\,\mathrm{atanh}\,s`$ of $`s = (m - 1)/(m + 1)`$ for the mantissa $`m`$ in $`[1/\sqrt{2}, \sqrt{2}]`$, $`m - 1`$ exact, so that $`x`$ near 1 keeps its relative accuracy; and the cosine and the sine reduce $`x`$ by its nearest integer and its quarter, exactly, to at most $`\pi/4`$.
- The double-double operations are within these bounds of their results: a sum $`3u^2/(1 - 4u)`$ (Joldes, Muller and Popescu 2017), a product $`5u^2/(1 + u)^2`$ (Muller and Rideau 2022), a product and a quotient by a binary64 $`2u^2`$ and $`3u^2`$ (Joldes, Muller and Popescu 2017), the quotient of two $`10u^2 + 2u^3`$, taken as the quotient by the divisor's first part times one less the quotient of its parts, and the square root $`6u^2`$. So each function's double-double is within a few tens of $`u^2`$ of its value: rounded once, a binary64 result is the binary64 nearest to its value unless that lies within about $`2^{-90}`$ of itself of a midpoint, errs by at most $`\mu = u\,(1 + 2^{-40})`$ of itself, and below the normal numbers, where it is rounded once as a count of $`2^{-1074}`$, by at most $`2^{-1074}`$. Every zero that they give is +0.
- The tests check them on 5552 arguments against mpmath at 300 bits (`scripts/elementary_references.py`): every binary64 result the nearest binary64 to its value, every double-double result within its bound, and the special points and the seams of their forms.
### 2.10 Cosine transforms and the STFT

- The DCT-II, the DCT-IV and the MDCT are computed through the FFT (§2.8). An MDCT of a block of $`n`$ samples takes one complex FFT of length $`n/4`$ and rotations before and after it (Lincoln), far less than an FFT of length $`2n`$.
- The decoders of lossy codings and bit completion (NODES §2.6) share one MDCT.
- The STFT has its analysis and its synthesis as a pair. The window, its length and its hop can be set.
- The optimizations of §2.16 take windows and hops that make a **Parseval tight frame**, in which the synthesis is the adjoint of the analysis, so that their proximal maps stay simple. The part finds out whether a choice makes one, and computes the factor that normalizes it.

### 2.11 Resampling by other ratios

- **A rational ratio** is divided into a power of 2 (§2.1) and a remainder $`L/M`$, made by a polyphase filter of a windowed sinc. The work of the polyphase stage grows with its rate, so it stands at the lowest rate of the chain.
  - It stops everything from the Nyquist frequency of the lower one of the two rates on, so that halfbands serve for the power of 2 (`Plan::within`, §2.1).
  - From 44.1 to 96 kHz, for instance, the ratio is $`2 \times 160/147`$: first $`160/147`$, to 48 kHz, and then one halfband. The signal has nothing above 22.05 kHz then, and the halfband's transition lies from there to 25.95 kHz.
- **For any other ratio,** the windowed sinc is kept as a table of fine steps, and interpolated between them (Smith). The error of this interpolation counts in the bound.
- **What folds, the images and the ripple of the passband are bounded together,** through all stages and up to the Nyquist frequency. The width of the transition band is shown in hertz (DESIGN §6.3).
- The length of the filter, its window and that window's parameters, its transition band, the step of the table and the interpolation in it can all be set. The phase can be linear or minimum. Coefficients of minimum phase are made from those of linear phase, by the cepstrum.
- The delays of all stages are summed, and reported as the node's (NODES §1.1).

### 2.12 Fractional delays

- **A windowed sinc** gives the band-limited signal at the delayed time, which is the exact result (NODES §1.9). Laakso and others (1996) survey such filters.
- **The bound** is the largest difference between its response and that of the ideal delay by $`\tau`$ samples, $`\mathrm{e}^{-\mathrm{j}\omega\tau}`$, over the whole passband and for every fraction of a sample. The transition band lies right below the Nyquist frequency, and its width is shown in hertz.
- **Other interpolators are not used** (NODES §1.10). The table has the frequency up to which the error stays 100 dB below the signal at the worst fraction of a sample. From some 32 taps on, the windowed sinc comes nearer to the Nyquist frequency, 0.5 cycles per sample, than any of the others, and how near can be set. 480 taps are 5 ms to either side at 48 kHz.

| Interpolator | Frequency, cycles per sample |
| --- | --- |
| Linear | 0.0014 |
| Lagrange's, of 16, 32 and 64 taps | 0.18, 0.26 and 0.33 |
| Thiran's allpass filters, of order 4, 8 and 16 | 0.087, 0.17 and 0.25 |
| Windowed sinc, of 16, 32, 64, 256 and 480 taps | 0.12, 0.32, 0.41, 0.48 and 0.49 |

- **Where the delay moves,** as in a chorus or by the Doppler effect, it stretches or squeezes the signal in time, and what is squeezed can pass the Nyquist frequency. The transition band is then lowered by the largest rate at which the delay shrinks.

### 2.13 Dynamics

Compressors, limiters, gates and envelope followers are built of these parts, divided as by Giannoulis and others (2012).

| Part | What can be set |
| --- | --- |
| Detecting the level | Peak, RMS with its window, or true peak (§2.14) |
| Computing the gain | Threshold, ratio and width of the knee, for compression and expansion |
| Its course in time | Attack and release, in the linear domain or in dB, before or after the gain is computed, and the kind of release |
| Lookahead | A delay (§2.12) in the path of the signal |

### 2.14 Metering

- **Loudness** follows ITU-R BS.1770-5: the K-weighting (two second-order sections, §2.3), the weights of the channels and the gating. Its annexes for advanced layouts of loudspeakers and for object-based audio serve spatial audio (DESIGN §2.4).
- **The measures of EBU R 128 and the loudness range** follow EBU R 128 and EBU Tech 3342.
- **True peaks** are found by oversampling (§2.1), as annex 2 of BS.1770-5 describes. At $`n`$ times the rate, a peak of a signal within the band of the base rate is at most $`1/\cos(\pi/2n)`$ times the largest sample (Boche and Wunder 2002): 0.688 dB more at 4 times, and 0.042 dB at 16 times. What the oversampling filter errs by comes on top of that.
- The test signals of these standards check them.

### 2.15 Reverberation

- **Feedback delay networks (FDN)** join several delay lines by a feedback matrix (Jot and Chaigne 1991). A Hadamard matrix takes $`O(N\,\log\,N)`$ operations for $`N`$ lines, a Householder matrix $`O(N)`$.
- **Scattering:** where the matrix consists of lossless FIR filters, the reflections spread in time, and the density rises without more delay lines. With sparse matrices of ±1 after velvet noise, on 16 lines, the time until the reverberation is dense fell to about a tenth of that of a usual FDN (Schlecht and Habets 2020).
- **Networks of few lines without colouration:** the matrix and the gains of about four lines are optimized offline, for a flat spectrum and a dense response (Dal Santo and others 2024). The result is saved as ordinary parameters.
- **An FDN from a measured impulse response** is to come later: the decay of its energy is estimated, and a network of six lines made after it (RIR2FDN, Dal Santo and others 2024).

### 2.16 Optimization

- **Proximal maps:** soft thresholding for the $`\ell_1`$ norm, the projection onto intervals, squared norms.
- **Convex problems** are solved by the primal-dual method of Chambolle and Pock, by Douglas and Rachford's, or by FISTA. **Problems that are not convex** are solved by Levenberg and Marquardt's method, from initial values that a convex problem gives (NODES §3.1).
- The number of iterations, the step sizes and the conditions for stopping can be set.
- **Bit completion** (NODES §2.6) can keep every sample inside its interval, or allow it outside at a penalty. For both, sparsity of the analysis and of the synthesis, and penalties convex and not, have been compared (Záviška and others 2021).
- **The term that takes the phase into account (PHADQ)** is the $`\ell_1`$ norm of the differences in time between Gabor coefficients whose phases are corrected by the instantaneous frequency (Kovanda and Rajmic 2025).
  - In its authors' evaluation, its signal-to-distortion ratio was below that of sparsity, with 60 iterations instead of 500.
  - The terms are compared by that ratio, on real media, and not by listening tests (DESIGN §6).
- **How far a solution of a convex problem is from the optimum** is bounded by the duality gap, by which the iterations stop.

### 2.17 Optimization over sequences: shortest paths

A problem that chooses in the order of time, such as the notes of a melody, can be solved exactly as a shortest path, if every rule looks back only over a bounded stretch. With $`x_n`$ the choice at step $`n`$, and $`s_n`$ the state, which holds what the rules have to remember, the sum of the penalties is

```math
J(x) = \sum_{n=1}^{N} c_n(s_{n-1}, x_n), \qquad s_n = g_n(s_{n-1}, x_n)
```

For every state, only the least penalty of reaching it is kept (dynamic programming). The work is the product of the length, the number of states and the number of choices. It grows in proportion to the length, where trying every sequence grows exponentially.

- **Rules are written as automata.** Each rule is a small finite automaton, and all of them side by side make the state. This is the idea of the constraints `regular` (Pesant 2004) and `cost-regular` (Demassey and others 2006).
- **Penalties are integers,** so that sums compare exactly, and the result can be checked against an exhaustive search.
- **Priorities are pairs, compared in lexicographic order:** first how often strict rules are broken, then the sum of the rest. Where strict rules cannot all be kept, the answer is the one that breaks the fewest, not "no solution".
- **Several answers:** the $`k`$ shortest paths (Eppstein 1998) are mostly alike. To find different ones, the choices of the answers already given are penalized, and the problem is solved again.
- **A set number of changes:** when the state counts the choices that differ from a given sequence, one computation finds the best sequence with no change, with one, with two, and so on.
- **The limit:** relations between notes far apart, as in imitation, make the number of states grow exponentially with the distance.

### 2.18 Counterpoint

The notes of one voice are chosen against voices that stay (DESIGN §3.7). Time is a grid, of quarter notes for instance. At each point, a new note begins, the last one goes on, or there is a rest. Machine learning takes no part.

| Kind of rule | Examples |
| --- | --- |
| Notes that sound together | Consonances on strong beats. Imperfect consonances rather than perfect ones |
| The motion of two voices | No parallel fifths and octaves. Contrary motion is preferred |
| The line of one voice | No leaps of an augmented fourth or a seventh. After a leap, a step back. A range that is not too wide |
| Dissonances | Passing notes go by in steps. Suspensions are prepared, and resolved a step downwards |

All of these can be judged from about the last two notes and their lengths, so §2.17 applies. Most of the traditional rules follow from a few principles of hearing (Huron 2001). MUTOS's explanations of the rules, and its first set of weights, go back to these.

| What is sought | How | Is it the least? |
| --- | --- | --- |
| One voice, the others given | A shortest path | Yes |
| Two voices together, note against note | A shortest path over pairs of states | Yes |
| Two voices in free rhythm, three voices or more | One or two voices at a time solved exactly, from many starting points | Not proven, which the screen says (NODES §3.1) |

- **Two voices are solved together because improving them in turn falls short.** For the six cantus firmi of Fux, note against note, improving one voice at a time reached the least penalty from only 0 to 94 of 200 random starting points.
- **The least penalty does not make the best music.** By one set of penalties, an example of Fux's own costs 56, where the least is 24, and the authors find that melodies of low cost resemble one another (Sprockeels and others 2023). MUTOS therefore offers several different candidates, and shows which rule is touched where.
- **A weighted sum alone can hide a grave fault:** many light ones can cost as much. Strict rules therefore come first in the order of priorities (§2.17).
- The tests use the examples in Fux's edition of 1725.

| Earlier work | Voices | Treatment of the rules | Method |
| --- | --- | --- | --- |
| Schottstaedt 1984 | All five species, several voices | Sums of penalties | Recursion with pruning, best-first search |
| Herremans and Sörensen 2012 | Fifth species, two voices | A weighted sum of 38 scores | Variable neighbourhood search |
| Komosinski and Szachewicz 2015 | First species, two voices | Dominance among 7 criteria, without weights | Exhaustive enumeration |
| Sprockeels and others 2023 | All five species, two voices | Constraints, and a sum of costs that the user can change | Constraint programming |

### 2.19 Rendering spatial audio

The scene (DESIGN §2.4) is rendered for loudspeakers at any places and for headphones. The method can be chosen.

| From | To | Default | Also |
| --- | --- | --- | --- |
| Objects | Loudspeakers | VBAP (Pulkki 1997), with MDAP (Pulkki 1999) for the spread of a source | DBAP (Lossius and others 2009), which assumes no place of the listener, for installations |
| Ambisonics | Loudspeakers | AllRAD (Zotter and Frank 2012), which also suits irregular layouts and those that cover a part of the sphere | |
| Ambisonics | Headphones | Least squares of the difference from the head-related transfer functions, which are complex | MagLS (Schörkhuber and others 2018), which above a given frequency gives up the phase between the ears, and takes least squares of the difference of the magnitudes |

- Other methods (EFAP, wave field synthesis) may come later. Before a method is made, it is checked for patents.
- Head-related transfer functions are read from SOFA files (AES69). MUTOS reads the parts that it needs by itself, in the media reader (DESIGN §11.7), as the library for the container (HDF5) is a large body of C.
- The axes of Ambisonics (x to the front, y to the left) differ from those of MUTOS (DESIGN §2.4). The encoder converts between them, and nothing else sees them.
- The tests compare with the renderer of ITU-R BS.2127, through its implementations by the EBU, which are used in the CI alone.

### 2.20 The time of a tempo curve

The tempo map (DESIGN §4.2) tells on which second a beat falls, and which beat falls on a second. For a curve, that takes an integral.

With $`t`$ from 0 to 1, $`x(t)`$ is the part of the segment that has passed, and $`y(t)`$ the tempo there in beats a minute. Both are cubic polynomials. Up to $`t`$, a segment of $`n`$ beats takes

```math
S(t) = 60\,n \int_0^t \frac{x'(\tau)}{y(\tau)}\,\mathrm{d}\tau
```

seconds. For a beat, $`t`$ comes from solving $`x(t) = u`$, with $`u`$ the beat's part of the segment. For a second, it comes from solving $`S(t) = s`$. Both are solved by Newton's method, and by halves wherever a step of it would leave the interval in which the solution lies.

**The integral is taken by quadrature, not in closed form.** The closed form is a sum of logarithms over the roots of $`y`$, whose terms cancel where roots lie close together or far away. Quadrature adds up terms of which none is below 0, and serves every shape alike. The tests take the closed form as their reference, with 6000 bits.

#### The quadrature

- **Pieces:** the curve is cut into pieces, and each is integrated by the rule of Gauss and Legendre with 24 nodes, in double-double.
- **How short a piece has to be:** in the complex plane, the disc around the middle of the piece with a radius of $`17/8`$ of its half length is taken. On it, $`y`$ may differ from its value in the middle by at most half of that. A piece on which it differs by more is cut in halves.
- **Usual curves** take from 1 to 6 pieces. One that all but stops takes more, some 150 where it comes down to $`10^{-7}`$ beats a minute.

What a rule of $`N`$ nodes leaves out is bounded whatever the curve:

- The rule is exact for polynomials up to degree $`2N - 1`$. Its error is therefore at most 4 times that of the best such polynomial.
- The disc holds the ellipse whose foci are the ends of the piece and whose half axes add up to $`\rho = 4`$ half lengths. For a function that is analytic there and at most $`M`$ in size, the best polynomial of degree $`k`$ errs by at most $`2M\rho^{-k}/(\rho - 1)`$ (Trefethen 2008).
- $`x'`$ is a quadratic polynomial that is not below 0 on the piece. Anywhere on the disc, it is less than 15 times its mean on the piece. $`1/y`$ is less than 3 times its least value there.
- All in all, a piece errs by at most $`60 \times 4^{-(2N - 1)}`$ of its time.

| Nodes | The bound, of the time | The largest error of 68 curves, of the time |
| --- | --- | --- |
| 8 | $`2^{-24}`$ | $`2^{-41}`$ |
| 12 | $`2^{-40}`$ | $`2^{-63}`$ |
| 16 | $`2^{-56}`$ | $`2^{-84}`$ |
| 20 | $`2^{-72}`$ | $`2^{-104}`$ |
| 24 | $`2^{-88}`$ | $`2^{-126}`$ |

With 24 nodes, what is left out of each of these curves is less than the rounding of double-double.

#### What is promised

- **The seconds of a beat** err by at most $`2^{-87} + m\,2^{-104}`$ of those that the segments from beat 0 to there take, $`m`$ of them. An hour from beat 0, that is less than $`10^{-22}`$ seconds.
  - Where the tempo holds, only the beats between the two count. Such a segment is counted from its beat nearest to beat 0, so that nothing cancels, however far away its points lie.
  - A segment whose tempo changes counts as a whole. Where the beat or beat 0 lies within one, the seconds that $`2^{-98}`$ of its length takes there are added: the rounding of the place in the segment.
- **Where a handle lies below 0,** terms of $`y`$ cancel. The seconds are then those of a curve whose four tempi differ from the given ones by at most $`2^{-100}`$ of themselves.
- **The beat of a second** is one whose seconds lie so close to the given one, but for $`2^{-100}`$ of itself, or of the point that its segment begins at, where the tempo changes there and that point lies farther from beat 0.
- **Tempi lie between** $`2^{-400}`$ **and** $`2^{400}`$ beats a minute. Beyond these, digits of the double-doubles would fall below the normal numbers of binary64.
- **The time:** on an i7-1360P, a beat takes 0.02 µs to place where the tempo is held, 0.5 µs on a straight line and 1.2 µs on a curve. The beat of a second takes from 2 to 6 µs on the latter two.

#### Curves that are refused, and three laws

A curve runs back in time where $`x'`$ is below 0. With $`x_1`$ and $`x_2`$ the places of its handles, it does not if and only if $`x_1 \ge 0`$, $`x_2 \le 1`$, and either $`x_1 \le x_2`$ or $`(x_1 - x_2)^2 \le x_1(1 - x_2)`$. The handles may thus stand in reverse order, as long as the curve is at most upright at one point.

Where a power $`T^q`$ of the tempo is a straight line over the beats, the course from $`T_0`$ to $`T_1`$ is a cubic Bézier curve exactly, for $`q`$ up to 3. The tempi of its handles lie at one and two thirds of the way from $`T_0`$ to $`T_1`$, and their places are these:

| $`q`$ | The course | $`x_1`$ | $`x_2`$ |
| --- | --- | --- | --- |
| 1 | Even over the beats | $`1/3`$ | $`2/3`$ |
| 2 | Even in time, as a body under a constant force | $`(2/3)\,T_0/(T_0 + T_1)`$ | $`x_1 + 1/3`$ |
| 3 | As a body braked at a constant power | $`T_0^2/(T_0^2 + T_0 T_1 + T_1^2)`$ | $`1 - T_1^2/(T_0^2 + T_0 T_1 + T_1^2)`$ |

These are the laws by which Friberg and Sundberg (1999) described runners who come to a stop, and final ritardandi.

#### Fractions

- Beats and seconds are fractions whose numerators and denominators have 63 bits (DESIGN §4). What has no room among them is rounded to the nearest one that has, by its continued fraction (DLMF §1.12): the nearest is the last convergent that has room, or the largest of the fractions on the way to the next one. Which of the two is nearer is told exactly, in integers.
- **A simple fraction comes back.** The beat that is computed for a second is rounded to the nearest fraction. Every other fraction lies at least $`2^{-63}/q`$ away from one with the denominator $`q`$, which is far more than what the computation errs by. The second on which a simple beat falls therefore leads back to that beat exactly.
- **Proved:** for all fractions and all double-doubles that there are, nothing of this overflows or panics, by Kani (DESIGN §13.4). A step of the search for the nearest fraction is proved for limits of 8 bits, as solvers take too long with more; the tests go on from there.
- **The tests** hold the seconds, the beats and the tempi to what is promised here: on 61 maps by the closed form in mpmath, and on any maps, drawn at random and by fuzzing, by another integration. This takes the integrand's Taylor series, and bounds its own error, what the series leaves out and the roundings, for every curve.

### 2.21 Between two points of a control

A control (DESIGN §4.4) has its values at points, and those between two of them are computed from the definition of the way. With $`u`$ from 0 to 1, the part of the way that has passed:

| Way | The value |
| --- | --- |
| Straight, in a linear space | $`(1 - u)\,a + u\,b`$ |
| Straight, in a logarithmic space | $`2^{(1 - u)\,\log_2\,a + u\,\log_2\,b}`$ |
| Straight, for an angle | $`a + u\,d`$, with $`d`$ the difference $`b - a`$ less whole rounds, above −180° and up to 180° |
| Curve | $`y(t)`$, or $`2^{y(t)}`$ over logarithms, where $`x(t) = u`$ (§2.20) |
| Swell | $`20\,\log_{10}\,m`$, with the amplitude $`m = (1 - u)\,10^{a/20} + u\,10^{b/20}`$, or that on a curve of such amplitudes |
| Around the listener | The distance $`(1 - u)\,\Vert a\Vert + u\,\Vert b\Vert`$ in the direction that has made the part $`u`$ of the turn |
| Straight, for an orientation | The quaternion that has made the part $`u`$ of the turn, from $`a`$ to the nearer one of $`b`$ and $`-b`$ (Shoemake 1985) |

**A turn is found by halves.** Halfway between two directions $`p`$ and $`q`$ of length 1 lies $`(p + q)/\Vert p + q\Vert`$. After 36 halves, what is left of the turn is so short that a straight line differs from the arc by less than the rounding. The usual formula, with $`\sin((1 - u)\,\omega)/\sin\,\omega`$ and $`\sin(u\,\omega)/\sin\,\omega`$, needs the angle $`\omega`$ first, and divides by next to nothing where the angle is small.

**A swell is computed over its loudest level,** so that no amplitude is above 1, however loud or quiet it is. Next to silence, the amplitude is small, and what it errs by is the more in decibels. The bound is therefore one of the amplitude.

**What has passed and what is left each come from the fractions.** The part $`1 - u`$ that is left is not taken from a rounded $`u`$, but divided from the exact difference of the two places. Taken from $`u`$, it would lose its digits near the end of the way. A position that comes from far away right up to the listener would then be off by more than the rounding of its distance there.

All of this runs in double-double, on numbers divided by a power of 2, so that nothing overflows between the largest and the least number of binary64.

| What | How far it may lie from the exact value |
| --- | --- |
| Numbers, levels and angles, and each axis of a position on a straight line | Half a unit in its last place, and $`2^{-88}`$ of the largest of the values between which it lies |
| The same on a curve | As far from the value at a place within $`2^{-100}`$ of the segment |
| Levels on a swell | As far from the level of an amplitude that lies within $`2^{-98}`$ of the largest one from the exact amplitude |
| Positions around the listener, orientations | $`2^{-52}`$ of their size, and the least number of binary64 |

- A turn is refused where the sum of its two directions is shorter than $`2^{-45}`$, as the rounding would then decide in which plane it lies.
- The tests hold 1,184 values to these bounds, by mpmath at 400 bits, among them values at both ends of binary64, and at places $`2^{-59}`$ of the way from either point.

### 2.22 Names, heights and rows

**How high a name sounds in a tuning** (DESIGN §4.5) comes from the note of the scale that has its letter and the nearest sign:

```math
h = 69 + 12\,\log_2\,\frac{f}{440} + (s + k\,P + \delta) - (s_0 + k_0\,P + \delta_0)
```

- $`s`$ is the height of that note above the root, $`k`$ by how many periods $`P`$ the name lies higher, and $`\delta`$ what its sign has beyond that of the note.
- $`s_0`$, $`k_0`$ and $`\delta_0`$ are those of the reference, whose frequency is $`f`$.

The sums run in double-double. The result lies within $`2^{-97}`$ of the sum of the sizes of all these numbers, the 69 among them. The tests compare 340 heights with mpmath, for tunings by fifths, by small ratios, by the 53 commas of an octave and by bells without an octave, for frequencies at both ends of binary64 and octaves at both ends of 32 bits.

**A height is written by the letter of the nearest note,** among those of the key and those of the harmonic chromatic scale (DESIGN §4.5). Of two that are as near, the one counts whose letter is altered less, and then the lower one. The sign is by how much the height lies above the letter in its octave, to within half a unit in the last place.

On the **line of fifths** (Meredith 2007), … B♭ F C G D A E B F♯ …, on which each step to the right is a fifth up, the twelve notes of a major key are neighbours, from the minor second above the root, five steps to the left of it, to the augmented fourth. So none of them is far from the key. In the Locrian mode, whose fifth is diminished, they lie one step further left.

**A form of a row** takes each number $`x`$ to $`t\,x + p`$, less whole multiples of the number $`n`$ of notes, and reads the row from another place or backwards. These are the operations by which twelve-tone rows are put into classes (Buongiorno Nardelli 2020), for any $`n`$. Where $`t`$ and $`n`$ have no common divisor, no two notes become one: of twelve, that holds for 1, 5, 7 and −1.

### 2.23 SHA-512

The one hash of MUTOS (DESIGN §11.5) is that of FIPS 180-4, and its authentication codes are those of FIPS 198-1 (DESIGN §11.8). There is one right answer, and the tests ask for it: the examples of the standard, the digests that OpenSSL has for every length from 0 to 272 bytes and for some up to a mebibyte, and any other message as a plain implementation has it that follows the words of the standard one by one.

A block of 128 bytes takes 80 rounds. Each needs a word of the block's **message schedule**, of which the first 16 are the block itself, and each later one comes of four before it. The rounds of a block follow one another, and so do the blocks. But the schedule of a block does not depend on the blocks before it.

- **Four schedules are made side by side** (Gueron and Krasnov 2012), a lane of a vector for each block. The rounds then read each word, with the constant of its round added, from memory.
- The rotations are written as shifts, as vectors of 64-bit numbers have no rotations on most processors, and compilers would take the numbers out of the vector for them.
- The function $`(a \land b) \oplus (a \land c) \oplus (b \land c)`$ of a round is computed as $`b \oplus ((a \oplus b) \land (b \oplus c))`$, where $`b \oplus c`$ is $`a \oplus b`$ of the round before.

## 3. Sources

Planning and execution:

- M. Frigo, S. G. Johnson, "The Design and Implementation of FFTW3," *Proceedings of the IEEE*, 93(2), 2005. https://math.mit.edu/~stevenj/papers/FrigoJo05.pdf

Multistage filters:

- R. E. Crochiere, L. R. Rabiner, "Further Considerations in the Design of Decimators and Interpolators," *IEEE Transactions on Acoustics, Speech, and Signal Processing*, ASSP-24(4), 296–311, 1976. https://web.ece.ucsb.edu/Faculty/Rabiner/ece259/Reprints/105_further%20considerations.pdf
- "Optimizing the Half-band Filters in Multistage Decimation and Interpolation," DSPRelated. https://www.dsprelated.com/showarticle/903/optimizing-the-half-band-filters-in-multistage-decimation-and-interpolation.php
- L. de Soras, HIIR (halfband IIR filters from polyphase allpass filters). http://ldesoras.free.fr/prod.html#src_hiir
- R. A. Valenzuela, A. G. Constantinides, "Digital Signal Processing Schemes for Efficient Interpolation and Decimation," *IEE Proceedings G*, 130(6), 225–235, 1983. https://doi.org/10.1049/ip-g-1.1983.0044
- J. F. Kaiser, "Nonrecursive Digital Filter Design Using the I₀-sinh Window Function," *Proceedings of the 1974 IEEE International Symposium on Circuits and Systems*, 20–23, 1974; its estimates as the documentation of MathWorks' `kaiserord` states them. https://www.mathworks.com/help/signal/ref/kaiserord.html
- G. Szegő, "Über einen Satz des Herrn Serge Bernstein," *Schriften der Königsberger Gelehrten Gesellschaft* 5, 59–70, 1928, as (2.1) of V. Totik, "Bernstein-Type Inequalities," *Journal of Approximation Theory*, 164(10), 1390–1401, 2012. https://doi.org/10.1016/j.jat.2012.03.002
- *NIST Digital Library of Mathematical Functions*: §10.25 and §10.37 (the modified Bessel functions), §20.2 and §20.7 (the theta functions and Jacobi's imaginary transformation), §22.2 (the Jacobian elliptic functions and the nome). https://dlmf.nist.gov/

IIR filters:

- R. Bristow-Johnson, "Audio EQ Cookbook," ed. R. Toy, W3C Working Group Note, 2021. https://www.w3.org/TR/audio-eq-cookbook/
- M. Vicanek, "Matched Second Order Digital Filters," 2016. https://www.vicanek.de/articles/BiquadFits.pdf
- S. J. Orfanidis, "Lecture Notes on Elliptic Filter Design," Rutgers University, 2006, as archived. https://web.archive.org/web/20220626012950/https://www.ece.rutgers.edu/~orfanidi/ece521/notes.pdf
- S. J. Orfanidis, "High-Order Digital Parametric Equalizer Design," *Journal of the Audio Engineering Society*, 53(11), 2005. https://aes2.org/publications/elibrary-page/?id=13397
- M. Holters, U. Zölzer, "Parametric Higher-Order Shelving Filters," EUSIPCO 2006. https://new.eurasip.org/Proceedings/Eusipco/Eusipco2006/papers/1568980789.pdf
- O. Aberth, "Iteration Methods for Finding All Zeros of a Polynomial Simultaneously," *Mathematics of Computation*, 27(122), 339–344, 1973. https://doi.org/10.1090/S0025-5718-1973-0329236-7
- W. E. Thomson, "Delay Networks Having Maximally Flat Frequency Characteristics," *Proceedings of the IEE, Part III*, 96(44), 487–490, 1949. https://doi.org/10.1049/pi-3.1949.0101
- S. H. Linkwitz, "Active Crossover Networks for Noncoincident Drivers," *Journal of the Audio Engineering Society*, 24(1), 2–8, 1976. https://aes2.org/publications/elibrary-page/?id=2649
- *NIST Digital Library of Mathematical Functions*: §18.34 (the Bessel polynomials), §22.7 (Landen's transformations). https://dlmf.nist.gov/

Partitioned convolution:

- W. G. Gardner, "Efficient Convolution without Input-Output Delay," AES, 1995. https://aes2.org/publications/elibrary-page/?id=7957
- G. Garcia, "Optimal Filter Partition for Efficient Convolution with Short Input/Output Delay," AES 113th Convention, Paper 5660, 2002. https://aes2.org/publications/elibrary-page/?id=11275
- F. Wefers, M. Vorländer, "Optimal Filter Partitions for Real-Time FIR Filtering using Uniformly-Partitioned FFT-based Convolution in the Frequency-Domain," DAFx-2011. https://dafx.de/paper-archive/details/fWi-8K36aSnULRLT-W7z2A
- F. Wefers, *Partitioned convolution algorithms for real-time auralization*, doctoral thesis, RWTH Aachen, 2015. https://doi.org/10.18154/RWTH-2015-02185
- J. A. Belloch, J. M. Badia, G. Leon, V. Välimäki, "Efficient Velvet-Noise Convolution in Multicore Processors," *Journal of the Audio Engineering Society*, 72(6), 2024. https://acris.aalto.fi/ws/portalfiles/portal/150959684/Efficient_Velvet-Noise_Convolution_in_Multicore_Processors.pdf

State variable filters:

- V. Zavalishin, *The Art of VA Filter Design*, rev. 2.1.2, Native Instruments, 2020. https://web.archive.org/web/20260201221722/https://www.native-instruments.com/fileadmin/ni_media/downloads/pdf/VAFilterDesign_2.1.2.pdf
- A. Simper, the linear trapezoidal SVF (Cytomic's technical papers), as explained with the implementation of chowdsp_utils. https://ccrma.stanford.edu/~jatin/chowdsp/chowdsp_utils/classchowdsp_1_1StateVariableFilter.html

The aliasing of nonlinear functions (with Trefethen 2008, below):

- J. D. Parker, V. Zavalishin, E. Le Bivic, "Reducing the Aliasing of Nonlinear Waveshaping Using Continuous-Time Convolution," DAFx-2016. https://dafx.de/paper-archive/details/vem_XXF5qBbfiWOH2RVVAA
- S. Bilbao, F. Esqueda, J. D. Parker, V. Välimäki, "Antiderivative Antialiasing for Memoryless Nonlinearities," *IEEE Signal Processing Letters*, 24(7), 2017. https://aaltodoc.aalto.fi/items/470aab15-1702-4ccf-a148-24e6173079fb
- L. Gabrielli, S. Squartini, "Simplifying Antiderivative Antialiasing with Lookup Table Integration," DAFx-2025. https://dafx25.dii.univpm.it/wp-content/uploads/2025/08/DAFx25_paper_30.pdf
- F. Esqueda, S. Bilbao, V. Välimäki, "Aliasing Reduction in Clipped Signals," *IEEE Transactions on Signal Processing*, 64(20), 2016. https://www.pure.ed.ac.uk/ws/files/26997332/07499828.pdf
- M. Holters, "Antiderivative Antialiasing for Stateful Systems," DAFx-2019. https://dafx.de/paper-archive/details/lp5GcJOo79OBkfcMfN3N_g
- V. Zheleznov, S. Bilbao, "Interpolation Filters for Antiderivative Antialiasing," DAFx-2024. https://dafx.de/paper-archive/2024/papers/DAFx24_paper_33.pdf

Sums and error-free transformations:

- N. J. Higham, *Accuracy and Stability of Numerical Algorithms*, 2nd ed., SIAM, 2002. https://doi.org/10.1137/1.9780898718027
- T. J. Dekker, "A Floating-Point Technique for Extending the Available Precision," *Numerische Mathematik*, 18, 224–242, 1971. https://doi.org/10.1007/BF01397083
- J. R. Shewchuk, "Adaptive Precision Floating-Point Arithmetic and Fast Robust Geometric Predicates," *Discrete & Computational Geometry*, 18(3), 305–363, 1997. https://people.eecs.berkeley.edu/~jrs/papers/robustr.pdf
- Rust RFC 3514, "Float semantics." https://rust-lang.github.io/rfcs/3514-float-semantics.html

The discrete Fourier transform:

- M. Reinecke, pocketfft (the mixed-radix FFT, real FFT and Bluestein's algorithm that NumPy and SciPy use). https://gitlab.mpcdf.mpg.de/mtr/pypocketfft
- C. Van Loan, *Computational Frameworks for the Fast Fourier Transform*, SIAM, 1992 (§1.7, Stockham's self-sorting form). https://doi.org/10.1137/1.9781611970999
- L. R. Rabiner, R. W. Schafer, C. M. Rader, "The Chirp z-Transform Algorithm and Its Application," *Bell System Technical Journal*, 48(5), 1249–1292, 1969. https://doi.org/10.1002/j.1538-7305.1969.tb04268.x
- C.-P. Jeannerod, P. Kornerup, N. Louvet, J.-M. Muller, "Error Bounds on Complex Floating-Point Multiplication with an FMA," *Mathematics of Computation*, 86(304), 881–898, 2017. https://doi.org/10.1090/mcom/3123
- M. Joldes, J.-M. Muller, V. Popescu, "Tight and Rigorous Error Bounds for Basic Building Blocks of Double-Word Arithmetic," *ACM Transactions on Mathematical Software*, 44(2), 2017. https://doi.org/10.1145/3121432
- J.-M. Muller, L. Rideau, "Formalization of Double-Word Arithmetic, and Comments on 'Tight and Rigorous Error Bounds for Basic Building Blocks of Double-Word Arithmetic'," *ACM Transactions on Mathematical Software*, 48(1), 1–24, 2022. https://doi.org/10.1145/3484514

Elementary functions:

- S. Gal, "Computing elementary functions: A new approach for achieving high accuracy and good performance," in *Accurate Scientific Computations*, Lecture Notes in Computer Science, Springer, 1–16, 1986. https://doi.org/10.1007/3-540-16798-6_1
- P. T. P. Tang, "Table-Driven Implementation of the Exponential Function in IEEE Floating-Point Arithmetic," *ACM Transactions on Mathematical Software*, 15(2), 144–157, 1989. https://doi.org/10.1145/63522.214389
- P. T. P. Tang, "Table-Driven Implementation of the Logarithm Function in IEEE Floating-Point Arithmetic," *ACM Transactions on Mathematical Software*, 16(4), 378–400, 1990. https://doi.org/10.1145/98267.98294
- J.-M. Muller, *Elementary Functions: Algorithms and Implementation*, 3rd ed., Birkhäuser, 2016. https://doi.org/10.1007/978-1-4899-7983-4
- J. R. Rice, K. H. Usow, "The Lawson Algorithm and Extensions," *Mathematics of Computation*, 22(101), 118–127, 1968. https://doi.org/10.1090/S0025-5718-1968-0232137-4
- B. Gladman, V. Innocente, J. Mather, K. Ozaki, P. Zimmermann, "Accuracy of Mathematical Functions in Single, Double, Double Extended, and Quadruple Precision," August 2026. https://members.loria.fr/PZimmermann/papers/accuracy.pdf

Cosine transforms:

- B. Lincoln, "A Fast MDCT Implementation," in *An Experimental High Fidelity Perceptual Audio Coder*, CCRMA, Stanford University. https://ccrma.stanford.edu/~jos/bosse/Fast_MDCT_Implementation.html

Resampling by other ratios, and fractional delays:

- J. O. Smith, "Digital Audio Resampling Home Page," CCRMA, Stanford University. https://ccrma.stanford.edu/~jos/resample/
- T. I. Laakso, V. Välimäki, M. Karjalainen, U. K. Laine, "Splitting the Unit Delay," *IEEE Signal Processing Magazine*, 13(1), 1996. https://doi.org/10.1109/79.482137

Dynamics and metering:

- H. Boche, G. Wunder, "Über eine Verallgemeinerung eines Resultats von Riesz über trigonometrische Polynome auf allgemeine bandbegrenzte Funktionen," *ZAMM*, 82(5), 347–351, 2002; and G. Wunder, H. Boche, "Peak Value Estimation of Bandlimited Signals from Their Samples, Noise Enhancement, and a Local Characterization in the Neighborhood of an Extremum," *IEEE Transactions on Signal Processing*, 51(3), 771–780, 2003. https://doi.org/10.1109/TSP.2002.808086
- D. Giannoulis, M. Massberg, J. D. Reiss, "Digital Dynamic Range Compressor Design—A Tutorial and Analysis," *Journal of the Audio Engineering Society*, 60(6), 399–408, 2012. https://aes2.org/publications/elibrary-page/?id=16354
- ITU-R BS.1770-5, "Algorithms to measure audio programme loudness and true-peak audio level," 2023. https://www.itu.int/rec/R-REC-BS.1770-5-202311-I
- EBU R 128, "Loudness normalisation and permitted maximum level of audio signals." https://tech.ebu.ch/publications/r128
- EBU Tech 3342, "Loudness Range: A measure to supplement EBU R 128 loudness normalisation." https://tech.ebu.ch/publications/tech3342

Reverberation:

- J.-M. Jot, A. Chaigne, "Digital Delay Networks for Designing Artificial Reverberators," AES 90th Convention, Paper 3030, 1991. https://aes2.org/publications/elibrary-page/?id=5663
- S. J. Schlecht, E. A. P. Habets, "Scattering in Feedback Delay Networks," arXiv:1912.08888, 2020. https://arxiv.org/abs/1912.08888
- G. Dal Santo, K. Prawda, S. J. Schlecht, V. Välimäki, "Optimizing tiny colorless feedback delay networks," 2024. https://arxiv.org/abs/2402.11216
- G. Dal Santo, B. Alary, K. Prawda, S. J. Schlecht, V. Välimäki, "RIR2FDN: An Improved Room Impulse Response Analysis and Synthesis," DAFx-2024. https://dafx.de/paper-archive/2024/papers/DAFx24_paper_20.pdf

Bit completion:

- P. Záviška, P. Rajmic, O. Mokrý, "Audio Dequantization Using (Co)Sparse (Non)Convex Methods," ICASSP 2021. https://arxiv.org/abs/2010.16386
- V. Kovanda, P. Rajmic, "Audio Dequantization Using Instantaneous Frequency," 2025. https://arxiv.org/abs/2510.16813

Sequences and counterpoint:

- J. J. Fux, *Gradus ad Parnassum*, 1725.
- B. Schottstaedt, "Automatic Species Counterpoint," Stanford University, Report STAN-M-19, 1984. https://ccrma.stanford.edu/files/papers/stanm19.pdf
- D. Huron, "Tone and Voice: A Derivation of the Rules of Voice-Leading from Perceptual Principles," *Music Perception*, 19(1), 2001. https://doi.org/10.1525/mp.2001.19.1.1
- D. Herremans, K. Sörensen, "Composing Fifth Species Counterpoint Music With Variable Neighborhood Search," University of Antwerp, 2012. https://repository.uantwerpen.be/docman/irua/93e44d/cff18030.pdf
- M. Komosinski, P. Szachewicz, "Automatic species counterpoint composition by means of the dominance relation," *Journal of Mathematics and Music*, 9(1), 2015. https://doi.org/10.1080/17459737.2014.935816
- D. Sprockeels, T. Wafflard, P. Van Roy, K. Haddad, "A Constraint Formalization of Fux's Counterpoint," JIM 2023. https://webperso.info.ucl.ac.be/~pvr/SPROCKEELS-JIM2023.pdf
- G. Pesant, "A Regular Language Membership Constraint for Finite Sequences of Variables," CP 2004. https://doi.org/10.1007/978-3-540-30201-8_36
- S. Demassey, G. Pesant, L.-M. Rousseau, "A Cost-Regular Based Hybrid Column Generation Approach," *Constraints*, 11(4), 2006. https://doi.org/10.1007/s10601-006-9003-7
- D. Eppstein, "Finding the k Shortest Paths," *SIAM Journal on Computing*, 28(2), 1998. https://ics.uci.edu/~eppstein/pubs/p-kpath.html

Tempo curves:

- A. Friberg, J. Sundberg, "Does Music Performance Allude to Locomotion? A Model of Final Ritardandi Derived from Measurements of Stopping Runners," *Journal of the Acoustical Society of America*, 105(3), 1469–1484, 1999. https://doi.org/10.1121/1.426687
- L. N. Trefethen, "Is Gauss Quadrature Better than Clenshaw–Curtis?," *SIAM Review*, 50(1), 67–87, 2008. https://doi.org/10.1137/060659831
- *NIST Digital Library of Mathematical Functions*: §1.12 (continued fractions). https://dlmf.nist.gov/1.12

Controls, spellings and scales:

- K. Shoemake, "Animating Rotation with Quaternion Curves," *ACM SIGGRAPH Computer Graphics*, 19(3), 245–254, 1985. https://doi.org/10.1145/325165.325242
- D. Meredith, "Optimizing Chew and Chen's Pitch-Spelling Algorithm," *Computer Music Journal*, 31(2), 54–72, 2007. https://research.gold.ac.uk/id/eprint/1006
- S. Abu Shumays, "Maqam Analysis: A Primer," *Music Theory Spectrum*, 35(2), 235–255, 2013. https://doi.org/10.1525/mts.2013.35.2.235
- B. Alves, "Graphic Representation of Some Gamelan Tunings." https://pages.hmc.edu/alves/laras.html
- W3C Music Notation Community Group, "Standard Music Font Layout (SMuFL)," version 1.4, 2021. https://www.w3.org/2021/03/smufl14/
- M. Buongiorno Nardelli, "The Hitchhiker's Guide to the All-Interval 12-Tone Rows," 2020. https://arxiv.org/abs/2006.05007
- MIDI Association, AMEI, "Universal MIDI Packet (UMP) Format and MIDI 2.0 Protocol," M2-104-UM. https://amei.or.jp/midistandardcommittee/MIDI2.0/MIDI2.0-DOCS/M2-104-UM_v1-1-1_UMP_and_MIDI_2-0_Protocol_Specification.pdf
- MIDI Association, AMEI, "MIDI 2.0 Bit Scaling and Resolution," M2-115-U, version 1.0.1, 2023. https://amei.or.jp/midistandardcommittee/MIDI2.0/MIDI2.0-DOCS/M2-115-U_v1-0-1_MIDI_2-0_Bit_Scaling_and_Resolution.pdf

Hashing:

- NIST, "Secure Hash Standard (SHS)," FIPS 180-4, 2015. https://doi.org/10.6028/NIST.FIPS.180-4
- NIST, "The Keyed-Hash Message Authentication Code (HMAC)," FIPS 198-1, 2008. https://doi.org/10.6028/NIST.FIPS.198-1
- S. Gueron, V. Krasnov, "Parallelizing Message Schedules to Accelerate the Computations of Hash Functions," *Journal of Cryptographic Engineering*, 2(4), 241–253, 2012. https://doi.org/10.1007/s13389-012-0037-z

Spatial audio:

- V. Pulkki, "Virtual Sound Source Positioning Using Vector Base Amplitude Panning," *Journal of the Audio Engineering Society*, 45(6), 456–466, 1997. https://aes2.org/publications/elibrary-page/?id=7853
- V. Pulkki, "Uniform Spreading of Amplitude Panned Virtual Sources," IEEE WASPAA 1999, 187–190. https://research.aalto.fi/en/publications/uniform-spreading-of-amplitude-panned-virtual-sources/
- T. Lossius, P. Baltazar, T. de la Hogue, "DBAP – Distance-Based Amplitude Panning," ICMC 2009, revised. https://www.jamoma.org/publications/attachments/icmc2009-dbap-rev1.pdf
- F. Zotter, M. Frank, "All-Round Ambisonic Panning and Decoding," *Journal of the Audio Engineering Society*, 60(10), 807–820, 2012. https://aes.org/e-lib/download.cfm?ID=16554
- C. Schörkhuber, M. Zaunschirm, R. Höldrich, "Binaural Rendering of Ambisonic Signals via Magnitude Least Squares," DAGA 2018.
- F. Zotter, M. Frank, *Ambisonics: A Practical 3D Audio Theory for Recording, Studio Production, Sound Reinforcement, and Virtual Reality*, Springer, 2019. https://link.springer.com/10.1007/978-3-030-17207-7
- AES69-2022, "AES standard for file exchange – Spatial acoustic data file format." https://aes.org/publications/standards/preview.cfm?ID=99
- ITU-R BS.2127-0, "Audio Definition Model renderer for advanced sound systems," 2019. https://www.itu.int/dms_pubrec/itu-r/rec/bs/R-REC-BS.2127-0-201906-S!!PDF-E.pdf
- EBU ADM Renderer (EAR). https://github.com/ebu/ebu_adm_renderer
