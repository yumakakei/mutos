<!--
SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
SPDX-License-Identifier: AGPL-3.0-or-later

This file is part of MUTOS. The SPDX lines name its copyright holder and its license, in the machine-readable form of the REUSE specification: the GNU Affero General Public License, version 3 or any later version (LICENSES/AGPL-3.0-or-later.txt).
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
- **Running.** A decimator and an interpolator hold the state of one channel and run with a read-only plan, which every channel and node that takes it shares. Each stage takes its samples in order, each through the same operations, so that the output does not depend on how the input is divided, and the state can be reset, taken as a snapshot and restored without allocating.
  - A decimating stage gives its output at each even input $`n = 2k`$: a Kaiser-windowed one $`\sum_j h_j(x_{2k-d+j} + x_{2k-d-j})`$ over the odd $`j`$ from $`d`$ down to 1, each pair's sum rounded and taken by one fused operation, then $`h_0 x_{2k-d}`$; an elliptic one $`((A_0e)_k + (A_1o)_k)/2`$ of the even inputs $`e_k = x_{2k}`$ and the odd ones $`o_k = x_{2k-1}`$, each path at half the input rate, the half of the second added to that of the first in one fused operation.
  - An interpolating stage gives two outputs an input, twice its filter's response to its input with zeros inserted, so that its passband's gain is 1: a Kaiser-windowed one $`y_{2k} = \sum_j 2h_j(x_{k-(d-j)/2} + x_{k-(d+j)/2})`$ and $`y_{2k+1} = x_{k-(d-1)/2}`$; an elliptic one $`y_{2k} = (A_0x)_k`$ and $`y_{2k+1} = (A_1x)_k`$.
  - A section computes $`y = (x_1 + ax) - ay_1`$, each product added by a fused operation, the one with the section's own last output last, as the section's next step waits for it alone. The rules of `engine.flush_below` and `engine.nonfinite_state` apply to each section's last output after each of its samples (NODES §1.4); its last input and a Kaiser-windowed stage's delay line, which only hold past inputs, are left as they are. A path's sections run side by side as those of an IIR filter do (§2.3).
- **Bounds of running.** A Kaiser-windowed stage's output is within $`\gamma(K)\sum_m\lvert h_m\rvert\lvert x_m\rvert`$ of its exact value on the same input, $`K = (d + 1)/2 + 2`$ roundings along each term's way. An elliptic section rounds $`x_1 + ax`$ and $`y`$ within $`u`$ of each, and the errors reach the path's output through $`G_s(z) = (1 + a_s z^{-1})^{-1}`$ and the path's later sections, so that the output is within $`\sum_s\lVert G_s\rVert_1\,u\,(T_s + Y_s)`$ of its value, $`T_s`$ and $`Y_s`$ the largest $`\lvert x_1 + a_sx\rvert`$ and $`\lvert y\rvert`$ of section $`s`$, and a decimator's mean of its paths rounds once more: a bound a posteriori, which the tests compute.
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
- **Sections** (`mutos_kernels::iir`). A section is the transfer function below, a first-order one with $`b_2 = a_2 = 0`$. A plan holds the sections of a cascade, in their order, and the structure that runs them. It takes only finite coefficients, and the SVF only sections whose poles lie inside the unit circle: $`\lvert a_2\rvert \lt 1`$ and $`\lvert a_1\rvert \lt 1 + a_2`$, or $`\lvert a_1\rvert \lt 1`$ in the first order, each compared exactly.

```math
H(z) = \frac{b_0 + b_1 z^{-1} + b_2 z^{-2}}{1 + a_1 z^{-1} + a_2 z^{-2}}
```

- **The structures.** Direct form I computes $`y = b_2x_2 + b_1x_1 + b_0x - a_2y_2 - a_1y_1`$. The transposed direct form II computes $`y = s_1 + b_0x`$, then $`s_1 \leftarrow s_2 + b_1x - a_1y`$ and $`s_2 \leftarrow b_2x - a_2y`$. Every sum is taken from the left, each product after the first term added by a fused operation, so that the products with a section's last output or states come last and the section's next step waits for these alone. The SVF is Simper's form by trapezoidal integration, with coefficients taken from the section's so that it realizes the same transfer function: $`c_1 = (1 - a_1 + a_2)/4`$, $`c_3 = (1 + a_1 + a_2)/4`$ and $`c_2 = \sqrt{c_1c_3}`$, which are Simper's $`1/(1 + g(g + k))`$ and its products by $`g^2`$ and by $`g`$, and the mixing coefficients from the responses at the Nyquist frequency and at 0 Hz, $`m_0 = H(-1)`$ and $`m_0 + m_2 = H(1)`$, and $`m_1 = (b_0 - b_2 - m_0(1 - a_2))/(2c_2)`$:

