<!--
SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
SPDX-License-Identifier: GPL-3.0-or-later

This file is part of MUTOS. The SPDX lines name its copyright holder and its license, in the machine-readable form of the REUSE specification: the GNU General Public License, version 3 or any later version (LICENSES/GPL-3.0-or-later.txt).
-->

# The shared computational parts of MUTOS

English | [日本語](ALGORITHMS.ja.md)

This document designs the algorithms used across several nodes (transforms, convolution, sample-rate conversion, filters, optimization and so on), and gives the sources that they rest on. The nodes of [docs/NODES.md](NODES.md) are implemented as combinations of the parts set here.

It assumes every principle of [docs/DESIGN.md](DESIGN.md): principle 5 (no constant is hard-coded), the accuracy and determinism of DESIGN §6, and the rules of assembly of DESIGN §7 above all.

## 1. Policies

- **Sharing:** an algorithm used by several nodes is implemented in one place and shared. The same processing is not written again in different nodes.
- **Planning apart from execution:** the preparatory computations that parameters decide, such as the length of an FFT, the coefficients of a filter and the arrangement of the partitions of a convolution, are made as **plans**, off the audio thread (the preparation of NODES §1.1). The audio thread only executes plans, and neither allocates memory nor computes coefficients (DESIGN §5). This follows FFTW's separation of planning and execution.
  - Where several nodes use the same plan (FFTs of the same length and the like), the compilation of the schedule makes them share one read-only plan. Plans are freed off the audio thread (DESIGN §5).
  - **Plans are made deterministically.** A plan is a function of the parameters and of the level of the instruction set (DESIGN §7.3) alone. Algorithms are never chosen by measuring execution time, as FFTW's measure mode does: measuring would let the load change the plan chosen, change the last bits of the output even on the same machine, and break the guarantee of DESIGN §6.2.
  - Heavy plans (the design of a long FIR by optimization and the like) are made on worker threads. In playback in real time, the old plan sounds until the new plan is published. Export and prerendering wait for the plan before computing, so their results do not depend on the time that making the plan took.
