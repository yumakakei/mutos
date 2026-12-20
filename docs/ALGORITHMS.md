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
y[n] = \frac{F\left(x[n]\right) - F\left(x[n-1]\right)}{x[n] - x[n-1]}, \qquad F(x) = \int_{0}^{x} f(u) \, \mathrm{d}u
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