```math
v_3 = x - s_2, \qquad v_1 = c_1s_1 + c_2v_3, \qquad v_2 = s_2 + c_2s_1 + c_3v_3
```

```math
s_1 \leftarrow 2v_1 - s_1, \qquad s_2 \leftarrow 2v_2 - s_2, \qquad y = m_2v_2 + m_1v_1 + m_0x
```

- A first-order section's SVF takes $`G = (1 + a_1)/2`$, $`v = G(x - s)`$ and $`\ell = v + s`$, then $`s \leftarrow \ell + v`$ and $`y = m_1\ell + m_0x`$, with $`m_0 = (b_0 - b_1)/(1 - a_1)`$ and $`m_1 = (b_0 + b_1)/(1 + a_1) - m_0`$.
- **Running.** A filter holds the states of one channel and runs with a read-only plan, which every channel and node that takes it shares. Each section takes its samples in order, each through the same operations, so that the output does not depend on how the input is divided or on which sections run together, and the state can be reset, taken as a snapshot and restored without allocating. The rules of `engine.flush_below` and `engine.nonfinite_state` apply to each section's recursive states after each of its samples (NODES §1.4): direct form I's last output, as the output before it was flushed when it was the last, the transposed direct form II's two states and the SVF's two, or one.
- **Sections side by side.** Within a section, every step waits for the one before it, so that vectors do not serve it alone. Several sections of a cascade therefore run in the same steps, each some samples behind the one before it, and a vector holds the same operation of all of them: the time for which one section's recursion makes its next step wait then serves them all. They run without the rules, while the least magnitude of the states that the rules concern is kept; where one fell below the threshold or is not finite, the samples are taken again, one section after another with the rules.
- **Bounds of running.** Each operation rounds within $`u`$ of its result, $`u = 2^{-53}`$, and the error enters the cascade where its result does, reaching the output through the response from that point on. So the output lies within $`\sum_p\lVert h_p\rVert_1\,u\,V_p`$ of that of the exact recursion on the same input, $`h_p`$ the impulse response from the point $`p`$ of a rounding to the output and $`V_p`$ the largest magnitude rounded there: a bound a posteriori, which the tests compute in double-double.
- **Responses.** A section's response at $`t`$ cycles per sample is computed in double-double from the cosines and sines of $`t`$ and $`2t`$, exact arguments, with a bound of its error; rounded once, each part lies within $`u`$ of itself and that bound. A plan's response is the product of its sections'.
- **Second-order designs of RBJ's Cookbook** (`mutos_kernels::iir::design::cookbook`): the lowpass, the highpass, the bandpass of 0 dB at its peak, the notch, the allpass, the peaking filter and the two shelves, with $`\omega_0 = 2\pi f_0`$, $`\alpha = \sin\,\omega_0/(2Q)`$ and $`A = 10^{G/40}`$ for a gain of $`G`$ dB. They are computed in double-double, $`1 - \cos\,\omega_0`$ as $`2\,\sin^2(\omega_0/2)`$ and $`1 + \cos\,\omega_0`$ as $`2\,\cos^2(\omega_0/2)`$, so that neither cancels at an end of the band, and each coefficient, over $`a_0`$ and rounded once, is within $`u\lvert c\rvert + 2^{-90}s`$ of its exact value, $`s`$ the largest magnitude of the terms that it is formed from over $`a_0`$, at most $`8\,\mathrm{max}(1, A)^2`$.
- **Matched designs** (`design::matched`; Vicanek 2016): second-order lowpass, highpass, bandpass and peaking filters whose poles are the analog filter's mapped by impulse invariance, $`a_2 = \mathrm{e}^{-2q\omega_0}`$ and $`a_1 = -2\mathrm{e}^{-q\omega_0}\,\cos(\sqrt{1 - q^2}\,\omega_0)`$, the cosine a hyperbolic one where $`q \gt 1`$, of $`q = 1/(2Q)`$, or $`1/(2Q\sqrt{G})`$ for the peaking filter of gain $`G`$. Their numerators come from Vicanek's closed forms, which match the analog filter's magnitude at chosen frequencies, so that the response does not cramp near the Nyquist frequency. Where $`(1 - q^2)\,\omega_0^2`$ lies within 4, the cosine is taken by its series in it, which the square root's slope at $`q = 1`$ does not reach. Each value is computed in double-double with a running bound of its error (Higham 2002, §3.3), and the design gives each coefficient's bound with the section.
- **Analog prototypes** (`mutos_kernels::iir::prototype`), of any order up to $`2^{20}`$, as zeros, poles and gain in double-double, $`H(s) = k\prod_i(s - z_i)/\prod_i(s - p_i)`$, each with its cutoff at 1 rad/s. Each complex root comes with its conjugate, its exact mirror. With $`\theta_k = \pi(2k - 1)/(2N)`$:
  - Butterworth's poles are $`-\sin\,\theta_k \pm \mathrm{j}\cos\,\theta_k`$. Linkwitz and Riley's of an even order $`N`$ (Linkwitz 1976) has each pole of Butterworth's of order $`N/2`$ twice, so that its lowpass and its highpass sum to an allpass.
  - Chebyshev's of type I of a ripple of $`R`$ dB has the poles $`-\sinh\,\mu\,\sin\,\theta_k \pm \mathrm{j}\cosh\,\mu\,\cos\,\theta_k`$, $`\mu = \mathrm{asinh}(1/\varepsilon)/N`$ and $`\varepsilon = \sqrt{10^{R/10} - 1}`$. That of type II of an attenuation of $`A`$ dB has the zeros $`\pm\mathrm{j}/\cos\,\theta_k`$ and the reciprocals of type I's poles of $`\varepsilon = 1/\sqrt{10^{A/10} - 1}`$.
  - The elliptic one of a ripple of $`A_\mathrm{p}`$ dB in $`[0, 1]`$ and an attenuation of $`A_\mathrm{s}`$ dB from $`1/k`$ on is Orfanidis's (2006). The degree equation $`NK'/K = K_1'/K_1`$ of $`k_1 = \varepsilon_\mathrm{p}/\varepsilon_\mathrm{s}`$ gives the selectivity $`k`$ through the nomes, $`\log\,q = (\log\,q_1)/N`$: $`q_1`$ comes from Jacobi's $`\lambda`$ as the halfbands' nome does (§2.1), and $`k`$ from $`q`$ by the theta functions (DLMF 22.2.2). With $`u_i = (2i - 1)/N`$, the zeros are $`\pm\mathrm{j}/(k\,\mathrm{cd}(u_iK, k))`$, the poles $`\mathrm{j}\,\mathrm{cd}((u_i - \mathrm{j}v_0)K, k)`$ and their conjugates, and for an odd $`N`$ the pole $`\mathrm{j}\,\mathrm{sn}(\mathrm{j}v_0K, k)`$, where $`v_0 = 2\,\mathrm{asinh}(y)/(\pi N)`$, $`y`$ the image of $`1/\varepsilon_\mathrm{p}`$ under $`k_1`$'s Landen transformations. cd and sn come from their circular values by the descending Landen transformation (DLMF 22.7), each modulus $`k_{n+1} = k_n^2/(1 + k_n')^2`$, which is $`(1 - k_n')/(1 + k_n')`$ without its cancellation.
  - Bessel's poles (Thomson 1949) are the roots of the reverse Bessel polynomial $`\theta`$ of order $`N`$ (DLMF 18.34), found by Aberth's iteration (Aberth 1973) in double-double, the polynomial taken by its recurrence $`\theta_k = (2k - 1)\,\theta_{k-1} + s^2\theta_{k-2}`$, whose terms do not cancel near a root as the sum of its monomials does. The prototype is normalized for a group delay of 1 s at 0 Hz, or for a magnitude of $`1/\sqrt{2}`$ at 1 rad/s by Newton's method. Its order is at most 25: the roots grow ill-conditioned with the order, so that the iteration settles them within $`2^{-64}`$ of themselves up to order 25 and no closer than $`2^{-55}`$ at order 30.
  - The gain $`k = \prod_i(-p_i)/\prod_i(-z_i)`$ makes the response 1 at 0 Hz, times $`10^{-R/20}`$, the passband's least, for an even order of type I or of the elliptic one, $`R`$ its ripple. The products are taken a pole and a zero in turn, so that they do not overflow where their ratio does not.
  - Ripples and attenuations are taken through $`\log_2(10^{x/10} - 1)`$, so that every finite specification whose roots and gain binary64 holds has them. Others are refused, as are orders so high for an elliptic specification that its selectivity rounds to 1.