- **References and optimized forms:** each part first has a reference implementation in portable Rust. A form in assembly is added only where a measurement shows it faster, and is tested against the reference (DESIGN §7).
- **Determinism:** the same plan and the same input give the same output, whatever the timing of the threads (DESIGN §6.2). Where computation is parallelized, the order of sums is fixed too.
- **What changes behaviour is a setting; the choice of implementation is the plan's:**
  - **What changes behaviour** (windows, the lengths and characteristics of filters, delay, the characteristics of phase, the delay that the partitions of a convolution make and so on) is a parameter that users can set (DESIGN principle 5).
  - **Choices of implementation that in theory do not change the result** (the radices of an FFT and the order of its factorization, SIMD paths, the division of loops and so on) are not settings of users: they change only the rounding of the last bits and the speed, not the meaning of the sound. The plan chooses them deterministically, from the parameters and the level of the instruction set.
  - For benchmarks and verification, developers have a means to override the choice of implementation (an environment variable and the like, after Keptone's `KEPTONE_ISA`), which is not saved in projects.
- Accuracy: computations inside are made in f64 (DESIGN §3.1).
- **Accuracy promised:** each part states a bound of its error, derived from an analysis of its rounding errors, and its tests check that it lies within that bound of a reference (DESIGN §6.1). The bounds are given with each part in §2.
- **References:** for running sums, FFTs, IIR filters and halfband stages, the tests compute the same definitions again, exactly or in double-double arithmetic built on the error-free transformations of Dekker and Knuth: precise enough to measure binary64 against, with no files of data, and for inputs of any length. Designs that involve transcendental functions (the poles of Bessel and elliptic filters, the Bessel function $`I_0`$ of the Kaiser window, the coefficients of elliptic halfbands and the like) are checked against values that mpmath computes at high precision, kept as the tests' data.
- **State:** a part with state can be reset, and its state can be taken as a snapshot and restored (NODES §1.1). Its output does not depend on how its input is divided into blocks (DESIGN §6.2). After every sample, the rules of `engine.flush_below` and `engine.nonfinite_state`, given to it as arguments, apply to its recursive states (NODES §1.4); the delay lines of FIR filters, which only hold past inputs, are left as they are.
- **No allocation in execution:** running a plan allocates nothing, which the tests check by counting the allocations of the thread that runs it.
- **Fuzzing:** every part is fuzzed over the whole space of its settings and over any signal, NaN, infinities, subnormal numbers, huge values, and lengths of 0 and extreme lengths included (DESIGN §13). It must not panic, a failed allocation must be an error, and its output must not depend on how its input is divided.
- **NaN:** Rust leaves unspecified the sign and the payload of a NaN that an operation produces (Rust RFC 3514), and a compiler may take the operands of an addition in either order. Where a part promises the same bits, it promises of a NaN only that it is NaN (DESIGN §6.2).

## 2. Settled parts

### 2.1 Resampling by powers of 2: multistage halfband filters

- Conversion by a ratio that is a power of 2 is made by **multistage halfband filters, each stage converting by 2**. Most oversampling is of this kind.
- Halfband FIR filters (linear phase) and IIR filters (low latency, light) can be chosen (principle 5). The default is FIR for the reading of clips and for device output; for the oversampling inside nodes, it is decided by measurement for each use.
- **The stages** (`mutos_kernels::halfband`). A plan of $`m`$ stages resamples by $`2^m`$. Stage $`\ell`$, from 1 beside the base rate $`f_{\mathrm{s}}`$ to $`m`$ beside the highest, runs between $`2^{\ell-1}f_{\mathrm{s}}`$ and $`2^{\ell}f_{\mathrm{s}}`$, and its passband $`p`$ is in cycles per sample of its higher rate. A decimating stage folds the band $`[1/2 - p, 1/2]`$ onto its passband $`[0, p]`$ as it keeps every second sample, and an interpolating stage puts the image of its passband there as it inserts a zero after each sample, so that each stage stops that band. For a passband of $`p_0`$ cycles per sample of the base rate, stage $`\ell`$ passes $`p_0/2^{\ell}`$, and its transition, $`1/2 - p_0/2^{\ell-1}`$, is the narrowest at stage 1: a decimator's last stage and an interpolator's first are the steepest, and the others take fewer coefficients (Crochiere and Rabiner 1976). Each stage has a kind, a passband and an attenuation of its own, which a plan takes as they are or changed stage by stage.
- **Kaiser-windowed stages** (linear phase) have $`2d + 1`$ taps, $`d`$ odd, the ideal halfband's under a Kaiser window (Kaiser 1974): $`h_0 = 1/2`$, $`h_n = 0`$ at every other even $`n`$, $`h_{-n} = h_n`$, and at odd $`n`$

```math
h_n = \frac{\sin(\pi n/2)}{\pi n}\,\frac{I_0\left(\beta\sqrt{1 - (n/d)^2}\right)}{I_0(\beta)}
```

- $`I_0`$ is its power series $`\sum_j q^j/(j!)^2`$, $`q = x^2/4`$ (DLMF 10.25.2), summed in double-double; a tap's $`q`$ is $`(\beta/(2d))^2(d - n)(d + n)`$, which never forms $`1 - (n/d)^2`$. As the terms' index averages less than $`x/2`$ (DLMF 10.37), each tap, rounded once, is within $`u\,(1 + 2^{-38})`$ of itself for every $`\beta`$ for which binary64 holds $`I_0(\beta)`$, up to about 713.99, $`u = 2^{-53}`$.
- Kaiser's estimates give $`\beta`$ and $`d`$ for a design attenuation, which starts at the attenuation $`A`$ asked and rises by 1 dB at a time until the stopband's bound below is at most $`10^{-A/20}`$, or its floor where that is larger: four times the bound's own rounding and what the taps' rounding can change of the response, over the bound's divisor, the least that the bound attests of the taps as they are. Raising the design attenuation raises $`\beta`$ with the length, which meets $`A`$ with fewer taps than lengthening at the $`\beta`$ of $`A`$.
- **The stopband's bound** (Szegő's inequality, as Totik 2012 states it). With $`\theta = \pi - \omega`$ the stopband is $`\theta \in [0, 2\pi p]`$, where the response is $`\sum_k c_k\cos\,k\theta`$, $`c_0 = h_0`$ and $`c_k = 2(-1)^k h_k`$; $`\sin(\theta/2) = \sin(\psi/2)\,\sin\,\pi p`$ makes it a cosine polynomial $`\tilde{H}(\psi)`$ of degree $`d`$ on $`[0, \pi]`$, whose largest magnitude $`\delta`$ is the stopband's. By Szegő's inequality $`\tilde{H}'^2 + d^2\tilde{H}^2 \le d^2\delta^2`$, so that $`\lvert\tilde{H}\rvert`$ is at least $`\delta\cos\,d\rho`$ within $`\rho \lt \pi/(2d)`$ of where it reaches $`\delta`$. At the points $`\psi_i = i\pi/J`$, $`i = 0, \ldots, J = 8d`$, each placed within $`1.001u`$ of itself through double-double, the largest magnitude $`M`$, which Reinsch's modification of Clenshaw's recurrence sums in binary64 within $`E`$ of itself, gives the bound below, with $`S_1 = \sum_k k\lvert c_k\rvert`$, $`S_0 = \sum_k\lvert c_k\rvert`$ and $`w = (6d + 8)u \le 1/2`$. It is at least $`\delta`$ for the taps as they are and at most 2 % above it but for $`E`$, and takes $`8d^2`$ steps.

