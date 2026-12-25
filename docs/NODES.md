<!--
SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
SPDX-License-Identifier: AGPL-3.0-or-later

This file is part of MUTOS. The SPDX lines name its copyright holder and its license, in the machine-readable form of the REUSE specification: the GNU Affero General Public License, version 3 or any later version (LICENSES/AGPL-3.0-or-later.txt).
-->

# The built-in nodes of MUTOS

English | [日本語](NODES.ja.md)

This document designs the nodes built into MUTOS. It assumes every principle of [docs/DESIGN.md](DESIGN.md), principle 5 (no constant is hard-coded) and principle 7 (fuzzing holds nothing back) above all.

Each node is implemented as a combination of the shared computational parts of [docs/ALGORITHMS.md](ALGORITHMS.md) (transforms, convolution, sample-rate conversion, filters, optimization and so on). No algorithm is written twice, in several nodes, and the sources of each algorithm are gathered in docs/ALGORITHMS.md.

## 1. What every node has in common

### 1.1 The interface of a node

Each node has the following:

- **Ports:** inputs and outputs with types (audio, note, control; DESIGN §3.1). The type of an audio port includes its channel layout, and that of a control port its value space.
  - One output port can have several edges (branching). Sends are branches, with no dedicated mechanism (DESIGN principle 1).
  - A sidechain is an additional audio input port.
- **Parameters:** each has a value space and a default. **Continuous parameters** are control input ports too, and **structural parameters** have no port and take constants alone (DESIGN §3.2, §1.2 below).
- **Channels:** a node takes the channel layout of its audio input and outputs in the same layout. Its audio input ports must all have the same layout. As the exception, a sidechain port accepts a different layout only for fully linked detection, and the user interface shows that the exception applies (DESIGN §3.1). Linking across channels (stereo link and the like) is a parameter.
- **Preparation:** the node receives the sample rate, the upper limit of the block length, the channel layout and the values of its structural parameters, and allocates the memory that it needs. It is called off the audio thread. Allocations are fallible, and their failure is returned as an error (DESIGN §13.3).
- **Processing:** the node processes one block. It does not allocate memory, wait for locks, make system calls or do I/O (DESIGN §5).
  - **What it computes must not depend on the block length** (DESIGN §6.2). The same input, given one sample at a time or in blocks of the full upper length, gives outputs within the node's bounds of error, and nothing is updated once a block. The block length is an upper limit, not the unit of processing. Units of processing inside, such as the length of an FFT, are settings of the node.
- **Reset:** clears the internal state (the states of filters, delay lines and so on). It is called when the playback position moves.
- **Snapshots of the internal state:** the internal state (the states of filters, delay lines, envelopes, the states of random generators and so on) is copied and restored later. The output processed after restoring is held to the same bounds of error as processing that goes on without a break. Snapshots serve to resume prerendering in the middle, and to switch from a prerendered output to computation in real time (DESIGN §5.2).
  - Snapshots are used inside the DAW alone and are not saved in projects (they may depend on the build and the ISA).
  - Taking and restoring them are done off the audio thread, into memory allocated beforehand.
  - Test: fuzzing takes a snapshot at an arbitrary time, restores it and goes on, and measures the output against the reference.
- **Reporting the delay:** the node reports the delay that it adds (in samples). Nodes with a lookahead or a linear-phase filter report a delay other than 0. Delay compensation (DESIGN §3.5) uses it.
- **Reporting the tail:** the time from the input falling silent to the output falling silent (the reverberation of a reverb and the like). It can be infinite (in settings that oscillate by themselves and the like). Stopping on the detection of silence (DESIGN §2.1) and deciding the length of the end of an export use it.
- **Saving the state:** the node gives the values of its parameters and its internal choices (an impulse response that it has loaded and the like) in a form that can be saved in the project. The form is deterministic (DESIGN §11.2).

### 1.2 Parameters

