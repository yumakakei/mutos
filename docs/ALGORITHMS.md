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

## 3. Sources

Planning and execution:

- M. Frigo, S. G. Johnson, "The Design and Implementation of FFTW3," *Proceedings of the IEEE*, 93(2), 2005. https://math.mit.edu/~stevenj/papers/FrigoJo05.pdf

Multistage halfband filters:

- R. E. Crochiere, L. R. Rabiner, "Further Considerations in the Design of Decimators and Interpolators," *IEEE Transactions on Acoustics, Speech, and Signal Processing*, ASSP-24(4), 296–311, 1976. https://web.ece.ucsb.edu/Faculty/Rabiner/ece259/Reprints/105_further%20considerations.pdf
- "Optimizing the Half-band Filters in Multistage Decimation and Interpolation," DSPRelated. https://www.dsprelated.com/showarticle/903/optimizing-the-half-band-filters-in-multistage-decimation-and-interpolation.php
- L. de Soras, HIIR (halfband IIR filters from polyphase allpass filters). http://ldesoras.free.fr/prod.html#src_hiir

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