```math
\delta \le \frac{M + E}{\cos(\pi/16 + 1.01ud)}, \qquad E = (u\,(4.9S_1 + 4.5S_0) + (d + 1)\,2^{-1073})(1 + 2w)
```

- **Elliptic stages** (two allpass paths; Valenzuela and Constantinides 1983) are designed by the formulas of de Soras's HIIR with the nome computed exactly, in double-double. The coefficients alternate between the paths, the odd-numbered in $`A_0`$ and the even-numbered in $`A_1`$, each $`a_c`$ in $`(0, 1)`$:

```math
H(z) = \frac{A_0(z^2) + z^{-1}A_1(z^2)}{2}, \qquad A_i(z) = \prod_c \frac{a_c + z^{-1}}{1 + a_c z^{-1}}
```

- The selectivity is $`k = \tan^2\,\pi p`$, and $`k' = \sqrt{\sin\,\pi\Delta}/\cos^2\,\pi p`$, $`\Delta = 1/2 - 2p`$, equals $`\sqrt{1 - k^2}`$ without its cancellation as $`\Delta`$ falls. The nome $`q = \mathrm{e}^{-\pi K(k')/K(k)}`$ (DLMF 22.2.1) and the complement's $`q'`$ have $`\ln\,q\,\ln\,q' = \pi^2`$, so that the smaller is at most $`\mathrm{e}^{-\pi}`$. It comes from Jacobi's $`\lambda = (1 - \sqrt{k'})/(2(1 + \sqrt{k'}))`$, or the complement's, by seven steps of the equation below (DLMF 20.2, 22.2.2), each contracting by at most $`8q^4 \le 2^{-15}`$, which leave $`2^{-123}`$ of $`q`$; below $`p = 2^{-100}`$ the nome is $`(\pi p)^4/16`$.

```math
q \leftarrow \lambda\,\frac{1 + 2q^4 + 2q^{16}}{1 + q^8 + q^{24}}
```