- Every number and every method that decides how processing behaves is a parameter (DESIGN principle 5). This covers not only what the design of each node says "can be chosen" or "can be set", but also the constants inside algorithms (how coefficients are obtained, windows, methods of interpolation, the time constants of smoothing and so on).
- The only values that may be refused are those for which the computation is undefined, such as non-finite values and filters of length 0.
- **Two kinds of parameter:** each parameter is either continuous or structural (DESIGN §3.2).
  - Continuous: may change from sample to sample. It has a control input port.
  - Structural: changing it requires allocating memory again or changes the delay. It has no port, and changing it compiles the schedule again. Parameters whose kind is in doubt are classified by whether they change the delay or require allocating again.
- **Units:** parameters are held in physical units that do not depend on the sample rate (seconds for time, hertz for frequency, decibels for levels and so on). Even what is naturally counted in samples, such as the length of an FIR, is given in seconds by default and converted into samples at each rate during preparation (the rounding of the conversion is a parameter too). A number of samples can be chosen instead, but the parameter is then documented as one that depends on the rate (DESIGN §2.3).
  - Each node sets the tolerance of the difference of its output (within the audible band) when the rate changes, and tests it.
- **Smoothing parameters:** to prevent the steps (zipper noise) that **changes of static values from the user interface**, such as turning knobs, would make, values change over time. The time and the curve of smoothing can be set for each parameter.
  - Values that come through control edges (lanes of the timeline, outputs of other nodes) are not smoothed: the interpolation of breakpoints (the curves of each value space, DESIGN §3.1) has already decided the shape of their changes.
  - Static values do not change in export and prerendering, so smoothing works only in playback in real time.
- **Accuracy to the sample:** breakpoints that come through control edges take effect at their offsets within the block. A node either divides the block at the breakpoints, or advances the value sample by sample.
- **Computing coefficients again:** values derived from parameters by heavy computation, such as the coefficients of a filter, are computed again only when the parameters change. How often they are computed again while the changes go on (during automation), every sample or every fixed number of samples, can be set too.
  - "Every fixed number of samples" counts **multiples of the absolute sample position from the start of the song**, not from the start of the block. This keeps the independence of block length, and computes again at the same times as the continuous computation does, even after the playback position moves.

### 1.3 Oversampling

- Nonlinear processing (distortion, the detection of compressors, limiters, the metering of true peaks) creates aliasing. These nodes have oversampling inside.
- Factors that are powers of 2 are made by multistage halfband filters (ALGORITHMS §2.1). Halfband FIR filters (linear phase) and IIR filters (low latency, light) can be chosen.
- By default, FIR filters oversample the sound itself. Their linear phase leaves no peaks and troughs in the frequency response where the result is mixed with the unprocessed sound. IIR filters are the default for detection alone, and for monitoring with low latency.
- The factor and the design of each stage's filter (length, stopband attenuation, width of the transition band, window, minimum or linear phase) can be set.
- The implementation uses the same shared parts as the resampler (§2.1). This is the first target of optimization in assembly (DESIGN §7).
- Combined with antiderivative antialiasing (ADAA, ALGORITHMS §2.4), lower factors give the same effect.
- The delay that the filters of oversampling add is reported as the node's delay.

### 1.4 Random numbers, and the rules for states

- Nodes that use random numbers (the generation of noise, dither, a random LFO) generate them from a seed saved in the project, so that the exact result of the node's settings is defined (DESIGN §6). The random number generator is written by MUTOS itself (SplitMix64 and the like take a few lines, so they add no dependency). It must not depend on time or on the state of threads.
- Each node has its own seed, which can be set.
- **Subnormal numbers:** the floating-point environment (FTZ and DAZ) is never changed (DESIGN §5). Instead, each node sets its recursive states (the states of IIR filters, delay lines with feedback, envelopes, the states of smoothing and so on) to 0 where their absolute value falls below `engine.flush_below` (by default $`2^{-500}`$).
  - The rule need not act after every sample: from the default threshold, a state takes hundreds of samples to decay into the subnormal range in all but the shortest responses. A node applies it at the end of each stretch of samples that it processes at once. What it takes away lies below the threshold, and is part of the error that the node bounds.
  - States that only hold past inputs as they are (the delay lines of FIR filters and the like) do not decay, so the rule does not cover them.
  - Test: every recursive state is given small values near the subnormal range, and no state may carry a subnormal number from one block to the next. After the input falls silent, every state reaches 0.