- **Bands and the bilinear transform** (`mutos_kernels::iir::transform::sections`). The band's edges are prewarped to $`\Omega = 2\,\tan\,\pi f`$, and the prototype's cutoff is taken to them: a lowpass by $`s \to s/\Omega`$, a highpass by $`s \to \Omega/s`$, a bandpass by $`s \to (s^2 + \Omega_0^2)/(Bs)`$ and a bandstop by $`s \to Bs/(s^2 + \Omega_0^2)`$, $`\Omega_0 = \sqrt{\Omega_\mathrm{l}\Omega_\mathrm{h}}`$ and $`B = \Omega_\mathrm{h} - \Omega_\mathrm{l}`$, the zeros at infinity to 0 or to $`\pm\mathrm{j}\Omega_0`$. Then $`z = (2 + s)/(2 - s)`$ takes every root, the zeros at infinity to $`-1`$, and the gain keeps the response. The transform takes only prototypes of finite roots and gain, each complex root with its conjugate and no more zeros than poles.
- **Sections from roots**, by fixed rules. A complex pole and its conjugate make a group, and the real poles, from the farthest from the origin, pair in turn, an odd one left alone; the zeros likewise. The pole groups, from the nearest the unit circle, each take the remaining zero group of their kind, a single root or not, whose root lies nearest their own, the first in order of those that lie equally near. A search sweeps the zero groups by their roots' real parts, each distinct root once, so that for the prototypes' designs its time grows about as $`N\,\log\,N`$, not as $`N^2`$. The sections run from the pole group farthest from the unit circle to the nearest, and the first takes the whole gain. Each coefficient, a sum or a product of roots in double-double, is rounded once. Where a section so rounded does not keep its poles inside the unit circle or a coefficient is not finite, the design does not hold in binary64, and is refused.
- The tests check, against mpmath (`scripts/iir_references.py`), the cookbook's coefficients and the sections' responses within their bounds, the prototypes' roots and gains within $`2^{-90}`$ of themselves, Bessel's within $`2^{-60}`$, the designs' responses within what rounding their coefficients can change, and the matched sections within their running bounds; that each design meets its definition: the half-power points of Butterworth's and of Bessel's normalized for magnitude, Linkwitz and Riley's half amplitude at the crossover, Chebyshev's passband and stopband, the elliptic ones' equal ripples in both, and the cookbook's values at $`f_0`$; that the SVF realizes the section's transfer function; and that the running filters lie within their bounds of the exact recursion in double-double, give the same response in every structure, do not depend on the division of their input or on snapshots, flush their states by the rules and allocate nothing. The fuzz target checks the same on cascades of any coefficients and of designs of any parameters, and on any signal.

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
- **The plan's choice** is a function of the length alone (§1). The length is split into radices in a fixed order: of its factors 2, as many 8s as leave a power of 4 over, and then the 4s, at most two, but for one or four factors 2, which take a 2 last; then its other prime factors from the least. Where the length has fewer than two factors 2, the greatest of its factors 7, 5 and 3 comes before all others, as the first radix is how many numbers lie in a block (below). The stages run in Stockham's self-sorting form, each reading and writing its buffers in order, with no bit-reversed permutation.
- **Butterflies.** Those of radices 2, 4 and 8 are written out. One serves every odd radix $`p`$ and takes its inputs in pairs, which halves the products of the plain sum: its outputs $`r`$ and $`p - r`$ are $`t_r - \mathrm{j}u_r`$ and $`t_r + \mathrm{j}u_r`$, where $`t_r = v_0 + \sum_k\cos(2\pi rk/p)\,(v_k + v_{p-k})`$ and $`u_r = \sum_k\sin(2\pi rk/p)\,(v_k - v_{p-k})`$ over $`k`$ from 1 to $`(p - 1)/2`$.
- **Layout.** Complex numbers come and go as an array of real parts and one of imaginary parts, so that the inverse transform is the forward one with the two exchanged before and after it. Between the stages the numbers lie in blocks of $`W`$ real parts and then $`W`$ imaginary parts: 8 wherever 8 divides the length, which fills one vector of AVX-512, two of AVX2 or four of NEON. A butterfly runs over the places of its blocks alike, so that vectors of any length serve it without rearranging a number, and none changes a result. The first stage, whose twiddles are 1, makes a block of the outputs of each of its butterflies. $`W`$ is 8 for a first radix of 8, 7 or 5 and 4 for one of 4 or 3, and the places that 7, 5 or 3 outputs leave hold zeros, so that lengths with few factors 2 take the same vectors as the others; it is 2 for a first radix of 2, and 1 for a prime above 7.
- **Bluestein's algorithm** takes a length with a prime factor above 7 where a fixed count of operations finds it cheaper (Rabiner, Schafer and Rader 1969). The count is of vectors of 4, whose operations cost the same whether or not all their places hold numbers: a prime from 23 on goes this way, whose butterfly by itself would have one number in each block. With the chirp $`w_m = \mathrm{e}^{-\pi\mathrm{j}\,m^2/n}`$, the transform becomes a convolution, which transforms of the least length $`L \ge 2n - 1`$ that is a multiple of 8 and has no prime factors but 2, 3 and 5 take circularly. Each $`w_m`$ takes its phase from the integer $`m^2 \bmod 2n`$, exactly.
- **The real transform** of an even length $`n = 2h`$ takes the complex transform of $`z_m = x_{2m} + \mathrm{j}\,x_{2m+1}`$, of length $`h`$, and one pass that separates its even and odd parts; that of an odd length takes the complex transform of the same length.
- **Twiddles** are computed when the plan is made, in double-double. The angle of $`k/n`$ of a turn is reduced to its octant with integers alone, and its distance from the octant's start or end, at most $`\pi/4`$, goes through the Taylor series of the cosine and the sine; a table of $`n`$ of them comes from about $`2\sqrt{n}`$ such values and their products. Rounded once, each twiddle is the binary64 nearest to its exact value unless that lies within $`2^{-100}`$ of itself of a midpoint, and errs by at most $`\mu = u\,(1 + 2^{-40})`$ of itself, $`u = 2^{-53}`$. libm takes no part, so that the plans hold the same bits on every system.
- **The bound:** each plan bounds its own error. The computed transform $`\hat{y}`$ of $`x`$ lies within $`s\,\lVert x\rVert_2 + f`$ of the exact transform $`y`$ in the 2-norm wherever nothing overflows, $`f`$ bounding what roundings below the normal numbers add. A stage of radix $`R`$ errs by at most $`\eta`$ of its output's norm: its twiddles' products, each within $`2u`$ (Jeannerod et al. 2017), and its butterfly, within $`c(R)\,u`$; the first stage, whose twiddles are 1, by the latter alone. As each stage is $`\sqrt{R}`$ times a unitary map, the stages' errors compound to $`\varepsilon`$ of the transform's norm, $`\sqrt{n}\,\lVert x\rVert_2`$ (Higham 2002, §24.1).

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

