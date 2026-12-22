<!--
SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
SPDX-License-Identifier: AGPL-3.0-or-later

This file is part of MUTOS. The SPDX lines name its copyright holder and its license, in the machine-readable form of the REUSE specification: the GNU Affero General Public License, version 3 or any later version (LICENSES/AGPL-3.0-or-later.txt).
-->

# The design of MUTOS

English | [日本語](DESIGN.ja.md)

MUTOS (**MU**sic **TO**pology **S**ystem) is a DAW in which music is made by editing the flow of signals directly, as a directed graph. Its window has two parts, one above the other: the timeline above, and the topology, the graph, below.

This document sets the constraints that the implementation follows. [docs/NODES.md](NODES.md) designs the built-in nodes, [docs/ALGORITHMS.md](ALGORITHMS.md) the computations that several nodes share, and [docs/DEPENDENCIES.md](DEPENDENCIES.md) lists what MUTOS depends on. MUTOS shares its conventions with other projects by the same author, which this document names where it follows them: [Keptone](https://github.com/yumakakei/keptone), [kiral](https://github.com/yumakakei/kiral), [ADLplug-Next](https://github.com/yumakakei/ADLplug-Next), [JPEG-Unround](https://github.com/yumakakei/JPEG-Unround) and [stable-diffusion.assembly](https://github.com/yumakakei/stable-diffusion.assembly).

## 1. Principles

1. **The graph is the only truth.** Where every signal comes from and where it goes is shown by the edges of the graph. MUTOS makes no implicit path: no hidden send, no implicit injection from the timeline into a plugin, no implicit upmix or downmix.
2. **The topology does not change in time; changes in time are the timeline's.** Precisely:
   - The structure of the graph and its static parameter values do not change with the position in the song.
   - Every piece of data indexed by the position in the song (notes, automation, the enabling of mixer inputs, tempo and metre) lives on the timeline.
   - Changes in time that run by themselves, as those of an LFO, an envelope or an oscillator do, are signal processing, and may be placed in the graph.
3. **The graph has no cycle (it is a DAG).** MUTOS does not handle feedback sample by sample between nodes.
   - A future virtual chip, a synthesizer built as a graph, will need subgraphs that contain cycles to be compiled into loops run sample by sample. Room is left for it and MUTOS to share a graph engine, but the implementation of MUTOS does not assume it.
4. **A settings screen is the settings of a node.** Dedicated screens such as the mixer view hold no state of their own: they show and edit the settings of the node that they belong to.
5. **The user is given the greatest freedom: no constant is hard-coded.** MUTOS forbids no choice of the user's, even one that seems wrong.
   - This covers every number and every method that decides how processing behaves. The length of a resampler's filter, the attenuation of its stopband, the width of its transition band, and the kind of window with its parameters can all be set by the user. So can the probability distribution of a dither, the coefficients of noise shaping, the pan law, the length of a gain ramp, the sizes of buffers and the deadlines of responses.
   - The defaults are chosen for the main use, making music. Choices for other uses, such as making films and animation, are offered as well.
   - Structural premises are not settings: that the graph is a DAG (principle 3), that the inside of the graph runs at one rate (§2.3), that the types of edges are checked (§3.1). Changing them would make another program.
   - Atomic saving (§11.5) and the verification of the hashes of media forbid the user nothing, so there is no means to loosen them.
   - This principle asks the following of the implementation:
     - **Every setting that affects the sound of the output is saved in the project.** Kept in the application's settings alone, it would make one project sound different on different machines or settings, and the determinism of §6.2 would be lost. The application's settings serve only as the defaults of new projects and nodes.
     - **Checks refuse only values for which the computation is undefined.** Non-finite values (NaN and infinities) are refused, and so are values with which the computation cannot be made at all, such as a filter of length 0. Extreme values for which it is defined, such as a very long filter, are accepted. Where one of them then makes something fail, as when memory cannot be allocated, MUTOS does not abort: it shows the user an error.
     - A change of a setting that requires allocating memory again, such as the length of a filter, is not made on the audio thread: it takes effect through the compilation of the schedule (§5).
     - The whole space of settings is fuzzed.
6. **Least privilege.** For the isolation of plugins (§10), loosening only the permissions that are needed, one by one, is strongly recommended (§10.3). Turning the isolation off as a whole is NOT RECOMMENDED, in the sense of RFC 2119.
   - By principle 5, turning it off as a whole is not forbidden. The user interface leads the user to the individual permissions first, and always shows when the isolation is off.
7. **Fuzzing holds nothing back.** Every conceivable attack surface is covered, and the contents of the inputs are never restricted: extremely small and extremely large inputs, impossible values such as infinities and NaN, nulls, and entirely random bytes are given too. Coverage is measured, and what the fuzzing does not reach is made reachable (§13).

## 2. The flow of signals

A typical path is as follows; the nodes can be rearranged freely.

```
(instrument plugin / audio media)
  -> (processing: filters such as a reverb, bit completion and so on)
  -> (mixer: one bus, with gain and pan)
  -> (file output: an export ends here)
  -> (processing for the device)
  -> (device output)
```

[docs/NODES.md](NODES.md) designs the built-in nodes other than the mixer (processing, sources, metering and so on). [docs/ALGORITHMS.md](ALGORITHMS.md) designs the algorithms that several nodes use (the FFT, convolution, sample-rate conversion, filters, optimization and so on), with their sources, and they are implemented once, as shared parts.

### 2.1 Mixers

- A mixer sums several inputs into one bus, and has placement parameters for each input (gain and pan for stereo).
- A graph can hold **several** mixers. The uses foreseen are:
  - Group processing: the drums summed apart, a bus compressor applied to them, and the output fed into a mixer above.
  - Exporting stems: with a file output on each mixer, one export writes every stem.
  - Monitor mixes: a mixer apart from the main mix, feeding another device output.
  - Nesting mixes of different formats: a submix made in stereo, fed as one source into a spatial mixer (§2.4).
- The enabling of inputs on the timeline is shown **mixer by mixer**.
  - To stop a submix as a whole, disable its input on the mixer above.
- Enabling and disabling an input is a **gain ramp**, not an instant switch between 0 and 1, so as to make no click. The length and the shape of the ramp are settings (principle 5), and the default length is a few milliseconds.
- While an input is disabled, the nodes upstream of it keep processing, to keep the tails of reverbs and the internal states. An optimization that saves CPU time by stopping what is found to output silence may be added later, but it must not change the sound.
- The mixer view is the **settings screen of a mixer node** (principle 4), and differs with the kind of mixer: rows of faders and pans for a stereo mixer, a placement in three dimensions for a spatial mixer.

### 2.2 Quantization and dither

- Dither and noise shaping are options of the export dialog that depend on the output format.
  - They are shown only for 16, 24 and 32-bit integers.
  - They are hidden (or greyed out) for 32 and 64-bit floating point: the quantization step of a float is proportional to the size of the value, so dither does not serve its purpose.
- A dither node can be placed anywhere in the graph, on the path to a device or off it.
- The curves of noise shaping depend on the sample rate of the output, so the choices offered follow the rate of the export.
- The random numbers of dither come from a fixed seed (for the determinism of §6).

### 2.3 Sample rate

- The sample rate is a setting of the project, chosen when the project is created and changeable afterwards.
- A resampler is placed **only right after the reading of audio media**, and is left out where the media come at the project's rate already.
  - The inside of the graph thus runs entirely at one rate, and the scheduler may assume that every node has the same block length.
- Where a device's rate differs from the project's, the device output node converts just before its output, and the device input node just after its input. What flows in the graph is always at the project's rate.
- As the rate can change, positions on the timeline must not be stored as numbers of samples (§4).
- **Independence of the sample rate:** the parameters of MUTOS's own nodes are held in **physical units that do not depend on the sample rate**: seconds for time, hertz for frequency (docs/NODES.md §1.2). When one project is exported at different rates, the differences within the audible band must lie within the tolerance that each node sets. A parameter whose behaviour depends on the rate says so in its documentation.
  - Changing the rate resamples the media, compiles the schedule again, restarts the plugins (CLAP's `deactivate` and `activate`, for instance) and makes the prerendered outputs again (their keys include the rate, §5.2).

### 2.4 Spatial audio (later)

MUTOS is to have a spatial audio system of its own, which places sources anywhere in three-dimensional space. It is not part of the first implementation, but the present design assumes the following.

**The reproduction system is not fixed by a standard.** Unlike Dolby Atmos, MUTOS defines no number or arrangement of loudspeakers as a standard. A scene is described independently of the reproduction system, and is rendered, at the output, for the actual system: any number of loudspeakers in any arrangement, or headphones.

- "Able to represent any state" means the following here. No finite representation can represent an arbitrary sound field exactly, so what is guaranteed is that **the representation assumes no particular reproduction system**. The reproduction on each system is an approximation, made by rendering for that system.
- As a format of exchange, ADM (ITU-R BS.2076) is close: it can describe objects, channels (loudspeakers at any position) and scenes (Ambisonics), and does not fix the number of loudspeakers. MUTOS's internal representation is its own, and ADM is a format of import and export (§11.6).
- **A channel layout is data, not an enumeration.** Holding 5.1 or 7.1.4 as members of an enumeration could not represent an arbitrary arrangement. A layout is a sequence of descriptions of what each channel means.
  - Examples of what a channel means: the signal for a loudspeaker at any position (azimuth, elevation and distance), a component of Ambisonics (its degree and order, and its normalization; with no limit on the order), a binaural signal (with the head-related transfer function that it assumes), mono.
  - 5.1, 7.1.4, stereo and the like are merely named combinations of this data.
  - Type checks compare the data of layouts.
  - This form of data is built into the model of the graph from the start (milestone M2, §14). Turning an enumeration into data later would mean remaking the project format and the type checks.
- **Audio edges have a channel layout as their type.** The layout is data, as above, and is checked when an edge is connected. Layouts are converted by explicit conversion nodes; there is no implicit upmix or downmix (principle 1).
- **Mixers have kinds.** The kind decides the placement parameters of each input and the layout of the output.
  - The stereo mixer: gain and pan (with a pan law that is a setting). Its output is stereo.
  - The spatial mixer: gain, a position in three dimensions, the direction and directivity of the source, its spread and so on.
  - New kinds of mixer can be added without changing the model of the graph.
- **The type of a control is a value space (§3.1).** Were a position three scalar edges with each coordinate interpolated linearly, a source meant to circle the listener would pass close by the listener instead. A space of positions in three dimensions, which has both a straight line and an orbit around the listener as interpolations, avoids this.
- The delays and the Doppler effect due to distance are time-varying delays inside the spatial mixer. They are signal processing, not a matter for delay compensation (§3.5).
- The directions of sources and of the listener are controls in the value space of orientations (quaternions, interpolated by spherical linear interpolation, §3.1). Where the listener's position and direction change discontinuously, as at a cut between cameras in a film, the change is a discontinuous segment of the lane.

### 2.5 Linking with a video editor (later)

Where a separate video editor is made in the future, it is to be linked with MUTOS both ways: for instance, the positions and directions of the people in a picture estimated from the video, and the placement of spatial audio optimized from them. It is not part of the first implementation, but the following is assumed.

- **The results of an estimation are fixed in the project as data.** An estimate is not computed again at every export of MUTOS: the result at the time of the estimation is written into the project as ordinary control lanes (positions in three dimensions, orientations and so on).
  - The reason: the bits of such an estimate change with the hardware and with the versions of the libraries that compute it. Estimated at every export, it would break the guarantee of §6.2 and the keys of prerendering (§5.2).
  - The user can edit the result, and correct the mistakes of the estimation by hand. Which method, in which version, made the estimate is recorded as the provenance of the lane.
  - The policy is the same as that of writing the results of automatic optimization as parameters and lanes (docs/NODES.md §3).
- **Time:** the frame rates of video (24000/1001 and so on) are represented exactly by rational numbers (§4). Media that must stay with the picture take seconds as the basis of their clips' start positions (§4.1).
- **Coordinates:** turning coordinates on the screen into acoustic coordinates in three dimensions needs the position, direction and angle of view of the camera. These too are lanes, shot by shot, and whether the listener follows the camera is a setting.
- **Sharing media:** if the video editor names media by their SHA-256 as MUTOS does (§11.5), both projects share the same media without duplicating them.
- **Division of roles:** MUTOS processes the audio, and the video editor the picture.

## 3. The data model of the graph

### 3.1 The types of edges

Edges have three types. Edges of different types cannot be connected.

| Type | Contents | Representation |
|---|---|---|
| Audio | Sequences of samples | f64, in blocks; the channel layout is part of the type (§2.4, and the rules below) |
| Note | Events such as note-ons and note-offs | Sequences of events, each with its sample offset within the block |
| Control | The change of a parameter's value in time | Sequences of breakpoints, each with its offset within the block; the value space is part of the type |

- The data bus (the audio edges) is **64-bit float**.
- **Nodes take their number of channels from their input.** A built-in node takes the channel layout of its input and outputs in that layout; given stereo, it processes the two channels together.
  - The audio input ports of one node must all have **the same channel layout**. Different layouts cannot be fed in together, and the validation of the graph refuses them. To bring different layouts together, an upmix or downmix node is placed before (principle 1).
  - **The exception of sidechains:** an input port for a sidechain alone may take a layout different from that of the main input (a mono key into a stereo compressor, for instance).
    - It is accepted only where the key is combined across its channels into one detection signal, which is used for every channel of the main input (fully linked detection). How the channels are combined (maximum, mean, sum and so on) is a parameter of the node. With detection independent for each channel, or linked only partly, which channel of the key goes with which channel of the main input is not determined, so a different layout is refused by the validation of the graph.
    - **It is never applied silently.** Where the exception applies, the edge and the port are marked, and the node's details show which layout of key (mono, for instance) is used, combined how, for which layout of the main input (stereo, for instance). The list of results of the validation of the graph shows it too, as a notice rather than a warning.
    - Instead of using the exception, an upmix or downmix node can be placed explicitly.
  - Whether processing is linked across channels (the stereo link of a compressor's detection and so on) is a parameter of each node.
  - The only exceptions are the nodes whose very role is to change the layout: splitting and joining channels, matrices, the conversion of layouts, and the kinds of mixer.
- Controls are sequences of breakpoints rather than of samples because third-party plugins can take changes of parameters only as events (CLAP's parameter events, VST3's `IParameterChanges`, AU's scheduled parameters). MUTOS's own nodes expand them into ramps sample by sample as they need.
- **The type of a control is a value space.** The space decides the dimensions and what interpolation means.
  - Examples of spaces: a linear scalar; a logarithmic scalar (frequencies and the like move at an uneven speed to the ear unless interpolated in a logarithmic space); decibels; discrete values (enumerations and Booleans, not interpolated but changing in steps); angles (from 359° to 1° through 0°, which interpolating components cannot do); positions in three dimensions; orientations (quaternions, interpolated by spherical linear interpolation).
  - A space has a set of permitted interpolations, from which each segment chooses. For positions in three dimensions, for instance, both a straight line and an orbit around the listener are legitimate intentions.
  - Only edges of the same space can be connected. Spaces are converted by explicit nodes.
  - The shape of a segment is not limited to a straight line: curves (exponentials, powers and so on) can be held too. At the boundary with a third-party plugin, a segment is divided adaptively into a polyline and turned into points, keeping within a bound of the error measured in its space. The bound is a setting (principle 5).

### 3.2 Parameter inputs

**Two kinds of parameter:**

- **Continuous parameters:** those that may change from sample to sample (gain, cutoff frequency, Q and so on). They have control input ports, and lanes of the timeline or other nodes can move them.
- **Structural parameters:** those whose change requires allocating memory again or changes the delay (the order of a filter, the length of an FIR, the length of an FFT, the factor of oversampling, the length of a lookahead and so on). They have no port and take constants alone. Changing one compiles the schedule again (§5). This is what makes good the premise of §3.5 that the values of delay compensation change only when the graph is edited.
  - Structural parameters are settings all the same, never hard-coded (principle 5). Changing one is recorded as an edit operation (§3.6).

The inputs of continuous parameters follow these rules:

- A parameter has an input port, which accepts **at most one control edge**.
- While an edge is connected, the parameter's knob is **for display only** (greyed out, showing the current value).
- Several sources of control are combined by explicit nodes of addition or multiplication. There is no implicit "base value plus modulation".

### 3.3 The timeline and the graph

- Notes come from the timeline.
- Each lane of the timeline corresponds one to one to a **source node** of the graph (a node that outputs notes or controls).
  - A note lane is a source node that outputs notes. One lane can play several instruments, and event-processing nodes (an arpeggiator, transposition and so on) can be placed between.
  - A lane that enables a mixer's input is a control input of the mixer (its values Boolean, drawn as the ramps of §2.1). Such lanes are shown together, mixer by mixer.
  - An automation lane is a control edge into the input of a parameter.
- Turning a knob during playback changes a static value. Writing automation is an operation that explicitly creates a lane and records into it.

### 3.4 Subgraphs

- A **subgraph** gathers several nodes into one node. It keeps a screen of many connected nodes from clutter, and makes combinations of nodes reusable as parts. Users make them freely.
- **Interface:** a subgraph has typed input and output ports (§3.1).
  - The parameters that it exposes are **control input ports**. Inside, control edges (with nodes of arithmetic and the like where needed) lead from such a port to the parameters of the nodes inside. As one port can have several edges, one exposed parameter can move several parameters inside. There is no dedicated mechanism of mapping (principle 1).
  - An exposed parameter that no edge from outside reaches takes the value of its knob on the subgraph's settings screen (a static value, §3.2).
  - **Exposed structural parameters:** the structural parameters of the nodes inside (the order of a filter and so on, §3.2) have no port, so the method above cannot expose them. A subgraph can therefore have **exposed structural parameters** without ports, constants of each instance; inside, structural parameters are bound to them. Changing one compiles the schedule again, as changing a structural parameter does.
- **Nesting:** subgraphs can be placed inside subgraphs, with no limit on the depth (principle 5). A subgraph that contains itself, directly or indirectly, is refused as a structural premise, since it would expand without end.
- **Expansion:** subgraphs are expanded flat at the compilation of the schedule (§5), so they cost nothing at run time.
  - The check that the graph is a DAG (principle 3) is made on the expanded graph: a graph with no cycle seen from outside can make a cycle once expanded, depending on the paths inside its subgraphs (which input leads to which output). So that edits can be checked quickly, each subgraph records which of its input ports lead to which of its output ports.
  - Delay compensation (§3.5) is computed on the expanded graph too. The delay of a subgraph can differ from one output port to another.
- **The timeline:** the source nodes of the lanes of the timeline (§3.3) are placed in the top-level graph alone, and subgraphs take notes and controls through their input ports. However many places a subgraph is used in as a part, which lane leads where is then determined uniquely. To automate a parameter inside a subgraph, expose it.
- **Definitions and instances.** Where one subgraph is placed in several places, the relation between the instances is chosen instance by instance (principle 5).
  - **Linked (the default):** one definition is shared, and editing the definition changes every instance.
  - **Copied:** unlinked, an instance becomes a copy of the definition at that time, which can be edited independently.
  - Linked instances still hold their own values of exposed parameters (the static values of knobs and the values of exposed structural parameters). What they share is the structure inside and the parameters inside that are not exposed.
- **Saving:** the definition of a subgraph is saved in the same line-oriented format as the graph (§11.3). A definition can be exported as a file of its own and imported into another project (as a part or a preset). A definition that contains a plugin shows that node as missing in a project whose environment lacks the plugin.
- The user interface moves between a subgraph closed (as one node) and opened for editing inside. The accessibility tree (§8.1) has levels that follow the subgraphs.

### 3.5 Delay compensation

As the graph is a DAG, the latency accumulated up to each node can be computed as a longest path. Where paths join, delays are inserted into the shorter paths to align them. As the topology does not change in time, the values of delay compensation change during playback only when the graph is edited (changes of structural parameters, and freezing and unfreezing, among the edits). Prerendering does not change them (§5.2).

A plugin in another process (§10) can add delay for the exchange between processes. That delay is counted in the latency of its node, and compensated too.

### 3.6 Edit operations, undo and redo

- Every change to the graph, the timeline and the settings of the project is a **typed edit operation**. Each operation has an inverse. Every path of change (the user interface, scripts, imports and so on) goes through one function that applies them.
  - The types of edit operations are inputs of fuzzing as they are (the arbitrary sequences of edit operations of §13.1). After each operation, the invariants of the graph and the timeline (a DAG, types, one rate and so on) are checked to hold. Applying any sequence of operations and then undoing it in reverse is checked to give back the original state byte for byte (compared through the deterministic writing of §11.2).
  - Each operation reports the scope that it affects (nodes and a range of time), which the invalidation of prerendered outputs (§5.2) uses.
- The history of undo and redo is held in memory alone and is not saved in the project (as the project keeps no history of files, §11.5). The history is linear: a new operation after an undo discards the history of redo.
  - The limits of the history (a number of operations, the memory used) are settings, with no limit by default (as far as memory allows). Where memory cannot be allocated, the oldest operations are discarded first.
- **Coalescing:** a continuous gesture, such as dragging a knob from its start to its end, becomes one operation.
- **Operations inside a plugin's GUI:** the changes of parameters that a plugin announces (CLAP's `begin_gesture` and `end_gesture`, VST3's `beginEdit` and `endEdit` and so on) are recorded as ordinary operations on parameters. Other changes (state that is not exposed as parameters) are invisible to MUTOS. When the GUI is closed, the state is saved and its hash compared (at the same point as in §5.2), and a difference is recorded as an operation "from state A to state B". Undoing it loads state A into the plugin.
  - Hence the changes that are not parameters, while a GUI is open, make one operation until it is closed, and cannot be undone in finer steps.
- **Cleaning up media:** when the project is saved, the media that neither the project nor the history of undo in memory refers to are taken out of the manifest, and their files are deleted. An import that is undone does not delete its file while the history of redo still holds it.

## 4. Time

- Positions on the timeline are stored as **rational numbers in units of beats** (not as integer ticks).
- They are turned into positions in samples through the tempo map, during playback and export.
- Tempo and metre are data of the timeline too (principle 2).

### 4.1 Two bases of time

- There are two bases of time:
  - **Beats:** for what follows the structure of the music, such as notes, automation and the enabling of mixer inputs. They move as the tempo changes.
  - **Seconds:** for the contents of audio clips. Audio that is not stretched in time flows in seconds, whatever the tempo.
- The **internal time** of an audio clip is in seconds. Lanes obtained from the media (the positions of ADM's objects and so on, §11.6) are attached to the clip too, and recorded in the clip's seconds. They move with the clip, and stay aligned with the audio when the tempo changes.
  - Seconds are rational numbers too, so that positions are not rounded when the sample rate changes (§2.3).
- The basis of a clip's **start position** is chosen by the user (principle 5).
  - **Beats by default:** when the tempo changes, the clip's start position moves with the beats, and its contents flow in seconds. The default suits making music.
  - **Seconds can be chosen:** the clip stays at its absolute time whatever the tempo. This serves work that follows a picture (sound effects and dialogue) in making films and animation.
  - The choice is held for each clip, and the default for new clips can be changed in the settings of the project, since media for music and for a picture can be mixed in one project.

## 5. Real-time processing

The audio thread does not allocate memory, wait for locks, make system calls or do I/O. The only exceptions are the waits that the APIs of audio devices require (§8.2) and the synchronization with the processes of plugins (§10.4).

- **From an edit of the graph to its effect:** an edit in the user interface is compiled into a schedule on a thread that is not real-time, and then published to the audio thread.
  - The publication passes slots, allocated beforehand, by index, and the audio side takes a slot with `Mutex::try_lock`. This method needs no unsafe code.
  - An old schedule is sent back to the side that is not real-time before it is dropped; nothing is freed on the audio thread.
- **Detecting allocations:** a `GlobalAlloc` wrapper of MUTOS's own aborts when memory is allocated on the audio thread. Tests and fuzzing always enable it.
- **Parallel execution:** counters of the DAG's dependencies hand the processing out to worker threads.
- **Thread priorities** (which depend on the system, so they follow the separation of files of §8):
  - Windows: MMCSS (`AvSetMmThreadCharacteristics`).
  - macOS: Audio Workgroups (`os_workgroup`). Without them, worker threads drop to the efficiency cores on Apple silicon.
  - Linux: SCHED_FIFO, first by `sched_setscheduler` directly, then through rtkit where that fails (§8.3).
- **The floating-point environment is never changed.** MUTOS does not change the rounding direction, FTZ and DAZ (the MXCSR of x86-64 and the FPCR of AArch64), or the masks of exceptions. In Rust, changing them is undefined behaviour, unless they are changed within one `asm!` block and restored by its end.
  - Subnormal numbers are avoided by structure. A recursive state (the state of an IIR filter, a delay line with feedback, an envelope, a smoother and so on) is set to 0 after the output of each sample where its absolute value falls below a threshold (`engine.flush_below`, by default $`2^{-500}`$). The rule is a function of the state alone, so it keeps the independence of block length (§6.2). The threshold is a setting of the project (it affects the sound of the output, so principle 5 saves it in the project), and 0 sets nothing to 0. docs/NODES.md §1.4 gives the details.
  - The tests give every recursive state small values near the subnormal range, adversarially, and check that no state carries a subnormal number from one sample to the next.
  - Third-party plugins run in other processes (§10). In those processes too, the host's side does not change the floating-point environment, and subnormal numbers are left to the plugins (many of them, like JUCE's plugin template, set and restore the environment themselves within their processing).

### 5.1 Disk I/O

- Audio media are streamed by a worker thread dedicated to I/O, which reads ahead into a buffer, and the audio thread only reads from a lock-free ring buffer. The audio thread never waits for I/O.
- The first implementation reads in the usual way on the worker thread (`pread` on Linux and macOS, `ReadFile` on Windows).
- io_uring (Linux) and IoRing (Windows) are added, as files of their own for each system, only when a measurement shows them faster than the usual reads (the same rule as for assembly, §7).
  - The expectation: a DAW's streaming is bound by bandwidth, not by the number of system calls. 200 stereo tracks at 96 kHz and 24 bits, for instance, take about 115 MB/s, which reads of 256 KiB make in about 450 calls a second. A system call costs a few microseconds, so io_uring could save only about 0.1 % of the CPU's time. Its advantages (submitting operations together, fewer context switches) tell only where tens or hundreds of thousands of small I/O operations are made each second.
  - Where it is used, a fallback to the usual reads always remains, for systems on which `kernel.io_uring_disabled` disables it.
- Only the process of the DAW itself may use io_uring. The processes of plugins are forbidden it (§10.2).

### 5.2 Prerendering

- To make playback lighter, **prerendering** writes the output of a part of the graph (a subgraph, a node, the upstream of a mixer's input and so on) to an audio file beforehand, and playback reads the file. It is the idea of a video editor's render cache. It behaves as if the whole graph were being processed.
- When anything that affects the output changes (the graph, parameters, the states of plugins and so on), the part concerned is made again. **A stale prerendered output is never used silently.**

#### The principle: prerendering does not change the result

- Playback with prerendered outputs and playback without them must give **the same output bit for bit** (within the guarantee of §6.2). Prerendering is an optimization; it does not change the meaning of the graph (principle 1).
- This needs two premises, in addition to §6.2:
  - **Independence of block length:** rendering in the background is efficient with a block length other than playback's. If the output of a node depended on the block length, the prerendered result would not match the computation of playback.
  - **The result computed continuously is the right one:** when the playback position moves, the internal state of each node is usually cleared before computing again (the reset of docs/NODES.md §1.1). The tails of reverbs and the like then sound different from a computation continuous from the start of the song. A prerendered output holds the result computed continuously from the start, so its tails are right even where playback starts in the middle. **As in export, the result computed continuously from the start is the right one.** The user interface shows that the sound just after the playback position moves, where there is no prerendered output, is an approximation.
- Tests check that the output with prerendering matches the output without it (the differential tests of §13.4).
- **Parts that contain third-party plugins** are outside the guarantee of §6.2, so their prerendered output and the computation in real time may not match. A plugin's output can change at every computation in the first place, and a prerendered output is one realization of it.

#### Keys and invalidation

- A prerendered output has, for each output port, **the hash (SHA-256, §11.5) of everything that decides the output as its key**, and is not used unless the key matches. The key includes:
  - the structure of the part (the nodes and edges of the expanded subgraph) and the values of all its parameters (the whole space of settings, principle 5);
  - its inputs: the outputs upstream (the key of the upstream where it is prerendered, otherwise, recursively, the key of the upstream part), the contents of the lanes of the timeline over the range concerned, and the hashes of the audio media;
  - the sample rate and the tempo map of the project;
  - the identifiers, versions and states (below) of the plugins;
  - the build of MUTOS and the level of the instruction set (the guarantee of §6.2 depends on them).
- **Invalidation by range of time:** an edit on the timeline does not change the output before the time of the edit, so only what follows the time of the edit is invalidated.
  - Processing with internal state can carry a change at one time into everything after it (a delay with feedback, self-oscillation, the state of a compressor and so on). The length of a tail (docs/NODES.md §1.1) is the time from silence at the input to silence at the output, not the reach of a change. By default, everything from the time of the edit to the end of the project is invalidated.
  - Where the output made again matches the old prerendered output bit for bit over a certain length, and the internal states of MUTOS's own nodes match too, the old output may be used from there on. This does not apply to parts that contain plugins, whose internal states cannot be compared.
- **Detecting changes of a plugin's state:** changes of parameters arrive as events, but the internal state of a plugin (samples loaded through its GUI, settings not exposed as parameters) may be invisible.
  - Notifications of a changed state, such as CLAP's `clap_host_state.mark_dirty` and VST3's `IComponentHandler2::setDirty`, invalidate.
  - Operations made while a plugin's GUI is open are taken as possibly changing its state, even without a notification. When the GUI is closed, the state is saved (`getState` and the like) and hashed, and a hash different from before invalidates.
- What depends on input in real time (device inputs, external MIDI devices) cannot be rendered deterministically, so it is not prerendered. An analysis of the graph finds it automatically, and the user interface shows it.

#### Rendering

- Worker threads in the background render, giving priority to what lies ahead of the playback position, without hindering the audio thread (§5). The priority of the threads and the share of the CPU that rendering may use are settings.
- **Resuming in the middle:** rendering again from an invalidated time needs the internal states at that time.
  - MUTOS's own nodes save **snapshots** of their internal states (docs/NODES.md §1.1) at regular intervals, from which rendering resumes. Being deterministic, the continuation matches bit for bit.
  - What a plugin saves as its state is its parameters, not the internal state of its DSP. Parts that contain plugins are rendered again from the start by default. Instead, resuming after a computation of a given length beforehand (pre-roll) can be chosen (principle 5); the seam is then shown not to match.
- **Second instances of plugins:** the instance of a plugin used for playback cannot render in the background at the same time. Rendering uses another instance with a copy of the state (in the offline mode of processing: CLAP's render extension, VST3's `kOffline`). Plugins that load large sample libraries can use twice the memory, so whether to use a second instance is a setting for each plugin.

#### Switching during playback

- Ranges that have a valid prerendered output are read from the files (with the reading ahead of §5.1). Meanwhile, the nodes of the part are not computed.
- On entering a range without a prerendered output, playback switches to computation in real time. The internal states at the switch are restored from snapshots for MUTOS's own nodes; for plugins, a computation beforehand is made in the background. What happens when it is not ready in time (outputting silence, or clearing the state and computing) is a setting.
- **Delay compensation does not change with prerendering.** A prerendered output is saved with the delay of its part (§3.5) removed, aligned with the timeline. Playback delays it by just the delay that the computation in real time would have. Prerendered outputs become invalid at every edit and valid again when made again; were delay compensation to change with them, the delay would change during playback, making the sound jump and the latency of monitoring waver (the premise of §3.5 is kept).
  - **Only frozen parts can lower the delay.** Parts that the user explicitly freezes (bundled into the project, below) can be taken as having a delay of 0, and delay compensation computed again. Freezing and unfreezing are edits of the graph (§3.6), which compile the schedule again. Freezing a part that contains a limiter with lookahead or a linear-phase EQ lowers the delay of the whole (the latency of monitoring). Delay compensation only aligns the paths, so the sum is the same.

#### Storage and size

- Prerendered outputs are saved as BW64 (§11.6) of f64: matching bit for bit needs f64.
  - Sizes: 768 kB a second at 48 kHz in stereo, about 2.8 GB an hour. 200 stereo outputs at 96 kHz are read at about 300 MB a second.
  - The environment assumed is an NVMe SSD, which reads several GB a second, so the amounts above set no limit. SATA SSDs (about 500 MB/s) and hard disks may fall short, so the bandwidth of reading is measured, and the user interface shows where it falls short.
  - The costs that remain are space and the amount written to the SSD (its endurance). Every edit rewrites from the time of the edit to the end, so the writes are heavy while editing goes on. Rendering again starts only after edits have stopped for a given time (the time is a setting, principle 5).
- By default, prerendered outputs are a **disposable cache**, kept in a folder of caches outside the project and not in the manifest (§11.2). The limit of its size and the method of eviction (the least recently used first and so on) are settings.
- **Bundling into the project (freezing):** where the user chooses, prerendered outputs are saved in the project as audio that MUTOS makes (§11.6). The part can then be played even in environments that lack the plugins.
  - Where the plugins are missing and the upstream or the parameters of the part are edited, it cannot be made again. The old output is never used silently: MUTOS shows that it is stale, and the user chooses whether to use it (principle 5).

#### Choosing what to prerender

- Both an explicit choice by the user and an automatic choice exist. The automatic choice picks parts by the weight of their computation (the measured processing time of each node) and the frequency of their edits.

## 6. Accuracy and determinism

Verification is divided into two layers.

### 6.1 Kernels: verified by accuracy

- What a kernel (each computation, such as a sum, a filter or a resampler) promises is an **accuracy**, not an order of operations.
- Tests compare it with a reference of at least double precision, within a tolerance derived from an analysis of rounding errors.
- The division into SIMD lanes and the orders of operations that differ between levels of instruction set may change the last bits between builds and between levels.
- MUTOS has no setting that confines the kernels to their portable references to give the same bits on every processor with FMA (as Keptone's `engine.kernels = portable` does), nor the constraints that such a setting needs (elementary functions of the project's own in place of libm, `f64::min` and `f64::max` forbidden). The keys of prerendering (§5.2) include the level of the instruction set.

### 6.2 The graph: independent of timing

- The guarantee is that **the same build, the same level of instruction set and the same project give the same output, whatever the timing of the threads**. Identical bits across machines are not required.
  - Where outputs are promised to be the same bits, a NaN is promised only to be NaN. Rust leaves unspecified the sign and the payload of a NaN that an operation produces (Rust RFC 3514), and a compiler may take the operands of an addition in either order, so that two paths of code, such as the body of a vectorized loop and its remainder, can give different NaNs from the same numbers. By default, non-finite values are set back to 0 just before file outputs and device outputs (§13.3), so the files exported with the default settings are the same bits.
- **The sum of each mixer is taken over a binary tree of fixed shape, not in the order in which threads finish.** The partial sums are scheduled as nodes of the graph, and any thread can compute one as soon as both of its children are ready.
  - The parallelism is the same as summing in the order of completion, and the bound of the error falls from the $`O(N \varepsilon)`$ of sequential addition to $`O(\varepsilon\,\log\,N)`$.
  - Why not the order of completion: there is no atomic addition of f64, so it would need a lock or a CAS, and the cache line of the bus would move between cores N times. What it would save (the additions left after the last input) is about 0.1 % of a block's period.
- The guarantee makes these checks possible:
  - Exporting one project twice is checked to give the same hash (projects that fuzzing generates included).
  - A fault that depends on the timing of threads (NaN, a crash), once fuzzing finds it, can always be reproduced.
- Third-party plugins may use random numbers and time internally, so they are outside the guarantee.
- **Independence of block length:** the output of MUTOS's own nodes must not depend on the host's block length (the period of the device, the unit of export), so that prerendering (§5.2) and export give the same result when computed with block lengths other than playback's.
  - A node that processes in units of a fixed length internally (partitioned convolution by FFT, an STFT and so on) holds that length apart from the host's block length, as a setting of its own. An internal buffer absorbs the difference from the host's blocks, and it is reported as delay.
  - The times at which parameters are smoothed and coefficients computed again are decided by positions in samples too, not by the boundaries of blocks.
  - Tests export one project with different block lengths and check that the hashes match.
- **The result computed continuously is the right one:** "the same output" means the output computed continuously from the start of the song. The output computed with internal states cleared, just after the playback position moves, is an approximation of it (§5.2).

## 7. Languages and rules of implementation

- Most of MUTOS is written in **Safe Rust**.
- Languages other than Rust are used only for the parts of dependencies that need them:
  - C# (.NET 11): the frontend for Windows (WinUI).
  - Swift: the frontend for macOS (SwiftUI), and the host of AUv3.
  - C++26: the frontend for Linux (Qt) alone.
  - C23: the checks of the plugins' ABI layouts (below) alone.
  - **As little C23 and C++26 as possible.** The plugin hosts are written in Rust:
    - **CLAP:** the ABI of CLAP (its structures and tables of functions) is declared by hand in Rust, with `#[repr(C)]` and `extern "C"`.
    - **VST3:** the tables of the interfaces are declared by hand in Rust, after Steinberg's [VST 3 C API](https://github.com/steinbergmedia/vst3_c_api). The interfaces of the host's side (`IHostApplication`, `IComponentHandler`, `IPlugFrame`, `IRunLoop`, `IBStream`, `IParameterChanges` and so on) are implemented in Rust. The VST 3 SDK is under the MIT license from 3.8.
    - **AUv2:** the C API of AudioToolbox is declared by hand in Rust (as the operating systems' functions are, §9).
    - **AUv3:** only Swift can handle it, so it is written in Swift.
    - **Layout checks:** so that the declarations by hand cannot drift from the real headers, a small program in C23 checks with `static_assert`, against the headers of CLAP and of the VST 3 C API, the size and alignment of each structure and the offset of each member. The expected values come from a table generated from the Rust definitions (as Keptone's `tests/layout/` does).
  - Swift's compiler comes with Xcode and is not upstream LLVM: the frontend for macOS alone is the exception to "LLVM's toolchain on every system" (§9).
- **Assembly** follows the policy of Keptone, as §7.2 sets out:
  - **Kernels** are written as **naked functions** (`#[unsafe(naked)]` and `naked_asm!`, stable since Rust 1.88), in one Rust file for each architecture and level of instruction set (`mutos-kernels/src/x86_64/avx2.rs`, `aarch64/neon.rs` and so on).
  - **`asm!` in ordinary functions** is used only for small things that the compiler cannot express (reading the time-stamp counter in benchmarks, for instance). It is not used to change the floating-point environment (§5).
  - **No intrinsics (`core::arch`).** The portable forms leave optimization to the compiler, and the hand-written forms show exactly the instructions that they execute.
  - The parts in C, C++, C# and Swift (the frontends, the layout checks, the host of AUv3) hold no assembly.
  - **`.S` files** are allowed only where a naked function cannot do (none so far). They would then follow kiral's build.rs.
  - Each kernel first has a portable form in Rust (its reference). A form in assembly is added only with **a measurement showing the portable form slower**, made with `mutos-tools bench` in the dist profile (§9), and is tested against the reference at each level of instruction set.
  - Assembly pays most in resampling, the FFT and partitioned convolution, and the filters of oversampling. Sums and gains are bound by memory, and the compiler's automatic vectorization usually suffices for them.
- **Unsafe code:** a call of assembly or of an operating system's function is one operation in one unsafe block, with a comment that says why it is sound. Crates that need no unsafe code forbid it at their roots.
- **Lints:** those of kiral (`missing_docs`, `clippy::pedantic`, `undocumented_unsafe_blocks`, `multiple_unsafe_ops_per_block`, `as_conversions` and others denied).

### 7.1 Assembly for AArch64

- Assembly for AArch64 is shared among Windows, Linux and macOS where it can be. Optimizations particular to Apple silicon are kept in files of their own, chosen by a branch at run time.
- Files are divided by **features of the instruction set**, not by system or product (`neon`, `dotprod`, `i8mm`, `sme` and so on). SME, for instance, is a standard extension of Arm, not Apple's own, so the same file will serve as it is once AArch64 machines with Windows or Linux support it.
- **Apple's undocumented AMX instructions are not used.** The hardware for matrix operations is reached through these official paths:
  - **SME:** Arm's standard extension, available from M4 on, written as files of their own for each feature (`sme.rs` and so on) in `mutos-kernels/src/aarch64/`.
  - **Accelerate (vDSP, BLAS):** it uses AMX internally on M1 to M3 and SME from M4 on, and is linked dynamically as a library of macOS. Which of the two a kernel uses is decided by measuring each kernel, and tested against the portable form.
  - Why not AMX: its specification is undocumented, with no official means of detecting it; M4 and later replace it with SME; and outer products pay only for processing shaped like matrices (the matrices of Ambisonics and the like), leaving little to gain for a DAW's main work (convolution by FFT, polyphase FIR filters, IIR filters).
  - Note: the matrix hardware of SME is shared within each cluster, so more worker threads do not raise its throughput. It also has a start-up latency, which small blocks may not pay back.
- Shared assembly **does not use x18**: the ABIs of Apple and of Windows both reserve it. Apple's ABI also differs from AAPCS64 in details (the packing of arguments on the stack and so on), so kernels are leaf functions that take arguments in registers alone.
- The detection of features at run time differs between systems, so it lives in files of each system in `mutos-sys`: `sysctlbyname("hw.optional.arm.FEAT_*")` on macOS, `getauxval(AT_HWCAP/AT_HWCAP2)` on Linux, `IsProcessorFeaturePresent` on Windows.
- Note: NEON's vectors are 128 bits wide, so they hold only two lanes of f64. The bus of f64 (§3.1) is therefore relatively less favourable on AArch64 than on x86-64 with AVX-512, which the measurements of kernels take into account.

### 7.2 Kernels as naked functions

- kiral and ADLplug-Next put their assembly in `.S` files, covered the differences between ELF, Mach-O and COFF with headers for the preprocessor, and assembled them with Clang. With naked functions, the compiler turns a function into global assembly and emits its symbol, section, visibility and name mangling correctly for each object format. build.rs, an outside `clang`, the steps of `llvm-ar` and `llvm-nm`, and the macros of `common.h` are no longer needed, and the signature and the argument for safety stay in one place, the definition of the function.
- **Calling conventions:** `extern "sysv64"` on every system for x86-64 (as kiral's kernels do), so that one ABI holds on Linux, macOS and Windows and the bodies are shared. `extern "C"` for AArch64, without touching x18 (§7.1).
- **Architectures are divided by files.** `#[cfg(target_arch)]` goes on the declarations of `mod` alone, never inside functions.
- **Allowing instructions:** instructions that the assembler must be told to allow (extensions of AArch64 and the like) are named with `.arch_extension` in the template. Naked functions carry no `#[target_feature]`.
- **Indirect branch tracking:** where builds for x86-64 enable indirect branch tracking (IBT), kernels begin with `endbr64`. The constant that writes it is kept in one place (as kiral's `KIRAL_BRANCH_TARGET` is).
- Notes on writing them, beyond Keptone's policy:
  - `{` and `}` are symbols of formatting in templates, so the masks of AVX-512 (`{k1}{z}`) and the lists of registers of AArch64 (`ld1 {v0.2d, v1.2d}`) are written `{{` and `}}`. Kernels that use no `sym` or `const` operands may instead take `options(raw)` and write them as they are.
  - Labels are numeric local labels alone (`2:` with `2b` and `2f`). The syntax of named local labels differs between object formats (`.L` in ELF, `L` in Mach-O). In the Intel syntax of x86 (Rust's default), labels made only of `0` and `1` can be read as binary immediates, so they are not used (rustc's lint `binary_asm_labels` refuses them).
  - The body of a function holds no constant data (`.rodata` and the like): the directives of sections and the ways of computing addresses (`:lo12:` for ELF on AArch64 against `@PAGEOFF` for Mach-O, and so on) differ between object formats. Tables of coefficients and the like are passed as pointer arguments.
- **What a kernel gives back:** in the unit tests every kernel runs through a wrapper that puts known numbers into the registers that its calling convention keeps, and panics where one has changed (`run_checked.rs` of x86-64 and of AArch64). Whether the compiler keeps a number in such a register differs from one caller to another, so that the results need not tell of a kernel that changes one.
- **Selection at run time:** naked functions can be taken as ordinary function pointers, so those chosen by the detection of features at start-up (§7.1) are put into a table.

### 7.3 Baseline instruction sets

- **x86-64:** the builds are for **x86-64-v3** (AVX2, FMA, BMI1, BMI2, F16C, LZCNT and MOVBE), as in Keptone and ADLplug-Next. With FMA in hardware, `f64::mul_add` is one instruction in the portable forms, which makes them fast. Every x86-64 machine that runs a DAW in 2026 has it.
  - A build for x86-64-v4 (AVX-512, using the whole 512 bits) is made as well. The build for x86-64-v3 also uses the forms for AVX-512, chosen at run time, where the processor has AVX-512.
  - **Vectors of 512 bits are used:** LLVM prefers vectors of 256 bits by default for x86-64-v4 and for Intel's processors, even where AVX-512 is enabled (its `prefer-256-bit` tuning). Every build for x86-64 **sets** `-C target-feature=-prefer-256-bit`, which turns that tuning off and lets vectors of 512 bits be used (`.cargo/config.toml`). Code for which AVX-512 is not enabled is unaffected. rustc warns that it does not know the feature, which is expected (rust-lang/rust#162235).
  - **The portable forms take no gathers and scatters:** where AVX-512 is enabled, LLVM makes gathers and scatters of loops over numbers that do not lie side by side. How fast these are differs greatly from one processor to the next, and on some, such as Intel's Ice Lake with the microcode against Gather Data Sampling, they are slower than single loads and stores. Every build for x86-64 therefore sets `+prefer-no-gather` and `+prefer-no-scatter` as well, the tunings of LLVM that Clang's `-mno-gather` and `-mno-scatter` set. A form that takes them is written in assembly, for the processors that a measurement shows to gain by them, and chosen at run time (§7.1). `ci/targets.sh` checks that in the build for x86-64-v4 the portable forms take vectors of 512 bits and neither gathers nor scatters.
- **AArch64:** the baseline is NEON (with FMA). Features above it (dotprod, i8mm, SME and so on) are chosen at run time (§7.1).
- **Levels:** a plan is made for one level of instruction set, `portable`, `neon`, `avx2`, `avx2-zen3` or, for AVX-512, one of `avx512`, `avx512-intel`, `avx512-halves` and `avx512vl`, the most preferred that the processor has unless told otherwise, and holds its coefficients laid out for the kernels of that level. What lays them out and calls the kernels is the same for every architecture (`mutos-kernels/src/arch/`), and the files of each hold the naked functions. `mutos-tools bench --level all` times the levels beside one another in one run, and a workflow started by hand (`.github/workflows/measure.yml`) does so on the processors of GitHub's runners. The same workflow times loops in assembler given to it (`ci/loops.rs`), so that the instructions and the forms that a kernel could take are compared on these processors before one is written.
  - **How AVX-512 serves depends on the kind of processor.** It was measured on five, all in servers: Ice Lake, Emerald Rapids, Granite Rapids, Zen 4 and Zen 5; the others go with the one that is nearest to them by its units. Where a processor has units enough of 512 bits, as AMD's Zen 5 has in desktops, in servers and in Strix Halo, and Intel's processors from Sapphire Rapids on, vectors of 512 bits serve wherever the data fill one (`avx512`): the windowed halfbands take about 0.6 of the time that they take with AVX2. Intel's among them take shuffles of 512 bits at one port alone, where Zen 5 has two units for them, and additions at the same two ports as products, where AMD's have units of their own for additions. The first stage of the Fourier transform, half of whose instructions are shuffles, there takes the pairs of a real transform's input apart by masked reads that begin a number on rather than by shuffles, its sums by additions alone, as fused steps with a factor of 1 gain nothing there, and the last exchange of its outputs by writing the halves of its vectors apart, the upper ones by `vextractf64x4`, which takes the units for stores alone there (`avx512-intel`): a loop of it takes from 0.98 to 1.02 cycles a number on Emerald Rapids and Granite Rapids, where shuffles took from 1.31 to 1.39, and real transforms of 256 to 1000 numbers take from 0.89 to 0.96 of the time that they take at `avx512`; on Zen 5 the loop takes 0.85 cycles, against 0.61 by shuffles. Of two arrays, a loop that writes the halves apart took from 0.73 to 0.78 cycles, where that of `avx512` takes from 0.84 to 0.87, but made complex transforms of 64 and 1024 numbers take from 1.02 to 1.07 times as long, where the next stage reads back blocks soon after they are written, which a read of 512 bits cannot take from two writes of 256 bits on their way to the cache; `avx512-intel` takes the stage of `avx512` there. Where a processor runs such a vector in two halves, as Zen 4 does, and Zen 5 in Strix Point and the like, the recursive filters take vectors of 256 bits as far as the registers go, and the windowed halfbands and the later stages of the Fourier transform, which do little but multiply and add, still those of 512, with half as many instructions (`avx512-halves`). The first stage of the Fourier transform takes them too from 2048 numbers on, where its inputs and outputs no longer fit in the first cache together: on Zen 4, complex transforms of 4096 to 65536 numbers then took 0.95 to 0.98 of the time, while shorter ones took up to 1.10 times as long. So do the real transform's steps around the complex one, though they exchange numbers across whole vectors: the inverse of 1024 real numbers took 0.71 of the time that it took with the last of them in the portable form. Intel's processors before Sapphire Rapids take vectors of 256 bits alone, with the 32 registers that AVX-512 has for these as well (`avx512vl`). In servers, their clock falls while they work on 512 bits, by a fifth on Ice Lake, and all that runs beside falls with it: a resampler of two stages, of which the longer one took vectors of 512 bits and three quarters of its time with AVX2, took as long as with AVX2 in all. In clients, they have one unit for 512 bits, where there are two for 256. The clock comes back only some time after the last vector of 512 bits, about 2 ms on Intel's processors for servers ([Gottschlag and Bellosa 2019](https://arxiv.org/abs/1901.04982)), so that `mutos-tools bench` runs the parts of each level together, after scalar work for longer than that (10 ms by default): on Ice Lake, the real transforms of 44100 numbers, forward and inverse, whose code is the same at `avx2` and at `avx512vl`, took 1.08 and 1.07 times as long at the latter, which ran right after the same transforms at `avx512`, while the complex transform of 44100 numbers, which takes no vectors of 512 bits at any level, took as long at both. One of its parts runs a filter, an oversampling and a convolution in turn at each level, as one thread of a graph of nodes runs them, so that what one part gains by vectors of 512 bits and what the others lose by the clock show together. On Ice Lake, in blocks of 512 samples, the chain took 1.06 times as long at `avx512` as at `avx2`, and 0.98 at `avx512vl`, though the windowed halfbands by themselves took 0.79 at `avx512` and two signals through eight sections 0.82: vectors of 512 bits pay there only for work that fills most of a thread's time. The stages of the Fourier transform in 32 registers take from 0.95 to 0.97 of the time that those of AVX2 take on Ice Lake, timed so.
  - Most processors read no more vectors in a cycle than they multiply, so that a kernel that reads a number for each multiplication, and others besides, waits for its reading. AVX-512 has 32 registers, whatever the length of the vectors, in which most of the coefficients of several signals side by side stay; and the windowed halfbands read each input once for two vectors (ALGORITHMS §2.1).
  - **Zen 3 takes AVX2 its own way.** The first stage of the Fourier transform makes a part of its sums fused steps with a factor of 1, which move them from the units of additions, where the shuffles across the halves of a vector go on Intel's processors and on Zen 4, to those of products: a loop of the stage takes from 1.02 to 1.15 cycles a number on Zen 4 and on Intel's processors for servers, where it took from 1.16 to 1.25 with additions. On AMD's Zen 3 those shuffles take the units of products themselves, and the fused steps made the loop take 1.23 cycles, where additions take 1.12, so that Zen 3 takes its sums by additions (`avx2-zen3`).
  - AMD's processors tell the width of their units by CPUID (leaf 0x8000001A, the bits FP256 and FP512), and Intel's before Sapphire Rapids are told by their models, a list that will not grow, as Zen 3 is by its family and models: what a processor can do tells them less well, as virtual machines hide some of it. The choice goes by the kind of the processor and never by timing it, and since the kernels of a part take the same operations in the same order at all levels of AVX2 and AVX-512, it changes no result.
- Rust does not contract floating-point operations (into FMAs) by itself. FMAs in Rust code come from explicit `mul_add` and from the kernels in assembly.
- At each level of the baseline instruction sets, the kernels are checked against their references. Levels that no runner has (AVX-512 and so on) are tested under Intel SDE (as Keptone's `ci/emulated.sh` does).

## 8. Operating systems

- MUTOS supports the following:
  - Windows 11 24H2 and later (x86-64 and AArch64)
  - macOS 27 and later (**AArch64 alone**): macOS 27 runs on every Mac with Apple silicon
  - Linux (x86-64 and AArch64): Ubuntu 26.04 and later, the latest Fedora, openSUSE Tumbleweed, and Arch Linux and its derivatives (§8.3).
  - RHEL and its family, such as AlmaLinux, have too old a libstdc++, and are not supported for now.
- Code that depends on an operating system is **separated by source file**. Code for another system must not stray into the same file: `#[cfg]` goes on the declarations of modules alone, never inside functions.
- Audio I/O uses each system's native API: WASAPI on Windows (ASIO optional), Core Audio on macOS, and PipeWire and ALSA on Linux. §8.2 sets how output is made.

### 8.1 Frontends and design guidelines

- On each system, the most modern technology, the one most at home in the system, is used, and the design **fully** follows the system's official guidelines.

| System | UI technology | Design guidelines |
|---|---|---|
| Windows | WinUI (Windows App SDK) | Fluent 2 |
| macOS | SwiftUI (with Liquid Glass) | Apple Human Interface Guidelines |
| Linux | Qt | KDE Human Interface Guidelines |

- What "fully" asks of the implementation:
  - **Liquid Glass is used for the navigation layer alone (toolbars, sidebars, inspectors, floating controls), never for content (the canvases of the timeline and the graph).** The HIG makes Glass the material of the layers that float above content.
  - **Accessibility:** the timeline and the graph are drawn by MUTOS itself, so they lack the accessibility information that standard controls provide by themselves. Rust generates an **accessibility tree** (nodes, ports, edges, lanes, clips) beside the display list, and each system maps it to NSAccessibility, UI Automation or Qt's QAccessible (AT-SPI). Every operation on the graph (selecting nodes, connecting ports, moving) can be made with the keyboard alone.
  - MUTOS follows the system's settings (dark and light, high contrast, "reduce transparency" and "reduce motion", the accent colour, the text size), and the colours of the canvases are taken from them.
- SwiftUI and MUTOS's own drawing divide the work: SwiftUI takes the frame of the window and the navigation layer, and the canvases are views drawn with Metal, embedded in SwiftUI (`NSViewRepresentable` and the like). SwiftUI's `Canvas` does not suit drawing thousands of elements every frame.
- So as not to triple the work of the user interface, the canvases of the timeline and the graph are divided as follows:
  - Rust (code shared by every system): layout, hit testing, and the generation of the display list and the accessibility tree. These are fuzzed.
  - Each system: the rasterization of primitives, the rendering of text (DirectWrite, Core Text, Qt), and the mapping to the accessibility API.
- Linux uses QtWidgets, with no style hard-coded. On Plasma, Qt's platform theme plugin applies the style chosen in the system (usually Breeze), the colour scheme, the fonts, the icons and the file dialogs by itself.
- Part of KDE Frameworks (KF6) is used. The platform theme alone makes the appearance follow the guidelines, but KDE's HIG asks for consistent behaviour too, and the features below would otherwise have to be implemented again. Kirigami is not used. On Plasma, KF6 is linked dynamically as a library of the system.
  - The modules used:
    - KXmlGui and KStandardActions: standard actions and standard shortcuts, and the screens that configure toolbars and shortcuts.
    - KColorScheme: colours with meanings such as "positive", "negative" and "neutral", roles that QPalette lacks. As the canvases are drawn by MUTOS itself, they are needed to match Breeze's colours.
    - KConfig, KI18n and KCrash: where and in what format settings are saved, translation, and crash reports (DrKonqi).
- On Linux, **Wayland alone** is supported. The DAW itself does not run on X11. §10.5 covers the GUIs of plugins.

### 8.2 Output to audio devices

#### The premise: no path delivers f64 to a device as it is

- PipeWire's graph always processes in 32-bit floating point (f32). A node given a format of f64 holds it as its internal format; f32 flows in the graph.
- But **most audio devices do not accept f64** in the first place. DACs and audio interfaces mostly accept integer PCM (16, 24 and 32 bits). Carrying f64 to a device bit for bit therefore cannot be a goal, whatever path is chosen.
- The goal is that **the final integer samples that MUTOS makes reach the device as they are, bit for bit**. The quantization from f64 to the device's integer format (with dither where wanted, §2.2) is made inside MUTOS, as the user sets. The system's audio stack is not left to quantize or convert.

#### What reaches the device bit for bit through f32

- The significand of f32 has 24 bits (with the hidden bit), so **integers of up to 24 bits are exact in f32**. Integer samples of 24 bits or fewer reach the device bit for bit through f32, as long as the volume is at 100 %, nothing is mixed with other streams, and nothing is resampled.
- **32-bit integers are not exact in f32** (the lowest 8 bits are lost). Delivering them bit for bit needs a path that does not pass through f32.
- The same holds for the shared mode of WASAPI on Windows and for Core Audio on macOS: every shared path mixes in floating point.

#### Two modes

- On each system, two modes can be chosen (principle 5):
  - **Shared mode (the default):** PipeWire on Linux, the shared mode of WASAPI on Windows, Core Audio on macOS. Other applications can play sound at the same time. MUTOS converts f64 to f32 itself (with an explicit method of rounding) and hands f32 to the system. For device formats of up to 24 bits, the samples arrive bit for bit under the conditions above.
  - **Exclusive mode:** on Linux, ALSA's `hw` device opened directly; on Windows, the exclusive mode of WASAPI, or ASIO. Other applications can no longer use the device. The device's integer formats, 32-bit integers included, arrive bit for bit, and the device's period (its latency) can be set directly.
- **Exclusive mode on Linux:** while PipeWire holds a device open, its ALSA `hw` device cannot be opened. As JACK does, MUTOS asks PipeWire to release the device through D-Bus's mechanism of device reservation (`org.freedesktop.ReserveDevice1`), and returns it when MUTOS quits or the mode is switched back. Only the process of the DAW itself uses D-Bus (the processes of plugins cannot reach D-Bus, §10.2).
  - libasound is linked dynamically as a library of the system, and its functions are declared by hand (§9).
  - In exclusive mode too, the real-time priority of the audio thread is obtained by the steps of §8.3 (`sched_setscheduler`, otherwise rtkit).
- The results of the negotiation with the device (format, rate, period) are always shown to the user. Where a condition keeps samples from arriving bit for bit (the system's volume not at 100 %, a different rate, a format that f32 cannot represent), MUTOS detects it and shows it.

### 8.3 Linux distributions

- **The minimum versions are those of Ubuntu 26.04.** MUTOS links dynamically with the system's libraries (glibc, libstdc++, Qt, KF6, libasound and so on), so it supports the versions that Ubuntu 26.04 has and later (libstdc++ 16, Qt 6.10 and later, and so on). The latest Fedora, openSUSE Tumbleweed and Arch Linux have newer versions.
  - The binary is built once, on Ubuntu 26.04 (§9), and used on the other distributions too: newer glibc and libstdc++ can run binaries built with older versions.
  - **The private APIs of Qt (`QtGui/private` and so on) are not used.** Qt keeps backward compatibility of its public API within a major version, but not of its private APIs. Distributions move to new versions of Qt at different times, so private APIs would break somewhere.
  - Derivative distributions may have kernels and packages of their own. What is guaranteed is support for "what meets the minimum versions and the premises below", not a list of names.
- **The premises of isolation (§10.2):** the policy of depending on neither AppArmor nor SELinux (§10.2) matters here too. openSUSE Tumbleweed made SELinux the default of new installations in February 2025, Fedora uses SELinux, and Ubuntu AppArmor.
  - Landlock is enabled by default in the kernels of Ubuntu, Fedora, openSUSE and Arch Linux. Where the kernel of a derivative distribution disables it, MUTOS shows that the isolation is weakened, as §10.2 says.
  - Of the distributions examined, only Ubuntu (through AppArmor) restricts unprivileged user namespaces. Elsewhere the layer of namespaces is likely usable too, but the design that holds without it does not change.
- **Audio:** Fedora and openSUSE Tumbleweed use PipeWire by default. Arch Linux leaves the choice to the user, so PipeWire may be absent. Without PipeWire, shared mode cannot be used, only exclusive mode (ALSA's `hw`, §8.2), and the user interface shows this.
- **Real-time priority:** first `sched_setscheduler` directly (it succeeds where `RLIMIT_RTPRIO` allows it, as for the group of Arch Linux's `realtime-privileges`), then rtkit where that fails (§5). Where neither works, MUTOS shows that it obtained no priority.

## 9. Toolchain, dependencies and CI

- Rust and LLVM/Clang are used at their latest versions, which the CI fetches. C and C++ (the Qt frontend and the layout checks) are compiled with LLVM's toolchain on every system, and LLD is the linker (Swift is the exception of §7).
  - "The latest" means **the latest version, pinned, and moved up regularly**. Fetching the latest at every run would make builds unreproducible and bisecting impossible. `ci/setup.sh` (after kiral's) pins the versions and checks what it fetches by SHA-256 and by the fingerprints of signing keys.
- **Panics abort** in the release builds (`panic = "abort"`). A panic means a broken invariant, and unwinding would carry on from it, perhaps as far as saving a project in that state; aborting leaves the project as it was last saved atomically (§11.5), and lets the system's crash reporter take the backtrace where the panic happened. On the audio thread a panic could not be caught in any case, as panicking allocates its payload (§5), and a panic that leaves an `extern "C"` function aborts whatever the setting. The processes that host plugins are restarted by the DAW when they crash (§10.1). The tests still unwind, as their harness needs.
- **The distributed builds take the dist profile:** the release profile with fat LTO and one codegen unit, so that the nodes can inline the kernels across crates. LTO changes no result in floating point: Rust neither contracts floating-point operations by itself (§7.3) nor reorders them. The release profile, which the CI tests, leaves LTO out, as LTO would go through every test binary with the standard library, which takes far longer than the tests themselves. The measurements that decide on forms in assembly (§7) are made in the dist profile.
- Dependencies are kept to a minimum for their own sake, but are not forbidden.
  - Every dependency is recorded in `docs/DEPENDENCIES.md`: what it does, what it saves over writing it, its license, and the version or commit that it is pinned to. A dependency is added in the same commit as its record.
  - Crates from crates.io may be used where there is a reason. cargo always runs with `--locked`.
  - Git submodules are pinned to commits.
  - The tools that the build and the CI use (LLVM, a nightly Rust, the REUSE tool and so on) are pinned too, and recorded in the same document.
  - The functions of the operating systems are declared by hand, as in kiral-sys (crates such as `libc`, `windows-sys` and `objc2` are not used).
  - The official SDKs that the frontends of the systems need (the Windows App SDK, KDE Frameworks and so on) are taken as part of the systems.
- Release builds for Linux are always made on runners of Ubuntu 26.04: a build in a newer environment could refer to newer symbols and make a binary that does not start on 26.04.
- That binary is started, and its tests run, in containers of the latest Fedora, openSUSE Tumbleweed and Arch Linux (§8.3). A container runs on the runner's kernel, so differences in the settings of kernels (Landlock enabled, namespaces restricted and so on) cannot be tested in containers; the isolation is tested in a virtual machine of each distribution.
- Every input path (project files, audio media, messages from the processes of plugins, display lists and so on) is fuzzed thoroughly.
- The license is AGPL-3.0-or-later, and the repository follows the REUSE specification (every file has SPDX lines). MUTOS may also be used over a network, where another machine renders a project or serves its editing, and the AGPL asks whoever offers a modified version in that way to offer its users the source of it too (its section 13), where the GPL asks this only of those who convey copies.

## 10. Hosting plugins

- The formats are CLAP, VST3 and AU (on macOS: AUv2 and AUv3). As §7 says, the hosts are written in Rust, apart from that of AUv3.
- **AAX is not hosted.** AAX is the format of Avid's products (Pro Tools and others), and AAX plugins run only inside Avid's products. Needing AAX for Pro Tools is a matter for those who make plugins (Keptone and others), not a format for MUTOS to host.
- Plugins are hosted in **separate processes**, as robustly as possible. Every isolation mechanism that each system offers is used where it can be.

### 10.1 The trust model

- The processes of plugins are **not trusted**. Their messages, the contents of shared memory, and the latencies and parameter information that they report are all inputs to be checked before use, and are fuzzed.
- The DAW does not stop when the process of a plugin crashes. Its nodes output silence, and the user interface shows the failure. The states of plugins are saved regularly, so that they can be restarted and restored.
- Playback in real time has a deadline for responses. A block not returned by its deadline is taken as silence, and a plugin that misses repeatedly is isolated and stopped. The deadline and the number of misses before stopping are settings (principle 5).
- **Offline computation does not fill with silence at a deadline.** Export, prerendering and analysis (docs/NODES.md §3.2) wait for the plugin's response: filling with silence at a deadline would make the result of the same project depend on the load at the time.
  - The limit of waiting that detects a hang is a setting apart from the deadline of real time. Beyond the limit, the computation stops with an error shown to the user. It is never filled silently with silence.

### 10.2 Isolation on each system

- **Linux:**
  - MUTOS depends on neither AppArmor nor SELinux, since distributions have only one or the other. The base of the isolation is **seccomp and Landlock**, with every feature of the kernel usable without privileges layered on as far as possible.
  - **Required layers** (needing neither privileges nor namespaces):
    - `PR_SET_NO_NEW_PRIVS`: the precondition for using seccomp without privileges, which also prevents gaining privileges through setuid and the like.
    - seccomp-bpf: an allowlist that forbids the system calls that plugins do not need, refusing the creation of new processes (clone without `CLONE_THREAD`, execve), ptrace, the creation of sockets of address families not permitted to plugins, binding to UNIX sockets and so on. `io_uring_setup` is refused too, as operations submitted through io_uring pass no check of seccomp. Existing plugins do their I/O with ordinary system calls, not io_uring, so forbidding it costs no speed.
    - **Mediating `connect()` through seccomp's user notification:** every `connect()` to a UNIX socket is notified to the process of the DAW, which decides whether to allow it (§10.8). By default every one is refused, which stops connections to the session's D-Bus, to PipeWire, to the display server and so on. This uses features of kernel 5.14 and later (`SECCOMP_IOCTL_NOTIF_ADDFD` and `SECCOMP_ADDFD_FLAG_SEND`).
    - Landlock: an allowlist that narrows access to the file system. At start-up, the version of Landlock's ABI that the kernel supports is queried, and every usable feature is used: restricting TCP connections and listening (ABI 4), ioctl on devices (ABI 5), abstract UNIX sockets and the reach of signals (ABI 6), the resolution of UNIX sockets named by paths (`LANDLOCK_ACCESS_FS_RESOLVE_UNIX`, added in 2026), UDP (added in 2026) and so on.
      - Note: on kernels without `LANDLOCK_ACCESS_FS_RESOLVE_UNIX` (the kernel that Ubuntu 26.04 ships among them, by the look of it), Landlock cannot stop `connect()` to UNIX sockets. The control of connections to UNIX sockets therefore rests on the mediation through seccomp above, and Landlock is a further defence where it can be used.
    - Where the kernel has Landlock disabled, the user is told plainly that the isolation is weakened. MUTOS does not go on silently.
  - **Layers used where possible:** namespaces (user, mount, pid, ipc, net).
    - Ubuntu lets only the applications that an AppArmor profile permits create unprivileged user namespaces (from 23.10). As MUTOS does not depend on AppArmor, it goes on without namespaces where creating them fails. The isolation is designed to hold with the required layers alone.
  - **Resources and processes:**
    - Shared memory is created with `memfd_create`, and sealed with `F_SEAL_SHRINK`, `F_SEAL_GROW` and `F_SEAL_SEAL`. Unsealed, it could be truncated by the plugin's side, and the DAW reading it would crash with SIGBUS.
    - Child processes are managed through pidfds (`CLONE_PIDFD` of `clone3`, `pidfd_send_signal`), so that reused PIDs cannot be mistaken for them.
    - `PR_SET_PDEATHSIG` ends the processes of plugins when the DAW ends.
    - Child processes keep no file descriptors other than those handed to them (`close_range`).
    - rlimits restrict core dumps and the number of file descriptors.
    - cgroup v2 limits memory (`memory.max`) and the number of processes (`pids.max`), where a delegated subtree exists. The limits are settings for each plugin (principle 5).
  - **Real-time priority:** the processes of plugins cannot reach D-Bus, and seccomp does not let them change priorities either. The DAW therefore gives the priority to the audio threads of plugins: as §8.3 says, the DAW first sets it on the thread with `sched_setscheduler`, and otherwise asks rtkit for it, with the thread's ID.
- **Windows:**
  - AppContainer, or a restricted token of low integrity level.
  - Job objects: limits of memory and CPU, and child processes surely ended when the DAW ends.
  - Process mitigation policies (`SetProcessMitigationPolicy`): forbidding the creation of child processes and so on. Forbidding dynamic code would break plugins that use JIT, so it is not used by default.
- **macOS:**
  - Only the helper application that hosts plugins runs in the App Sandbox.
  - Loading third-party plugins needs library validation disabled (`com.apple.security.cs.disable-library-validation`). This entitlement is given **to the helper alone**; the DAW itself keeps library validation enabled.
  - AUv3 runs in another process (an app extension) by the design of the system itself, and so rests on the system's mechanism.

### 10.3 Isolation against what plugins need

- Many commercial plugins need access to the folders of sample libraries and presets and to license files, and network connections to activate their licenses. Too strict an isolation breaks them.
- By default the isolation is strict, and the user adds permissions plugin by plugin (folders allowed to be read, whether the network is allowed). Permissions are saved for each plugin, not for each project.

### 10.4 Exchanging audio

- Audio and events are exchanged through ring buffers in shared memory.
- Waiting across processes needs the system's mechanisms of synchronization. This is, with the exchange with the APIs of audio devices, the exception to "no system calls on the audio thread" of §5:
  - Linux: futex (which can wait on an address in shared memory).
  - macOS: `os_sync_wait_on_address` (in its variant that supports waiting in shared memory).
  - Windows: `WaitOnAddress` cannot cross processes, so an event object or a semaphore.
- Every block makes a context switch between processes, so the number of processes adds directly to the latency and to the load on the CPU.
- **One process for each plugin binary.** The instances of one product share one process. The latency and the load on the CPU are lower than with a process for each instance, and different products are isolated from each other.
  - Hence when one instance of a binary crashes, the other instances in the same process go down with it. The restoring of §10.1 covers every instance in the process.

### 10.5 The GUIs of plugins

- Plugins run in other processes, so their GUIs cannot always be embedded in the DAW's window.
  - Windows (`SetParent`) and X11 (XEmbed) can embed across processes.
  - **Wayland cannot embed.** CLAP's specification too asks for floating windows on Wayland.
  - On macOS, there is no public API to embed an NSView across processes, AUv3 apart.
- The GUIs of plugins are therefore **floating windows first**. Embedding is an optional feature where the environment allows it.

#### Linux: the DAW on Wayland alone, the GUIs of plugins through XWayland as well

- Almost every existing GUI of a plugin for Linux is X11. JUCE's Linux port is X11 alone, and the existing plugins made with JUCE stay on X11 even if JUCE supports Wayland in the future. VST3 3.8 added a type for Wayland (`kPlatformTypeWaylandSurfaceID`), but few plugins support it yet.
- The DAW itself runs on Wayland alone (§8.1). The GUI of a plugin is shown by the process that hosts it, as an X11 window through XWayland. The GUIs of plugins are floating windows of other processes, so the DAW itself need not speak X11.
- The process that hosts plugins implements the following:
  - X11 parent windows: VST3 has no floating mode and always embeds into a parent window that the host provides (`kPlatformTypeX11EmbedWindowID`), and some CLAP plugins too can only embed on X11. The host's process therefore creates a top-level window on XWayland and passes it as the parent. libxcb is linked dynamically as a library of the system, and its functions are declared by hand.
  - An event loop: VST3's `Linux::IRunLoop`, and CLAP's `posix-fd-support` and `timer-support`, on the main thread of the host's process, independent of the DAW's UI toolkit.
  - Wayland: CLAP's floating windows on Wayland, and VST3 3.8's type for Wayland (`IWaylandHost`).
- The benefit: the DAW is a native Wayland client, so plugins on XWayland can neither snoop on the DAW's windows nor inject input into them. The lack of isolation between X11 clients is confined within XWayland.
- The limitation: an X11 window cannot be made a child (transient) of a Wayland window, so a plugin's window is a top-level window independent of the DAW's, and can be hidden behind it.
- Where there is no XWayland, X11 plugins run without GUIs (audio processing and the operation of parameters still work), and the user is told so.

### 10.6 Bringing the windows of plugins to the front

- The window of a plugin need not always stay on top. It may hide behind the DAW, but an operation in the DAW (a node's "Show GUI" and the like) can **always bring it to the front**.
- Bringing it to the front is done by the process that hosts the plugin, not by the process of the DAW. Every system restricts bringing the windows of other processes to the front at will (the prevention of focus stealing). The DAW therefore obtains a "right to come to the front" on the ground of the user's operation, and passes it to the host's process.
  - **Linux (Wayland):** the DAW obtains an xdg-activation token tied to the user's input event (`requestXdgActivationToken` of KF6's KWindowSystem), and passes the token to the host's process through IPC.
    - A native Wayland window of a plugin comes to the front by passing the token to `xdg_activation_v1.activate`.
    - An X11 window uses the token as the ID of its startup notification (`_NET_STARTUP_ID`), and requests `_NET_ACTIVE_WINDOW`.
  - **Windows:** the DAW grants the right to the host's process with `AllowSetForegroundWindow`, and the host's process calls `SetForegroundWindow`.
  - **macOS:** the DAW yields activation to the helper with `NSApplication.yieldActivation(to:)`, and the helper calls `activate()` (cooperative app activation).

### 10.7 HiDPI

- Plugins are given the scale of their GUIs explicitly: VST3's `IPlugViewContentScaleSupport::setContentScaleFactor`, CLAP's `clap_plugin_gui.set_scale` (X11 and Win32 are APIs of physical pixels, so the host passes the scale). The sizes of parent windows are decided in physical pixels too, multiplied by the scale.
- **X11 plugins on Linux are given the scale that XWayland uses**, not the monitor's scale that the DAW knows on Wayland: XWayland decides the coordinate system of X11 windows. The host's process reads the X server's XSETTINGS (`Xft/DPI`) or the resource `Xft.dpi`, and divides it by 96 to get the scale.
- Plasma's settings: "Legacy applications (X11)" in the display settings has two modes.
  - "Apply scaling themselves": X11 applications render at the physical resolution. Plugins that handle the scale correctly show sharply, and those that do not show small.
  - "Scaled by the system": X11 applications render at 1×, and the compositor enlarges them. The sizes are right, but everything blurs.
  - The setting is for the whole system, and cannot be chosen for each plugin.
- "Apply scaling themselves" is recommended, and MUTOS passes the scale correctly. For plugins that ignore it, the scale can be overridden for each plugin. Many plugins have a zoom setting in their own GUIs, which MUTOS points to as well.
- Native Wayland windows of plugins receive their scale themselves through `wp_fractional_scale_v1`.
- On Windows, the host's process runs with per-monitor DPI awareness (Per-Monitor V2), and passes the scale again when a window moves to another monitor.

### 10.8 Permissions when a GUI opens

- The process of a plugin **is not allowed to connect to the display server until its GUI is opened**.
- The permission is given by **a gatekeeper of connections**, not by opening the process again. Opening it again could change the sound during playback, and would involve every instance in the binary's process (§10.4).

#### The gatekeeper: mediating `connect()` through seccomp's user notification

- The gatekeeper does not relay bytes; it mediates `connect()` itself.
  - Before its isolation begins, the process of a plugin installs its seccomp filter and passes the listener of user notifications (a file descriptor) to the DAW, through an IPC channel made before the isolation.
  - When a plugin calls `connect()` on a UNIX socket, the kernel stops the call and notifies the DAW.
  - The DAW uses the destination's address **only to classify it** (an X11 display, a Wayland display, or something else).
    - If no GUI has been opened, or the destination is not a display server (the session's D-Bus, PipeWire and so on), the DAW returns a refusal (`ECONNREFUSED` or the like).
    - If a GUI has been opened and the destination is a display server, **the DAW itself connects to the real display server**, and installs that socket into the process of the plugin at the same file descriptor number (`SETFD` and `SEND` of `SECCOMP_IOCTL_NOTIF_ADDFD`). To the plugin, `connect()` seems to have succeeded as usual.
  - The point of its safety: the arguments of a notification (the destination's address) lie in the plugin's memory, which can be rewritten while the DAW reads it (TOCTOU). But the DAW never connects to the address that the plugin gave. It connects only to the real display server that it chose itself, so however the address is rewritten, the result is either a refusal or a connection to the display server. After reading, `SECCOMP_IOCTL_NOTIF_ID_VALID` checks that the notification is still valid.
- The advantages over relaying bytes:
  - Nothing is copied for relaying: once connected, the plugin and the display server talk directly.
  - No implementation is needed to relay the passing of file descriptors (MIT-SHM, DRI3, Wayland's shared memory).
  - The gate holds even on kernels whose Landlock lacks `LANDLOCK_ACCESS_FS_RESOLVE_UNIX` (§10.2).
- X11 authentication: plugins may be allowed to read the Xauthority file. Knowing the cookie, they still reach the display server only through the gatekeeper, and only if it allows.

#### No revocation

- After a GUI is closed, the connection to the display server must not be cut. libX11's default error handler makes the process `exit()` when the connection is lost, and JUCE keeps its X connection for the lifetime of the module, after its editors are closed. Cutting the connection would therefore bring down every instance in the process. Plugins that use libwayland-client may abort when the connection is lost too.
- A process that has once opened a GUI may keep its connection to the display server until the process ends. It goes back to a process without the permission only while playback is stopped, or when the project is opened again.
- The risk that remains: after its GUI is closed, a plugin can still snoop on the other X11 applications on XWayland. The DAW itself is a native Wayland client, so its windows are not among them (§10.5).

#### Other permissions that GUIs need

- Besides the connection to the display server, the following permissions are given from the start. None of them is a means of showing a GUI without a connection to the display server.
  - ioctl on GPU render nodes (`/dev/dri/renderD*`), which plugins that draw their GUIs with OpenGL and the like need. Landlock restricts ioctl on devices (§10.2), so it is allowed explicitly.
  - Reading fonts and the settings of fontconfig, icon themes and the like.

#### Plugins that look for the display server when they are initialized

- Some plugins may try to connect to the display server when they are loaded, remember "no display" when refused, and be unable to open their GUIs later.
- For such plugins alone, the GUI is opened by opening them again, in a process allowed to connect to the display server from the start. The procedure of opening again (saving and loading the state, running side by side with a crossfade, sending the held notes again) is used in this case alone. Which plugins need it is recorded, and they are loaded into processes allowed from the start the next time.

## 11. Project files

### 11.1 Two forms with the same contents

- There are two forms of saving:
  - **The folder form:** the contents are individual files in a folder, which users can edit by hand.
  - **The single-file form:** everything in one file.
- The two forms have **exactly the same contents (the files and the format of each file)**, and differ only in how they are wrapped. The single-file form is the folder form put as it is into one container. Converting between them is lossless, and one reader serves both.

### 11.2 The contents

```
project.mutos/
  manifest              the manifest: the version of the format, the hash of each file, the list of media
  graph                 the graph (nodes, ports, edges, static parameter values)
  timeline/
    tempo               the tempo map and metre
    lanes/<lane ID>     a file for each lane
  media/
    sha256-<hex>.<extension>  audio media (named by the hash of their contents; the extension is that of the format told from the contents)
  meta                  metadata (title, author, date of creation and so on)
```

- Each lane has a file of its own: edits by hand and the diffs of version control (git and the like) stay local.
- Nodes and lanes are referred to by **stable IDs**, not by indices into arrays. Referring by index shifts every later reference when one node is deleted (the weakness of Pure Data's `.pd` format).
- Writing is **deterministic**. The order (by ID and so on) is fixed, so that the same contents always give the same bytes, and version control shows no meaningless diffs.
- **The extensions of media:** the extension of a medium is **that of the format told from its contents** (`.wav`, `.flac`, `.mp3` and so on), not that of the original file, since the extension and the contents of a medium may not match.
  - The format is told at import by reading the headers strictly with the decoder of each format; the extension is not used. What cannot be read as any format is not imported (it could not be used, as it cannot be decoded).
  - The name of the original file (with its extension) is recorded in the manifest, for display and export. Where the original extension and the format found differ, the user is told at import.
  - Extensions are for people and outside tools, and MUTOS does not trust them when reading either. It decodes with the format recorded in the manifest, and contents that do not match it are an error (the files of a project are inputs that may have been rewritten, §13.1).
- **The version of the format, and unknown items** (the same policy as Keptone's format of states):
  - The manifest holds the name and the version of the format.
  - Later versions **only add** items, and never change the meaning of existing ones.
  - Unknown items (lines, parameters and items of the manifest added by a newer version) are kept when read, and written back after the known items. What a newer version adds is not lost when it passes through an older MUTOS.
  - Unknown kinds of node are kept with their ports and edges, and shown in the graph as "unknown nodes". Such a node cannot be computed, so it outputs silence, and MUTOS shows that it does.
  - Where a meaning must change, the name of the format or its major version changes, and a conversion from older versions is written. An older MUTOS does not open a project of a major version that it does not know.

### 11.3 The format of the graph

- There are several standard formats that describe graphs, but none suffices for this use:
  - GraphML (XML): the closest, as it can have ports and typed attributes. But it is verbose and hard to edit by hand, and it would need an XML parser of MUTOS's own (a wide attack surface).
  - DOT (Graphviz): it can express ports with the notation `node:port`, and is easy to write by hand. But its attributes have no types, and its syntax is loose.
  - GML, GEXF, the JSON Graph Format: general formats for exchanging graphs, with no means to express the types of ports (channel layouts, value spaces).
  - SPICE netlists, Pure Data's `.pd`, ComfyUI's workflows in JSON: each is a format particular to its tool.
- MUTOS implements **only a line-oriented format of its own**, after netlists. Simplicity comes first: GraphML and DOT are neither read nor written.
  - Line-oriented, one line is one node or one edge, easy to edit by hand, with readable diffs.
  - The grammar is strict, and the parser is fuzzed.
  - If the documents of the future virtual chip (principle 3) take the same format, they can share the parser.

### 11.4 The format of the timeline

- Saving in the Standard MIDI File (SMF) as it is is not recommended:
  - The times of SMF are integer ticks (a resolution per quarter note), which cannot represent rational times (§4).
  - It cannot represent control lanes with value spaces (§3.1). Meta events could extend it, but other tools would not interpret them.
- The timeline has a format of its own.
  - Times are rational numbers, and the contents of events such as notes take the meaning of MIDI 2.0's UMP (Universal MIDI Packet) as it is. The expressiveness of MIDI 2.0, such as velocities of 16 bits and per-note controllers, is kept as it is. SMF and MIDI 2.0's clip files are supported in import and export.

### 11.5 Hashes and robustness

- The hash is SHA-256. Users can check it with standard tools such as `sha256sum`. It is computed fast with the SHA extensions of x86-64 and the cryptographic extension of AArch64, which suits the policy of assembly (§7).
  - Why not SHA-512: SHA-512 computes on 64-bit words, so among implementations without dedicated instructions it is faster than SHA-256 on 64-bit CPUs (by about 1.5 times, as a rough guide). But most of the CPUs targeted have dedicated instructions for SHA-256 (on x86-64, AMD's from Zen and Intel's from Ice Lake and Alder Lake; on AArch64, models with the cryptographic extension, such as Apple silicon), and SHA-256 with dedicated instructions is several times faster than SHA-512 without. Few CPUs have dedicated instructions for SHA-512 yet.
  - On CPUs without dedicated instructions (such as the desktop Intel processors of the 8th to 10th generations, which Windows 11 supports), SHA-256 is slower, but still hashes hundreds of MB a second on one core. Hashes are computed once when media are imported and once when saving, and several files are hashed in parallel, so hashing limits nothing.
- **Media:** the name of a file is the hash of its contents (content addressing). The name itself is the check value, so it need not be recorded apart, and identical media become one by themselves. The file of a medium never changes once written.
  - Media that users import (WAV, FLAC, MP3 and so on) are stored **byte for byte, without encoding them again**. They have the same hash as the original files, which users can check against the files they have, and lossy formats are not degraded by conversion. (An audio track taken out of a container has a hash different from the original file's; the hash of the original file is recorded in the manifest as its provenance.)
  - **Media in lossy formats are stored as their encoded bits too.** Keeping only the decoded PCM would lose the information of the quantization inside the coding (the quantized values of the MDCT's coefficients, their steps, the shapes of windows and so on), and with it decoding that removes the degradation of lossy coding by those intervals (the extension of bit completion, docs/NODES.md §2.6). Decoded results are derived data, which can be made again from the bits.
  - **Where derived data is kept:**
    - The results of heavy optimization (bit completion, decoding by intervals, docs/NODES.md §2.6) **are saved in the project** (as audio that MUTOS makes, §11.6), so that they sound the same when opened on another machine or build. The conditions they were made under (the hash of the original medium, the parameters, the version of MUTOS) are recorded in the manifest as their provenance, and they are made again when the parameters change.
    - What is light and can be made again by MUTOS itself, such as decoding as the standard specifies, is not saved but computed at every reading.
  - **Containers and codings are handled apart.**
    - From containers (MP4, MOV, MKV and so on), the access units of an audio track are taken out **without encoding them again**, and stored with the decoder's configuration (AAC's AudioSpecificConfig and the like) in a simple format of MUTOS's own (a sequence of access units with their lengths). The video as a whole is not stored. Taking a container apart is much simpler than decoding, so the parts needed to take out an audio track are written by MUTOS itself, and fuzzed (§13.1).
    - MUTOS has decoders of its own for the codings (MP3, AAC and so on). For decoding by intervals, the insides of the decoders are divided into stages, which are exposed (docs/NODES.md §2.6).
- **Text files edited by hand (the graph, the timeline, the metadata):** their hashes are recorded in the manifest, but a mismatch is taken **not as damage but as a mark of "edited outside MUTOS"**. Reading is left to the checks of the strict parsers, and a mismatch gives a warning and goes on. The design does not make users fix the hash at every edit by hand.
- **The manifest:** damage to the manifest itself must be detectable, so the manifest ends with its own hash.

#### Atomic writing

- Saving writes the new files first, and then replaces the manifest. Replacing the manifest is **the only point of commitment** (as git writes its objects before updating its references). Even if the power fails midway, the old manifest still points to a consistent state.
  - Media are addressed by content and never change, so new ones are only added.
  - Text files too are written as new versions under other names, which take effect at the same time as the manifest is replaced.
  - The previous manifest is kept, one of it, and the project is restored from it where the manifest is damaged. Files that no manifest refers to any longer are collected later.
- Replacing the manifest takes different steps on each system (in files of each system):
  - Linux: write to a temporary file, `fsync` it, `rename` it, and then `fsync` the **directory**.
  - macOS: `fsync` does not flush the disk's cache, so use **`fcntl(F_FULLFSYNC)`**, then `rename`.
  - Windows: `FlushFileBuffers`, then replace with `MoveFileExW` (`MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH`).

#### History

- MUTOS manages as little as it can by itself. It keeps no history of snapshots at each save: what it keeps is the previous manifest alone, for restoring.
- Users who need version control put a project of the folder form under Git or the like themselves. The deterministic writing of §11.2 and the division of lanes into files serve that too.

### 11.6 The container of the single-file form, and compression

- In the form of one file too, **damage to a part must not lose the whole**.
  - A tar compressed as a whole with zstd (solid compression) makes everything after one damaged byte unreadable, and allows no reading at arbitrary positions.
  - The container is ZIP (with Zstandard, below as its method of compression). Each entry is compressed independently and has its own CRC-32, and when the central directory is damaged, the entries can be recovered by scanning their local headers. ZIP64 is supported too, for large projects.
- The method of compression can be **chosen entry by entry**, within the ZIP container.
- Compression is implemented by MUTOS itself, in Rust, relying on no library of the systems or bundled DLL. Windows has no public API for either Deflate or Zstandard, and with different implementations on different systems, reading and writing one project could differ between systems. Decompression receives damaged and malicious inputs, so it is fuzzed.

#### Encoding and compressing media

- This concerns only the audio that MUTOS makes itself (recordings, exports, freezes). Media that users import are stored byte for byte (§11.5).
- The single-file form is **ZIP with Zstandard (method 93)**.
- Audio that MUTOS makes itself is stored as **uncompressed WAV**, integer and floating point alike. FLAC is not used: implementations differ in their support of 32-bit integer FLAC, and simplicity comes first. Compression is left to the outer Zstandard of the single-file form.
  - The WAV files follow **BW64 (ITU-R BS.2088)**. BW64 is the successor of RF64 (EBU Tech 3306), and the EBU itself recommends BW64 in place of RF64.
    - Files with more than two channels, with more than 16 bits, or of floating point are written with `WAVE_FORMAT_EXTENSIBLE`.
    - Files of less than 4 GiB are written with the classic RIFF/WAVE header, for compatibility, and only files of 4 GiB or more with BW64's identifier and `ds64` chunk. The policy puts the number of tools that can read them first.
    - The channel mask of WAV can represent only loudspeakers at fixed positions (front left, rear right and so on), and not loudspeakers at arbitrary positions, Ambisonics or objects. Audio in such layouts (§2.4) gets the metadata of ADM (Audio Definition Model, ITU-R BS.2076) written into BW64's `chna` and `axml` chunks, so that the layout is conveyed when other tools open the media of the folder form.
    - But MUTOS itself reads channel layouts **from the manifest**, and does not interpret the `axml` of the files that it wrote: writing ADM's XML needs only generating it, but reading it would need an XML parser.
  - The ADM metadata of BW64 media that users import is read **once, at import**. What is read is recorded in the manifest, and read from the manifest afterwards. The file of the medium itself is stored byte for byte (§11.5).
    - MUTOS has a strict XML parser of its own, which accepts only the parts of ADM that it needs, and fuzzes it.
    - Hence the XML parser runs only when users import media themselves. Opening a project received from someone else never runs it, which confines the attack surface to the operation of importing.
    - Where the manifest and a file's `axml` disagree, **the manifest is right**. But where the layout recorded in the manifest does not match the number of channels of the file, it is an error of reading.
  - Where the position of an ADM object changes in time (positions with times, in `audioBlockFormat`), it is data indexed by the position in the song. Following principle 2, it is turned at import into **a control lane of the timeline** (in the space of positions in three dimensions, §3.1), not kept as metadata inside the medium.
    - That lane is **attached to the clip and recorded in the clip's seconds** (§4.1). ADM's times are seconds from the start of the medium, so they are copied as they are. Recorded in beats, the lane would drift from the audio, which flows in seconds, when the tempo map changed later.
  - Export: when spatial audio (§2.4) is implemented, export as BW64 with ADM (ADM BWF), the format widely used to deliver object-based audio, is supported.
  - The benefit: in the folder form the media are ordinary WAV files, which users can open with other tools as they are.
  - The cost: general-purpose compression shrinks integer audio less than FLAC does (FLAC removes the correlation of the signal by linear prediction, which Zstandard does not). A project with many recordings can be about twice the size in the single-file form that it would be with FLAC.
- Text: Zstandard.
- The drawback: few tools decompress ZIP's method 93, and Windows's File Explorer cannot open it. The single-file form is accepted as MUTOS's own format, and users who want to look inside by hand are offered the folder form (§11.1) and the conversion between the two forms.

#### Verifying the integrity of media

- FLAC holds the MD5 of its decoded audio inside the file (STREAMINFO). WAV and BW64 have no standard chunk for a check value (some tools write a chunk of MD5, but it is not standard).
- The media inside a project need no check value inside their files: the name of a medium is the SHA-256 of the whole file (§11.5), a stronger check than FLAC's MD5.
  - FLAC's MD5 covers only the decoded audio, so it cannot detect damage to the metadata, and it can be checked only by decoding the whole. Content addressing by SHA-256 checks the whole file, headers included, without decoding.
  - In the single-file form, ZIP's CRC-32 of each entry is added to it.
  - FLAC media that users import are checked with FLAC's own MD5 as well when they are decoded, which costs nothing.
- Exported files (which leave the project) have no content address. Export therefore offers to write their SHA-256 into a separate file (in the format of `sha256sum`).

#### A reversible transform before compression

- Whether to apply a reversible transform to the samples of WAV files when they are packed into the single-file form, to help the outer Zstandard, is decided by measuring real media when the single-file form is implemented.
- If a transform is applied, these invariants hold:
  - **The hash is always taken of the bytes of the WAV before the transform.** The transform is a representation inside the ZIP container alone, below the layer of hashes, so that one medium has the same hash in the folder form and in the single-file form.
  - The kind of transform is recorded in the manifest for each entry, and undone when the single-file form is turned back into the folder form. The conversion between the two forms is exact byte for byte.

## 12. The repository

The layout follows kiral's.

```
Cargo.toml              the workspace (its dependencies only those recorded in docs/DEPENDENCIES.md)
.cargo/config.toml      the linker (LLD) and the baseline instruction sets
crates/
  mutos-graph/          the data model of the graph, type checks (channel layouts included), the check of cycles, delay compensation
  mutos-timeline/       lanes, rational time, the tempo map
  mutos-engine/         the compilation into a schedule, parallel execution, publication and reclamation
  mutos-mixer/          the kinds of mixer (stereo, and spatial in the future)
  mutos-kernels/        the shared computational parts (docs/ALGORITHMS.md), portable and as naked functions
    src/x86_64/avx2.rs  the naked functions of each architecture and level of instruction set (§7.2), one file each
    src/x86_64/avx512.rs
    src/aarch64/neon.rs (and dotprod, sme and the others, one file for each feature)
  mutos-optim/          the parts of optimization (docs/ALGORITHMS.md)
  mutos-nodes/          the built-in nodes (docs/NODES.md), each a combination of mutos-kernels and mutos-optim
  mutos-sys/            the functions of the operating systems declared by hand, the detection of CPU features (files of each system)
  mutos-io/             audio devices (WASAPI shared and exclusive, ASIO, Core Audio, PipeWire, ALSA)
  mutos-prerender/      prerendering (§5.2): keys, invalidation, rendering in the background, the management of the cache
  mutos-ipc/            shared memory with the processes of plugins, synchronization, the checking of messages
  mutos-sandbox/        isolation on each system (seccomp, Landlock, AppContainer and so on)
  mutos-plugin-host/    the executable that hosts plugins (in an isolated process), the ABIs of CLAP, VST3 and AUv2 declared by hand in Rust
  mutos-project/        reading and writing project files
  mutos-media/          importing media: telling formats, decoders, taking audio tracks out of containers (§11.5)
  mutos-tools/          tools without a user interface: export (mutos-tools render), checks, benchmarks (mutos-tools bench)
  mutos-canvas/         layout, hit testing, display lists, accessibility trees
  mutos-capi/           the C ABI for the frontends
ci/                     setup.sh, rust.sh, targets.sh, reuse.sh, fuzz.sh, python.sh: the scripts of the CI; measure.sh and loops.rs: measurements
docs/                   DESIGN, NODES and ALGORITHMS (each with its Japanese version), DEPENDENCIES
fuzz/                   the fuzz targets (libfuzzer/, a crate outside the workspace), their seed inputs, and the inputs that once made them fail
scripts/                the scripts that derive constants and write the references of the tests, with mpmath, and that make tables of measurements (ruff.toml checks them)
```

Directories to come:

```
shell/
  winui/                C# / WinUI (Fluent 2)
  macos/                Swift / SwiftUI (HIG, Liquid Glass), and the host of AUv3
  qt/                   C++26 / Qt (KDE HIG)
tests/layout/           the checks of the plugins' ABI layouts, in C23
thirdparty/             submodules (the headers of CLAP and of the VST 3 C API and so on), pinned to commits
```

## 13. Tests and fuzzing

Principle 7, made concrete.

### 13.1 The attack surfaces

Everything below is fuzzed. When a new input path is added, this list and the fuzz targets are updated together.

- **Project files:** the formats of the manifest, the graph, the timeline and the metadata (§11).
- **Containers and compression:** ZIP (ZIP64 included) and the decompression of Zstandard (§11.6).
- **Audio media:** every decoder of media that users import, WAV and BW64, FLAC, MP3 and the rest (§11.5). The parser of ADM's XML (§11.6).
- **Containers of video:** the parts that take audio tracks out of MP4, MOV, MKV and the like, and MUTOS's format for the access units taken out (§11.5).
- **Inputs to come:** head-related transfer functions in SOFA, and the communication with a video editor (§2.5). They are added to this list when implemented.
- **The boundary with the processes of plugins:** IPC messages, the contents of shared memory, and the latencies, parameter information and name strings (invalid UTF-8 included) that plugins report (§10.1).
- **seccomp's user notifications:** their contents, and the destination addresses read through them (§10.8).
- **Values received from the display server:** XSETTINGS, `Xft.dpi` and the like (§10.7).
- **Input from external devices:** MIDI and UMP messages, and the results of negotiating formats with audio devices.
- **The cache of prerendering:** the files in the cache's folder are taken as inputs that other processes can rewrite. Reading checks the key against the hash of the file, and what does not match is not used but made again (§5.2). The index of the cache and every chunk of BW64 are fuzzed.
- **What the clipboard and drag and drop deliver.**
- **The space of settings** (principle 5).
- **The model of the user interface:** the generation of display lists and accessibility trees (§8.1). Arbitrary sequences of edit operations are given, and after each operation the invariants of the graph and the timeline (a DAG, types, one rate and so on) are checked to hold.
- **The DSP kernels:** infinities, NaN, subnormal numbers, extreme amplitudes, and buffers of length 0 or of extreme length are given (§6.1).

### 13.2 Reaching deep without restricting the inputs

- Entirely random bytes are mostly rejected by the identifiers or checksums at the head of a file, and do not reach the code beyond, the more so with the SHA-256 of the manifest and the CRC-32 of ZIP. To raise the coverage without restricting the inputs, the following are combined:
  - **Inputs as they are:** testing the checks themselves too.
  - **Builds without the checks:** in builds for fuzzing alone, mismatches of hashes and checksums are not errors (they are only recorded), as libpng and others do for fuzzing. Random inputs then reach the parsers beyond the checksums.
  - **Mutation that knows the structure:** valid projects are generated, and mutators break them, mutations that follow the grammar of the line-oriented format (§11.3) included.
- **Extreme sizes:** fuzzing tools often have a default limit on the length of inputs, so runs without the limit are made too. The paths of BW64 and ZIP64 beyond 4 GiB are tested with sparse files (files mostly made of holes), without using the disk.
- **Inputs that lie about sizes:** inputs whose headers claim huge lengths (decompression bombs included) are given.

### 13.3 What fuzzing asks of the implementation

- **Allocations whose size an input decides are fallible.** Rust's usual allocation aborts the process when it fails. A process that crashes on an input claiming a huge length is a fault against principle 5 (no abort, but an error shown). Allocations whose size an input decides use `try_reserve` and the like, and return failure as an error.
- **Shared memory is read once.** The process of a plugin can rewrite shared memory even while the DAW reads it. Reading the same value twice (once to check it and once to use it) lets the checks be bypassed. The contents of shared memory are copied once, and the copy is checked and used. Fuzzing reads while another thread keeps rewriting the shared memory.
- **Non-finite values on audio edges.** NaN or infinities from a plugin or a computation, passed on downstream as they are, would make everything NaN through the sums of the mixers, and could send an abnormal signal to the device.
  - Non-finite values mostly make no physical sense, so by default they are set back to 0. But some users may use non-finite signals on purpose, so it is not forced (all of it can be turned off by settings).
  - **The internal states of MUTOS's own nodes:** a recursive state that becomes non-finite is set back to 0 by default (docs/NODES.md §1.4). Settings that diverge (an IIR filter with poles outside the unit circle and the like) are not refused, by principle 5, and this keeps infinities and NaN from staying in a state and polluting what is downstream.
  - By default, non-finite values are detected at the boundary of the output of a plugin, **replaced with 0, and a warning shown on the node**.
  - How they are handled is a setting (principle 5). The choices are replacing them with 0 (the default), passing them on as they are (for investigating faults), and stopping the node's output to make it silent.
  - Where they are checked is a setting too. By default, at the boundary of the outputs of plugins and **just before file outputs and device outputs**. MUTOS's own nodes accept extreme parameters too, by principle 5, so they can output non-finite values; the check just before the outputs is the last defence against that.
  - The replacement is deterministic, so the guarantee of §6.2 holds.
- **Against finite but excessive amplitudes.** Even without non-finite values, extreme parameters or the faults of plugins can output huge finite values, such as $`10^{30}`$. Handed to a device in floating point, depending on how the system and the driver treat it, it can become a signal at full volume, which can harm loudspeakers and hearing.
  - A protection of amplitude can be placed just before a device output. **It is disabled by default**, and enabled in the settings, so as not to stand in the way of raising loudness up to just below 0 dBFS.
  - The limit is a setting (principle 5).
  - What happens beyond the limit can be chosen too: limiting the amplitude at the limit, or muting the output and telling the user.
  - File outputs are records, not playback, so they are not covered.

### 13.4 Comparison and measurement

- **Differential fuzzing:** the same input is given to MUTOS's implementation and to a reference implementation, and the results are compared.
  - The kernels in assembly against their portable forms (§7).
  - MUTOS's own decoders against reference implementations (libFLAC, FFmpeg and so on), used in the CI alone.
  - MUTOS's own decompression of Zstandard against the reference zstd, and its own SHA-256 against `sha256sum`.
- **Differential fuzzing of prerendering:** for projects that fuzzing generates, the following outputs are checked to match bit for bit (§5.2, §6.2). The parts covered are those made of MUTOS's own nodes alone.
  - Playback with prerendered outputs, and playback without them.
  - Exports with different block lengths (one sample included).
  - Prerendered outputs made again partly after an edit at an arbitrary time, and made again from the start.
  - The output after a snapshot of the internal states is taken at an arbitrary time and restored, and the output that goes on without it.
- **Round-trip fuzzing:** writing, reading and writing again gives the same bytes (the deterministic writing of §11.2). The conversion between the folder form and the single-file form is exact byte for byte (§11.6).
- **Coverage:** fuzzing is guided by coverage, and reports of coverage are made regularly to find the branches not reached (after ADLplug-Next's `ci/coverage.sh`).
- **Sanitizers:** the parts in C and C++ (the Qt frontend, the layout checks) are fuzzed under AddressSanitizer, UndefinedBehaviorSanitizer and MemorySanitizer (after ADLplug-Next's `ci/msan-libraries.sh`). Where fuzzing Rust needs a nightly Rust for sanitizers or fuzzing tools, it is used in the CI of fuzzing alone, with its version pinned and recorded in `docs/DEPENDENCIES.md` (§9).
- **Regressions:** the inputs that fuzzing finds are kept in `fuzz/regressions/` under names that say what they are, and run as ordinary tests every time (as in ADLplug-Next).
- **Fuzzing in the CI:** every push fuzzes each target for a minute, and once a day each target is fuzzed for half an hour, from the corpus that the last day's run kept, after replaying the inputs that failed then (`ci/fuzz.sh`, `.github/workflows/fuzz.yml`). The targets are built with the address sanitizer by a nightly Rust pinned for the fuzzing alone.

## 14. Milestones

A tool that exports without a user interface comes before the user interface, built so that the guarantees of §5.2 and §6.2 can be checked (the same idea as Keptone's M3). Each stage ends when its tests pass in the CI and the documents are updated.

| Stage | Contents | Done when |
| --- | --- | --- |
| M0 | The scaffolding: the workspace, lints, pinned toolchains, REUSE, `docs/DEPENDENCIES.md`, and the skeleton of the CI (three systems). | With empty crates, the CI passes on the three systems. |
| M1 | The first shared computational parts (docs/ALGORITHMS.md): the FFT (real, Bluestein), the design of IIR filters and running them as second-order sections, halfband and multistage resampling, the sum over a binary tree of fixed shape. References, and tests of accuracy. | Each part meets its promise of accuracy. Where a form of naked functions exists, it matches the reference within that promise at each level of instruction set (under SDE for the levels that no runner has); identical bits are not required (§6.1). |
| M2 | The graph, the timeline and the project: type checks, the check of cycles, the expansion of subgraphs, rational time and the tempo map, reading and writing the folder form (the manifest, hashes, atomic saving, versions and unknown items, §11), edit operations and undo (§3.6). Fuzzing of each parser and of the edit operations. | Round trips match byte for byte. Arbitrary sequences of edit operations keep the invariants, and undoing them gives back the original. A day of fuzzing in the CI finds nothing. |
| M3 | The engine without a user interface: the compilation into a schedule, parallel execution, delay compensation, the first nodes (clip playback, gain, mixer, a single filter, delay, file output), reading WAV and BW64 (`mutos-media`), and the tool that exports (`mutos-tools render`). | The hashes of exports match across different block lengths (one sample and random lengths included) and timings of threads. No subnormal number is carried over. |
| M4 | Prerendering (§5.2): snapshots of internal states, keys, invalidation, rendering in the background. | The differential fuzzing of prerendering (§13.4) finds the outputs with and without it the same bit for bit. |
| M5 | Device input and output (§8.2): starting with Linux (PipeWire, ALSA's `hw`), then WASAPI and ASIO, and Core Audio. Real-time priorities, the detection of allocations, RTSan. | RTSan reports nothing. In exclusive mode, 32-bit integer samples are checked to reach the device bit for bit (through a digital loopback or the like). |
| M6 | Hosting plugins (§10), starting with the isolation on Linux. | The crash of a plugin does not spread to the DAW. IPC and seccomp's notifications are fuzzed. The tests of isolation (forbidden operations are refused) pass. |
| M7 | The frontends: the model of the canvases (§8.1), Qt first (the development environment is Kubuntu), then WinUI and SwiftUI. | The fuzzing of sequences of edit operations passes on the model of the user interface too. Each system's design guidelines are checked to be followed. |
| M8 | The rest of the initial nodes (docs/NODES.md), decoders of FLAC and MP3, the export dialog (dither, §2.2), the single-file form (§11.6). | Each node matches its reference implementation. The conversion between the single-file form and the folder form is exact byte for byte. |

M0, the scaffolding, is the present stage.