- **Non-finite states:** a recursive state that becomes non-finite (NaN, infinity) is set back to 0 by default, after the output of each sample, so that the output is finite again as soon as it can be.
  - A setting (`engine.nonfinite_state`) chooses between setting it back to 0 (the default) and carrying it over. Nothing is forced (DESIGN §13.3). Like `engine.flush_below`, it affects the sound of the output, so it is a setting of the project.
  - When a state is set back to 0, the node shows a warning.

### 1.5 Feedback inside nodes, and decomposition into graphs

- The graph is a DAG (DESIGN principle 3), but feedback **inside a node** (the feedback of a delay, IIR filters, the detection of a feedback compressor) is free.
- Processing with feedback therefore cannot be expressed as a combination of small nodes. A feedback compressor, for instance, has a cycle that returns its output to its detector, so it cannot be decomposed in the graph into "detector, gain computer, multiplication". Such processing is implemented as one node.
- Processing without feedback (a feed-forward compressor and the like) can be decomposed in principle. But the signal of gain changes sample by sample, so it must be carried on an audio edge (a mono signal), not a control edge (a sequence of breakpoints).
- Combinations of processing without feedback can be distributed as subgraphs (DESIGN §3.4). Multiband dynamics and the like may be offered as subgraphs made of built-in nodes.

### 1.6 Passing measured values to the user interface

- The values used by meters and displays of spectra are not edges of the graph. They are passed from the audio thread to the user interface through lock-free mechanisms (triple buffers and the like). The audio thread allocates no memory.
- Where a measured value is to be used in processing (driving something by loudness and the like), the node that measures it has a control output port too.

### 1.7 From audio to control

- Turning an audio signal into a control edge (an envelope follower and the like) is done by explicit conversion nodes (DESIGN principle 1).
- The conversion decimates, and turns the signal into a polyline within a bound of the error measured in the value space (DESIGN §3.1). The interval of decimation and the bound of the error can be set.

### 1.8 Tests

- Each node is tested against a reference of accuracy (double precision or higher) (DESIGN §6.1).
- The whole space of parameters is fuzzed. Extreme values (cutoff frequencies of 0 Hz and of exactly the Nyquist frequency, Q near 0 and huge, time constants of 0 and so on) are always included (DESIGN principle 7).
- Where the values are known, outputs are compared with analytic solutions (the frequency responses of filters, the test signals of loudness standards and so on).

## 2. The nodes

"Initial" marks the nodes that the basic work of making music needs: recording, editing, mixing, mastering and exporting.

| Kind | Nodes | When |
| --- | --- | --- |
| Input and output | Playing audio clips, device input, device output, file output | Initial |
| Sources | Note lanes, control lanes, test signals, noise, metronome | Initial |
| Sources | A simple sampler | Later |
| Routing and structure | Mixer (DESIGN §2.1), gain, inversion of polarity, pan, balance and width, splitting and joining channels, matrix of channels, conversion of layouts, conversion to and from M/S, delay, removal of DC | Initial |
| Control | Constant, arithmetic, conversion of value spaces, smoothing, LFO, envelope follower | Initial |
| Control | Envelopes started by notes (ADSR and the like), random values, sample and hold | Later |
| Notes | Transposition, velocity curve, splitting and selecting by range, changing channels, joining | Initial |
| Notes | Arpeggiator, making chords | Later |
| Filters and EQ | Single filters of any order, parametric EQ (a subgraph) | Initial |
| Filters and EQ | Linear-phase EQ, general FIR filter, crossover | Later |
| Dynamics | Compressor, limiter, expander and gate | Initial |
| Dynamics | Multiband dynamics (a subgraph), dynamic EQ | Later |
| Effects of time | Echo, algorithmic reverb, convolution reverb | Initial |
| Effects of time | Chorus, flanger, phaser | Later |
| Quantization and distortion | Dither, noise shaping | Initial |
| Quantization and distortion | Bit completion, saturation, reduction of bit depth and of sample rate as effects | Later |
| Meters | Peak, true peak, RMS, loudness | Initial |
| Meters | Correlation, spectrum, oscilloscope and goniometer | Later |
| Spatial audio | Spatial mixer, encoding, decoding and rotation of Ambisonics, renderers for loudspeakers and headphones | With spatial audio (DESIGN §2.4) |