IIR filters:

- R. Bristow-Johnson, "Audio EQ Cookbook," ed. R. Toy, W3C Working Group Note, 2021. https://www.w3.org/TR/audio-eq-cookbook/
- M. Vicanek, "Matched Second Order Digital Filters," 2016. https://www.vicanek.de/articles/BiquadFits.pdf
- S. J. Orfanidis, "Lecture Notes on Elliptic Filter Design," Rutgers University, 2006, as archived. https://web.archive.org/web/20220626012950/https://www.ece.rutgers.edu/~orfanidi/ece521/notes.pdf
- O. Aberth, "Iteration Methods for Finding All Zeros of a Polynomial Simultaneously," *Mathematics of Computation*, 27(122), 339–344, 1973. https://doi.org/10.1090/S0025-5718-1973-0329236-7
- W. E. Thomson, "Delay Networks Having Maximally Flat Frequency Characteristics," *Proceedings of the IEE, Part III*, 96(44), 487–490, 1949. https://doi.org/10.1049/pi-3.1949.0101
- S. H. Linkwitz, "Active Crossover Networks for Noncoincident Drivers," *Journal of the Audio Engineering Society*, 24(1), 2–8, 1976. https://aes2.org/publications/elibrary-page/?id=2649
- *NIST Digital Library of Mathematical Functions*: §18.34 (the Bessel polynomials), §22.7 (Landen's transformations). https://dlmf.nist.gov/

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