- The order $`N`$ is the least odd number for which $`4q^{N/2}/(1 + 4q^{N/2}) \le 10^{-A/10}`$, which bounds the stopband's peak power (DLMF 20.2, 22.2.2): the least odd number at least $`2(\log_2\,\varepsilon - 2 - \log_2(1 - \varepsilon))/\log_2\,q`$, $`\varepsilon = 10^{-A/10}`$.
- The coefficients are $`a_c = (1 - x_c)/(1 + x_c)`$, $`c = 1, \ldots, (N - 1)/2`$, where $`x_c = \mathrm{dn}\,\mathrm{cn}/(1 + w_c^2)`$ of $`w_c = \sqrt{k}\,\mathrm{sn}(2cK/N, k)`$ is taken through the theta functions of the smaller nome (DLMF 20.2, 22.2), through Jacobi's imaginary transformation where that is $`q'`$ (DLMF 20.7), so that $`1 - kw^2`$ and $`1 - w^2/k`$, which cancel as sn nears 1, are never formed. Every angle is a whole number over $`4N`$ of a turn, reduced exactly, and every sum of terms of both signs falls from its first term to its second by a factor of at most $`3\mathrm{e}^{-\pi} \lt 0.13`$, so that none cancels. Each coefficient is within $`u\lvert a\rvert + 2^{-90}`$ of its exact value, and is taken within $`[0, 1 - u]`$, so that no section's poles reach the unit circle.
- A stage's group delay at 0 Hz, in samples of its higher rate, is half the sum of its sections' $`2(1 - a_c)/(1 + a_c)`$ and of 1; a Kaiser-windowed stage delays by $`d`$ at every frequency. A plan's delay in samples of the base rate is the sum of its stages', each over $`2^{\ell}`$.
- **An attenuation above** $`20\,\log_{10}\,2^{53} \approx 319.09`$ dB, that of $`u`$, which binary64 attests of no stopband, is taken as that by both kinds of stage.
- **Running.** A decimator and an interpolator hold the state of one channel and run with a read-only plan, which every channel and node that takes it shares. Each stage takes its samples one by one, so that the output does not depend on how the input is divided, and the state can be reset, taken as a snapshot and restored without allocating.
  - A decimating stage gives its output at each even input $`n = 2k`$: a Kaiser-windowed one $`\sum_j h_j(x_{2k-d+j} + x_{2k-d-j})`$ over the odd $`j`$ from $`d`$ down to 1, each pair's sum rounded and taken by one fused operation, then $`h_0 x_{2k-d}`$; an elliptic one $`((A_0e)_k + (A_1o)_k)/2`$ of the even inputs $`e_k = x_{2k}`$ and the odd ones $`o_k = x_{2k-1}`$, each path at half the input rate.
  - An interpolating stage gives two outputs an input, twice its filter's response to its input with zeros inserted, so that its passband's gain is 1: a Kaiser-windowed one $`y_{2k} = \sum_j 2h_j(x_{k-(d-j)/2} + x_{k-(d+j)/2})`$ and $`y_{2k+1} = x_{k-(d-1)/2}`$; an elliptic one $`y_{2k} = (A_0x)_k`$ and $`y_{2k+1} = (A_1x)_k`$.
  - A section computes $`y = a(x - y_1) + x_1`$, the difference rounded and the rest one fused operation. The rules of `engine.flush_below` and `engine.nonfinite_state` apply to each section's states after each of its samples (NODES §1.4); a Kaiser-windowed stage's delay line is left as it is.
- **Bounds of running.** A Kaiser-windowed stage's output is within $`\gamma(K)\sum_m\lvert h_m\rvert\lvert x_m\rvert`$ of its exact value on the same input, $`K = (d + 1)/2 + 2`$ roundings along each term's way. An elliptic section rounds $`a(x - y_1)`$ and $`y`$ within $`u`$ of each, and the errors reach the path's output through $`G_s(z) = (1 + a_s z^{-1})^{-1}`$ and the path's later sections, so that the output is within $`\sum_s\lVert G_s\rVert_1\,u\,(T_s + Y_s)`$ of its value, $`T_s`$ and $`Y_s`$ the largest $`\lvert a_s(x - y_1)\rvert`$ and $`\lvert y\rvert`$ of section $`s`$, and a decimator's mean of its paths rounds once more: a bound a posteriori, which the tests compute.
- **Responses.** Each stage's response, and a plan's, the product of its stages', stage $`\ell`$ at $`t\,2^{m-\ell}`$ cycles per sample of its higher rate for $`t`$ cycles per sample of the highest rate, are computed in double-double and rounded once, each part within $`u`$ of itself and a bound of the double-double's error more.
- The tests check, against mpmath (`scripts/halfband_references.py`), the nomes, every one the nearest binary64 to its value, the orders, the coefficients, the delays and the responses of elliptic stages, and the taps, the stopbands' peaks, which the bound holds within 3 %, the responses and the bound's points of Kaiser-windowed ones; that every design meets its condition; and that the running stages compute the operations above bit for bit against a plain implementation on whole sequences, lie within their bounds of the same stages in double-double, do not depend on the division of their input or on snapshots, flush their states by the rules and allocate nothing. The fuzz target checks the same on plans of up to three stages of any parameters and on any signal.

### 2.2 Partitioned convolution

- The arrangement of the partitions (the sequence of block lengths) can be set (principle 5): the partitions decide the delay, so they are among what changes behaviour (§1). The default is found deterministically from the required delay and the length of the FIR, by an optimization over a model of the cost (an estimate of the number of operations). Execution time is not measured.

### 2.3 IIR filters

- A filter of high order is always represented as **a cascade of second-order sections** (with one first-order section for an odd order). Direct forms of high order are not used: where poles lie close to the unit circle (low cutoff frequencies, high Q), the rounding of the coefficients makes them unstable.
- The coefficients and the states are held in f64.
- The low-pass, high-pass and other filters **have orders that can be set**.
- **Where parameters change in time, the state variable filter (SVF) is the default.** An SVF by trapezoidal integration (TPT, zero-delay feedback) stays stable even when its parameters move fast, which suits automation and modulation (Zavalishin, Simper).
- **Coefficients are interpolated in the space of the SVF's parameters ($`g`$ and $`k`$).** Interpolating the coefficients of a direct form ($`b`$ and $`a`$) linearly can give intermediate coefficients with unstable poles; interpolating the SVF's parameters does not have this problem.
- **Evaluating frequency responses:** every linear time-invariant (LTI) node has a function that returns its complex frequency response at any frequency. A second-order section evaluates it in closed form.

### 2.4 Antiderivative antialiasing by tables

- Antiderivative antialiasing (ADAA) applies a nonlinear function to the discrete-time signal interpolated in continuous time, convolves the result in continuous time and samples it again. In its first order, the output is the difference of the antiderivative $`F`$ of the nonlinear function $`f`$ between two consecutive input samples, divided by the difference of the inputs (Parker and others 2016, Bilbao and others 2017):

```math
y[n] = \frac{F(x[n]) - F(x[n-1])}{x[n] - x[n-1]}, \qquad F(x) = \int_{0}^{x} f(u) \, \mathrm{d}u
```

- MUTOS holds the nonlinear function as a table, and obtains its antiderivative by numerical integration of the table (ADAA-LUT, Gabrielli and Squartini 2025). No analytic antiderivative is needed, so ADAA applies as it is to **any transfer function that a user draws**, which suits principle 5. It also takes less time to compute than analytic ADAA.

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
- **The output must be the same bit for bit before and after fusion.** Fusion removes only the round trips through memory, without changing the order of computation. This keeps the determinism of DESIGN §6.2, and lets the fused and unfused forms be tested against each other (the differential tests of DESIGN §13.4).
- Fusion is a choice of implementation (§1), so it is not a setting of users. Developers have a means to turn fusion off for investigation, which is not saved in projects.

### 2.7 The sum by a binary tree of fixed shape

- Mixers sum their inputs element by element by a binary tree whose shape the number of inputs alone decides, not in the order in which the threads that compute the inputs finish (DESIGN §6.2). The tree over $`n \ge 2`$ inputs, in their order, sums the first $`\lceil n/2\rceil`$ in its left subtree and the rest in its right, each subtree shaped by the same rule, and each node adds its right subtree's sum to its left's.
- Each node is one addition, so the sum is the same number however the nodes are scheduled: the engine makes each node a step that any thread can take once its two children are done (`mutos_kernels::sum`).
- The depth of the tree is $`d = \lceil \log_2\,n\rceil`$, so that the computed sum $`\hat{s}`$ of $`x_1, \ldots, x_n`$ is within the bound below of the exact sum $`s`$, where adding one input after another would be within $`\gamma(n - 1)\sum_i \lvert x_i\rvert`$ (Higham 2002, §4.2).

```math
\lvert \hat{s} - s\rvert \le \gamma(d) \sum_{i=1}^{n} \lvert x_i\rvert, \qquad \gamma(d) = \frac{du}{1 - du}, \qquad u = 2^{-53}
```

- An addition whose result is subnormal is exact, so the bound has no term for underflow; it holds wherever no partial sum overflows. With no input the sum is +0, and with one it is a copy of that input.
- The tests compare the sum with the tree built apart from the kernel, on special numbers and on bytes at random (the property that the fuzz target checks), and with exact sums by Shewchuk's expansions within the bound, on numbers of every size, on pairs that cancel and on 50 000 inputs.

### 2.8 The discrete Fourier transform

- The forward transform of $`n`$ complex numbers is $`X_k = \sum_{m=0}^{n-1} x_m\,\mathrm{e}^{-2\pi\mathrm{j}\,km/n}`$, and the inverse is the same with $`+2\pi\mathrm{j}`$. Neither is normalized, as in FFTW: the inverse of the forward transform is $`n`$ times the input. The transform of $`n`$ real numbers gives the bins 0 to $`\lfloor n/2\rfloor`$, and its inverse takes the real parts of bin 0 and of bin $`n/2`$ alone (`mutos_kernels::fft`).
- **The plan's choice** is a function of the length alone (§1). The length is split into radices in a fixed order: as many 4s as divide it, then a 2 if one is left, then its 3s and 5s, then its other prime factors from the least. The stages run in Stockham's self-sorting form, each reading and writing its buffers in order, with no bit-reversed permutation. Radices 2, 3, 4 and 5 have butterflies written out, and a larger prime takes a plain sum.
- **Bluestein's algorithm** takes a length with a prime factor above 5 where a fixed count of operations finds it cheaper (Rabiner, Schafer and Rader 1969). With the chirp $`w_m = \mathrm{e}^{-\pi\mathrm{j}\,m^2/n}`$, the transform becomes a convolution, which transforms of the least length $`L \ge 2n - 1`$ whose prime factors are 2, 3 and 5 take circularly. Each $`w_m`$ takes its phase from the integer $`m^2 \bmod 2n`$, exactly.
- **The real transform** of an even length $`n = 2h`$ takes the complex transform of $`z_m = x_{2m} + \mathrm{j}\,x_{2m+1}`$, of length $`h`$, and one pass that separates its even and odd parts; that of an odd length takes the complex transform of the same length.
- **Twiddles** are computed when the plan is made, in double-double. The angle of $`k/n`$ of a turn is reduced to its octant with integers alone, and its distance from the octant's start or end, at most $`\pi/4`$, goes through the Taylor series of the cosine and the sine; a table of $`n`$ of them comes from about $`2\sqrt{n}`$ such values and their products. Rounded once, each twiddle is the binary64 nearest to its exact value unless that lies within $`2^{-100}`$ of itself of a midpoint, and errs by at most $`\mu = u\,(1 + 2^{-40})`$ of itself, $`u = 2^{-53}`$. libm takes no part, so that the plans hold the same bits on every system.
- **The bound:** each plan bounds its own error. The computed transform $`\hat{y}`$ of $`x`$ lies within $`s\,\lVert x\rVert_2 + f`$ of the exact transform $`y`$ in the 2-norm wherever nothing overflows, $`f`$ bounding what roundings below the normal numbers add. A stage of radix $`R`$ errs by at most $`\eta`$ of its output's norm: its twiddles' products, each within $`2u`$ (Jeannerod et al. 2017), and its butterfly, within $`c(R)\,u`$. As each stage is $`\sqrt{R}`$ times a unitary map, the stages' errors compound to $`\varepsilon`$ of the transform's norm, $`\sqrt{n}\,\lVert x\rVert_2`$ (Higham 2002, §24.1).

```math
\eta = 2u + \mu\,(1 + 2u) + c(R)\,u\,(1 + 2u + \mu\,(1 + 2u)), \qquad \varepsilon = \prod_i (1 + \eta_i) - 1, \qquad s = \varepsilon\,\sqrt{n}
```

- $`c(R)`$ is 1, 4.163332, 2.121321 and 5.774946 for radices 2, 3, 4 and 5, which `scripts/fft_constants.py` derives from the operations of each butterfly: with $`W`$ the matrix of the values that its roundings round and $`G`$ that of the ways by which their errors reach its outputs, $`c(R) = \lVert G\rVert_2\,\lVert W\rVert_2/\sqrt{R}`$. For the plain sum of a prime $`p`$, Parseval's identity gives $`c(p) = 2\sqrt{(p - 1)(3p - 1)}`$. $`\eta`$ is raised by $`2^{-30}`$ of itself for the terms of second order.
- **Bluestein's bound** adds the chirp's products and the errors of the transforms of length $`L`$, carried through the convolution. It bounds the transform of $`x_m w_m`$ by $`\lVert x\rVert_1 \le \sqrt{n}\,\lVert x\rVert_2`$, so that it holds for every input, at the price of growing as $`\sqrt{n}`$ against the transform. **The real transform's bound** adds the pass over its even and odd parts to the bound of its complex transform.
- Examples of $`s/(\sqrt{n}\,u)`$: 25.6 for $`n = 1024`$, 41.0 for 65536, 35.4 for 1000 and 66.5 for the prime 19; through Bluestein's algorithm, 2491 for 1009 and 27288 for 65537.
- Running a plan allocates nothing: the caller hands it a scratch buffer, so that one read-only plan can serve several nodes.
- The tests check the twiddles against mpmath at 300 bits (`scripts/twiddle_references.py`), and the transforms against references in double-double, themselves checked against plain sums: at every length up to 300 and at longer ones, primes that Bluestein's algorithm takes among them, on numbers of every size and on subnormal ones, within the bounds.

### 2.9 Elementary functions of plans

- Plans that take elementary functions compute them in double-double (`mutos_kernels::elementary`): $`2^x`$, $`2^x - 1`$, $`\log_2\,x`$, $`\log_2(1 + x)`$ and the cosine and the sine of $`x`$ turns, of binary64 arguments and of double-double ones. libm takes no part: its results differ among systems and its accuracy is not specified, and a plan is a function of its parameters (§1).
- Each function reduces its argument exactly and sums a series in double-double by Horner's scheme: $`2^x`$ takes $`\mathrm{e}^t`$ of $`t = f\,\ln\,2`$, $`f = x - \mathrm{round}(x)`$, by its Taylor series to $`t^{23}/23!`$, and $`2^x - 1`$ the same series less its first term where $`\lvert x\rvert \le 1/2`$, without the cancellation of $`2^x`$ and 1; $`\log_2\,x`$ takes the exponent of $`x`$ and $`2\,\mathrm{atanh}\,s`$ of $`s = (m - 1)/(m + 1)`$ for the mantissa $`m`$ in $`[1/\sqrt{2}, \sqrt{2}]`$, $`m - 1`$ exact, so that $`x`$ near 1 keeps its relative accuracy; and the cosine and the sine reduce $`x`$ by its nearest integer and its quarter, exactly, to at most $`\pi/4`$.
- The double-double operations are within these bounds of their results: a sum $`3u^2/(1 - 4u)`$ (Joldes, Muller and Popescu 2017), a product $`5u^2/(1 + u)^2`$ (Muller and Rideau 2022), a product and a quotient by a binary64 $`2u^2`$ and $`3u^2`$ (Joldes, Muller and Popescu 2017), the quotient of two $`10u^2 + 2u^3`$, taken as the quotient by the divisor's first part times one less the quotient of its parts, and the square root $`6u^2`$. So each function's double-double is within a few tens of $`u^2`$ of its value: rounded once, a binary64 result is the binary64 nearest to its value unless that lies within about $`2^{-90}`$ of itself of a midpoint, errs by at most $`\mu = u\,(1 + 2^{-40})`$ of itself, and below the normal numbers, where it is rounded once as a count of $`2^{-1074}`$, by at most $`2^{-1074}`$. Every zero that they give is +0.
- The tests check the functions on 5552 arguments against mpmath at 300 bits (`scripts/elementary_references.py`): every binary64 result the nearest binary64 to its value, every double-double result within its bound, and the special points and the seams of their forms.

## 3. Sources

Planning and execution:

- M. Frigo, S. G. Johnson, "The Design and Implementation of FFTW3," *Proceedings of the IEEE*, 93(2), 2005. https://math.mit.edu/~stevenj/papers/FrigoJo05.pdf

Multistage halfband filters:

- R. E. Crochiere, L. R. Rabiner, "Further Considerations in the Design of Decimators and Interpolators," *IEEE Transactions on Acoustics, Speech, and Signal Processing*, ASSP-24(4), 296–311, 1976. https://web.ece.ucsb.edu/Faculty/Rabiner/ece259/Reprints/105_further%20considerations.pdf
- "Optimizing the Half-band Filters in Multistage Decimation and Interpolation," DSPRelated. https://www.dsprelated.com/showarticle/903/optimizing-the-half-band-filters-in-multistage-decimation-and-interpolation.php
- L. de Soras, HIIR (halfband IIR filters from polyphase allpass filters). http://ldesoras.free.fr/prod.html#src_hiir
- R. A. Valenzuela, A. G. Constantinides, "Digital Signal Processing Schemes for Efficient Interpolation and Decimation," *IEE Proceedings G*, 130(6), 225–235, 1983. https://doi.org/10.1049/ip-g-1.1983.0044
- J. F. Kaiser, "Nonrecursive Digital Filter Design Using the I₀-sinh Window Function," *Proceedings of the 1974 IEEE International Symposium on Circuits and Systems*, 20–23, 1974; its estimates as the documentation of MathWorks' `kaiserord` states them. https://www.mathworks.com/help/signal/ref/kaiserord.html
- G. Szegő, "Über einen Satz des Herrn Serge Bernstein," *Schriften der Königsberger Gelehrten Gesellschaft* 5, 59–70, 1928, as (2.1) of V. Totik, "Bernstein-Type Inequalities," *Journal of Approximation Theory*, 164(10), 1390–1401, 2012. https://doi.org/10.1016/j.jat.2012.03.002
- *NIST Digital Library of Mathematical Functions*: §10.25 and §10.37 (the modified Bessel functions), §20.2 and §20.7 (the theta functions and Jacobi's imaginary transformation), §22.2 (the Jacobian elliptic functions and the nome). https://dlmf.nist.gov/

Partitioned convolution:

- W. G. Gardner, "Efficient Convolution without Input-Output Delay," AES, 1995. https://aes2.org/publications/elibrary-page/?id=7957
- G. Garcia, "Optimal Filter Partition for Efficient Convolution with Short Input/Output Delay," AES 113th Convention, Paper 5660, 2002. https://aes2.org/publications/elibrary-page/?id=11275
- F. Wefers, M. Vorländer, "Optimal Filter Partitions for Real-Time FIR Filtering using Uniformly-Partitioned FFT-based Convolution in the Frequency-Domain," DAFx-2011. https://dafx.de/paper-archive/details/fWi-8K36aSnULRLT-W7z2A
- F. Wefers, *Partitioned convolution algorithms for real-time auralization*, doctoral thesis, RWTH Aachen, 2015. https://doi.org/10.18154/RWTH-2015-02185

State variable filters:

- V. Zavalishin, *The Art of VA Filter Design*, rev. 2.1.2, Native Instruments, 2020. https://web.archive.org/web/20260201221722/https://www.native-instruments.com/fileadmin/ni_media/downloads/pdf/VAFilterDesign_2.1.2.pdf
- A. Simper, the linear trapezoidal SVF (Cytomic's technical papers), as explained with the implementation of chowdsp_utils. https://ccrma.stanford.edu/~jatin/chowdsp/chowdsp_utils/classchowdsp_1_1StateVariableFilter.html

Antiderivative antialiasing:

- J. D. Parker, V. Zavalishin, E. Le Bivic, "Reducing the Aliasing of Nonlinear Waveshaping Using Continuous-Time Convolution," DAFx-2016. https://dafx.de/paper-archive/details/vem_XXF5qBbfiWOH2RVVAA
- S. Bilbao, F. Esqueda, J. D. Parker, V. Välimäki, "Antiderivative Antialiasing for Memoryless Nonlinearities," *IEEE Signal Processing Letters*, 24(7), 2017. https://aaltodoc.aalto.fi/items/470aab15-1702-4ccf-a148-24e6173079fb
- L. Gabrielli, S. Squartini, "Simplifying Antiderivative Antialiasing with Lookup Table Integration," DAFx-2025. https://dafx25.dii.univpm.it/wp-content/uploads/2025/08/DAFx25_paper_30.pdf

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