### 2.1 Playing audio clips

- Where the sample rate of a medium differs from the project's, it is resampled right after it is read (DESIGN §2.3). The order is decoding, then bit completion or decoding by intervals (§2.6, where used), then resampling.
- Resampling by a ratio that is a power of 2 is made by multistage halfband filters (ALGORITHMS §2.1).
- Any other ratio is divided into a power of 2 and a remainder L/M, which a polyphase filter makes at the lowest rate of the chain (ALGORITHMS §2.11).
- The length of the filters, their stopband attenuation, transition band, window and phase (linear or minimum) can be set.
- The length and the curve of fades and crossfades can be set for each clip.

### 2.2 Device output

- The node outputs to an audio device. It makes the following steps, in this order, as set:
  1. The check for non-finite values (DESIGN §13.3).
  2. Resampling to the device's rate (where needed, DESIGN §2.3).
  3. The protection against excessive amplitudes (disabled by default, DESIGN §13.3). It comes after resampling, because the filter of a resampler can make peaks between samples that raise the amplitude above the limit.
  4. The conversion to the device's sample format. MUTOS quantizes to the device's format itself (DESIGN §8.2), with dither where it is an integer format (§2.5). Where f32 is handed to the system in shared mode, the samples are quantized to the device's integer format (24 bits and the like) first, and then carried into f32 exactly.

### 2.3 File output

- It is the end point of an export. The format is chosen among BW64 and WAV, with 16, 24 or 32-bit integers or 32 or 64-bit floating point. The options of dither and noise shaping are shown only for integer formats (DESIGN §2.2).
- It checks for non-finite values (DESIGN §13.3).
- At the end of its range, an export adds the longest tail of the nodes upstream (§1.1), or a length that the user gives.
- It can write the SHA-512 of the output as a file of its own (DESIGN §11.6).

### 2.4 Filters and EQ

- **The order of a filter can be set,** with no limit (DESIGN principle 5).
- The parametric EQ is not a node of its own but **a subgraph of single filter nodes in series** (DESIGN §3.4). It is offered as a built-in subgraph (a preset).
  - The number of bands has no limit. Users add and remove bands (filter nodes) freely, and can build bands in parallel (branching and joining) too.
  - The frequency, gain and Q of each band are exposed parameters of the subgraph (control input ports), which automation and modulation can move.
  - The order and the characteristic of each band (structural parameters) are exposed structural parameters (DESIGN §3.4). They can differ from instance to instance, and changing them compiles the schedule again.
- **Its screen:** the settings screen of an EQ subgraph draws the curve of the whole, composed from the frequency responses of the filters inside, and each band can be moved on the curve (the LTI analysis of ALGORITHMS §2.5). This agrees with settings screens being the settings of nodes (DESIGN principle 4).
- **Speed:** the chain of filters in series of an expanded subgraph is fused into one kernel at the compilation of the schedule (ALGORITHMS §2.6), so that the block is not read and written again for each band. The fused kernel is held to the bounds of error of its parts.
- **The kinds:** lowpass, highpass, bandpass, bandstop, peaking, low shelf, high shelf, allpass and tilt. Each is a node of its own.
- **The design and the structure can be chosen** (ALGORITHMS §2.3): the bilinear transform or a matched design, and direct form I, transposed direct form II or the state variable filter. The state variable filter is the default where a parameter changes in time.
- **The linear-phase EQ (later)** is an FIR filter made from the composed amplitude response of an EQ subgraph (ALGORITHMS §2.5). One design can then be switched between IIR filters, with low latency, and linear phase, with a delay and without distortion of the phase.
- **The general FIR filter (later)** is given by its coefficients. Long ones use partitioned convolution (ALGORITHMS §2.2).
- **The crossover (later)** divides a signal into bands (by Linkwitz–Riley filters and the like), each with an output port of its own. Multiband processing is built on it.

### 2.5 Dither and noise shaping

- The options of dither and noise shaping in the export dialog (DESIGN §2.2) and the dither node placed in the graph share one implementation.
- **Dither:** the distribution (rectangular, triangular, Gaussian) and the amplitude can be chosen. The random numbers come from the seed (§1.4).
- **Noise shaping:** a filter feeds the error of the quantization back, and so shapes the spectrum of its noise. A curve that comes with MUTOS can be chosen, or the coefficients given. The curves follow the sample rate of the output (DESIGN §2.2).

### 2.6 Bit completion

- The bits that quantization has lost are estimated by mathematical optimization, and restored as a smooth signal of 64-bit float. The idea is the same as that of [JPEG-Unround](https://github.com/yumakakei/JPEG-Unround), which processes JPEG images and 8-bpc PNG images in the same way.
- **A quantized sample stands for an interval.** A value $`q`$ says only that the signal lay somewhere in $`[q - \Delta/2,\ q + \Delta/2]`$, with $`\Delta`$ the step of the quantization. Among the signals within all their intervals, the most natural by a regularization term is sought, which is a convex optimization (ALGORITHMS §2.16).
- **The regularization is not that of images.** The total variation of images presumes flat pieces, and would shave the peaks off a signal that oscillates.
  - The default is the term that takes the phase into account (PHADQ), which prefers sinusoidal components that go on in time.
  - Sparsity in time and frequency (the $`\ell_1`$ norm), the energy above a frequency, and differences of higher order can be chosen too, and combined.
- **It comes before resampling,** as the intervals are right only for values as they were quantized. As a node of its own, it takes the step and the offset from the user, for signals that are still on their grid.
- **Media with dither** need not lie in their intervals. A term that models the noise can be used in their place.
- The iterations are heavy, so by default they run once, when a medium is imported, and the result is saved in the project (DESIGN §11.5). A form in real time solves overlapping sections with a fixed number of iterations, and reports its lookahead as a delay.
- **The decoders are divided into stages.** MUTOS's own decoders of lossy codings (MP3, AAC and so on) are built in these stages:
  1. Parsing the bitstream: reading the syntax from the access units.
  2. **The description of quantization:** the quantized value of each coefficient, its step (scale factor), the shape of windows and their switching, the processing of stereo (M/S, intensity), TNS and so on, gathered into an intermediate representation independent of the syntax.
  3. Reconstructing the coefficients: either the dequantization of the standard (the default), or an optimization constrained by the intervals of quantization (the framework of bit completion).
  4. The synthesis filter bank: the inverse MDCT and the overlap of windows.
  - Decoding as the standard specifies is ready at once, and is computed at every reading without being saved. Decoding by optimization is heavy, so it is computed once, at import or in the background, and saved in the project (where derived data is kept, DESIGN §11.5). The conditions it was made under (the hash of the bitstream, the parameters of decoding, the version of MUTOS) are recorded as its provenance.
  - It is placed, as the bit completion of PCM is, at the reading of media, before resampling.
- **The intervals of lossy codings** need care where decoding is an optimization.
  - Their bounds depend on how the encoder rounded, which no standard fixes. The range to assume is a parameter, and wide by default.
  - They are not of equal width: AAC and MP3 dequantize by $`\lvert q\rvert^{4/3}`$. They still make a box in the space of the coefficients, which is a convex set.
  - The filter bank of AAC is orthogonal, so that projecting onto the box takes one transform, a clipping and the inverse transform. That of MP3 is not quite orthogonal, and its projection is not so simple.
  - Bands that are synthesized from parameters (SBR, PS, PNS) have no intervals, and are decoded as the standard specifies.

### 2.7 Device input

- It takes the input of an audio device, for recording (DESIGN §3.8).
- The latency of the input (what the device reports, and a correction by the user) sets the recorded clip back to its place.
- Where the device's rate differs from the project's, the input is resampled right after it arrives.

### 2.8 Sources

- **Note lanes and control lanes** output what lies on their lanes (DESIGN §3.3): notes with the meaning of UMP, and sequences of breakpoints in a value space.
- **Test signals:** sine, sweep (linear or logarithmic), impulse, square wave and the like. An impulse sent through a graph also checks delay compensation, by the times at which it arrives on each path.
- **Noise:** white, pink and brown. The distribution, and the filter that approximates pink noise, can be set.
- **The metronome** clicks along the tempo map and the time signature, with other sounds for the first beat of a bar. Its edges decide where it goes, to the headphones of the player alone for instance (DESIGN §3.8).
- **The simple sampler (later)** plays media by notes.

### 2.9 Routing and structure

- **Gain** moves in the space of dB. The polarity can be inverted channel by channel.
- **Pan, balance and width:** a mono input is panned. For a stereo input, the ratio of left and right, or the place of each, can be moved. The pan law can be chosen (0, −3, −4.5 or −6 dB, or any curve), and is shared with the mixer. Width changes the share of S in M/S.
- **The matrix of channels** adds each input channel, times a coefficient, to each output channel. Exchanging and copying channels are cases of it.
- **The conversion of layouts** is always explicit (DESIGN §2.4). By default, the coefficients of a downmix follow ITU-R BS.775, and all of them can be set.
- **Delay:** by a time in samples, seconds or beats, with the interpolation of ALGORITHMS §2.12. Delay compensation (DESIGN §3.5) uses the same part.
- **The removal of DC** is a highpass filter of the first order.

### 2.10 Control

- **Arithmetic** (sums, products, scaling with an offset) combines several sources of control, which a parameter does not do by itself (DESIGN §3.2).
- **Smoothing:** by a limit on the rate of change, or by a lag of the first order.
- **LFO:** the waveform (sine, triangle, sawtooth, square, any table), the frequency (in Hz or by beats) and the phase can be set.
- **The envelope follower** outputs the amplitude of audio as a control (§1.7), detected by peak or RMS, with times of attack and release.

### 2.11 Notes

- **Transposition** by semitones, and by cents through the pitch of each note in MIDI 2.0.
- **The velocity curve** maps velocities by any curve, with the 16 bits of MIDI 2.0.
- **Splitting and selecting:** only notes in a range of pitch, of velocity and of channels pass. Two such nodes split a keyboard.
- **Joining** makes one stream of several, as an input port takes one edge (DESIGN §3.1). What becomes of a note that two of them hold at once is a setting.

### 2.12 Dynamics

- **The compressor** is built of the parts of ALGORITHMS §2.13.
  - Detection from the input (feedforward) or from the output (feedback). As the latter is a cycle, the compressor is one node (§1.5).
  - Threshold, ratio, width of the knee, attack and release, lookahead (reported as a delay), the degree of the link between channels, processing in M/S, makeup gain, and the mix with the unprocessed sound.
  - A sidechain input, and a filter before the detection, by which it also serves as a de-esser.
  - The reduction of the gain is shown, and output as a control.
- **The limiter** looks ahead, and lets no peak go above the limit. True peaks, between the samples, are found by oversampling as ITU-R BS.1770 describes. It is meant for mastering, and is another thing than the protection of the device output (§2.2).
- **The expander and gate:** threshold, ratio, range, attack, hold, release and hysteresis, with a sidechain input.
- **The dynamic EQ (later)** is one node, as it moves the gains of its filters sample by sample. On control edges, that would take a breakpoint for every sample. Multiband dynamics is a subgraph of the crossover and compressors.

### 2.13 Effects of time

- **The echo:** a time in seconds or beats, feedback with a filter in its path, the crossed feedback of a ping-pong, and the mix. Moving the time can either bend the pitch or crossfade.
- **The algorithmic reverb** is a feedback delay network (ALGORITHMS §2.15). The number and lengths of the delay lines, the feedback matrix, the reverberation time for each band, early reflections, diffusion, predelay and modulation can be set. Matrices optimized for a colourless sound are saved as ordinary parameters.
- **The convolution reverb** convolves the input with an impulse response, which is a medium of the project (DESIGN §11.5), by partitioned convolution (ALGORITHMS §2.2). Predelay, truncation, decay and true stereo (four responses) can be set.

### 2.14 Distortion

- **Saturation (later):** the transfer function is a formula, a function in pieces, or a curve that the user draws. Its aliasing is reduced by oversampling (§1.3) and by antiderivative antialiasing with tables (ALGORITHMS §2.4), which works on drawn curves too.
- **The reductions of bit depth and of sample rate (later)** are effects. The samples are held inside the node, and the rate of the graph does not change (DESIGN §2.3).

### 2.15 Meters

- **Loudness** follows ITU-R BS.1770 and EBU R 128: momentary (400 ms), short-term (3 s), integrated (gated), and the loudness range (EBU Tech 3342). The windows and the thresholds of the gates have the values of the standards, and can be set. The test signals of the standards check them.
- **True peak** is measured as BS.1770 describes. For peak and RMS, the hold, the decay and the window can be set.
- The values go to the user interface (§1.6), and to control outputs where wanted.

## 3. Analysis and automatic optimization

- The EQ, pan and the like have functions that analyse spectra, loudness and so on, and derive mathematically optimal settings automatically (Auto-EQ and the like).

### 3.1 Principles

- **Results are left as ordinary parameter values or lanes.** The results of automatic optimization are written as static values of nodes' parameters, or as automation lanes of the timeline (DESIGN §3.3). They are not held as hidden internal states (DESIGN principles 1 and 4). Users can edit the results as they are, and refine an automatic result by hand, taking it as a starting point.
- **The objective function and the constraints are explicit, and can all be set.** What counts as "optimal" (the objective function), what is kept (the constraints), the windows of analysis, the method of solution, its number of iterations and the like can be seen and changed by users (DESIGN principle 5).
- **A computation can be made again.** Where initial values use random numbers, the seed is saved (§1.4).
- **"Optimal" is said only of convex problems.** A convex problem (finding only the gains of bands whose frequencies are fixed, for instance) gives the global optimum. A nonconvex problem (finding the frequencies, gains and Q of an EQ together, for instance) guarantees only a local optimum. The user interface and the documentation make the distinction explicit. For nonconvex problems, the default is a solution in steps, such as finding initial values with a convex problem and then refining them with a nonlinear optimization (the Levenberg–Marquardt method and the like).

### 3.2 What the engine provides

- For analysis, the engine can **render the input of any node, over a given range of time, offline and faster than real time**. The rendering is held to the same bounds of error as playback (DESIGN §6), and does not hinder the audio thread.

### 3.3 Three ways

- **Once (static):** a range of time is analysed, and static values of parameters are written.
- **Changing in time:** a solution is found for each window, and written as an automation lane. It belongs to a place in the song, so it lies on the timeline (DESIGN principle 2).
- **Adapting in real time** is signal processing, and is the behaviour of a node, such as the dynamic EQ.

### 3.4 Objectives

| Purpose | What is optimized |
| --- | --- |
| EQ | The difference in dB from a target spectrum (a slope, or the long-term average of a reference), weighted and squared, over logarithmic frequency |
| EQ of several tracks | The energy that overlaps in the same bands, for all tracks together |
| Pan | Tracks whose spectra overlap are moved apart, with left and right kept in balance |
| Gain | The distance from a target loudness or peak |

- Frequencies can be weighted by a scale of hearing (ERB, Bark) or by the equal-loudness contours of ISO 226.
- **No learned models are used.** Their results change with the machine and with the versions of libraries, by amounts for which there is no bound (DESIGN §6).
- The optimization that makes and improves notes (DESIGN §3.7) follows the same principles. It is a function of editing, not a node.
