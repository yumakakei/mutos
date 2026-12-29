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

   - What a node goes by, such as a tempo, a metre or a tuning (§4.4), is no signal, and no edge. A node names it by its number, as a lane does, and the graph shows at the node which one it is.
1. **The graph is the only truth.** Where every signal comes from and where it goes is shown by the edges of the graph. MUTOS makes no implicit path: no hidden send, no implicit injection from the timeline into a plugin, no implicit upmix or downmix.
2. **The topology does not change in time; changes in time are the timeline's.** Precisely:
   - The structure of the graph and its static parameter values do not change with the position in the song.
   - Every piece of data indexed by the position in the song (notes, automation, the enabling of mixer inputs, tempo and metre) lives on the timeline.
   - Changes in time that run by themselves, as those of an LFO, an envelope or an oscillator do, are signal processing, and may be placed in the graph.
3. **The edges of the graph make no cycle (it is a DAG).** A signal goes back only within a subgraph that is placed as a loop (§3.4), and comes back at least one sample later.
   - A future virtual chip, a synthesizer built as a graph, will need subgraphs that contain cycles to be compiled into loops run sample by sample. Room is left for it and MUTOS to share a graph engine, but the implementation of MUTOS does not assume it.
4. **A settings screen is the settings of a node.** Dedicated screens such as the mixer view hold no state of their own: they show and edit the settings of the node that they belong to.
5. **The user is given the greatest freedom: no constant is hard-coded.** MUTOS forbids no choice of the user's, even one that seems wrong.
   - This covers every number and every method that decides how processing behaves. The length of a resampler's filter, the attenuation of its stopband, the width of its transition band, and the kind of window with its parameters can all be set by the user. So can the probability distribution of a dither, the coefficients of noise shaping, the pan law, the length of a gain ramp, the sizes of buffers and the deadlines of responses.
   - The defaults are chosen for the main use, making music. Choices for other uses, such as making films and animation, are offered as well.
   - Structural premises are not settings: that the graph is a DAG (principle 3), that the inside of the graph runs at one rate (§2.3), that the types of edges are checked (§3.1). Changing them would make another program.
   - Atomic saving (§11.5) and the verification of the hashes of media forbid the user nothing, so there is no means to loosen them.
   - **A method that errs by about as much as the signal itself over a wide part of the band is not offered** (docs/NODES.md §1.10). No bound could tell anything of it, and another method does the same within a bound. Accuracy sets no other limit to this principle.
   - This principle asks the following of the implementation:
     - **Every setting that affects the sound of the output is saved in the project.** Kept in the application's settings alone, it would make one project sound different on different machines or settings. The application's settings serve only as the defaults of new projects and nodes.
     - **Checks refuse only values for which the computation is undefined.** Non-finite values (NaN and infinities) are refused, and so are values with which the computation cannot be made at all, such as a filter of length 0. Extreme values for which it is defined, such as a very long filter, are accepted. Where one of them then makes something fail, as when memory cannot be allocated, MUTOS does not abort: it shows the user an error.
     - A change of a setting that requires allocating memory again, such as the length of a filter, is not made on the audio thread: it takes effect through the compilation of the schedule (§5).
     - The whole space of settings is fuzzed.
6. **Least privilege.** For the isolation of plugins (§10), loosening only the permissions that are needed, one by one, is strongly recommended (§10.3). Turning the isolation off as a whole is NOT RECOMMENDED, in the sense of RFC 2119.
   - By principle 5, turning it off as a whole is not forbidden. The user interface leads the user to the individual permissions first, and always shows when the isolation is off.
7. **Fuzzing holds nothing back.** Every conceivable attack surface is covered, and the contents of the inputs are never restricted: extremely small and extremely large inputs, impossible values such as infinities and NaN, nulls, and entirely random bytes are given too. Coverage is measured, and what the fuzzing does not reach is made reachable (§13).
8. **One view of music for all styles.** Harmony, scales, counterpoint and twelve-tone technique are not theories apart from one another here. They are rules over the same notes, and over the same few quantities: how far notes move, how far they lie from a key, how rough they sound together, and in which order they come.
   - Styles differ in how much each of these counts. What one style seeks, another avoids: notes that point to a key are sought by functional harmony, and many twelve-tone rows keep clear of them.
   - So the functions that help with composing (§3.7) rest on one foundation. The rules and weights of a style are data that the user can change and mix, and no style is built in as the right one.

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
- While an input is disabled, the nodes upstream of it keep processing, to keep the tails of reverbs and the internal states. An optimization that saves CPU time by stopping what is found to output silence may be added later, and what it changes counts in the bounds of the errors (§6).
- The mixer view is the **settings screen of a mixer node** (principle 4), and differs with the kind of mixer: rows of faders and pans for a stereo mixer, a placement in three dimensions for a spatial mixer.

### 2.2 Quantization and dither

- Dither and noise shaping are options of the export dialog that depend on the output format.
  - They are shown only for 16, 24 and 32-bit integers.
  - They are hidden (or greyed out) for 32 and 64-bit floating point: the quantization step of a float is proportional to the size of the value, so dither does not serve its purpose.
- A dither node can be placed anywhere in the graph, on the path to a device or off it.
- The curves of noise shaping depend on the sample rate of the output, so the choices offered follow the rate of the export.
- The random numbers of dither come from a fixed seed, so that the exact result, which accuracy is measured against, is defined (§6).

### 2.3 Sample rate

- The sample rate is a setting of the project, chosen when the project is created and changeable afterwards.
  - It can be a fraction. A film that runs at 24000/1001 pictures a second instead of 24 takes its music along at 48000000/1001 Hz.
  - Without a rate, a project is not computed. No default takes its place, as none would be right for all projects.
- A resampler is placed **only right after the reading of audio media**, and is left out where the media come at the project's rate already.
  - The inside of the graph thus runs entirely at one rate. The nodes of one schedule take blocks of the same length, which is shorter within loops (§3.4).
- Where a device's rate differs from the project's, the device output node converts just before its output, and the device input node just after its input. What flows in the graph is always at the project's rate.
- A file output has a rate of its own, by default that of the project, and converts right before it writes.
- As the rate can change, positions on the timeline must not be stored as numbers of samples (§4).
- **Independence of the sample rate:** the parameters of MUTOS's own nodes are held in **physical units that do not depend on the sample rate**: seconds for time, hertz for frequency (docs/NODES.md §1.2). A parameter whose behaviour depends on the rate says so in its documentation.
- **At any rate, accuracy is promised up to the Nyquist frequency** (§6). An export lies within its bounds of the exact result at its rate over the whole band, from 0 Hz to half the rate: up to 384 kHz at 768 kHz.
  - No tolerance is set for the difference between exports at two rates. Their Nyquist frequencies differ, and so do the exact results themselves. Each is measured against the exact result at its own rate.
  - Changing the rate resamples the media, compiles the schedule again, restarts the plugins (CLAP's `deactivate` and `activate`, for instance) and makes the prerendered outputs again (their keys include the rate, §5.2).

### 2.4 Spatial audio (later)

MUTOS is to have a spatial audio system of its own, which places sources anywhere in three-dimensional space. It is not part of the first implementation, but the present design assumes the following.

**The reproduction system is not fixed by a standard.** Unlike Dolby Atmos, MUTOS defines no number or arrangement of loudspeakers as a standard. A scene is described independently of the reproduction system, and is rendered, at the output, for the actual system: any number of loudspeakers in any arrangement, or headphones.

- "Able to represent any state" means the following here. No finite representation can represent an arbitrary sound field exactly, so what is guaranteed is that **the representation assumes no particular reproduction system**. The reproduction on each system is an approximation, made by rendering for that system.
- As a format of exchange, ADM (ITU-R BS.2076) is close: it can describe objects, channels (loudspeakers at any position) and scenes (Ambisonics), and does not fix the number of loudspeakers. MUTOS's internal representation is its own, and ADM is a format of import and export (§11.6).
- **A channel layout is data, not an enumeration.** Holding 5.1 or 7.1.4 as members of an enumeration could not represent an arbitrary arrangement. A layout is a sequence of descriptions of what each channel means.
  - What a channel can mean: the signal for a loudspeaker in a direction (azimuth and elevation), at a distance or at none in particular; that for a loudspeaker for low frequencies alone; a component of Ambisonics (its degree and order, and its normalization; with no limit on the degree); the signal for an ear (with the head-related transfer function that it assumes, if known); the sum or the difference of two channels (M/S); mono, a signal without a place; or a channel that has a number alone, such as an input of a device.
  - 5.1, 7.1.4, stereo and the like are merely named combinations of this data. The loudspeakers of these stand where ITU-R BS.2051 has them.
  - Type checks compare the data of layouts. Two are the same where their channels are, in the same order.
  - This form of data is built into the model of the graph from the start (milestone M2, §14). Turning an enumeration into data later would mean remaking the project format and the type checks.
- **Audio edges have a channel layout as their type.** The layout is data, as above, and is checked when an edge is connected. Layouts are converted by explicit conversion nodes; there is no implicit upmix or downmix (principle 1).
- **Mixers have kinds.** The kind decides the placement parameters of each input, and what comes out: audio of a layout, or a scene.
  - The mixer that only adds: gain. Its inputs all have one layout, whichever it is, and so has its output. It chooses no number of loudspeakers.
  - The stereo mixer: gain and pan (with a pan law that is a setting), for inputs in mono and in stereo. Its output is stereo.
  - The spatial mixer: gain, a position in three dimensions, the direction and directivity of the source, its spread and so on.
  - New kinds of mixer can be added without changing the model of the graph.
- **The spatial mixer outputs a scene, and a renderer turns the scene into signals.** Nothing before the renderer tells how many loudspeakers there are. A scene is a type of edge of its own (§3.1). It carries its elements (objects, sets of Ambisonics components, signals for loudspeakers at any positions) as signals together with what changes in time about them: positions, directions, spread. From one scene, monitoring on headphones, a set of loudspeakers and an export as ADM can branch off.
  - A signal and its position cannot drift apart. On edges of their own, positions could lose their match with the signals on the way through branches and subgraphs.
  - The check of types refuses connections without a meaning, such as a scene straight into an equalizer.
  - The elements of a scene correspond to the objects, HOA and DirectSpeakers of ADM, so reading and writing them are direct.
  - The cost: nodes that work on scenes (rotation, the reverberation of a whole scene, renderers) have to be made for them, and ordinary audio nodes reach an element only by taking it out and putting it back.
- **The type of a control is a value space (§3.1).** Were a position three scalar edges with each coordinate interpolated linearly, a source meant to circle the listener would pass close by the listener instead. A space of positions in three dimensions, which has both a straight line and an orbit around the listener as interpolations, avoids this.
- **The renderer has the listener.** The places of a scene are seen from a fixed origin. Where the listener is and which way they face belong to the renderer, and so does what the distance does to a sound: its level, its delay and the Doppler effect. The listener can then move without the scene being made anew. A node of its own puts these effects into a signal for those who want them there. The delays are signal processing, not a matter for delay compensation (§3.5).
- The directions of sources and of the listener are controls in the value space of orientations (quaternions, interpolated by spherical linear interpolation, §3.1). Where the listener's position and direction change discontinuously, as at a cut between cameras in a film, the change is a discontinuous segment of the lane.
- **Sources are placed with the mouse, in a view of the space in three dimensions.** Three more views stand beside it, so that a source can be placed exactly: from above (x and y), from the front (x and z) and from the side (y and z). Selecting and editing work in all four together.
  - The mouse moves in two dimensions. A point on a view taken at an angle stands for endlessly many positions at different depths. In a view along an axis, a drag changes two coordinates and leaves the third as it is. In the view taken at an angle, a drag keeps the height, which changes only while a modifier key is held.
  - Positions can be entered as numbers too, in Cartesian coordinates (x, y, z) or in polar ones (azimuth, elevation, distance). There is a grid to snap to, an axis can be locked, and sources can be placed in symmetry.
  - The path of a source that moves in time is drawn in all four views, where its points can be moved. The listener and the loudspeakers stand in the same views.
  - The axes are those of ADM (ITU-R BS.2076): x to the right, y to the front and z upwards, with the azimuth 0 in front and positive to the left. Lengths are in metres: from the normalized distances of ADM, no delay can be computed.
  - The code that the systems share computes the projection, and hands lines and shapes in two dimensions to the systems. No API for drawing in three dimensions is used.

### 2.5 Linking with a video editor (later)

Where a separate video editor is made in the future, it is to be linked with MUTOS both ways: for instance, the positions and directions of the people in a picture estimated from the video, and the placement of spatial audio optimized from them. It is not part of the first implementation, but the following is assumed.

- **The results of an estimation are fixed in the project as data.** An estimate is not computed again at every export of MUTOS: the result at the time of the estimation is written into the project as ordinary control lanes (positions in three dimensions, orientations and so on).
  - The reason: such an estimate changes with the hardware and with the versions of the libraries that compute it, by amounts for which there is no bound (§6). Estimated at every export, it could give another sound than the one that the user has heard and accepted.
  - The user can edit the result, and correct the mistakes of the estimation by hand. Which method, in which version, made the estimate is recorded as the provenance of the lane.
  - The policy is the same as that of writing the results of automatic optimization as parameters and lanes (docs/NODES.md §3).
- **Time:** the frame rates of video (24000/1001 and so on) are represented exactly by rational numbers (§4). Media that must stay with the picture take seconds as the basis of their clips' start positions (§4.1).
- **Coordinates:** turning coordinates on the screen into acoustic coordinates in three dimensions needs the position, direction and angle of view of the camera. These too are lanes, shot by shot, and whether the listener follows the camera is a setting.
- **Sharing media:** if the video editor names media by their SHA-512 as MUTOS does (§11.5), both projects share the same media without duplicating them.
- **Division of roles:** MUTOS processes the audio, and the video editor the picture.
- **The clock is that of the audio.** The clock of an audio device is exact, and a break in the sound is noticed more than a dropped frame. The picture follows it, and skips or repeats frames where it must.
- **The playback position is published as the time that is being heard.** MUTOS relates the time on the timeline, the count of samples of the device's clock and the system's monotonic clock to one another, with the delay of the output taken in, and can give this relation to others.
- **What gives the commands can be exchanged.** Starting, stopping, moving the position and looping take one path, whether the command comes from the user interface or from another program.
- **The origin of the timeline** can be set to any time of the picture's timecode, as a rational number of seconds, since timecode often starts at 01:00:00:00.
- **The sound of a picture** is taken out by the video editor without encoding it again, and handed to MUTOS as a medium named by its hash. Decoded PCM would lose the information of the quantization of a lossy format (§11.5).
- **The video editor takes part as one of those who work together (§8.9).** Pairing, permissions, the order of the operations and their fuzzing then need one mechanism alone.

## 3. The data model of the graph

### 3.1 The types of edges

Edges have four types. Edges of different types cannot be connected. Scenes come with spatial audio (§2.4).

| Type | Contents | Representation |
|---|---|---|
| Audio | Sequences of samples | f64, in blocks; the channel layout is part of the type (§2.4, and the rules below) |
| Note | Events such as note-ons and note-offs | Sequences of events, each with its sample offset within the block |
| Control | The change of a parameter's value in time | Sequences of breakpoints, each with its offset within the block; the value space is part of the type |
| Scene | The elements of spatial audio (objects, sets of Ambisonics components and so on) | The signals of each element together with its position, its direction and the like |

- The data bus (the audio edges) is **64-bit float**.
- **Nodes take their number of channels from their input.** A built-in node takes the channel layout of its input and outputs in that layout; given stereo, it processes the two channels together.
  - The audio input ports of one node must all have **the same channel layout**. Different layouts cannot be fed in together, and the validation of the graph refuses them. To bring different layouts together, an upmix or downmix node is placed before (principle 1).
  - **The exception of sidechains:** an input port for a sidechain alone may take a layout different from that of the main input (a mono key into a stereo compressor, for instance).
    - It is accepted only where the key is combined across its channels into one detection signal, which is used for every channel of the main input (fully linked detection). How the channels are combined (maximum, mean, sum and so on) is a parameter of the node. With detection independent for each channel, or linked only partly, which channel of the key goes with which channel of the main input is not determined, so a different layout is refused by the validation of the graph.
    - **It is never applied silently.** Where the exception applies, the edge and the port are marked, and the node's details show which layout of key (mono, for instance) is used, combined how, for which layout of the main input (stereo, for instance). The list of results of the validation of the graph shows it too, as a notice rather than a warning.
    - Instead of using the exception, an upmix or downmix node can be placed explicitly.
  - Whether processing is linked across channels (the stereo link of a compressor's detection and so on) is a parameter of each node.
  - The only exceptions are the nodes whose very role is to change the layout: splitting and joining channels, matrices, the conversion of layouts, and the kinds of mixer.
- **An input port takes one edge at most,** whatever its type. From an output port, any number can go out (branching).
  - Signals are summed by mixers, notes are joined by a node of their own, and controls are combined by nodes. Each of these is then seen in the graph (principle 1), and has a place for its settings, such as what becomes of a note that two lanes hold at once.
- Controls are sequences of breakpoints rather than of samples because third-party plugins can take changes of parameters only as events (CLAP's parameter events, VST3's `IParameterChanges`, AU's scheduled parameters). MUTOS's own nodes expand them into ramps sample by sample as they need.
- **The type of a control is a value space.** The space decides the dimensions and what interpolation means.
  - Examples of spaces: a linear scalar; a logarithmic scalar (pitch goes by the logarithm of the frequency, so that one that moves at an even speed is a straight line there); decibels; discrete values (enumerations and Booleans, not interpolated but changing in steps); angles (from 359° to 1° through 0°, which interpolating components cannot do); positions in three dimensions; orientations (quaternions, interpolated by spherical linear interpolation).
  - A space has a set of permitted interpolations, from which each segment chooses. For positions in three dimensions, for instance, both a straight line and an orbit around the listener are legitimate intentions.
  - Only edges of the same space can be connected. The unit of a number belongs to its space (hertz, seconds, beats, metres and so on, or one of any other name), so that a time cannot drive a frequency by mistake, and screens can show it. Spaces are converted by explicit nodes.
  - A choice can be connected where the input has all of its names among its own. An input that has one more name in a later version then still takes what it took before.
  - The shape of a segment is not limited to a straight line: curves (exponentials, powers and so on) can be held too. At the boundary with a third-party plugin, a segment is divided adaptively into a polyline and turned into points, keeping within a bound of the error measured in its space. The bound is a setting (principle 5).

### 3.2 Parameter inputs

**Two kinds of parameter:**

- **Continuous parameters:** those that may change from sample to sample (gain, cutoff frequency, Q and so on). They have control input ports, and lanes of the timeline or other nodes can move them.
- **Structural parameters:** those whose change requires allocating memory again or changes the delay (the order of a filter, the length of an FIR, the length of an FFT, the factor of oversampling, the length of a lookahead and so on). They have no port and take constants alone. Changing one compiles the schedule again (§5). This is what makes good the premise of §3.5 that the values of delay compensation change only when the graph is edited.
  - Structural parameters are settings all the same, never hard-coded (principle 5). Changing one is recorded as an edit operation (§3.6).
  - Besides a value of a space, one can be a list of numbers in columns (coefficients, or points that were measured), a curve that is drawn, a medium of the project (an impulse response), another thing of the project by its number (§3.9), or a text.
  - One can have nothing by default: a delay that keeps to no tempo, a convolution that has no impulse response yet. Only such a parameter can be set to `none`.
  - Which structural parameters a node has, its kind and its rows alone tell, and never what another parameter is. So nothing that is set is lost where a mode is changed and changed back.
- **Defaults stay as they are once a version is out.** With another default, earlier projects would sound different without a word.

The inputs of continuous parameters follow these rules:

- A parameter has an input port, which accepts **at most one control edge**.
- While an edge is connected, the parameter's knob is **for display only** (greyed out, showing the current value).
- Several sources of control are combined by explicit nodes of addition or multiplication. There is no implicit "base value plus modulation".

### 3.3 The timeline and the graph

- Notes that belong to a place in the song lie on the timeline. What is played on a keyboard, and the notes that nodes make, go along the same edges.
- Each lane of the timeline corresponds one to one to a **source node** of the graph (a node that outputs notes, controls or audio). Lanes of marks (§4.4) have none, as nothing of them is heard.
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
  - **Inputs of controls can be bound to exposed structural parameters too.** Such an input has a value of its own at each instance, and no edge drives it. A parameter that has been structural can thus become a continuous one in a later version, and the definitions that expose it stay right.
  - **An audio port can leave its layout open.** What is inside then takes on the layout that comes there, instance by instance: one definition serves mono and stereo. Where two ports must have the same layout, as two signals that are summed inside, that is checked at each instance.
- **Nesting:** subgraphs can be placed inside subgraphs, with no limit on the depth (principle 5). A subgraph that contains itself, directly or indirectly, is refused as a structural premise, since it would expand without end. The number of nodes after the expansion can grow exponentially with the depth. The size is computed before anything is expanded, and what cannot be handled is an error (§13.3).
- **A subgraph can be placed in three ways:** as it is; as a loop, in which what comes out at some of its output ports goes back into some of its input ports after a time that is told for each; or once for each note that comes to one of its input ports, where every copy has states of its own.
- **Expansion:** subgraphs are expanded flat at the compilation of the schedule (§5), so they cost nothing at run time.
  - **The checks expand nothing.** A graph with no cycle seen from outside can have one once it is expanded, depending on the paths inside its subgraphs. So each definition tells which of its input ports lead to which of its output ports, and which of them must have the same layout. Where it has an instance, the check goes by this alone.
  - A cycle is found if and only if the expanded graph has one: in the innermost network that holds the whole cycle, each passage through an instance leads from one of its inputs to one of its outputs. The check takes a time in proportion to the definitions, not to the expanded graph.
  - Delay compensation (§3.5) is computed on the expanded graph too. The delay of a subgraph can differ from one output port to another.

The time that the check and the expansion take, as medians on an i7-1360P:

| Graph | Nodes as written | Nodes expanded | Check | Expansion |
| --- | --- | --- | --- | --- |
| 200 tracks, each of 31 nodes and an equalizer of 10 filters, and a mixer | 6,411 | 8,201 | 6 ms | 1.4 ms |
| 17 definitions, each with two instances of the one before it | 36 | 131,073 | 0.02 ms | 21 ms |

- **The timeline:** the source nodes of the lanes of the timeline (§3.3) are placed in the top-level graph alone, and subgraphs take notes and controls through their input ports. However many places a subgraph is used in as a part, which lane leads where is then determined uniquely. To automate a parameter inside a subgraph, expose it.
- **Definitions and instances.** Where one subgraph is placed in several places, the relation between the instances is chosen instance by instance (principle 5).
  - **Linked (the default):** one definition is shared, and editing the definition changes every instance.
  - **Copied:** unlinked, an instance becomes a copy of the definition at that time, which can be edited independently.
  - Linked instances still hold their own values of exposed parameters (the static values of knobs and the values of exposed structural parameters). What they share is the structure inside and the parameters inside that are not exposed.
- **Saving:** the definition of a subgraph is saved in the same line-oriented format as the graph (§11.3). A definition can be exported and imported into another project (as a part or a preset): as a small folder laid out as a project is (`graph`, `states/`, `media/`), or as the same in the single-file form (§11.6). The parsers, the check of the hashes and the trust levels (§11.7) are then those of projects. A definition that contains a plugin shows that node as missing in a project whose environment lacks the plugin.
- **Definitions received from others:** a definition can contain the states of the plugins inside it. Where an imported definition, or nodes pasted from the clipboard, contain plugins, the trust levels of §11.7 apply, as when a project is opened.
- The user interface moves between a subgraph closed (as one node) and opened for editing inside. The accessibility tree (§8.1) has levels that follow the subgraphs.

### 3.5 Delay compensation

As the graph is a DAG, the latency accumulated up to each node can be computed as a longest path. Where paths join, delays are inserted into the shorter paths to align them. This holds for edges of every type: audio, notes, controls and scenes. As the topology does not change in time, the values of delay compensation change during playback only when the graph is edited (changes of structural parameters, and freezing and unfreezing, among the edits). Prerendering does not change them (§5.2).

A plugin in another process (§10) can add delay for the exchange between processes. That delay is counted in the latency of its node, and compensated too.

### 3.6 Edit operations, undo and redo

Every change to a project, be it to the graph, the timeline, the settings, the media or what is told of the work, is a **typed edit operation**. Every path of change (the user interface, scripts, imports and so on) goes through one function that applies them.

**An operation sets any entries of one table, or takes them away.** Nodes, edges, settings, notes, points, clips and all else that a project has lie in such tables, by their numbers, names or places, so that all operations have one form.

| Part | What it is |
| --- | --- |
| Operation | Some entries of one table, each with the value that it comes to have, or with none where it goes |
| Inverse | The operation itself. Where it is made, it takes over the values that stood there before. Made again, it brings them back exactly |
| Step | What the user does at once: any number of operations, all of which are made or none. What is wrong between two of them is no harm, as where a lane goes together with its node, its edges and its place in the order |
| Check | What a step has changed is looked at, and the whole graph or timeline where others refer to it. The answer is that of a check of everything |
| Scope | What a step concerns: which nodes, or which of their settings alone, which guides, and which beats or seconds of which lanes. The sample rate and other settings by which everything is computed concern all. The invalidation of prerendered outputs (§5.2) uses it, and so does the audio process (§5), as another value of an input needs no new schedule |

- Many entries are changed in one pass through their table. To take 100,000 notes out of a million takes a tenth of a second so, and some twelve minutes one by one (on an i7-1360P), as each that goes from the middle moves all behind it.
- **A project in which something is wrong can be edited all the same.** Files can be edited by hand (§11.5) and may then hold several mistakes. As long as one is left, a step may leave something wrong too, so that they are put right one after the other. Where all is right, no step makes anything wrong.
- **No step makes a project worse than it is.** Where all that is found is unknown (§11.2), a step may leave something unknown, but nothing wrong. What keeps all from being computed, signals that go round, a subgraph within itself or a number that comes twice, is refused wherever nothing of that kind was there before.
- **A copy of the project can follow a step,** as those of the other processes do (§8.4), and as a lost project does while it is recovered (§11.11). Whether something is wrong afterwards is not checked once more, as it was so in the first copy. A step that does not fit to the copy, as it is one of another project, is refused as a whole.
- **What no file can tell is refused, whatever else is wrong with the project:** a name for something that the graph does not have, a sound without a sample rate above 0, or a second date of creation. The file would lose it, or could not be read any more.
- The operations are inputs of fuzzing as they are (the arbitrary sequences of edit operations of §13.1). A step is compared with a plain way of making it on a copy, entry by entry with a check of everything: it is made or refused alike, and to the same end. What is undone is exactly as it was.

#### The history

- The history of undo and redo is held in memory alone and is not saved in the project (as the project keeps no history of files, §11.5). The history is linear: a new step after an undo discards the history of redo.
- **To undo and to redo takes no memory, and so it never fails.** Where there is no memory for a new step, the history gives up what had been undone, and then its oldest steps.
- The limits of the history (a number of steps, the memory used) are settings, with no limit by default (as far as memory allows).
- **Coalescing:** a continuous gesture, such as dragging a knob from its start to its end, becomes one step. Of an entry that it changes many times, the value before the first change is kept.
- **Operations inside a plugin's GUI:** the changes of parameters that a plugin announces (CLAP's `begin_gesture` and `end_gesture`, VST3's `beginEdit` and `endEdit` and so on) are recorded as ordinary operations on parameters. Other changes (state that is not exposed as parameters) are invisible to MUTOS. When the GUI is closed, the state is saved and its hash compared (at the same point as in §5.2), and a difference is recorded as an operation "from state A to state B". Undoing it loads state A into the plugin.
  - Hence the changes that are not parameters, while a GUI is open, make one operation until it is closed, and cannot be undone in finer steps.
- **Media are not deleted by themselves.** A medium may be there though no clip has it, as a picture or a recording that is kept for later. Where the user asks for it, MUTOS lists the media and states that neither the project, nor the history in memory, nor the previous manifest refers to, and the user tells which of them go.

### 3.7 Voices and the counterpoint mode

MUTOS has a screen and functions for counterpoint.

- **The screen turns the piano roll around.** The piano roll of a DAW is built on functional harmony: notes are stacked upwards, and the stacks are joined in time. In the counterpoint mode, notes are joined in time into melodies, and the melodies are laid over one another.
- **It makes countermelodies** to a main melody.
- **It evaluates a main melody and a countermelody that exist already,** and optimizes them into a better form.
- **Both are solved as optimization problems over a mathematical model, without machine learning.** The rules of counterpoint have been set out in words since Fux (1725), so they can be formulated as constraints and penalties. An explicit model can show which rule a passage touches and where, and the user can change the rules and their weights (principle 5).
- The results are written as ordinary notes, as those of automatic optimization are written as ordinary parameters and lanes (docs/NODES.md §3.1).

#### The data and the screen

- **A voice is a note lane.** The counterpoint mode shows a set of lanes in another form, and makes no data of its own. An edit in the piano roll changes the same notes.
- A voice is drawn as a line that joins its notes. Voices are told apart by the kind of their line and by their names, not by colour alone (§8.8).
- The intervals between notes that sound together are shown as numbers, and the motion of the voices (contrary, oblique, parallel) as signs.
- Where a passage touches a rule, a mark stands there, and a sentence says what the matter is and why.
- **Notes can carry their spelling.** An augmented fourth and a diminished fifth are equally wide on a keyboard, but counterpoint treats them differently, and the number of a MIDI note cannot tell them apart. The key is data of the timeline, as the tempo is, and spells the notes that carry no spelling (§4.5).

#### One theory for all styles

Harmony, scales, counterpoint and rows rest on one foundation (principle 8). It has data of two kinds, and users change both and add their own:

| Kind | What it is | For instance |
| --- | --- | --- |
| Rule | A quantity of notes that sound together or follow one another, with a weight | How far the voices move, how far notes lie outside the key, a bass that falls by a fifth, a tritone that resolves |
| Change | A way to write a chord otherwise that keeps what it does, with what this costs | IVm in a major key is IV as the parallel minor has it |

- **What has many names comes from few rules.** A dominant seventh, its substitute a tritone away, an augmented sixth and a diminished chord between two others have the same tritone, which resolves alike, while the bass falls by a fifth or goes by a semitone. In a blues, the tritone goes on by semitones as a whole. II–V–I is one motion of the bass made twice. Styles differ in the weights and the costs.
- **A rule is an expression** over intervals, motions, the weights of beats, places in a scale, spellings and the like, with arithmetic, comparisons, the larger or the smaller of two, and conditions. It has no loops and reaches nothing outside itself. So it always ends, and a set of rules that someone else has written can do no harm.
- **The same rules serve three ends:** to suggest chords and voices, to tell what the chords of a piece are and what they do, and to find the weights by which a piece is as one would expect.
- An analysis leaves no note out: one that belongs to no chord is told to be such a note. Where notes can be read in several ways, as C6 and Am7, it shows them all with what each costs. A chord of many notes is read as several chords at once too: Cmaj13 as C, G7 and Dm, or G9sus4 as Dm7 over G, and each of them counts in what the chord does.

#### Making and improving voices

- The user gives the voices and the notes that stay, the range, the finest rhythm, and a set of rules (a style) with its weights.
- **The answer is several different candidates, not one.** The one that the user chooses after listening is written as ordinary notes, by one edit operation that can be undone. The settings that made it are recorded as its provenance.
- Where a melody that exists is improved, the user can limit **how many of its notes may change**. The best form with one note changed, with two, and so on are shown in turn.
- **A low sum of penalties is not taken for good music.** By one set of penalties from the literature, an example of Fux's own costs 56, where the least possible is 24 (docs/ALGORITHMS.md §2.18). MUTOS shows which rule is touched where, not a sum alone, and never keeps a note from being written.
- The rules and their weights are data, which the user can change (principle 5). What was used is saved in the project.
- The computation runs in a process like that of rendering, which can touch neither files nor the network, and can be stopped midway.

### 3.8 Recording

| Item | What it does | Why |
| --- | --- | --- |
| Where it records | Into the lanes that are armed, all of them at once | The switch in the box of an instrument decides it alone (§8.8) |
| What it records | The input as it is. To record a processed sound, the end point of a recording is placed inside the graph | The processing can be changed later, and what is recorded can be seen as an edge (principle 1) |
| Takes | Recording over a passage erases nothing: each recording stays as a take of the same place, and the take to use can be chosen stretch by stretch | Nobody can play the same thing twice |
| The range | A set start and end (punching in and out), and recording in a loop | Only what needs it is recorded again |
| The metronome | A node of the graph, whose edges decide where it goes. The number of bars counted before a recording is a setting | It can go to the player's headphones alone, and stays out of exports |
| Monitoring oneself | A path that does not wait for delay compensation (§3.5) can be chosen, and its delay is shown as a number | Nobody can play while hearing themselves late |
| A crash midway | What has been recorded is written to its file at short intervals, and is there when the project is opened again | A performance cannot be made again |

### 3.9 Numbers and names

- **Everything that can be changed has a number:** nodes, the rows of mixers, the definitions of subgraphs, lanes, clips, notes and marks, what lanes go by (§4.4), scales, and rows (§4.5). The numbers are integers of 64 bits, counted from 1 on for all of these together.
- **A number is never given again,** even when what had it is deleted. Edit operations (§3.6), the recovery journal (§11.11) and people who work together (§8.9) name things by their numbers, and a number given twice would lead them to something else.
  - What goes to another place in one step, as a note to another layer, keeps its number.
  - Whoever adds something to a file by hand gives it any number that nothing else has. The next number that MUTOS gives lies behind the largest one that there is.
- A lane of the timeline and its source node (§3.3) belong together one to one, and have the same number.
- **Ports and parameters have short names of ASCII,** by which edges and files refer to them. Where a node has several alike, as a mixer has a level for every row, the number of the row goes with the name. An edge then stays with its row when the rows are put in another order.
- What a screen shows is another text, in the user's language.

## 4. Time

- Positions on the timeline are stored as **rational numbers in units of beats** (not as integer ticks).
  - A beat is a quarter note, whatever the metre.
  - The numerator and the denominator have 63 bits each. Sums, products and comparisons are exact as long as the result has room, and otherwise the nearest fraction that has. A thousand beats into a song, that lies within $`10^{-16}`$ of a beat.
- They are turned into positions in samples through the tempo map that their lane goes by (§4.4), during playback and export.
- Tempo and metre are data of the timeline too (principle 2). There are as many of each as the music needs, and each lane tells which it goes by (§4.4).

### 4.1 Two bases of time

- There are two bases of time:
  - **Beats:** for what follows the structure of the music, such as notes, automation and the enabling of mixer inputs. They move as the tempo changes.
  - **Seconds:** for the contents of audio clips. Audio that is not stretched in time flows in seconds, whatever the tempo.
- The **internal time** of an audio clip is in seconds. Lanes obtained from the media (the positions of ADM's objects and so on, §11.6) are attached to the clip too, and recorded in the clip's seconds. They move with the clip, and stay aligned with the audio when the tempo changes.
  - Seconds are rational numbers too, so that positions are not rounded when the sample rate changes (§2.3).
- The basis of a clip's **start position** is chosen by the user (principle 5).
  - **Beats by default:** when the tempo changes, the clip's start position moves with the beats, and its contents flow in seconds. The default suits making music.
  - **Seconds can be chosen:** the clip stays at its absolute time whatever the tempo. This serves work that follows a picture (sound effects and dialogue) in making films and animation.
  - The choice is held for each clip, and the default for new clips can be changed in the settings of the project (`clip-basis`, §11.2), since media for music and for a picture can be mixed in one project.
- **A lane can go by no tempo.** Each of its beats then lasts a second, so that notes and controls too can stay with a picture.

### 4.2 The tempo map

A tempo map is a list of points. A point has its beat, the tempo from there on in beats a minute (a binary64 number, as the values of other controls are), and the shape in which the tempo goes on to the next point.

| Shape | The tempo up to the next point |
| --- | --- |
| Held | It stays as it is. |
| Straight line | It goes evenly over the beats to the value at the end of the segment. |
| Curve | It follows a cubic Bézier curve, shaped by two handles, to the value at the end of the segment. |

- **Any course can be drawn.** On the screen, the handles shape a curve, and with more points it comes as close to any other as wanted. The place of a handle is held as a part of the segment, so that the curve keeps its form when its points move.
- **The value at the end of a segment is its own,** not that of the next point. After a ritardando, the old tempo can return at once.
- **Ritardandi by the laws of motion** are such curves exactly (docs/ALGORITHMS.md §2.20). One slows evenly in time, as a body does under a constant force. Another slows as a body braked at a constant power, which is found in runners who come to a stop and in the final ritardandi of music alike.
- **Two kinds of curves are refused,** as no seconds belong to them. By a curve that runs back in time, one beat would have several tempi. A curve that comes down to 0 would take for ever.
- **A tempo tells on which second of the timeline its beat 0 falls,** so that music can begin where a picture has it. Before the first point its tempo holds, and after the last point the tempo of that.

From beats to samples:

- **Seconds are computed in double-double,** about 106 bits. Counted from beat 0, they err by less than $`10^{-25}`$ of the time that the segments from there take (docs/ALGORITHMS.md §2.20).
- **A place in the stream of samples is the nearest sample and the distance from it,** at most half a sample to either side. If it were the sample before and the distance behind that, the rounding of the seconds could move a place that lies on a sample to the one before.

### 4.3 Metre

The metre is a list of points too. A bar begins at each of them, whatever is left of the bar before. An upbeat is a bar in a metre of its length.

**A metre is a list of groups of notes,** and no quotient of two numbers. A group has a number of notes, the number of these that make a whole note, a level, and a name if one wants.

| Metre | Its groups |
| --- | --- |
| 3/4 | 3 quarter notes |
| 7/8 by twos and threes | 2, 2 and 3 eighth notes |
| Three quarters and a sixteenth | 3 quarter notes and 1 sixteenth note |
| 5/12 | 5 of the eighth notes of triplets. The second number need not be a power of two |
| A cycle of strokes, as in a tala or an usul | Its parts, with the names of the strokes |

- **The level tells how much weight the beginning of a group has:** a bar has 0, a group 1, a group within it 2, and so on. The grid and the metronome can show and sound each level and each name in its own way.
- **There may be no metre,** from a point on or throughout. All up to the next metre is then one bar.
- The metre tells which bar and which note of it a beat is, for the display, the grid and the metronome. The time of a beat does not depend on it.

### 4.4 What the lanes hold

A lane holds one of four things. Beside that it has a name and the picture of its instrument (§8.8), and tells what it goes by.

| Lane | What it holds | What its source node gives (§3.3) |
| --- | --- | --- |
| Notes | Notes, in one or more layers | Notes |
| Control | Points with values of one space | Values of this space |
| Audio | Clips, in one channel layout | Audio of this layout |
| Marks | Things that are read and not heard: words, letters for rehearsals, sections, notes to oneself. Each has a place, a length, a sort and what it says | Nothing |

#### What the lanes go by

What a lane goes by is held in **guides,** as many as the music needs.

| Guide | What it holds | What a lane goes by it for |
| --- | --- | --- |
| Tempo | A tempo map (§4.2) | When its beats fall |
| Metre | Metres (§4.3) | Its bars |
| Harmony | Notes above a root, each from its beat on (§4.5) | Its key, its scale, its chords, or something else to which a user gives a name |
| Tuning | Tunings, each from its beat on (§4.5) | How high the names of its notes sound |
| Signs | A table of accidentals (§4.5) | With which signs its notes are written |

- **A lane tells for each of these which guide it goes by, or that it goes by none.** Where it does not tell, it goes by that of the whole timeline.
- So one voice can hurry while another slows down, and one hand play in another key or another metre than the other.
- A guide of notes above a root can serve several purposes at once, as where a lane takes the notes of its key for its scale.
- **Nodes go by guides too,** as a delay goes by a tempo, and a metronome by a metre as well. Which, a node tells as a lane does, and the graph shows it at the node.
  - Where a node does not tell, it goes by that of the instance in which it lies, from the innermost one outwards. Where none of these tells one, a node that gets notes goes by that of their lane, and any other one by that of the whole timeline.
  - **No node of a definition tells the number of a guide,** as that would be something else in another project. Where one has to go by another guide than those around it, the definition has a structural parameter for that, which each instance sets (§3.4).
  - A node whose guide is not there is silent, as is a lane without its tempo (§11.2).

#### Controls

A point of a control has its beat, the value from there on, and the way in which the value goes on to the next point. As in the tempo map (§4.2), a segment has a value at its end that is its own.

| Way | For | Between the two points |
| --- | --- | --- |
| Held | All spaces | The value stays |
| Straight | Numbers, levels, angles, positions, orientations | The value goes straight, as its space has it |
| Curve | Numbers, levels, angles | A cubic Bézier curve with two handles, as for a tempo. An angle follows it as a number, so that a curve can lead round several times |
| Swell | Levels | The amplitude goes evenly, or along a curve of amplitudes. So a sound can come from silence and go there |
| Around the listener | Positions | The direction turns evenly, by the smallest turn, while the distance changes evenly |

What is straight depends on the space:

| Space | A straight way |
| --- | --- |
| Linear, decibels | Equal differences |
| Logarithmic | Equal factors. A curve is drawn over the logarithms too |
| Angle | The shorter way round. Of two ways of 180°, the one on which the angle grows |
| Position | A straight line through the room |
| Orientation | The smallest turn, at an even speed (spherical linear interpolation) |

- Before the first point the control has the value of that, and after the last point the value of this.
- **Ways that have no value in between are refused:** a curve that runs back in time, a straight way or a curve over decibels from silence or to it, as silence is at −∞ there, and a way around the listener that begins or ends at the listener or leads to the opposite side, where no turn is the smallest.
- What lies between two points is computed to within the rounding of binary64 (docs/ALGORITHMS.md §2.21).

#### Notes

Notes have the meaning that MIDI 2.0 gives them (§11.4), and hold more than that has.

| Part of a note | What it holds |
| --- | --- |
| Beginning, length | Fractions of beats, as a score has them |
| When it is played | If it is not played as it is written: how much later or earlier it begins, and how long its key stays down, in beats or in seconds |
| Pitch | A name in an octave, or a number of semitones; none where it has no definite one, as a clap |
| Key or pad | The one that it presses, by a number or by a name such as `snare`. If it does not tell, the key that is nearest to its pitch |
| Channel | A number from 0 on, with no last one |
| Velocity, release velocity | Numbers from 0 to 1 |
| Its own controls | How its pitch moves from where it begins, pressure, the controllers that MIDI 2.0 has for single notes, and others by their names, such as a parameter of an instrument. Each goes over beats or over seconds, from where the note is heard to begin |
| Marks | Whatever else belongs to it, by names: a syllable, a bowing, a finger, a string and a fret, a stroke of a drum |
| Rows | For which number of which row it stands (§4.5) |

**What is written and what is played are apart.** A passage that swings is written straight, and what was recorded freely can be put in order for a score without losing how it was played.

**A pitch is told by a name or by a number.**

| | A name, such as C♯4 | A number, such as 60.774 |
| --- | --- | --- |
| How high it sounds | As the tuning of its lane has it (§4.5) | Just as high: 69 is 440 Hz, and 1 is a semitone, of which an octave has twelve equal ones |
| When the lane takes another tuning | It goes with the tuning | It stays |
| How it is written | As it tells | As the note tells, or else as the key has it (§4.5) |

- **A note can have any pitch.** Numbers are binary64, so that quarter tones, just intonation and any division of the octave can be told by them, and the 32 bits that a pitch has in MIDI 2.0 are kept as they are.
- The way of the pitch within a note is told in semitones too, and sounds the same whatever range of pitch bend an instrument is set to.

**The spelling tells how a note is written:** a letter, by how many semitones its sign raises it, and, if one wants, which sign that is (§4.5).

- What is written and what sounds can differ, as a sharp is no semitone in every tuning. With 31 equal steps to the octave and C at 60, C♯ lies at 60.774: it is written as C♯, and shown as 22.6 cents lower than that.
- A note that tells its height by a number does not tell the octave of its spelling. This is the one in which what is written lies nearest to the pitch: at 60, B♯ is of the third octave, and C of the fourth.

**Velocities and controllers of MIDI are binary64 numbers from 0 to 1,** so that no step of the processing rounds them to 16 or 32 bits.

- The integer $`n`$ of $`b`$ bits is $`n/2^b`$ up to the middle, $`2^{b-1}`$, and $`(n-1)/(2^b-2)`$ above it. This is what the standard's own rule for taking an integer to more bits (Min-Center-Max Scaling) comes to when it never ends. The least integer, the middle and the greatest are 0, 1/2 and 1 with any number of bits, and every integer comes back.
- Registered controllers up to index 31, such as the range of the pitch bend, and the pitch that MIDI 2.0 has as a controller of single notes are numbers of a fixed point. They are $`n/2^b`$ throughout.
- The handles of a controller's curve lie from 0 to 1 as well. The curve then never leaves this range.
- The controllers of whole channels, such as the sustain pedal, lie beside the notes in the same layer.

#### Takes

| | Lane of notes | Clip of audio |
| --- | --- | --- |
| Where the takes lie | In layers of the lane | In the clip |
| Where another take begins to be heard | At a beat | At a second of the clip |
| What happens there | Each note sounds to its own end, by the take that was heard where it began. The controllers have the values of the new take from there on | The takes go over into one another by a crossfade, half of it before the place and half behind |

- Notes follow the beats, and their takes do so too. The place at which one take of audio follows another stays at the same sound, whatever the tempo.
- Where nothing is chosen, the oldest take is heard.

#### Clips of audio

| Part of a clip | What it holds |
| --- | --- |
| Place | A beat or a second of the timeline (§4.1), and the second of the clip that falls there |
| Part that is heard | From one second of the clip to another |
| Takes | For each, the medium by its hash, the channels of it that are taken, the part of it, and where in the clip that lies |
| Level | Decibels, and points over the seconds of the clip that raise or lower it, such as those that make each word of a song as loud |
| Fades in and out | A length in seconds, and a shape: straight, of equal power, or a curve |
| Values for lanes of controls | Points over the seconds of the clip, such as the positions of ADM's objects (§11.6) |

- **Any second of a clip can be the one that stands at its place,** not its beginning alone. A breath may come before a sung note: with the second of the note at the beat, the note stays on the beat when the tempo changes, and the breath comes as long before it as it did.
- The seconds of a clip, those of its takes and fades among them, count what is heard.
- Clips that lie over one another are summed. A crossfade between two clips is the fade out of the one over the fade in of the other.
- **Values that come with a clip take the place of the lane's own** while the clip is heard. Where two clips have some for the same lane, those of the clip that began last count.

### 4.5 Scales, keys, chords, tunings and rows

**A scale, a key, a chord and a tuning are all notes above a root, and have one form.** They are data, and no entries of a closed list. Users add their own, and a project holds the notes themselves and not a name alone.

| Part | What it holds |
| --- | --- |
| Name | What it is called |
| Notes | For each, how many semitones it lies above the root, which may be any number. If one wants, how it is written, as a letter so many letters above that of the root and by how much it is altered there, and what it is called, such as Sa or nem |
| Notes going down | Where they are others than those going up, or in another order: as they are played, from the top |
| Period | After how many semitones all of it repeats: 12 for an octave, or another number, or none |
| Remarks | Other names, where it is from, and what else there is to say. Nothing is computed by them |

So a scale can have twelve equal steps, repeat at the octave, and be the same in both directions, but need not. In many maqamat the notes of the next octave are others ([Abu Shumays 2013](https://doi.org/10.1525/mts.2013.35.2.235)), the tunings of gamelans differ from one to the next ([Alves](https://pages.hmc.edu/alves/laras.html)), and some scales repeat at the twelfth.

**The form serves for four purposes, of which one alone changes the sound.**

| Purpose | What it decides | For instance |
| --- | --- | --- |
| Key | The signature, and how notes are written that do not tell it | C minor |
| Scale | Which notes are taken: those that a keyboard marks, and by whose steps a melody is moved | The altered scale over a chord of G7 |
| Chord | Which notes sound together, with the lowest one if that is not the root | C over E |
| Tuning | How high the names of notes sound | Pure thirds, with A at 415 Hz |

- The key and the scale are apart, as a scale such as the altered one mostly belongs to one chord alone. If it were the key, the signature and the spelling would change just there.
- **Each of them can be none,** from a beat on or throughout.

#### How notes are written

A note that does not tell its spelling gets it from the key in which it begins, and is written as it sounds:

- It has the letter of the note that lies nearest to it, among those of the key and those of the harmonic chromatic scale. What its pitch has beyond this note belongs to its sign.
- The harmonic chromatic scale has beside the major scale the minor second, the minor third, the augmented fourth, the minor sixth and the minor seventh above the root. On C these are D♭, E♭, F♯, A♭ and B♭. Where the key has a note of its own as high as one of the twelve, that one counts.
- A quarter tone can lie halfway between two of these notes. It takes the letter that it alters less, or else the lower one. In C major the one above C is C raised by a quarter tone, and the one below E is E lowered by one.
- Where a piece has no key, it has no signature, and its notes are written as in C major.

#### Signs

**Several signs can alter a note by as much.** A flat turned round, a flat with a stroke and a koron all lower a note by a quarter tone, in different traditions.

- A table of signs has for each its name, by how many semitones it raises a note, and what is drawn. The names of what is drawn are those of [SMuFL](https://www.w3.org/2021/03/smufl14/), the layout that fonts for music have in common.
- MUTOS has tables for the usual signs, for quarter tones by flats turned round and by arrows, for Arabic, Persian and Turkish music, and for commas. Users add their own signs and tables.
- A note that does not tell its sign gets the first one of the table that alters it by as much.

#### How chords are written

**How chords are written is data as well,** as it differs from school to school and from one person to the next. A major seventh is written M7, maj7 or △7, a half-diminished chord m7♭5 or ø, and a root by its letter or by its degree in the key.

- It is apart from what a chord holds: its root, its notes and its lowest one. Another way to write chords changes none of these.
- Users change the ways that MUTOS brings, and add their own.

#### Tunings

A tuning has a scale, its root, and one note whose frequency is told, such as A in the fourth octave at 440 Hz.

- Its scale has as many notes as the piece needs names, such as 21 for the seven letters, each without a sign, with a sharp and with a flat. C♯ and D♭ can then differ.
- For a sign that the tuning does not have on a letter, the note with the nearest sign counts, and equal semitones tell what the two signs differ by.
- Without a tuning, an octave has twelve equal semitones, and A has 440 Hz.
- Heights are computed in double-double (docs/ALGORITHMS.md §2.22).

#### Rows

**Music without a key can have an order of its own.** A row puts the notes of a scale into an order, as twelve-tone technique does.

| Part | What it holds |
| --- | --- |
| Row | The scale whose notes it orders, and their numbers one after the other. It may leave some out, and have others more than once |
| Statement | A row in one of its forms, at one place of the music. Each note tells for which number of which statement it stands |

A form multiplies the numbers of the row and adds to them, counted round, and tells where the row begins and which way it is read:

| Form | Multiplied by | Read |
| --- | --- | --- |
| Transposition | 1 | From the beginning |
| Inversion | −1 | From the beginning |
| Retrograde | 1 | From the end |
| Retrograde inversion | −1 | From the end |
| Fourths and fifths for semitones | 5, 7 | Either way |

- **A row need not have twelve notes, nor any notes.** It can order the 24 quarter tones, the five notes of a slendro, and just as well a list of lengths, levels or ways to play.
- As each note tells its place, a screen can show which form it belongs to, and whether it is the note that the form asks for.

#### The library

**MUTOS brings more than 500 scales, chords and tunings.** They are files of the same form as the scales of a project, so that any project's file of scales can serve as a library too.

| Group | Number | Mainly from |
| --- | --- | --- |
| Modes, scales of five notes, blues and jazz | 49 | Aebersold, Hutchinson |
| Modern composers, and scales by Western names | 34 | Messiaen, Busoni, Ring |
| Chords | 80 | MusicXML, Musical MIDI Accompaniment |
| Temperaments, and tunings by ratios | 66 | Barbour, Benson, Gann |
| Ancient Greece and Byzantine chant | 29 | Chalmers, Panteli and Purwins |
| Arabic maqamat, Turkish makams and Persian dastgahs | 85 | MaqamWorld, Güler and Göktaş, and Signell, Ederer and Farhat as Between Frets cites them |
| Hindustani and Carnatic music | 130 | Tanarang, karnatik.com |
| Japan, China, Java, Bali and Thailand | 40 | Koizumi, Duran, and the database of measured scales of McBride and others |
| Africa and Jewish music | 16 | Kebede, Abate, Wikipedia |

- **Each scale tells where it is from,** what else it is called, and what else there is to say of it. The files begin with the sources and where these are found.
- A project that takes a scale takes its notes along, so that it sounds the same whatever becomes of the library.
- A raga, a maqam or a dastgah is more than its scale. The library calls what it has the scales of ragas and of maqamat.
- Tunings that were measured are those of one instrument or the mean of several, and say which.
- Heights are worked out from what defines them, such as a ratio or a part of a comma or of an octave, and are rounded once.
- **What a second way leads to as well, the tests compare with it.** The modes are the notes of their scale from another one on, a meantone tuning is a chain of equal fifths, ragas have the notes of their melakartas, and makams have the signs of their theory alone on their usual roots.
- What a rule makes needs no file: any period in equal steps, chains of fifths, the modes of a scale, and the 72 melakartas.

## 5. Real-time processing

The audio thread does not allocate memory, wait for locks, make system calls or do I/O. The only exceptions are the waits that the APIs of audio devices require (§8.2), the synchronization with the processes of plugins (§10.4), and the waits of the threads that compute one block together for one another.

- **From an edit of the graph to its effect:** edit operations reach the audio process from the core process (§8.4), where they are compiled into a schedule on a thread that is not real-time, and then published to the audio thread.
  - The publication passes slots, allocated beforehand, by index, and the audio side takes a slot with `Mutex::try_lock`. This method needs no unsafe code.
  - An old schedule is sent back to the side that is not real-time before it is dropped; nothing is freed on the audio thread.
- **Detecting allocations:** a `GlobalAlloc` wrapper of MUTOS's own aborts when memory is allocated on the audio thread. Tests and fuzzing always enable it.
- **Parallel execution:** counters of the DAG's dependencies hand the processing out to worker threads.
- **Thread priorities** (which depend on the system, so they follow the separation of files of §8):
  - Windows: MMCSS (`AvSetMmThreadCharacteristics`).
  - macOS: Audio Workgroups (`os_workgroup`). Without them, worker threads drop to the efficiency cores on Apple silicon.
  - Linux: SCHED_FIFO, first by `sched_setscheduler` directly, then through rtkit where that fails (§8.3).
- **The floating-point environment is never changed.** MUTOS does not change the rounding direction, FTZ and DAZ (the MXCSR of x86-64 and the FPCR of AArch64), or the masks of exceptions. In Rust, changing them is undefined behaviour, unless they are changed within one `asm!` block and restored by its end.
  - Subnormal numbers are avoided by structure. A recursive state (the state of an IIR filter, a delay line with feedback, an envelope, a smoother and so on) is set to 0 where its absolute value falls below a threshold (`flush-below`, by default $`2^{-500}`$). What the rule takes away is part of the error that a node bounds (§6.1). The threshold is a setting of the project (it affects the sound of the output, so principle 5 saves it in the project), and 0 sets nothing to 0. docs/NODES.md §1.4 gives the details.
  - The tests give every recursive state small values near the subnormal range, adversarially, and check that no state carries a subnormal number from one block to the next.
  - Third-party plugins run in other processes (§10). In those processes too, the host's side does not change the floating-point environment, and subnormal numbers are left to the plugins (many of them, like JUCE's plugin template, set and restore the environment themselves within their processing).

### 5.1 Disk I/O

- Audio media are streamed by a worker thread dedicated to I/O in the media reader process (§11.7), which reads ahead into a lock-free ring buffer in shared memory, and the audio thread only reads from it. The audio thread never waits for I/O.
- The first implementation reads in the usual way on the worker thread (`pread` on Linux and macOS, `ReadFile` on Windows).
- **io_uring (Linux) and IoRing (Windows) are not used.** A DAW's streaming is bound by bandwidth, not by the number of system calls.
  - 200 stereo tracks at 96 kHz and 24 bits, for instance, take about 115 MB/s, which reads of 256 KiB make in about 450 calls a second. A system call costs a few microseconds, so io_uring could save only about 0.1 % of the CPU's time. Its advantages (submitting operations together, fewer context switches) tell only where tens or hundreds of thousands of small I/O operations are made each second.
  - Operations submitted through io_uring pass no check of seccomp, so the processes of plugins and the media reader are forbidden it (§10.2). Reading media through it would mean moving the reading alone into a process of its own.

### 5.2 Prerendering

- To make playback lighter, **prerendering** writes the output of a part of the graph (a subgraph, a node, the upstream of a mixer's input and so on) to an audio file beforehand, and playback reads the file. It is the idea of a video editor's render cache. It behaves as if the whole graph were being processed.
- When anything that affects the output changes (the graph, parameters, the states of plugins and so on), the part concerned is made again. **A stale prerendered output is never used silently.**

#### The principle: prerendering is as accurate as playback

- Playback with prerendered outputs and playback without them are held to **the same bounds of error** (§6). Prerendering is an optimization; it does not change the meaning of the graph (principle 1).
- This needs two premises:
  - **Independence of block length:** rendering in the background is efficient with a block length other than playback's. A node that computed something else at another block length, such as a parameter that moved once a block, would sound different when prerendered (§6.2).
  - **The result computed continuously is the right one:** when the playback position moves, the internal state of each node is usually cleared before computing again (the reset of docs/NODES.md §1.1). The tails of reverbs and the like then sound different from a computation continuous from the start of the song. A prerendered output holds the result computed continuously from the start, so its tails are right even where playback starts in the middle. **As in export, the result computed continuously from the start is the right one.** The user interface shows that the sound just after the playback position moves, where there is no prerendered output, is an approximation.
- Tests measure the output with prerendering and the output without it against one reference (§13.4).
- **Parts that contain third-party plugins** have no bound of error (§6.2), so that nothing limits how far their prerendered output and the computation in real time may differ. A plugin's output can change at every computation in the first place, and a prerendered output is one realization of it.

#### Keys and invalidation

- A prerendered output has, for each output port, **the hash (SHA-512, §11.5) of everything that decides the output as its key**, and is not used unless the key matches. The key includes:
  - the structure of the part (the nodes and edges of the expanded subgraph) and the values of all its parameters (the whole space of settings, principle 5);
  - its inputs: the outputs upstream (the key of the upstream where it is prerendered, otherwise, recursively, the key of the upstream part), the contents of the lanes of the timeline over the range concerned, and the hashes of the audio media;
  - the sample rate of the project, and its other settings by which the part is computed; the guides that the part goes by (tempo, tuning, metre and so on, §4.4), with the scales of these;
  - the identifiers, versions and states (below) of the plugins;
  - the build of MUTOS, as another build may compute more accurately, or put right what was wrong. The level of the instruction set is not in the key, as every level is held to the same bounds (§6.1).
- **Invalidation by range of time:** an edit on the timeline changes the output from the time of the edit on, and before it as far as the part looks ahead. Once its latency has been taken off, a filter of linear phase or a lookahead responds before the edit begins. What is invalidated therefore begins at the time of the edit, less all the latency between what was edited and the output, and less the reach of the filter where a clip is resampled.
  - Processing with internal state can carry a change at one time into everything after it (a delay with feedback, self-oscillation, the state of a compressor and so on). The length of a tail (docs/NODES.md §1.1) is the time from silence at the input to silence at the output, not the reach of a change. By default, everything from there to the end of the project is invalidated.
  - **The old output may be used again from some time on** where it stays within the bounds promised. The internal states of the computation made again are compared with the old one's snapshot of the same time. The bounds of the nodes' responses tell how much of that difference can reach any later output. Where this and the old output's own error together lie within the bounds, the old output serves from there on.
    - Nothing bounds that for parts that amplify differences, nor for those that contain plugins, whose internal states cannot be read. They are always made again to the end.
- **Detecting changes of a plugin's state:** changes of parameters arrive as events, but the internal state of a plugin (samples loaded through its GUI, settings not exposed as parameters) may be invisible.
  - Notifications of a changed state, such as CLAP's `clap_host_state.mark_dirty` and VST3's `IComponentHandler2::setDirty`, invalidate.
  - Operations made while a plugin's GUI is open are taken as possibly changing its state, even without a notification. When the GUI is closed, the state is saved (`getState` and the like) and hashed, and a hash different from before invalidates.
- What depends on input in real time (device inputs, external MIDI devices) is not known beforehand, so it is not prerendered. An analysis of the graph finds it automatically, and the user interface shows it.

#### Rendering

- A process of its own (§8.4) renders in the background, giving priority to what lies ahead of the playback position, without hindering the audio thread (§5). If it crashes, playback goes on. Exports to files are made by a process of the same kind. The priority of the threads and the share of the CPU that rendering may use are settings.
- **Resuming in the middle:** rendering again from an invalidated time needs the internal states at that time.
  - MUTOS's own nodes save **snapshots** of their internal states (docs/NODES.md §1.1) at regular intervals, from which rendering resumes. What follows is held to the same bounds as a rendering without a break.
  - What a plugin saves as its state is its parameters, not the internal state of its DSP. Parts that contain plugins are rendered again from the start by default. Instead, resuming after a computation of a given length beforehand (pre-roll) can be chosen (principle 5); the seam is then shown not to match.
- **Second instances of plugins:** the instance of a plugin used for playback cannot render in the background at the same time. Rendering uses another instance with a copy of the state (in the offline mode of processing: CLAP's render extension, VST3's `kOffline`). Plugins that load large sample libraries can use twice the memory, so whether to use a second instance is a setting for each plugin.

#### Switching during playback

- Ranges that have a valid prerendered output are read from the files (with the reading ahead of §5.1). Meanwhile, the nodes of the part are not computed.
- On entering a range without a prerendered output, playback switches to computation in real time. The internal states at the switch are restored from snapshots for MUTOS's own nodes. The switch is made where the rendering took one, so that the computation goes on from the states that gave the prerendered output, and the sound does not jump even where a loop amplifies small differences (§6.2). For plugins, a computation beforehand is made in the background. What happens when it is not ready in time (outputting silence, or clearing the state and computing) is a setting.
- **Delay compensation does not change with prerendering.** A prerendered output is saved with the delay of its part (§3.5) removed, aligned with the timeline. Playback delays it by just the delay that the computation in real time would have. Prerendered outputs become invalid at every edit and valid again when made again; were delay compensation to change with them, the delay would change during playback, making the sound jump and the latency of monitoring waver (the premise of §3.5 is kept).
  - **Only frozen parts can lower the delay.** Parts that the user explicitly freezes (bundled into the project, below) can be taken as having a delay of 0, and delay compensation computed again. Freezing and unfreezing are edits of the graph (§3.6), which compile the schedule again. Freezing a part that contains a limiter with lookahead or a linear-phase EQ lowers the delay of the whole (the latency of monitoring). Delay compensation only aligns the paths, so the sum is the same.

#### Storage and size

- Prerendered outputs are saved as BW64 (§11.6) of f64, so that saving them adds no error.
  - Sizes: 768 kB a second at 48 kHz in stereo, about 2.8 GB an hour. 200 stereo outputs at 96 kHz are read at about 300 MB a second.
  - The environment assumed is an NVMe SSD, which reads several GB a second, so the amounts above set no limit. SATA SSDs (about 500 MB/s) and hard disks may fall short, so the bandwidth of reading is measured, and the user interface shows where it falls short.
  - The costs that remain are space and the amount written to the SSD (its endurance). Every edit rewrites from the time of the edit to the end, so the writes are heavy while editing goes on. Rendering again starts only after edits have stopped for a given time (the time is a setting, principle 5).
- By default, prerendered outputs are a **disposable cache**, kept in a folder of caches outside the project and not in the manifest (§11.2). The limit of its size and the method of eviction (the least recently used first and so on) are settings.
- **Bundling into the project (freezing):** where the user chooses, prerendered outputs are saved in the project as audio that MUTOS makes (§11.6). The part can then be played even in environments that lack the plugins.
  - Where the plugins are missing and the upstream or the parameters of the part are edited, it cannot be made again. The old output is never used silently: MUTOS shows that it is stale, and the user chooses whether to use it (principle 5).

#### Choosing what to prerender

- Both an explicit choice by the user and an automatic choice exist. The automatic choice picks parts by the weight of their computation (the measured processing time of each node) and the frequency of their edits.
- The automatic choice works only while the computation has little time to spare. It begins with the parts that are heavy and have not been edited for a while, and stops once there is time to spare again. Rendering with time to spare would only wear the SSD.

## 6. Accuracy

What MUTOS promises of an output is its **accuracy**: how far it may lie from the exact result of the project's settings. Of two outputs, the one nearer to the exact result is the right one, whatever form, machine or version gave the other.

**Accuracy is a matter of numbers alone.**

- **Whether a person can hear an error MUST NOT decide anything about accuracy** (in the sense of RFC 2119): no tolerance, no band for which a promise holds, no default and no choice of a method goes by the audible band, by listening tests or by a model of hearing.
- **At any sample rate, the promise covers the whole band from 0 Hz to the Nyquist frequency:** at 768 kHz, up to 384 kHz. It holds at extremely low frequencies and right below the Nyquist frequency as it does between.
- **Only bounds that can be proved count.** They contain the errors of the method (truncation, interpolation, discretization, aliasing) as well as those of rounding (§6.3). A maximum measured at sample points, statistics or a factor from experience takes the place of none.
- Scales of hearing may still be an **objective** that a user chooses, such as a weighting for automatic equalization or a loudness standard (docs/NODES.md §3.4). They decide what is computed, not how accurately.

### 6.1 How accuracy is checked

- **Each part promises bounds of its error,** not an order of operations (docs/ALGORITHMS.md). A part (a sum, a filter, a resampler and so on) may have many forms: the portable one, one for each level of instruction set, one for several signals side by side, one for short blocks.
- **The tests measure each form against a reference itself,** never against another form, as an error that two forms share would pass such a comparison unseen.
- **The reference** computes the definition anew, exactly or in at least twice the precision of binary64, or comes from mpmath. What it takes from the code that it measures, such as the coefficients of a plan, has tests of its own against mpmath.
- **The bound is that of the worst case,** from an analysis of the errors. No input may pass it, and it holds for any order in which a form may take the operations. It alone decides whether an output is right.
- **The root mean square of the error over noise is a check beside the bound, and no promise.** It is compared with what independent roundings add up to. That is a model and proves nothing. But the worst case lies far above the usual error, so that a form that loses a few bits without need stays within the bound, and this check finds it.
- **Both ends of the band are tested:** signals at 0 Hz, right above it, right below the Nyquist frequency and at it, and filters designed there. Digits cancel there more than anywhere else (§6.3).
- **Equal results MUST NOT be asked for** (in the sense of RFC 2119) by the design, a test, a baseline or a review: neither of two forms, levels, processors, builds or versions, nor of two runs that divide the work in other ways (§6.2).
  - They are no evidence that a result is right.
  - Whoever asks for them keeps one sequence of rounded operations, though another be faster or more accurate.

### 6.2 The division of the work changes the rounding alone

- The block length, the timing of the threads, prerendering (§5.2), snapshots and the level of the instruction set decide how the work is divided, not what is computed. Every output lies within its bounds whatever they are, so that two of them differ by no more than both bounds together.
- **Independence of block length:** a node computes the same thing whatever the host's block length (the period of the device, the unit of export), so that prerendering and export mean what playback means.
  - A node that processes in units of a fixed length internally (partitioned convolution by FFT, an STFT and so on) holds that length apart from the host's block length, as a setting of its own. An internal buffer absorbs the difference from the host's blocks, and it is reported as delay.
  - The times at which parameters are smoothed and coefficients computed again are decided by positions in samples too, not by the boundaries of blocks.
  - Tests render one project with different block lengths, one sample included, and measure each output against the reference.
- **The sum of each mixer is taken over a binary tree, not in the order in which threads finish.** The partial sums are scheduled as nodes of the graph, and any thread can compute one as soon as both of its children are ready.
  - The parallelism is the same as summing in the order of completion, and the bound of the error falls from the $`O(N \varepsilon)`$ of sequential addition to $`O(\varepsilon\,\log\,N)`$.
  - Why not the order of completion: there is no atomic addition of f64, so it would need a lock or a CAS, and the cache line of the bus would move between cores N times. What it would save (the additions left after the last input) is about 0.1 % of a block's period.
- **Where a loop amplifies differences,** as feedback through a nonlinear node can, every rounding grows with time, until a bound of the output itself says nothing. MUTOS promises **a bound for every single step** there: no step lies farther than that from the exact step from the same state and input. The whole run is then an exact run of a system that is disturbed by no more than so much at each step.
  - Tests read the state before each step, take one step from there by the reference, and compare.
- **Making a fault again:** fuzzing records the input, the settings and the order in which the threads took the nodes, and can run them again in that order.
- **Third-party plugins have no bounds of error.** They may use random numbers and time internally, and what they compute is not known.
- **The result computed continuously is the right one:** the exact result is that of a computation from the start of the song. The output computed with internal states cleared, just after the playback position moves, is an approximation of it (§5.2).

### 6.3 Exact results, and the errors of a method

Every node defines its exact result by a formula, and its bounds contain every departure from it. docs/NODES.md §1.9 lists them.

- **A computation on samples** (sums, gains, matrices, delays by whole samples, recursions, windows) has the formula of its samples as its exact result. Rounding is its only error.
- **Processing that is defined in continuous time** (analog filters, distortion, delays by fractions of a sample, oscillators, conversion between rates) has this as its exact result: the processing of the band-limited signal that the samples stand for, of which the part up to the Nyquist frequency is sampled. Discretization, truncation, interpolation and aliasing all count as errors.

#### Aliasing

- What folds into the band is bounded **as a sum, through all stages,** at every frequency from 0 Hz to the Nyquist frequency. The attenuation of each stage's stopband by itself promises nothing of that sum.
- The bound holds for the coefficients as they are rounded, and between the points at which it is evaluated (docs/ALGORITHMS.md §2.1).
- Where a rate is converted in several stages, the one beside the lowest rate stops everything from that rate's Nyquist frequency on. A halfband does not serve there, as its response at that frequency is 1/2 or more.

#### The transition band is shown

- A filter of finite length has a band, between what it passes and what it stops, in which its response falls from 1 to 0. MUTOS puts it right below the Nyquist frequency and tells its width in hertz.
- The length of the filter in seconds alone decides that width. With half a length of $`T`$ seconds and an attenuation of $`A`$ dB, a Kaiser window needs some $`(A - 7.95)/(14.36 \cdot 2T)`$ Hz: about 1 kHz for 150 dB and 5 ms.

#### How coefficients are held

- Rounding a coefficient to binary64 counts as an error too. However exact a design is, its output is not where the rounded coefficients respond otherwise.
- The poles of a filter with a low cutoff frequency crowd at $`z = 1`$, and those of a high one can crowd at $`z = -1`$. There the sum of its coefficients is as small as the square of the distance, and rounding them loses it. Sections are therefore held by how far $`z`$ is from the nearer of the two points, in twice the precision (docs/ALGORITHMS.md §2.3).

| Cutoff frequency, cycles per sample | Error of the response where five coefficients are rounded to binary64 | As MUTOS holds them |
| --- | --- | --- |
| $`10^{-2}`$ | $`10^{-14}`$ to $`10^{-13}`$ | less than a quarter of a rounding |
| $`10^{-4}`$ | $`10^{-10}`$ to $`10^{-9}`$ | the same |
| $`10^{-6}`$ | $`10^{-7}`$ to $`10^{-5}`$ | the same |
| $`10^{-8}`$ | $`10^{-2}`$ to $`10^{-1}`$ | the same |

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
    - **AUv3:** only Swift can handle it, so it is written in Swift, as a host process of its own (§8.4).
    - **Layout checks:** so that the declarations by hand cannot drift from the real headers, a small program in C23 checks with `static_assert`, against the headers of CLAP and of the VST 3 C API, the size and alignment of each structure and the offset of each member. The expected values come from a table generated from the Rust definitions (as Keptone's `tests/layout/` does).
  - Swift's compiler comes with Xcode and is not upstream LLVM: the frontend for macOS alone is the exception to "LLVM's toolchain on every system" (§9).
- **Assembly** follows the policy of Keptone, as §7.2 sets out:
  - **Kernels** are written as **naked functions** (`#[unsafe(naked)]` and `naked_asm!`, stable since Rust 1.88), in one Rust file for each architecture and level of instruction set (`mutos-kernels/src/x86_64/avx2.rs`, `aarch64/neon.rs` and so on).
  - **`asm!` in ordinary functions** is used only for small things that the compiler cannot express (reading the time-stamp counter in benchmarks, for instance). It is not used to change the floating-point environment (§5).
  - **No intrinsics (`core::arch`).** The portable forms leave optimization to the compiler, and the hand-written forms show exactly the instructions that they execute.
  - The parts in C, C++, C# and Swift (the frontends, the layout checks, the host of AUv3) hold no assembly.
  - **`.S` files** are allowed only where a naked function cannot do (none so far). They would then follow kiral's build.rs.
  - Each kernel first has a portable form in Rust. A form in assembly is added only with **a measurement showing the portable form slower**, made with `mutos-tools bench` in the dist profile (§9), and is tested against the reference (§6.1) at each level of instruction set.
  - Assembly pays most in resampling, the FFT and partitioned convolution, and the filters of oversampling. Sums and gains are bound by memory, and the compiler's automatic vectorization usually suffices for them.
- **Unsafe code:** a call of assembly or of an operating system's function is one operation in one unsafe block, with a comment that says why it is sound. Crates that need no unsafe code forbid it at their roots.
- **Lints:** those of kiral (`missing_docs`, `clippy::pedantic`, `undocumented_unsafe_blocks`, `multiple_unsafe_ops_per_block`, `as_conversions` and others denied).

### 7.1 Assembly for AArch64

- Assembly for AArch64 is shared among Windows, Linux and macOS where it can be. Optimizations particular to Apple silicon are kept in files of their own, chosen by a branch at run time.
- Files are divided by **features of the instruction set**, not by system or product (`neon`, `dotprod`, `i8mm`, `sme` and so on). SME, for instance, is a standard extension of Arm, not Apple's own, so the same file will serve as it is once AArch64 machines with Windows or Linux support it.
- **Apple's undocumented AMX instructions are not used.** The hardware for matrix operations is reached through SME, by an official path.
  - **SME:** Arm's standard extension, available from M4 on, written as files of their own for each feature (`sme.rs` and so on) in `mutos-kernels/src/aarch64/`. It is measured when the matrices of spatial audio (§2.4) are made.
  - **Accelerate (vDSP, BLAS) is not used.** It states no bound of its error, so that the accuracy that MUTOS promises (§6) could not be checked.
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

Two things are kept apart here: the instruction set that the builds assume (the **baseline**), and the set of kernels that is chosen at run time to suit the processor (the **level**).

#### The baseline of the builds

| Architecture | Baseline | Features above it |
| --- | --- | --- |
| x86-64 | **x86-64-v3** (AVX2, FMA, BMI1, BMI2, F16C, LZCNT and MOVBE) | AVX-512, chosen at run time |
| AArch64 | **NEON** (with FMA) | dotprod, i8mm, SME and so on, chosen at run time (§7.1) |

- x86-64-v3 is the baseline of Keptone and ADLplug-Next as well. Every x86-64 machine that runs a DAW in 2026 has it.
- With FMA in hardware, `f64::mul_add` is one instruction in the portable forms, which makes them fast. Rust does not contract floating-point operations (into FMAs) by itself, so FMAs come from explicit `mul_add` and from the kernels in assembly.
- A build for x86-64-v4, which assumes AVX-512, is made as well.
- The kernels of each level are measured against the reference (§6.1). Levels that no runner has (AVX-512 and so on) are tested under Intel SDE (as Keptone's `ci/emulated.sh` does).

Every build for x86-64 changes two tunings of LLVM (`.cargo/config.toml`). Neither affects code for which AVX-512 is not enabled.

| Setting | Purpose | Reason |
| --- | --- | --- |
| `-prefer-256-bit` | Vectors of 512 bits are used | LLVM prefers vectors of 256 bits by default for x86-64-v4 and for Intel's processors, even where AVX-512 is enabled |
| `+prefer-no-gather`, `+prefer-no-scatter` | The portable forms take no gathers and scatters | How fast these are differs greatly from one processor to the next. On some, such as Intel's Ice Lake with the microcode against Gather Data Sampling, they are slower than single loads and stores |

- rustc warns that it does not know these features. The warnings are expected (rust-lang/rust#162235).
- A kernel that takes gathers is written in assembly, for the processors that a measurement shows to gain by them, and chosen at run time (§7.1).
- `ci/targets.sh` checks that in the build for x86-64-v4 the portable forms take vectors of 512 bits and neither gathers nor scatters.
- **Vectors on the stack.** A loop with more vectors than there are registers keeps some of them on the stack, which LLVM aligns to no more than 16 bytes there. Whether a vector of 256 bits lies across two cache lines is then up to the functions that call the loop's, and the same stages of the Fourier transform took up to 1.15 times as long. These stages therefore hold a place that asks for 64 bytes, by which the compiler aligns their stack (`aligned::frame`).

#### The levels

A plan is made for one level, and holds its coefficients laid out for the kernels of that level. Unless told otherwise, it takes the level that goes with the kind of the processor:

| Level | Processors | How it takes vectors |
| --- | --- | --- |
| `portable` | Only where it is asked for | Rust alone. Making vectors is left to the compiler |
| `neon` | AArch64 | 128 bits |
| `avx2` | x86-64 without AVX-512, except Zen 3 | 256 bits |
| `avx2-zen3` | AMD's Zen 3 | As `avx2`, but for the first stage of the Fourier transform |
| `avx512` | AMD's Zen 5 in desktops, in servers and in Strix Halo | 512 bits wherever the data fill a vector |
| `avx512-intel` | Intel's from Sapphire Rapids on | As `avx512`, but for the first stage of the real Fourier transform and for the hyperbolic functions (ALGORITHMS §2.9) |
| `avx512-halves` | AMD's Zen 4, and Zen 5 in Strix Point and the like | As `avx512`, but for the elliptic halfbands, the IIR filters of one signal and short cascades of them for several, and the first stage of short Fourier transforms on 256 bits |
| `avx512vl` | Intel's before Sapphire Rapids | 256 bits alone, with the 32 registers that AVX-512 adds |

- **Every level is held to the same bounds of error** (§6.1). The kernels of a level may take the operations of a part in an order of their own.
- **Levels are never chosen by timing them.** The kind of the processor alone decides. AMD's processors tell the width of their units by CPUID (leaf 0x8000001A, the bits FP256 and FP512). Zen 3, and Intel's processors before Sapphire Rapids, are told by lists of their families and models, neither of which will grow. What instructions a processor has does not decide, as virtual machines hide some of them.
- What lays out the coefficients and calls the kernels is the same for every architecture (`mutos-kernels/src/arch/`). The files of each architecture hold the naked functions.
- The levels themselves, and how a processor's is told, are in `mutos-math`, the lowest of the crates that have kernels. Each crate chooses its own kernels for a level.

#### How the processors differ

There are several levels because the same instructions are held up in different places on different processors. Six kinds, all in servers, were measured (Zen 3, Zen 4, Zen 5, Ice Lake, Emerald Rapids and Granite Rapids). The others go with the one that is nearest to them by its units.

| Processors | How they compute vectors of 512 bits | What it means for the kernels |
| --- | --- | --- |
| Zen 5 in desktops, in servers and in Strix Halo | They have units of 512 bits, two of them for shuffles, and those for additions apart from those for products | 512 bits are the fastest |
| Intel's from Sapphire Rapids on | They have units of 512 bits, but one port alone takes shuffles, and additions go to the same two ports as products | Stages with many shuffles are held up |
| Zen 4, and Zen 5 in Strix Point and the like | In two halves of 256 bits | The arithmetic is no faster. The gain is only that there are half as many instructions |
| Intel's before Sapphire Rapids, in servers | Their clock falls meanwhile (by a fifth on Ice Lake) | All that runs beside slows down too |
| Intel's before Sapphire Rapids, in clients | They have only one unit for 512 bits, where there are two for 256 | No gain |

What they have in common is the limit on reading. Most processors read no more vectors in a cycle than they multiply, so a kernel that reads a number for each multiplication waits for its reading. With AVX-512, most of the coefficients of several signals side by side therefore stay in the 32 registers. The windowed halfbands read each input once, and use it for two vectors (ALGORITHMS §2.1).

#### What was measured

The time at the level that each processor takes, where that at `avx2` is 1 (less is faster; blocks of 512 samples; medians on GitHub's runners):

| Work | Zen 5 | Granite Rapids | Emerald Rapids | Zen 4 | Ice Lake | Zen 3 |
| --- | --- | --- | --- | --- | --- | --- |
| Level | `avx512` | `avx512-intel` | `avx512-intel` | `avx512-halves` | `avx512vl` | `avx2-zen3` |
| Edge of 1579 taps (ALGORITHMS §2.1), decimating by 2 | 0.50 | 0.54 | 0.50 | 0.97 | 1.00 | 1.00 |
| IIR filter, 8 sections, 2 signals | 0.53 | 0.64 | 0.64 | 0.90 | 0.97 | 1.00 |
| Complex Fourier transform, 1024 numbers | 0.70 | 0.78 | 0.77 | 0.92 | 0.97 | 0.98 |
| Real Fourier transform, 1024 numbers | 0.62 | 0.73 | 0.72 | 0.92 | 0.96 | 0.99 |
| Elementary functions, the mean of 13 (ALGORITHMS §2.9) | 0.66 | 0.85 | 0.85 | 0.86 | 1.01 | 1.00 |
| In a chain | 0.74 | 0.92 | 0.91 | 0.93 | 0.97 | 1.00 |

"In a chain" is a filter, an oversampling and a convolution that run in turn, as one thread of a graph of nodes runs them.

**Intel's from Sapphire Rapids on (`avx512-intel`).** Half of the instructions of the Fourier transform's first stage are shuffles, which hold it up on Intel's processors, as only one port takes them. For real transforms, the first stage therefore takes this form:

- It takes the pairs of a real part and an imaginary one apart not by shuffles, but by masked reads that begin one number on.
- It takes its sums by additions alone. Additions go to the same ports as products, so fused steps with a factor of 1 gain nothing.
- In the last exchange of its outputs, it writes the halves of the vectors apart. `vextractf64x4`, which writes the upper ones, takes the units for stores alone there.

| A loop of the first stage from pairs, in cycles a number | Emerald Rapids, Granite Rapids | Zen 5 |
| --- | --- | --- |
| Taken apart by shuffles (`avx512`) | 1.31 to 1.39 | 0.61 |
| Taken apart by masked reads (`avx512-intel`) | 0.98 to 1.02 | 0.85 |

Real transforms of 256, 480 and 1024 numbers then take from 0.89 to 0.96 of the time that they take at `avx512`. Complex transforms do not take this form. A loop of the stage alone went from 0.84 to 0.87 cycles down to 0.73 to 0.78, but transforms of 64 and 1024 numbers took from 1.02 to 1.07 times as long. The probable cause is that the next stage reads back, 512 bits at a time, blocks that were just written: such a read cannot take its value from two writes of 256 bits that are still on their way to the cache.

**Zen 4 and others that compute in halves (`avx512-halves`).** Vectors of 512 bits pay only for work that does little but multiply and add: the windowed halfbands, most of the IIR filters, and the Fourier transform from its second stage on. The other parts were decided by measurement.

| Part moved to 512 bits (Zen 4) | Time ratio | Decision |
| --- | --- | --- |
| The first stage, complex transforms of 4096 to 65536 numbers | 0.95 to 0.98 | Taken from 2048 numbers on, where the inputs and the outputs no longer fit in the first cache together |
| The first stage, shorter complex transforms | Up to 1.10 | Not taken |
| The last step of the inverse real transform, 1024 numbers | 0.71 | Taken |
| A loop of the IIR filters, 8 sections of two signals, or 4 sections of four | 0.93, 0.91 | Taken |
| The same, 4 sections of two signals, or 2 sections of four | 1.06, 1.21 | Not taken |
| The same, 8 sections of one signal | 0.91 | Not taken. The last section begins 56 samples after the first, and 20 after it with 256 bits, so that calls of up to some 360 samples take longer |

**Intel's before Sapphire Rapids (`avx512vl`).** Some parts are faster with 512 bits when they run by themselves. In a chain, however, the other parts lose more by the lower clock. 512 bits pay only for work that fills most of a thread's time.

| Time on Ice Lake (`avx2` is 1) | 512 bits (`avx512`) | 256 bits (`avx512vl`) |
| --- | --- | --- |
| Edge of 1579 taps, decimating by 2 | 0.75 | 1.00 |
| IIR filter, 8 sections, 2 signals | 0.81 | 0.97 |
| In a chain | 1.05 | 0.97 |

**The 32 registers of AVX-512 on 256 bits (`avx512vl`, `avx512-halves`).** The kernels of the IIR filters in two vectors of 256 bits hold most of their numbers in registers, where those of AVX2 read them from memory. This pays most on Intel's processors before Sapphire Rapids.

| A loop of the IIR filters on 256 bits, in cycles a sample | Ice Lake | Zen 4 | Zen 5 | Granite Rapids |
| --- | --- | --- | --- | --- |
| 8 sections of one signal, 16 registers | 7.90 | 7.52 | 7.63 | 7.31 |
| The same, 32 registers | 7.21 | 7.51 | 7.62 | 7.15 |
| 4 sections of two signals, 16 registers | 8.30 | 7.49 | 7.30 | 7.32 |
| The same, 32 registers | 7.21 | 7.03 | 7.12 | 7.12 |
| 2 sections of four signals, 16 registers | 8.01 | 7.74 | 7.28 | 6.84 |
| The same, 32 registers | 7.04 | 7.48 | 6.99 | 6.71 |

**Zen 3 (`avx2-zen3`).** The first stage of the Fourier transform makes a part of its sums fused steps with a factor of 1, which moves them from the units for additions to those for products. On most processors, the shuffles across the halves of a vector go to the units for additions, so this is a gain. On Zen 3 they go to the units for products, so it is a loss.

| A loop of the first stage of 256 bits, in cycles a number | Zen 3 | Zen 4 | Zen 5 | Ice Lake | Emerald Rapids | Granite Rapids |
| --- | --- | --- | --- | --- | --- | --- |
| Sums by additions alone (`avx2-zen3`) | 1.12 | 1.24 | 0.92 | 1.13 | 1.24 | 1.25 |
| A part of them by fused steps (`avx2`) | 1.23 | 1.05 | 0.91 | 1.13 | 1.07 | 1.02 |

Over whole transforms the difference is small. On average over 12 lengths, complex ones take 0.99 of the time, and real ones 1.00.

#### How it is measured

- `mutos-tools bench --level all` times the levels beside one another in one run. A workflow started by hand (`.github/workflows/measure.yml`) does so on the processors of GitHub's runners. It can also time loops in assembler given to it (`ci/loops/`), so that the instructions and the forms that a kernel could take are compared on these processors before one is written.
- **The clock is given time to come back.** It does so only some time after the last vector of 512 bits, about 2 ms on Intel's processors for servers ([Gottschlag and Bellosa 2019](https://arxiv.org/abs/1901.04982)). `mutos-tools bench` therefore runs the parts of one level together, after 10 ms of scalar work by default. On Ice Lake, `avx512vl` timed right after `avx512` seemed to take 1.07 to 1.08 times as long for a transform whose code is that of `avx2` (44100 real numbers).
- **Where the memory lies is averaged out.** Each part is made eight times, its memory at other places each time, and its runs take these in turn. On Zen 4, where two arrays lie in their pages alone made a real transform of 16,384 numbers take up to 1.3 times as long (ALGORITHMS §2.8).
- **Parts are timed in a chain too.** What one part gains by vectors of 512 bits, and what the others lose by the lower clock, does not show in the times of single parts. Each level has an item that runs a filter, an oversampling and a convolution in turn.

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
- Linux uses QtWidgets, with no style hard-coded. On Plasma, Qt's platform theme plugin applies the style chosen in the system (usually Breeze), the colour scheme, the fonts and the icons by itself. File dialogs go through the desktop portal (§10.12).
- Part of KDE Frameworks (KF6) is used. The platform theme alone makes the appearance follow the guidelines, but KDE's HIG asks for consistent behaviour too, and the features below would otherwise have to be implemented again. Kirigami is not used. On Plasma, KF6 is linked dynamically as a library of the system.
  - The modules used:
    - KXmlGui and KStandardActions: standard actions and standard shortcuts, and the screens that configure toolbars and shortcuts.
    - KColorScheme: colours with meanings such as "positive", "negative" and "neutral", roles that QPalette lacks. As the canvases are drawn by MUTOS itself, they are needed to match Breeze's colours.
    - KConfig, KI18n and KCrash: where and in what format settings are saved, translation, and crash reports (DrKonqi).
- On Linux, **Wayland alone** is supported. The UI process does not run on X11. §10.5 covers the GUIs of plugins.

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
  - **On macOS,** MUTOS quantizes to 24 bits and hands the samples over as f32, which carries them exactly (above). An integer format matters only to devices that take more than 24 bits. Where a device offers one, MUTOS tries it.
- **Exclusive mode on Linux:** while PipeWire holds a device open, its ALSA `hw` device cannot be opened. As JACK does, MUTOS asks PipeWire to release the device through D-Bus's mechanism of device reservation (`org.freedesktop.ReserveDevice1`), and returns it when MUTOS quits or the mode is switched back. The core process makes the reservation. The audio process is not given D-Bus (§8.6), and the processes of plugins cannot reach it (§10.2).
  - libasound is linked dynamically as a library of the system, and its functions are declared by hand (§9).
  - **ALSA's configuration files are not read.** Even to open a device by the name `hw:0,0`, libasound reads `/etc/alsa` and `~/.asoundrc`. What is written there can change the meaning of `hw` and load an arbitrary `.so` into the audio process, and it can break the bit-for-bit path that opening `hw` directly is to guarantee. MUTOS uses the functions that take a configuration (`snd_pcm_open_lconf`, `snd_ctl_open_lconf`), hands them a minimal one that it builds itself, and lists the devices in the same way.
  - In exclusive mode too, the real-time priority of the audio thread is obtained by the steps of §8.3 (`sched_setscheduler`, otherwise rtkit).
- The results of the negotiation with the device (format, rate, period) are always shown to the user. Where a condition keeps samples from arriving bit for bit (the system's volume not at 100 %, a different rate, a format that f32 cannot represent), MUTOS detects it and shows it.

#### ASIO: in a process of its own

An ASIO driver is a DLL loaded into the application's process. Drivers that crash when they are stopped or released are often reported, and would take the whole DAW down. **The driver is therefore not loaded into the audio process, but into another one, `mutos-asio-host`.**

The main purpose is not to guard against malicious drivers. An administrator installs drivers, and most of them have a part in the kernel, so they are trusted already. What is to be prevented is that a fault of a driver corrupts MUTOS's memory, and that the DLL to be loaded is swapped for another.

**The flow of data**

- In the driver's callback, the host copies the input into shared memory, tells the audio process, waits for the computation to end, copies the output into the driver's buffer, and returns. All of it ends within the same period, so **the delay does not grow by a buffer.** What is added is two switches between processes in each period, and the time to copy the input and the output once each. This time is measured and shown once implemented.
- Where the computation does not end by its deadline, the host hands over silence, returns, and counts a dropout. For environments that are not stable with small buffers, computing one period ahead (which adds a period of delay) can be chosen too (principle 5).
- The waiting uses the same mechanisms as the exchange with the processes of plugins (§10.4).
- The quantization from f64 to the device's format is made in the audio process. The host only copies bytes, and computes nothing in floating point.

**MUTOS computes nothing on the driver's threads**

- The callback is called on a thread that the driver made, whose floating-point environment, stack size and priority are up to the driver. Computing there would let a driver break the premise that the floating-point environment is never changed (§5). In separate processes, this problem does not arise either.
- This is a structural premise, so there is no setting that loads a driver straight into the audio process (principle 5).

**How the DLL is found**

- `CoCreateInstance` is not used. COM prefers the registrations in the part of the registry that the user can write (`HKCU`) to those of the administrator (`HKLM`), so that code with the user's rights can swap the driver for another DLL. The samples that come with the ASIO SDK use `CoCreateInstance` too.
- Only the registrations in `HKLM` are read, directly, to get the path of the DLL. The DLL and the folders on the way to it are checked to be writable by administrators alone (in the same way as in §10.10). When the DLL is loaded, the search for further DLLs is limited to its own folder and the system's. MUTOS then calls `DllGetClassObject` itself.
- A driver registered in `HKCU` alone needs the user's approval, as an unapproved plugin does (§10.10).
- Looking into the drivers to list them is done in a throwaway process for each driver too, with a limit of time.

**The rules at the boundary of the ABI** (where the host meets the driver)

- **The packing of structures:** the SDK's headers pack them to 4 bytes (`#pragma pack(push,4)`), so that both their size and their alignment differ from the natural layout of x86-64 (`ASIOTime` has 148 bytes, and would have 152 in the natural layout). In Rust they are `repr(C, packed(4))`, and the layout checks in C23 compare their sizes and the places of their fields with the SDK's headers. No references to the fields are made: they are read and written by functions that assume no alignment (`read_unaligned` and the like).
- **The callbacks get no pointer to user data.** Which driver called cannot be told, so **one process loads one driver alone**. Several devices take several processes.
- **Strings:** the functions that receive names and errors are not told the size of the buffer, and the SDK contradicts itself about the limits (124 and 128 bytes for the strings of errors). MUTOS hands over buffers that are ample, with a page that cannot be accessed right behind them, and stops within the range where no terminator comes.
- **Checking values:** the number of the buffer (0 or 1), the number of channels, the sizes of buffers and their granularity, the sample format and the pointers to buffers are checked before use. A value out of range never indexes an array.
- **When callbacks come:** callbacks are taken as possible even after `stop()` has returned and after the buffers are released. Stopping goes in the order of `stop`, `disposeBuffers` and `Release`, and a process in which one of them does not return is ended.
- The audio process checks the values that come from the host before it uses them, as it does those from the processes of plugins (§10.1).

**When it crashes:** the DAW does not stop. It takes the device as lost, stops playback and shows it, and opens the device again when the user asks.

**What it cannot prevent:** the faults that a driver causes in the kernel (a crash of the whole system and the like) are not prevented by separate processes.

**The standard driver:** Microsoft is developing, with Yamaha and others, a standard driver with ASIO for devices of USB Audio Class 2. Once available, it can be chosen beside the makers' drivers.

### 8.3 Linux distributions

- **The minimum versions are those of Ubuntu 26.04.** MUTOS links dynamically with the system's libraries (glibc, libstdc++, Qt, KF6, libasound and so on), so it supports the versions that Ubuntu 26.04 has and later (libstdc++ 16, Qt 6.10 and later, and so on). The latest Fedora, openSUSE Tumbleweed and Arch Linux have newer versions.
  - The binary is built once, on Ubuntu 26.04 (§9), and used on the other distributions too: newer glibc and libstdc++ can run binaries built with older versions.
  - **The private APIs of Qt (`QtGui/private` and so on) are not used.** Qt keeps backward compatibility of its public API within a major version, but not of its private APIs. Distributions move to new versions of Qt at different times, so private APIs would break somewhere.
  - Derivative distributions may have kernels and packages of their own. What is guaranteed is support for "what meets the minimum versions and the premises below", not a list of names.
- **The premises of isolation (§10.2):** MUTOS depends on neither AppArmor nor SELinux, and uses them, where they are there, as an optional layer (§10.11). openSUSE Tumbleweed made SELinux the default of new installations in February 2025, Fedora uses SELinux, and Ubuntu AppArmor. On Arch Linux, the kernel has AppArmor, but it works only once the user enables it by a kernel parameter, and SELinux is not officially supported.
  - Landlock is enabled by default in the kernels of Ubuntu, Fedora, openSUSE and Arch Linux. Where the kernel of a derivative distribution disables it, MUTOS shows that the isolation is weakened, as §10.2 says.
  - Of the distributions examined, only Ubuntu (through AppArmor) restricts unprivileged user namespaces. Elsewhere the layer of namespaces is likely usable too, but the design that holds without it does not change.
- **Audio:** Fedora and openSUSE Tumbleweed use PipeWire by default. Arch Linux leaves the choice to the user, so PipeWire may be absent. Without PipeWire, shared mode cannot be used, only exclusive mode (ALSA's `hw`, §8.2), and the user interface shows this.
- **Real-time priority:** first `sched_setscheduler` directly (it succeeds where `RLIMIT_RTPRIO` allows it, as for the group of Arch Linux's `realtime-privileges`), then, where that fails, the core process asks rtkit in its place (§5, §8.6). Where neither works, MUTOS shows that it obtained no priority. rtkit refuses processes without a limit on such threads, so the process first sets `RLIMIT_RTTIME` for itself.
- **Packages:** MUTOS is distributed as packages of the distributions: deb for Ubuntu, rpm for Fedora and openSUSE Tumbleweed, and packages for Arch Linux and the distributions derived from it.
  - For the Arch family there is a `PKGBUILD` that builds on any of them, so that the repositories of these distributions, the AUR and users themselves can take it alike. One builds from the sources, and another takes the distributed binary.
  - Flatpak is not used. Inside it, no namespaces can be created, and the plugins in the system's folders cannot be seen.
  - The policies of AppArmor and SELinux (§10.11) come with these packages.
  - Wine is an optional dependency, for plugins for Windows (§10.13), and the host for Windows is a package of its own.

### 8.4 The processes

MUTOS looks like one program, but consists of the processes below. In this document, "the DAW" alone means the whole of MUTOS as seen from outside. Where it matters which process is meant, the text says the core process, the audio process or the UI process.

| Process | What it does | Third-party code in it | When it crashes |
| --- | --- | --- | --- |
| **Core** (`mutos-core`) | The one authoritative state of the project: applying edit operations, undo and redo, saving, the recovery journal (§11.11), the protected record and its key (§11.8), starting and watching the external processes | None | Playback stops. The state is rebuilt from the recovery journal at the next start |
| **Audio** (`mutos-engine`) | The compilation of the schedule, the computation in real time, audio and MIDI devices | The system's audio libraries | The core process opens it again, and playback can go on from where it stopped. The project is not lost |
| **UI** (one for each system) | Drawing, input, accessibility | Qt, WinUI, input methods, GPU drivers and so on | **Playback goes on.** The core process opens the UI process again |
| The hosts of plugins (§10) | Loading plugins, their computation and their GUIs. One for each binary | Plugins | The nodes of that binary alone go silent |
| The ASIO hosts (§8.2) | The exchange with a driver. One for each device | Drivers | The device is lost |
| The media reader (§11.7) | Reading ahead, decompression, decoding | None (its input is not trusted) | It is opened again. Only the medium at fault cannot be read |
| Export and prerendering (§5.2) | Computation that is not real-time | None | That rendering alone fails. Playback goes on |
| Scans (§10.10), dialogs (§10.12), trial openings (§11.12) | Thrown away after each use | Plugins, shell extensions | That one use alone fails |

#### What is put in a process of its own

- Whatever meets one of these is put in a process of its own: it loads third-party code; it interprets input that is not trusted; it needs other permissions; the rest should be able to go on when it crashes.
- **MUTOS's own nodes, mixers and tracks are not separated.** They are its own code in Safe Rust, and handle neither third-party code nor untrusted input. Separating them would add switches between processes to every block, so that small buffers would no longer work, and a new kind of fault, that of waiting for one another. Separation has a cost of its own.
- The communication of people who work together (§8.9) is put in processes of its own too. What it receives comes from outside the machine, and it needs the network, which nothing else in MUTOS uses.
- On macOS, one process has to hold both an instance of an AUv3 and the window of its GUI. A host process of its own, written in Swift, therefore holds them, as for the other formats.
- The tool that exports (`mutos-tools render`) is one process, which uses the libraries of the core and of the audio process directly. The hosts of plugins and the media reader are separate processes here too. Its results are held to the same bounds of error as those of the separate processes.

#### One authoritative state

- The core process alone changes the state of the project. The UI process sends edit operations (§3.6) to it. The core process checks each one, applies it, numbers it, writes it to the recovery journal, and then hands **the same operation** to the audio process and the UI process.
- The audio process and the UI process apply the operations that they receive in order, by the same code, and keep copies of their own. Where a number is skipped, or the hash that compares the copies does not match, they receive the whole again from the core process.
- The UI process may show an operation provisionally before its result comes, so as to respond at once. The order that the core process decides is the right one.
- What may drop old values, such as the playback position and the level meters, goes apart from the edit operations, through shared memory in one direction, from the audio process to the UI process. The audio process does not care whether it has been read.
- **The core process and the UI process are not on the path of the audio.** The audio process exchanges audio with the devices, the hosts of plugins and the ASIO hosts directly, through shared memory and the like. The separation therefore adds no delay to the audio, and no dropout comes from a core or a UI process that is late.

#### Starting and ending

- The core process, not the audio process, starts the external processes, and hands their shared memory to the audio process. When the audio process crashes, the hosts of plugins keep running, and a new audio process connects to them again. The states of the plugins and their open GUIs remain. Connecting again uses a generation number, and blocks of an old generation are thrown away. The shared memory is made anew (§8.5).
- When the UI process ends abnormally, the core process opens it again. Where it crashes again and again within a short time, it is opened without decorations and without the GPU (§11.12). If it crashes even then, the recovery journal is committed and the whole of MUTOS ends. MUTOS does not run on without a user interface.
- When the core process ends, all the other processes end by themselves (§10.1).
- A normal end, when the user closes the user interface, is told to the core process first, which distinguishes it from a crash.

#### Checks between the processes

- The messages that reach the core process from the UI process and the audio process are checked before use too, and are fuzzed. The rules that keep faults from spreading (§10.1) apply between these three processes as well.
- The core process alone touches the protected record and its key. The UI process, into which third-party code comes, may not.
- §8.5 sets the defences against tampering and takeover.

#### When memory runs short

The core process is to be **the last of MUTOS's processes to remain**. That the system never ends it cannot be guaranteed without administrator rights. For when it could not be saved, there is the recovery journal (§11.11).

- **The core process is kept small.** Systems mostly end the processes that use the most memory first. The core process does not hold on to audio data, images of waveforms or the contents of plugins' states. It unmaps shared memory on its own side once it has made it and handed it over.
- **The system is told what may be ended first.** The order is: rendering and scans, plugins and the media reader, the UI, the audio, the core.
- **Memory is given back early.** On signs of a shortage from the system (PSI on Linux, the notifications of memory pressure on macOS, `CreateMemoryResourceNotification` on Windows), MUTOS stops prerendering and drops the caches that can be made again. It also commits the recovery journal sooner (§11.11).

| System | What ends processes | What keeps the core process |
| --- | --- | --- |
| The kernel of Linux | Ends the process with the highest score, its use of memory plus `oom_score_adj` | The values of the other processes are **raised** (this needs no privileges, while lowering that of the core process would). §10.2 |
| `systemd-oomd` on Linux | Picks a cgroup, and ends every process in it | The core process has a cgroup of its own, with `ManagedOOMPreference=avoid` (picked only where there is no other candidate). It holds with the user's rights where memory pressure is the reason. Where it is a lack of swap, it is ignored unless root owns the cgroup |
| Windows | Nothing ends processes: allocations fail. Rust's usual allocation aborts when it fails | The other processes have limits (§10.2). Large allocations of the core process treat failure as an error (§13.3) |
| macOS | Ends processes once memory and swap are used up. Changing the priority needs a permission that Apple alone can use | Nothing but keeping it small |

- **MUTOS has no feature that sets the `oom_score_adj` of the core process to `-1000` (exempt).**
  - It needs administrator rights (`CAP_SYS_RESOURCE`).
  - Were the core process itself to use too much memory, the kernel would end unrelated applications one after another, and once nothing was left to end, the whole machine would stop.
  - It does not prevent allocations from failing. What it would give is hardly more than what the recovery journal gives already.
  - An administrator is free to set it (principle 5). As child processes inherit the value, MUTOS always sets the values of all the processes that it starts anew.

#### What is measured when it is made

- **What the separation costs:** the limits are set before anything is measured. The time until an edit is heard may grow by 10 ms at most, and the copies of a project with 10,000 nodes and 100,000 notes may take 200 MB in all. Beyond that, the copies become shared memory that may only be read.
- **The permission for the microphone (macOS):** all executables lie in the bundle of the application, which starts them, so that the system asks in the name of MUTOS, and once.
- **The host of AUv3 (macOS):** the time of the additional switch between the host and the process of the app extension.

### 8.5 Protecting the communication between the processes

Once the processes are separate, the communication between them can be tampered with or taken over. The paths of attack are closed for each kind of attacker.

| Attacker | What it can do | Defence |
| --- | --- | --- |
| A plugin or a media reader that has been taken over | Sends anything through its own channel. Rewrites the shared memory handed to it at any time | It reaches no other channel. What can be asked through its own is narrow. The receiver checks everything (§10.1, §13.3) |
| Other applications, themselves isolated | Look for named endpoints and connect to them. Take the same name first and pose as the real one | There are no named endpoints |
| Whoever can run arbitrary code with the user's rights | Takes channels and shared memory out of running processes. Starts MUTOS itself and operates it | Taking them out is prevented on Linux and macOS. Operating MUTOS cannot be prevented wholly, so the user's signature (§11.9) guards the important changes |
| Whoever has administrator rights | Everything | None |

#### Channels

- **They are inherited at the start, and have no names.** Were a process to listen under a name, other programs could connect to it or pose as it.
  - **Linux:** `socketpair` and `memfd_create` are used. Abstract sockets, `shm_open` and sockets under `/tmp` are not.
  - **Windows:** shared memory and events have no names. Asynchronous I/O needs named pipes, so a pipe gets a random name, must be the first instance of it (`FILE_FLAG_FIRST_PIPE_INSTANCE`), is limited to one instance, and refuses connections from other machines (`PIPE_REJECT_REMOTE_CLIENTS`). The core process opens both ends before it starts the child, which inherits only the handle.
  - **macOS:** no Mach service that other applications can see is registered. Where XPC is used, it is only with services inside the application's bundle, and the system checks the code signature of the peer (`xpc_connection_set_peer_code_signing_requirement`). PIDs are not used for the check, as they are reused.
- **What is inherited is listed.** File descriptors and handles are made so that they are not inherited, and only those to be handed over are named. The channels of other plugins thus cannot leak.
- **The core process accepts no channel for commands from whoever starts it.** Otherwise, any program could start the core process, pose as the user interface and loosen the isolation. The record that the core process then writes has a valid authentication code, so that neither §11.8 nor the strict package (§10.11) could tell.
  - On Linux and Windows, the core process starts first. It starts the executable of the user interface from the same place as its own (writable by administrators alone, in the distributed packages), and makes the channel. It first closes whatever it has inherited apart from the standard streams.
  - On macOS, the system starts the application of the user interface, so the core process makes sure that its peer is MUTOS's user interface by the launch constraints (§10.2) and the check of code signatures above.
  - From the arguments at the start, and from a second MUTOS that is started, only the paths of files to open are taken, and the trust levels (§11.7) apply to them.

#### Who may ask for what

- **Who sent a message is told by the channel that it came through, not by its contents.** Messages carry no names and no rights of their senders.
- **Each kind of channel has its own types of messages.** Where a type comes that the channel does not have, its process is treated as faulty (§10.1).

| Sender | What it can send to the core process |
| --- | --- |
| The UI process | Edit operations, and what the user does (saving, exporting, changing trust and permissions, and so on) |
| The audio process | Reports of its state. It can send neither edit operations nor changes of settings |
| The hosts of plugins | Answers to what was asked, changes of the parameters of their own nodes, and requests such as the size of a GUI |
| The media reader | The headers of the media asked for, and its progress |
| The dialog process | The path that the user chose |

- **Paths, PIDs and the numbers of handles that an external process sends are never used to act with the rights of the core process.** A handle is made by the core process and handed over, not received as a number and duplicated. In 2025, an escape from the sandbox of Chromium on Windows was exploited in the wild, in which the parent duplicated a pseudo-handle, the special value for the current thread, that a child had sent (CVE-2025-2783).
  - The one exception is the listener of seccomp's user notifications (§10.8), which is received once, before the plugin is loaded.
- Only answers whose request number and process generation match are accepted. The amount at a time and the number over time are limited.

#### Shared memory

- **Each pair of processes has its own.** The memory shared with one plugin is not shown to another.
- **Each direction has its own, and the receiver may only read.** Neither the memory that the audio process hands to a plugin nor that of the meters, which it hands to the UI process, can be rewritten by the receiver.
  - **Linux:** handing over a file descriptor opened for reading alone does not suffice: the receiver can open it again through `/proc/self/fd` and write, even under Landlock. The memory is sealed with `F_SEAL_FUTURE_WRITE` once the writer has mapped it, and handed over after that. As no new writable mapping can be made after the seal, the shared memory is made anew when the audio process is opened again.
  - **Windows:** the handle that is handed over has the right to read alone (`FILE_MAP_READ`). **macOS:** the memory entry that is handed over can only be read.
- The memory in the other direction can be rewritten by the plugin at any time. It is read once, and the copy is checked (§13.3).

#### Against other programs of the same user

- **Linux:** by default, other programs of the same user can take shared memory and sockets out of a running process. The core process and the audio process set `PR_SET_DUMPABLE` to 0 as the first thing they do, which refuses it.
  - The setting goes back to its default at `execve`, so each process sets it itself. As a process cannot change its own `oom_score_adj` (§10.2) afterwards, that is set first.
  - No core dumps are made either. It can be turned off for investigations, by a setting that lies in the protected record (§11.8).
  - **It is not set in the hosts of plugins.** The core process could no longer read the destinations of `connect()`, and the gatekeeper (§10.8) would not work. Where a plugin sets it itself, connections are refused. Whoever takes the channel of a host can do no more than a plugin that has been taken over, against which there are defences already.
  - It is set in the UI process only where the desktop portal and the crash reports (DrKonqi) still work with it.
  - It does not prevent libraries from being injected through environment variables (`LD_PRELOAD` and the like).
- **macOS:** the Hardened Runtime is not loosened (§11.8), so the system keeps other programs from touching the memory.
- **Windows:** programs of the same user and the same integrity level can touch each other's memory and handles. There is no means to prevent it.

#### No encryption and no authentication codes on the channels

- Nobody can get in the middle of an inherited channel. Whoever can get in can touch the memory or the handles of the processes, and so can read the keys as well. It would add no protection, only work on the path of the audio.
- The record on the disk (§11.8) and the recovery journal (§11.11) have authentication codes because they can be rewritten while MUTOS is not running, which is a different matter.
- **This does not hold for the communication with other machines or other applications (the video editor of §2.5 and so on).** When it is made, pairing by the user's approval, mutual authentication, encryption and the limits on what can be sent are to be set. Until then, there is no such endpoint. What is set for people who work together is in §8.9.

#### What is tested

- Other programs cannot take shared memory, sockets or the contents of memory out of a running core process or audio process (Linux and macOS).
- Starting the core process with arbitrary file descriptors, environment variables and arguments changes neither the record nor the settings.
- Child processes have no file descriptors and handles other than those handed to them.
- Messages of another kind of sender, answers of an old generation and answers that were not asked for are refused on every channel.
- A receiver cannot write to shared memory that it may only read, by any means.

### 8.6 Isolating MUTOS's own processes

Isolation extends to MUTOS's own processes, not to plugins alone. But it does not extend without end.

#### The approach

- **Isolation is worth it where there is one of these:** third-party code, input that is not trusted, permissions that a process has without using them.
- **Taking permissions away comes before adding processes.** Fewer permissions cost almost nothing at run time. More processes cost switches, and faults of a new kind (§8.4).
- **The core process alone opens the user's files.** The other processes receive what it has opened. The dialog process only returns the path that was chosen.
- **MUTOS itself does not use the network.** It has no process that checks for updates, sends statistics of use or fetches media. The one use of the network is that of people who work together (§8.9), when the user starts it, and it belongs to a process of its own, which can use the network but touch no files and read none of the contents.

#### The permissions of each process

| Process | Files | Network | D-Bus | Screen and GPU | Audio and MIDI devices | Starting other programs |
| --- | --- | --- | --- | --- | --- | --- |
| Core | The user's | Not used | Used | None | None | MUTOS's executables and the signing tools (§11.9) alone |
| Audio | Reading the system's libraries and settings alone | None | None | None | Yes | None |
| UI | The system's files, themes, fonts, and the UI's settings and caches alone. None of the user's documents | None | Used | Yes | None | None |
| The media reader, rendering, trial openings | None but what they are handed | None | None | None | None | None |
| Plugins | §10.2, §10.3 | Only where allowed | None | Once a GUI is opened (§10.8) | None | None |
| ASIO, dialogs | Not restricted, as the third-party code needs them (§8.2, §10.12) | The same | None | Dialogs alone | ASIO alone | Not restricted |

- For an export, the core process opens the destination and hands it over. So it does for the cache of prerendering.

#### The audio process

- **Linux:** the core process does in its place what needs D-Bus or connecting a socket: reserving devices (§8.2), asking rtkit (§8.3), connecting to PipeWire (the connected socket is handed over and used by `pw_context_connect_fd`). After that, Landlock allows only reading the system's places and `/dev/snd`, and seccomp forbids making sockets, starting programs, ptrace and so on.
- **macOS:** it runs in the App Sandbox, with the permission for audio input alone.
- **Windows:** it runs in an LPAC (§10.2) where the exclusive mode of WASAPI and MMCSS work in one. Otherwise, only a lower integrity level and the mitigation policies are applied.
- The effect: even with a flaw in the system's audio libraries or in the handling of what plugins send, the user's files cannot be read, and nothing can be sent out. As this process handles the sound of microphones, that it cannot send anything out is worth something by itself.

#### The UI process

- **Linux:** Landlock keeps it from the user's documents, and it cannot make sockets for the network. Both are applied right after the start, before Qt and the GPU drivers are loaded.
  - No allowlist of system calls is used, as what the GPU drivers and the input methods call cannot be known beforehand.
  - Where the user interface does not work under them, they are left off, and the screen of the state of the isolation shows it.
- **macOS:** it runs in the App Sandbox where it can. **Windows:** by default, nothing beyond the mitigation policies of §10.2 is applied, as isolation is hard to reconcile with WinUI, input methods and accessibility.
- **The limit:** the UI process can command the core process in the user's name (§8.5). What the isolation prevents is that third-party code in it reads or sends **files that have nothing to do with MUTOS** (SSH keys, the data of browsers and so on).

#### The core process is not isolated, but little is let into it

- The reasons:
  - Restrictions cannot be reconciled with opening projects in any folder of the user's.
  - On Linux, child processes inherit the restrictions of Landlock and seccomp, and cannot loosen them. Were the core process restricted, plugins that the user has allowed the network or folders would no longer work.
  - The core process holds the key and the record. Once it has been taken over, there is hardly anything left to protect.
- Instead, these are kept out of it: third-party code (§10.12), the decoding of media and images, decompression, input from the network.
- **An unknown project is first read by a trial opening (§11.12).** Once this has shown that nothing crashes, the core process reads **the same bytes**.

#### The environment of child processes

- **Only the environment variables that are needed are handed over, by a list.** Inherited as they are, `SSH_AUTH_SOCK` and variables that hold API keys would reach the plugins.
- The working directory is an empty place. The arguments of a process are visible to other programs, so they hold no secrets and no names of projects.

#### Where the isolation stops

- MUTOS does not separate its own nodes or tracks (§8.4), keep a process running for each medium, separate the user interface from the work of the GPU, or use virtual machines all the time (§10.9). They would prevent little for what they cost.
- **Should scripts, or nodes written by users, be added later, they are treated as third-party code.** They run neither in the core process nor in the audio process, but in a process that is allowed nothing.

### 8.7 Staying alive

#### When MUTOS is updated while it runs

- On Linux, updating a package replaces its files while they are in use. A child process started afterwards is of **the new build**, and does not match the old core process.
- The core process opens all the executables of its children when it starts, and starts them from what it has opened (`execveat`). The old build is then started even after an update. This does not prevent shared libraries from being exchanged. AppArmor's profile is given by its name (§10.11).
- On every system, the first exchange compares the identifiers of the builds. Where they differ, the child is not used. The work goes on as far as it can, and MUTOS recommends starting it again.

#### Waking from sleep

- **Limits of time are measured by a clock that leaves out the time asleep.** Otherwise, every external process would be mistaken for one that does not respond, and stopped, as soon as the machine wakes. Rust's `Instant` leaves it out on Linux and macOS, but not on Windows, where `QueryUnbiasedInterruptTime` is used.
- After waking, the devices are opened again, and the time waited for responses is counted anew.

#### When the core process or the UI process hangs

- A process may hang rather than crash. The core process and the UI process check each other's responses at short intervals.
- **When the core process does not respond:** the user interface shows it, and the user chooses whether to wait, or to end the core process and open the project again from the recovery journal (§11.11). It is not ended automatically, as it may just be at work on something long.
- **When the UI process does not respond:** the core process opens it again after 30 seconds (a setting). Playback goes on.

#### When one project is open in two places

- Editing takes a lock on a file. Where it cannot be taken, the user chooses whether to open the project for reading alone, or to open a copy.
- **The lock is not relied on alone.** It may not work in folders on a network or with services that synchronize files. Right before saving, the manifest is checked to be the same as when it was read. Where it differs, nothing is overwritten: the user chooses whether to save under another name or to read the project again. This also protects the work where Git has switched to another commit.

#### When the place of saving fails

- Where saving fails for lack of space, a removed disk or a write protection, the previous state remains (§11.5). The edits stay in the recovery journal, and MUTOS recommends saving in another place. Where the journal cannot be written either, MUTOS shows it plainly.

#### What is tested

- The audio process and the UI process can neither read the user's files nor reach the network, and can still use the devices and draw.
- The environment variables of child processes are those listed and no others.
- Where executables are replaced while MUTOS runs, no child process of the new build talks to the old core process.
- No process that responds is stopped after a sleep. The core process and the UI process are each made to hang, and what is written above happens.
- Where a project is open in two places and saved from each in turn, neither silently erases the changes of the other.

### 8.8 The main screen

#### Creation above, engineering below

- The timeline is above, and the graph below. The upper half is for those who create: who play, record, compose and arrange. The lower half is for those who engineer: who build the paths of the signals and their processing.
- What creators mainly use, such as recording, is in the upper half.
- People who work together can divide the work between the halves (§8.9).

#### The boxes of the instruments

- Each instrument has a box at the left of the timeline.
- **The name of the instrument is shown large,** so that it is found at a glance.
- **An icon** tells at a glance which instrument it is.
- Recording and the like are in a menu that opens by a triangle pointing down.

#### Universal design

- The design is made with universal design in mind: **the state of every control can be told at a glance.**
- What is on or off is a switch that slides to the left or the right. A button that only changes its shade when it is pressed, as the record buttons of many DAWs do, does not tell which of its two states it is in.
  - A switch shows its state by its position, and so not by colour alone, as [WCAG 2.2](https://www.w3.org/TR/WCAG22/) (1.4.1) and [Apple's guidelines](https://developer.apple.com/design/human-interface-guidelines/toggles) ask. [KDE's](https://develop.kde.org/hig/getting_input/) and [Microsoft's](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/toggles) give switches to what takes effect at once.
- **The user can change the fonts freely.** The default is that of the system (§8.1).

#### How states are shown

- **Only states that last are switches:** being armed for recording, an input being enabled, solo, the monitoring of an input. Actions such as playing, stopping and starting a recording stay buttons.
- A state is shown by the position of the knob, the words "on" and "off", a shape and a colour together.
- **No switch has a negative name.** A switch "mute" that is on makes the sound stop, which is easily misread. MUTOS has "enabled" for each input of a mixer (§2.1), and the sound is there when it is on.
- **A closed menu does not hide a state.** A box whose menu is closed still shows, by words and shapes, every state that is not the usual one, such as being armed, disabled or solo.
- That a recording is going on is always shown at one place in the upper half, by words and a shape. Nothing blinks.
- Text has a contrast of at least 4.5:1 and the parts of controls 3:1. Targets for the pointer measure at least 24 by 24 pixels, and nothing can be done by dragging alone (WCAG 2.2: 1.4.3, 1.4.11, 2.5.8, 2.5.7).
- QtWidgets has no switch, so MUTOS draws its own on Linux, with the colours of the theme and with its role and state for assistive technology.

#### Fonts

- The family, the size and the weight can be chosen for the parts of the screen: the whole, the names of instruments, the graph, numbers.
- **They are settings of the screen, and are not saved in projects.** They are the taste of the user, and a project from someone else must not change the user's screen. Projects carry no font files either: the parsing of fonts is a large attack surface.
- The layout goes by the measured width of the text. With any font, and enlarged to 200 %, no text overlaps and no control is hidden. Names that do not fit are shortened, and shown in full in a tooltip and in the accessibility tree (§8.1).
- Characters that the chosen font lacks are shown in the system's fallback font.

#### The icons of instruments

- They are chosen from pictures that come with MUTOS, and never stand without the name in words.
- The first choice follows the category that a plugin declares (VST3's `Instrument|Piano` and `Instrument|Drum`, CLAP's features), and the user can change it.
- The name and the icon are data of the lane, saved in the project.

#### How the halves are joined

- Selecting a lane above highlights the path from its instrument to the outputs below. Selecting a node below highlights the lanes that send notes or sound to it.
- The share of each half can be changed, and one of them can fill the screen.

### 8.9 Working together over a network (later)

Two people or more can connect over a network, and work on one project at the same time. The more they are, the more they are expected to form two groups, one working mainly in the upper half of the screen and one mainly in the lower (§8.8). It is not part of the first implementation, but the following is set.

- **Nobody is confined to one half.** Who does what is for the people themselves to arrange. Whoever may edit can edit the timeline and the graph alike.
- **Nobody is the host.** Everybody holds the whole project. Whoever leaves, the others can go on, and nobody can shut the others out of the work.
- **The communication is encrypted from end to end (E2EE).** It is authenticated, and protected against tampering.
- **Every machine computes the sound by itself.** No live sound is sent, and talking to one another is left to other programs.
- The number of people has no limit (principle 5). The design is meant for about 2 to 10, and is tried with 16.

#### Who sets the order

One of the people, **the orderer**, gives the edit operations (§3.6) their numbers, and does nothing else. The orderer can be exchanged at any time.

| Way | For it | Against it |
| --- | --- | --- |
| A fixed host | Simple: checks and permissions are in one place | When the host leaves, everybody stops. All media go through the host's line |
| A server | It can be joined at any time | Somebody has to run it and pay for it. With E2EE, it cannot check the operations |
| Equal peers that merge by themselves (CRDTs) | It goes on whoever leaves | Conditions such as the ban on cycles need a single order in the end. Permissions withdrawn while others edit are hard to settle |
| The consensus of a majority (Raft and the like) | The leader changes by itself, and there is never a split | Without a majority it stops: of two people, as soon as one leaves |
| **An orderer that can be exchanged (chosen)** | As simple as a fixed host, and it goes on whoever leaves | It needs rules for merging after a split |

- **The orderer has no other rights, and need not be trusted.** Every operation carries its author's signature, so the orderer can forge none. Each entry of the order holds the SHA-512 of the entry before it. An orderer that showed different orders to different people would be found out when these compare their entries. This is the idea of [SPORC](https://www.cs.princeton.edu/courses/archive/fall15/cos518/papers/sporc.pdf) (2010), which lets people edit together through a server that they do not trust.
- Everybody applies their own operations at once, without waiting. When an operation with a number arrives, one's own operations that have none yet are undone, the new one is applied, and one's own are applied again.
- Whether an operation takes effect depends on the contents of the project and the order alone, not on what differs between machines, such as the plugins installed. The same order gives the same project on every machine.
- The orderer writes an operation into its recovery journal (§11.11) before handing it out.

The rules of the orderer:

1. **Terms.** Each change of the orderer raises the number of the term by one. Where two orders meet, that of the higher term stays, and with equal terms, that of the person who was ranked higher beforehand.
2. **Merging.** The operations of the other order are not thrown away. They are added behind the order that stays, each author's in their own sequence. Whoever holds them adds them, so that they are not lost where their author has left.
3. **Absence.** Where the orderer cannot be reached, the highest in rank among those who are connected takes over. Rules 1 and 2 put a mistaken takeover right.
4. **Restarts.** An orderer that has restarted always begins a new term. Going on in the old one could make two different orders of the same term.
5. **Gaps.** An operation waits for an earlier one of the same author that has not arrived yet. Where the author cannot be reached, it does not wait.
6. **Late operations.** An operation that arrives after a newer one of the same author has no effect, as it would overturn what its author did later. It stays in a list, from which the author can make it again.
7. **Removals and revocations** are sent to everybody directly, without waiting for their turn, and are exchanged again at every reconnection.

#### Permissions

| Level | What it allows |
| --- | --- |
| Manager | All that an editor may do. Inviting and removing people, changing levels, the settings of the whole project such as the sample rate, lifting the protections that others have set |
| Editor | Editing everything, the timeline and the graph alike. Adding media and plugins, setting protections |
| Viewer | Looking and listening |

- Whoever is invited begins as an editor, or as a viewer where the invitation says so. There can be several managers.
- **Protecting single objects:** once a lane, a node or a subgraph is protected, only the one who protected it and the managers can change it. In larger groups, changes made by mistake are more common than ill will.
- **A change of permissions is one of the operations in the order.** Every machine therefore knows alike under which permissions an operation was made, even where a removal and an edit meet.
- **Every machine checks the permissions by itself.** They are left neither to the orderer nor to the screens.
- **No permission forbids exporting or copying.** Nothing can enforce it on a machine that has received the contents, and MUTOS does not make it look as if it could.
- Whatever the permissions are, these belong to the one who sits at the machine: where to save and export, the settings of the devices, starting a recording, the approval of plugins, and the settings of the isolation.

#### Making sure who the others are

**However strong the cryptography is, it is worth nothing where the wrong person is taken for the right one at the start.**

1. Every machine makes a signing key for this purpose alone, and keeps it in the system's key store (§11.8). Someone with two machines has two keys, both listed as theirs.
2. A manager makes an **invitation**, which works once and for a limited time. It holds the SHA-512 of the manager's public key, the address to connect to, and a random secret of 256 bits. It is sent by a means that the people already trust.
3. When the two are connected, both screens show the same **check number**. They read it to each other over the telephone, for instance. Where it agrees, each registers the other's public key in the protected record (§11.8).
4. The manager adds the new public key to the **list of members**, signs the list and hands it to everybody. The others trust the newcomer through the manager's signature, so that one comparison for each person is enough.

- **A connection that does not know the secret of an invitation gets no answer.** Its first message has to carry an authentication code made with the secret (HMAC-SHA-512). Fewer people on the Internet can then reach the implementation of TLS at all.
- **The check number is not simply a hash cut short,** for which an attacker could search for a matching key. Each side first commits itself to a random number by a hash, and reveals the number afterwards ([Vaudenay 2005](https://iacr.org/archive/crypto2005/36210303/36210303.pdf)). Six digits then leave an attack one chance in a million each time.

#### Revoking a key

- **Whether a signature counts is decided by its place in the order, not by its date.** A thief can write any date into a signature, so that by dates alone, every signature of a stolen key would become doubtful. The order is a chain of hashes that everybody holds. What stands in it before the revocation cannot have been made afterwards, and remains valid. What gets its number after the revocation has no effect.
- A key can be revoked by itself, by a manager, or by whoever holds the **certificate of revocation** that was made along with it, and that is kept in another place in case the key is lost.
- Where a key was stolen, the revocation can say from where on its operations are in doubt. They remain valid but are marked, and a manager can undo them together.
- The news is sent to everybody directly (rule 7), and saved in the project with the list of members. A machine that receives it also stops the registration of the key in its protected record, so that the key is refused in other projects too. No server hands out lists of revocations.
- **The list of members expires,** after 30 days by default, and a manager signs it anew. Even where the news does not arrive, the danger comes to an end.
- **The signature of the old key is not enough to change to a new one,** as a thief could make it too. It takes the check number again, or the approval of a manager.
- **A key in use at two places is noticed.** Every operation holds a running number of its author and the hash of the author's operation before it. Two different operations with one number mean that the key was stolen, or that a machine was restored from a backup. The operations of that author are stopped, and everybody is told.

#### The processes

| Process | What it holds | What it does not |
| --- | --- | --- |
| Network (`mutos-net`) | The sockets, the choice of the route | Keys, decrypted contents, files |
| Session (`mutos-session`), one for each peer | The keys of its connection, the cryptography, the interpretation of the messages | The network, files, the signing key |
| Core | The signing key, the permissions, the order of the operations | The network |

- **The process that can read the contents cannot use the network, and the one that can use the network cannot read the contents.** The network process counts as a part of the line, which is not trusted. Once taken over, it yields nothing but encrypted data.
- One session process for each peer keeps the connections with the others alive where the data from one person makes it crash.
- The core process signs. It checks that what it is asked to sign has the fixed form of this purpose, and signs nothing else.
- Both kinds are started only when people work together, and end afterwards.

#### The cryptography

The exchange of keys and the signatures each join a classical method with a post-quantum one. What is recorded today could be decrypted by a quantum computer of the future, so the exchange of keys is post-quantum from the start. The classical method beside it keeps what it protects safe, should a weakness be found in the newer one.

| Purpose | Method | Standard |
| --- | --- | --- |
| Protocol | TLS 1.3, directly between each two machines | [RFC 9846](https://www.rfc-editor.org/rfc/rfc9846.html) |
| Exchange of keys | MLKEM1024X448, which joins ML-KEM-1024 with X448 | Registered [with IANA](https://www.iana.org/assignments/tls-parameters/tls-parameters.xhtml#tls-parameters-8) as 0x11EF, as defined by [its draft](https://datatracker.ietf.org/doc/draft-preussmattsson-tls-mlkem1024-x448/) |
| Encryption, and protection against tampering | AES-256-GCM (`TLS_AES_256_GCM_SHA384`) | [NIST SP 800-38D](https://csrc.nist.gov/pubs/sp/800/38/d/final) |
| Authentication | Signatures that join ML-DSA-87 with Ed448 | [RFC 10073](https://www.rfc-editor.org/rfc/rfc10073.html) |

- **The exchange of keys and the signatures share one curve.** X448 and Ed448 are both computed on Curve448, so one implementation of a curve serves both.
  - The communication is safe only where the exchange of keys and the authentication both hold. A second curve, such as P-384 in the groups of [RFC 10024](https://www.rfc-editor.org/rfc/rfc10024.html), would therefore not make it stronger, but would be one more thing to trust and to test.
  - Any 56 bytes received can go into X448 as they are, and only a result of all zeros has to be refused. With P-384, a check that the point received lies on the curve must not be forgotten, or secrets can leak.
  - What is shared is the code, never a key. An X448 key is made for one connection and thrown away.
  - OpenPGP pairs the same methods for its higher level ([RFC 9980](https://www.rfc-editor.org/rfc/rfc9980.html)).
- **MUTOS makes no protocol of its own.** With TLS directly between two machines, the communication is encrypted from end to end even where others relay it. Three people or more connect in pairs. A protocol for groups is not needed, as everybody who takes part may read everything.
- **There is one set of methods, and no negotiation.** Nobody can be led to a weaker one. To change a method, the version of the format of the communication is raised.
- Neither 0-RTT nor the resumption of sessions is used. Every connection exchanges keys and signs anew, and a long one is made again from time to time.
- The standards fix the hashes inside these methods: SHA-384 in TLS, and SHAKE256 with an output of 64 bytes in the signatures. They are used as they are. Where MUTOS decides, it uses SHA-512 (§11.5).
- Until the libraries for TLS support these signatures, the handshake runs with throwaway keys. Right after it, each side signs a value that belongs to this connection alone (TLS's exporter) together with its role, and sends the signature to the other.

#### The routes

- As far as possible, everybody is connected with everybody directly. Where two cannot be, another of the people or a relay passes their data on, still encrypted.
- **MUTOS does not rest on servers run by its author.** People connect directly (by IPv6, the settings of the router or a VPN), or through a relay that they choose. The program of the relay is distributed for people to run themselves.
- A relay need not be trusted, as it carries encrypted data alone. It sees the IP addresses, the times and the amounts. In direct connections, people see each other's IP addresses. MUTOS shows which of the two applies before connecting.

#### Where edits meet

| What meets | What happens |
| --- | --- |
| Two people change the same parameter | The value with the later number stays |
| One changes what the other has deleted | The change has no effect, and the one who made it is told |
| Two edges would make a cycle together | The later edge is refused, and the one who made it is told |
| Changes to different things, or to different parameters of the same thing | Both take effect |

- The same function applies the operations and checks the graph as when one person works alone (§3.6).
- Values in the middle of a drag are sent as a preview. They have no number, and may be lost.
- When the connection breaks, everybody can go on with their own copy. It is merged at the reconnection, and MUTOS lists the operations that had no effect.
- **Undoing takes back one's own operations alone,** by sending the opposite as a new operation. Where someone else has changed the same place since, MUTOS first shows what would be lost.

#### Recordings, media and plugins

- Every machine records by itself. What has been recorded is sent part by part, and checked by its hash.
- Media can come from anybody who has them. As their names are their hashes (§11.5), whoever hands them over need not be trusted. Edit operations go first on the line, so that media never hold them up. Only the media reader (§11.7) interprets media that arrive.
- A node whose plugin is missing plays the prerendered output (§5.2) of someone who has the plugin, and only those who have it can change its settings.
- **The executables of plugins are not sent.** A state of a plugin that has come from someone else is given to the plugin only once the user has allowed it for that person, as a crafted state can be an attack (§11.7).

#### What the others receive

- Before the start, MUTOS shows what will be handed over: the contents of the project, the media, the names of their original files, and the names and states of the plugins. Paths of files, other projects, settings and the name of the user's account are not sent. The name that others see is chosen when connecting.
- **What has been handed over cannot be taken back.** Removing someone does not delete their copy, and MUTOS does not say that it does.
- The first messages exchange the version of the format, the identifier of the build and the place where its source code can be had, and the screen of the connection shows them. Whoever lets others use a modified MUTOS this way thereby offers its source code, as section 13 of the AGPL asks.

#### What is tested

- Where any one bit of a message is changed on its way, or messages are reordered or repeated, the receiver closes the connection.
- Keys that are not registered, revoked keys, signatures for another purpose, and invitations that have expired or been used are all refused.
- The news of a revocation reaches everybody, even where the orderer drops it or someone was cut off. Operations with a number after it have no effect, and those before it remain.
- Neither keys nor decrypted contents appear in the memory of the network process or on the line. The session process reaches neither the network nor files.
- Operations beyond the permissions, of extreme sizes, or on things that do not exist are refused, and leave the project unchanged.
- The rules of the orderer hold in a model with the actual types and the function that applies the operations (§13.4). An orderer that shows different orders is found out.
- Whichever process is ended by force during a connection, the project is not lost.

## 9. Toolchain, dependencies and CI

- Rust and LLVM/Clang are used at their latest versions, which the CI fetches. C and C++ (the Qt frontend and the layout checks) are compiled with LLVM's toolchain on every system, and LLD is the linker (Swift is the exception of §7).
  - "The latest" means **the latest version, pinned, and moved up regularly**. Fetching the latest at every run would make builds unreproducible and bisecting impossible. `ci/setup.sh` (after kiral's) pins the versions and checks what it fetches by SHA-256 and by the fingerprints of signing keys.
- **Panics abort** in the release builds (`panic = "abort"`). A panic means a broken invariant, and unwinding would carry on from it, perhaps as far as saving a project in that state; aborting leaves the project as it was last saved atomically (§11.5), and lets the system's crash reporter take the backtrace where the panic happened. On the audio thread a panic could not be caught in any case, as panicking allocates its payload (§5), and a panic that leaves an `extern "C"` function aborts whatever the setting. Only the process that panicked goes down (§8.4). Even where it is the core process, the recovery journal (§11.11) gives the work back up to the last operation. The processes that host plugins are restarted by the core process when they crash (§10.1). The tests still unwind, as their harness needs.
- **The distributed builds take the dist profile:** the release profile with fat LTO and one codegen unit, so that the nodes can inline the kernels across crates. LTO changes no result in floating point: Rust neither contracts floating-point operations by itself (§7.3) nor reorders them. The release profile, which the CI tests, leaves LTO out, as LTO would go through every test binary with the standard library, which takes far longer than the tests themselves. The measurements that decide on forms in assembly (§7) are made in the dist profile.
- **Integer overflow is checked in the release builds too** (`overflow-checks = true`). Unchecked, a size computed from an input silently becomes a small one. Computations meant to overflow use functions such as `wrapping_add`.
  - It costs little time. The parts of `mutos-kernels` take about 1 % longer on average with the kernels for AVX2, and no longer in their portable forms.
  - Slices in a loop are written `x[from..][..n]`, not `x[from..from + n]`. Once the addition is checked, the compiler no longer sees how long the slice is, and the loop does not become vectors. The portable halfbands took from 1.3 to 1.7 times as long for that reason.
  - Should a crate still become slower, the checks are turned off for it alone.
- **Hardened binaries:** PIE and full RELRO on Linux, CFG and CET on Windows, and BTI and PAC on AArch64 are enabled as stable Rust comes to offer them. The kernels in naked functions (§7.2) are checked to keep their rules too. Whether the distributed binaries have them is checked in the CI by **examining the files that were made**, not the settings.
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

- The formats are CLAP, VST3 and AU (on macOS: AUv2 and AUv3). As §7 says, the hosts are written in Rust, apart from that of AUv3. They are made in the order CLAP, VST3, AUv2, AUv3: CLAP is a small C ABI, on which the isolation can be made solid first, and AUv3 takes a host in Swift.
- **AAX is not hosted.** AAX is the format of Avid's products (Pro Tools and others), and AAX plugins run only inside Avid's products. Needing AAX for Pro Tools is a matter for those who make plugins (Keptone and others), not a format for MUTOS to host.
- **LV2 is not supported.** The main plugins of that format come as CLAP or VST3 too. It would take a parser of its metadata (RDF) and a host of its own kind of user interfaces, which add to the attack surface (§13.1).
- **Plugins for x86-64 on AArch64** run on Windows alone, where the system emulates the host for x86-64. The general support of Rosetta 2 ends with macOS 27, and Linux has no emulation as a standard.
- **Plugins for Windows** are to run on Linux too, through the Wine of the user (§10.13).
- Plugins are hosted in **separate processes**, as robustly as possible. Every isolation mechanism that each system offers is used where it can be.

### 10.1 The trust model

- The processes of plugins are **not trusted**. Their messages, the contents of shared memory, and the latencies and parameter information that they report are all inputs to be checked before use, and are fuzzed.
- The DAW does not stop when the process of a plugin crashes. Its nodes output silence, and the user interface shows the failure. The states of plugins are saved regularly, so that they can be restarted and restored.
- Playback in real time has a deadline for responses. A block not returned by its deadline is taken as silence, and a plugin that misses repeatedly is isolated and stopped. The deadline and the number of misses before stopping are settings (principle 5).
- **Offline computation does not fill with silence at a deadline.** Export, prerendering and analysis (docs/NODES.md §3.2) wait for the plugin's response: an output that is filled with silence at a deadline is not the right result, and nothing bounds its error.
  - The limit of waiting that detects a hang is a setting apart from the deadline of real time. Beyond the limit, the computation stops with an error shown to the user. It is never filled silently with silence.

#### Rules that keep faults from spreading

Even between separate processes, a fault spreads where another process waits for the one that failed, or writes to it. The rules below apply to **all** of these: the hosts of plugins, the ASIO hosts (§8.2), the media reader (§11.7), the processes that render (§5.2) and the dialog process (§10.12). They are called "external processes" from here on. The same rules apply between the core process, the audio process and the UI process (§8.4).

- **No thread of the core process, the audio process or the UI process waits for an external process without a limit.** The threads of the user interface do not wait at all. Every inquiry (the list of parameters, getting the state, opening and closing a GUI and so on) is asynchronous, and its result comes later. Even where a plugin's API is synchronous, that synchrony ends inside the host's process.
- **Writing does not block either.** Where the other side does not read, a write stops once the buffer is full. Sending is non-blocking, and what cannot be sent at once goes into a queue with a limit. Beyond the limit, the other side is treated as not responding.
- **The end of a process is told to everything that waits for it.** A wait on shared memory (a futex and the like) does not wake when the other side ends. The end of each external process is watched (a pidfd on Linux, the handle of the process on Windows, kqueue's `EVFILT_PROC` on macOS), and the threads that wait for it are woken at once, not left waiting until the deadline of real time or the limit of offline computation.
- **SIGPIPE ends nothing.** By default, writing to a pipe or a socket whose other side has ended ends the process. In a program that starts from Rust's `main`, the standard library has the signal ignored, but not in the processes that start from a `main` in C++ or Swift. It is ignored as the first thing done, on every system that has it. Sending to sockets uses `MSG_NOSIGNAL` as well (`SO_NOSIGPIPE` on macOS). The external processes do not inherit the setting.
- **Shared memory holds no locks with an owner.** Where a process ends while it holds one, nobody can release it. The exchange only advances numbers.
- **All the pages of shared memory are allocated when it is made**, so that no allocation can fail later and crash a read or a write. The core process unmaps it on its own side once it has handed it over (§8.4).

**The sound of a node that has crashed**

- The change to silence, and the return after restoring, get a gain ramp (§2.1).
- **The delay stays as it was before the crash.** A change would compile the schedule again, and make the sound of the other paths jump too.
- **The silence of a crash or a missed deadline is never written into anything that remains.** In prerendering (§5.2) and export, the whole computation fails once an external process crashes or returns an error. A partial result does not enter the cache, and the file of an unfinished export is not left as if it were complete. A recording in real time does not stop: the ranges that are missing are recorded and shown.

**Saving the project**

- Saving does not keep waiting for the answers of plugins. Where a state does not come within the limit, the project is saved with **the last correct state that was received**, and MUTOS shows this.
- The state of a plugin that has crashed, cannot be loaded or is missing is not overwritten with an empty or an initial one. The bytes that were read are saved again as they were.

**Starting again**

- Starting again automatically has a limit of times, and intervals that grow (settings). Beyond the limit, it stops until the user acts, so that a plugin that crashes whenever it loads its state is not started for ever. §11.12 sets what is stopped so that the rest can go on.
- The system's dialogs that tell of a crash (Windows Error Reporting and the like) are not shown for external processes. While such a dialog is open, the process does not end, and its end is noticed late.
- **When the core process crashes:** the audio process, the UI process and the external processes notice its end by themselves and end. The ASIO host is not killed at once, but given time to stop and release its driver in order. Otherwise the device could stay in use, and might not open even after MUTOS is started again. Where it does not end in time, it is killed.
- The standard output and the standard error of external processes go into a log with a limit. A reader that has stopped then cannot stop an external process, and the log cannot fill the disk.

### 10.2 Isolation on each system

Linux has the most items because MUTOS stacks small, independent mechanisms there by itself. AppContainer on Windows and the App Sandbox on macOS gather most of them into one mechanism of the system. The number of items says nothing about strength. This is what each system uses for the same purpose:

| Purpose | Linux | Windows | macOS |
| --- | --- | --- | --- |
| Restricting files | Landlock | AppContainer, and PSEC where it can be used | App Sandbox |
| Restricting the network | Landlock, seccomp | The capabilities of AppContainer | The entitlements of the App Sandbox |
| Restricting calls to the kernel | seccomp | Only those for the screen (win32k) can be forbidden, as a whole. It cannot be used for processes with a GUI | There is no public means |
| Restrictions until a GUI is opened | The gatekeeper of connections (§10.8) | There is no such mechanism. The integrity level is low, so MUTOS's windows cannot be operated | There is no such mechanism |
| Limits of resources | cgroup v2, rlimits | Job objects | Few means to set limits. The use is watched, and a process that goes beyond is ended |
| Another layer against bugs in the implementation | SELinux, AppArmor (§10.11) | Integrity levels, process mitigation policies | Launch constraints |
| Protecting the record from ordinary applications | The strict package (SELinux) | None. The user's signature (§11.9) serves | The container of an app group (§11.8) |

- **Where the processes of plugins may never write, on any system:** the settings of MUTOS, the record of trust and approvals (§11.8), the executables of MUTOS, the folders searched for plugins, and the folder of the project. Where the user allows a plugin to write to a folder, a folder that contains any of these cannot be allowed. Were the folders searched for plugins writable, an isolated plugin could put another there, to be loaded next. This is an exception to principle 5.
- **Linux:**
  - MUTOS depends on neither AppArmor nor SELinux, since distributions have only one or the other, or neither enabled. The base of the isolation is **seccomp and Landlock**, with every feature of the kernel usable without privileges layered on as far as possible. Where AppArmor or SELinux is enabled and MUTOS's policy is installed, that layer is added as well (§10.11).
  - **Required layers** (needing neither privileges nor namespaces):
    - `PR_SET_NO_NEW_PRIVS`: the precondition for using seccomp without privileges, which also prevents gaining privileges through setuid and the like.
    - seccomp-bpf: an allowlist that forbids the system calls that plugins do not need, refusing the creation of new processes (clone without `CLONE_THREAD`, execve), ptrace, the creation of sockets of address families not permitted to plugins, binding to UNIX sockets and so on. `io_uring_setup` is refused too, as operations submitted through io_uring pass no check of seccomp. Existing plugins do their I/O with ordinary system calls, not io_uring, so forbidding it costs no speed. `seccomp()` and `prctl(PR_SET_SECCOMP)` are refused as well: a filter installed later that takes precedence over the user notification could bypass it (`seccomp_unotify(2)`). The gatekeeper of §10.8 rests on this.
    - **Mediating `connect()` through seccomp's user notification:** every `connect()` to a UNIX socket is notified to the core process (§8.4), which decides whether to allow it (§10.8). By default every one is refused, which stops connections to the session's D-Bus, to PipeWire, to the display server and so on. This uses features of kernel 5.14 and later (`SECCOMP_IOCTL_NOTIF_ADDFD` and `SECCOMP_ADDFD_FLAG_SEND`).
    - Landlock: an allowlist that narrows access to the file system. At start-up, the version of Landlock's ABI that the kernel supports is queried, and every usable feature is used: restricting TCP connections and listening (ABI 4), ioctl on devices (ABI 5), abstract UNIX sockets and the reach of signals (ABI 6), the resolution of UNIX sockets named by paths (`LANDLOCK_ACCESS_FS_RESOLVE_UNIX`, added in 2026), UDP (added in 2026) and so on.
      - Note: on kernels without `LANDLOCK_ACCESS_FS_RESOLVE_UNIX` (the kernel that Ubuntu 26.04 ships among them, by the look of it), Landlock cannot stop `connect()` to UNIX sockets. The control of connections to UNIX sockets therefore rests on the mediation through seccomp above, and Landlock is a further defence where it can be used.
    - Where the kernel has Landlock disabled, the user is told plainly that the isolation is weakened. MUTOS does not go on silently.
  - **Layers used where possible:** namespaces (user, mount, pid, ipc, net).
    - Ubuntu lets only the applications that an AppArmor profile permits create unprivileged user namespaces (from 23.10). Where MUTOS's profile of AppArmor (§10.11) is installed, namespaces are used with its permission. Without it, creating them fails, and MUTOS goes on without namespaces. The isolation is designed to hold with the required layers alone.
  - **Resources and processes:**
    - Shared memory is created with `memfd_create`, and sealed with `F_SEAL_SHRINK`, `F_SEAL_GROW` and `F_SEAL_SEAL`. Unsealed, it could be truncated by the plugin's side, and the audio process reading it would crash with SIGBUS. Where the receiver may only read, `F_SEAL_FUTURE_WRITE` is added before `F_SEAL_SEAL` (§8.5).
    - Child processes are managed through pidfds (`CLONE_PIDFD` of `clone3`, `pidfd_send_signal`), so that reused PIDs cannot be mistaken for them.
    - The processes of plugins end when the core process ends. What `PR_SET_PDEATHSIG` watches is not the parent **process**, but the **thread** that started the child: when that thread ends, the plugin's process is ended even though the core process still runs. The external processes are therefore started by a thread of their own, which lasts until the core process ends. At an `execve` with a transition of policy (§10.11), as SELinux makes, the kernel can clear the setting, so the process that was started sets it again first, and checks that its parent has not ended already.
    - Child processes keep no file descriptors other than those handed to them (`close_range`).
    - rlimits restrict core dumps and the number of file descriptors.
    - **Runaway threads of high priority:** `RLIMIT_RTTIME` limits how long a thread under SCHED_FIFO can run without making a system call that blocks. The kernel ends a process that goes beyond. Without the limit, one endless loop in a plugin would all but stop MUTOS's user interface and the machine itself.
    - **Running out of memory:** the `oom_score_adj` of the processes that are started is raised above that of the core process (raising needs no privileges). The initial values, adjusted in the implementation, are +900 for rendering and scans, +800 for plugins and the media reader, +100 for the UI and +50 for the audio. The higher the value, the sooner a process is picked before other applications, so those of the UI and the audio are modest. A plugin's process can **lower a raised value back by itself**, so Landlock does not let it write to `/proc`.
    - seccomp too allows the system calls that send signals (`kill`, `tgkill` and so on) only for the process itself. `pidfd_send_signal` is not allowed, as its arguments do not tell the target. This is added to the restriction by Landlock (ABI 6).
    - **The processes are put into separate cgroups.** Desktop environments put all the processes of an application into one scope (a cgroup). When memory runs short, `systemd-oomd` ends **a cgroup as a whole**. Unless they are separate, one plugin that wastes memory takes the core process, the audio and the UI down with it. Even where the kernel picks the plugin alone, systemd by default (`OOMPolicy=stop`) stops the other processes of the same scope.
      - The user's systemd is asked (`StartTransientUnit`, which needs no privileges) to put the core, the audio, the UI, each host of plugins, rendering and the media reader into scopes of their own. The scopes of the core and the audio get `ManagedOOMPreference=avoid` and `OOMPolicy=continue` (§8.4).
      - The scopes of plugins, rendering and the media reader get limits of memory (`MemoryMax`) and of the number of processes (`TasksMax`). The limits are settings for each plugin (principle 5).
      - The names of the scopes follow the naming of the desktop environments (`app-<application ID>-<random>.scope`), as the desktop portal and others identify applications by them. The separate scopes are checked to be identified still.
      - Where there is no systemd, the processes cannot be separated. The screen of the state of the isolation shows it, and only `oom_score_adj` and rlimits are used.
  - **Real-time priority:** the processes of plugins cannot reach D-Bus, and seccomp does not let them change priorities either. The audio process therefore gives the priority to the audio threads of plugins: as §8.3 says, it first sets it on the thread with `sched_setscheduler`, and otherwise the core process asks rtkit for it, with the thread's ID.
- **Windows:**
  - **Required layers:**
    - **AppContainer.** Each binary of plugins gets **an AppContainer of its own**, with its own identifier (SID) and folder. Sharing one would let a plugin read the settings and licenses of another. An LPAC (Less Privileged AppContainer) is tried first: by default, it does not even reach the resources that are open to every AppContainer (`ALL APPLICATION PACKAGES`). Only plugins that do not work in an LPAC run in an ordinary AppContainer, which is recorded and shown (§11.8). A restricted token of low integrity level, for those that do not work in an AppContainer either, is used only where the user chooses it.
    - **The network:** by default, its capabilities (`internetClient` and so on) are not given. They are given only to the plugins that the user has allowed.
    - **Job objects:** they limit memory and CPU, limit the number of processes to 1, and surely end the process when the core process ends. They also forbid the clipboard, switching desktops, changing the system's settings and logging off. The clipboard can be allowed by the user, for plugins that need pasting.
    - **Process mitigation policies:** they are given as attributes when the process is made, so that they hold before the code of the plugin runs. They forbid creating child processes, loading DLLs through extension points (AppInit's DLLs and so on) and loading DLLs from places on the network, and make the use of an invalid handle an error at once. They also forbid loading files of low integrity level, with exceptions for the plugins that do not work under it, kept in the protected record (§11.8): a plugin could otherwise load a DLL that it wrote itself, past the approval (§10.10).
    - **Handles to be handed over are listed:** a child process inherits only the handles that are named (`PROC_THREAD_ATTRIBUTE_HANDLE_LIST`).
  - **A layer used where possible: PSEC (Process Security Environment).** This API, added to Windows 11 in 2026, can allow the process of an AppContainer to read and write folder by folder **without changing any setting of the folders**.
    - Whether it can be used is told not by the version of the system, but by whether the API is there and an environment can actually be made. It is new, and there are reports of environments where making one fails. On failure, MUTOS falls back to the next method, and the screen of the state of the isolation shows it.
    - Where it cannot be used, only the SID of the plugin's AppContainer is added to the ACL of a folder that the user has allowed. The places where it was added are kept in the protected record (§11.8), and it is always removed when the permission is withdrawn or the approval of the plugin is taken back.
  - **Not used:**
    - Forbidding dynamic code (ACG) and forbidding DLLs without Microsoft's signature (CIG) are not used for the hosts of plugins: they would break plugins that use JIT, and the plugins themselves.
    - Forbidding the calls for the screen (win32k) is not used for the hosts of plugins with GUIs either. These are used for the media reader (§11.7).
  - **The core process, the audio process and the UI process** may not load DLLs from places on the network or from files of low integrity level, so that none of them loads by mistake a DLL that an isolated plugin has written. The core process also refuses DLLs without Microsoft's signature (CIG), as it uses none but those of the system. What other software would inject is kept out. Where it cannot start under this, it goes on without, and MUTOS shows it.
  - **ASIO drivers** are third-party DLLs. They are not loaded into the audio process, but run in processes of their own (§8.2). Unlike plugins, they have to reach the device and the services of its maker, so they are not put into an AppContainer.
- **macOS:**
  - **The App Sandbox:** the helpers that host plugins run in it. Loading third-party plugins needs library validation disabled (`com.apple.security.cs.disable-library-validation`). This entitlement is given **to the helpers alone**; the core process, the audio process and the UI process keep library validation enabled.
  - **How permissions are given:** the entitlements of the App Sandbox are fixed for each executable when it is signed, and cannot be changed when it starts. The permissions of each plugin (§10.3) are realized as follows.
    - **The network and JIT:** a separate helper is bundled for each combination of entitlements (neither, the network alone, JIT alone, both). Which one is started depends on the permissions given to the plugin.
    - **Folders:** the core process hands the folders that the user has allowed to the helper as bookmarks. Only the helper that receives them can use the folders.
    - No helper has entitlements for the microphone, the camera, contacts and the like.
  - **Separating plugins from each other:** there is one container (a folder of its own) for each bundle ID of a helper, so that by itself, plugins that run in the same helper could read each other's settings and licenses. Plugins do not write to the shared container. The core process prepares a folder for each plugin, and hands over the bookmark of that folder alone. Where something is still not separated, the screen and the documents tell of the limit.
  - **Launch constraints:** a helper can be started only where its parent process is MUTOS (the same developer's signature and identifier). Otherwise, other programs could run code of their own under MUTOS's signature, through a helper that can load arbitrary code. They hold only for signed builds.
  - **AUv3** runs in another process (an app extension) by the design of the system itself, and so rests on the system's mechanism. Loading out of process is always asked for explicitly, and a host process of its own holds the instances (§10.12, §8.4).
  - **The core process, the audio process and the UI process** have the Hardened Runtime enabled, with no exceptions that loosen it (§11.8). The protections of memory that Xcode's Enhanced Security turns on are used in the core process and the UI process, which have time to spare. For the audio process, a measurement decides.

### 10.3 Isolation against what plugins need

- Many commercial plugins need access to the folders of sample libraries and presets and to license files, and network connections to activate their licenses. Too strict an isolation breaks them.
- By default the isolation is strict, and the user adds permissions plugin by plugin (folders allowed to be read, whether the network is allowed). Permissions are saved for each plugin, not for each project. The unit of a plugin here is not the identifier that it declares, but **the binary that was approved** (§10.10). An identifier is only a claim: tied to it, the permissions given to the real plugin would pass to a malicious one that claims the same identifier.
- **Saved permissions are used only for trusted projects.** They are saved for each plugin. Used everywhere, they would fall to the attacker when a state planted in someone else's project takes over a plugin, with all that the user once allowed it (reading folders, the network). A project that is not trusted (§11.7) starts without permissions.
- **Where the binary of a plugin lies is never taken from a project.** A project holds only the identifier and the version of a plugin. The binary to run is looked up by the identifier among the **approved** plugins (§10.10) of the environment. A path in the project could make MUTOS run any binary bundled with it.

### 10.4 Exchanging audio

- Audio and events are exchanged through ring buffers in shared memory.
- Waiting across processes needs the system's mechanisms of synchronization. This is, with the exchange with the APIs of audio devices, the exception to "no system calls on the audio thread" of §5:
  - Linux: futex (which can wait on an address in shared memory).
  - macOS: `os_sync_wait_on_address` (in its variant that supports waiting in shared memory).
  - Windows: `WaitOnAddress` cannot cross processes, so an event object or a semaphore.
  - Between Linux and a host in Wine (§10.13): a byte written into a pipe.
- Every block makes a context switch between processes, so the number of processes adds directly to the latency and to the load on the CPU.
- **One process for each plugin binary.** The instances of one product share one process, but for the second instance by which a part is rendered in the background (§5.2): it has a host of its own, so that a crash there does not silence what is playing. The latency and the load on the CPU are lower than with a process for each instance, and different products are isolated from each other.
  - Hence when one instance of a binary crashes, the other instances in the same process go down with it. The restoring of §10.1 covers every instance in the process.
- **The design of the IPC does not assume that both sides run on the same kernel**, so that the same format can serve plugins in a virtual machine (§10.9) later.
  - Messages and the layout of shared memory hold no pointers, no handles and no numbers of file descriptors. Places are offsets from the start of the shared memory.
  - The layout fixes the widths of words, their alignment and the order of bytes.
  - Waiting is abstracted into two operations, "wake the other side" and "wait to be woken", which the mechanisms of each system above implement. A futex cannot cross the boundary of a virtual machine.
  - Passing file descriptors (for the gatekeeper of §10.8 and so on) goes through a separate channel particular to each system, not through that of the audio.
- **A process is never shared between different trust levels (§11.7).** When the level is raised, the plugin is opened anew in a new process.

### 10.5 The GUIs of plugins

- Plugins run in other processes, so their GUIs cannot always be embedded in the DAW's window.
  - X11 (XEmbed) can embed across processes.
  - Windows can too, by `SetParent`, **but MUTOS does not use it**. A parent, child or owner relation across processes ties the handling of input of both threads together, so that MUTOS's user interface would stop when a plugin's GUI stops responding.
  - **Wayland cannot embed.** CLAP's specification too asks for floating windows on Wayland.
  - On macOS, there is no public API to embed an NSView across processes, AUv3 apart.
- The GUIs of plugins are therefore **floating windows** on every system, and are not embedded in MUTOS's windows. On Windows, no owner window is set either.
- MUTOS sends no messages to the windows of plugins directly. Bringing one to the front (§10.6), changing its scale (§10.7) and the like are asked of the host through IPC.

#### Linux: the DAW on Wayland alone, the GUIs of plugins through XWayland as well

- Almost every existing GUI of a plugin for Linux is X11. JUCE's Linux port is X11 alone, and the existing plugins made with JUCE stay on X11 even if JUCE supports Wayland in the future. VST3 3.8 added a type for Wayland (`kPlatformTypeWaylandSurfaceID`), but few plugins support it yet.
- The UI process runs on Wayland alone (§8.1). The GUI of a plugin is shown by the process that hosts it, as an X11 window through XWayland. The GUIs of plugins are floating windows of other processes, so the UI process need not speak X11.
- The process that hosts plugins implements the following:
  - X11 parent windows: VST3 has no floating mode and always embeds into a parent window that the host provides (`kPlatformTypeX11EmbedWindowID`), and some CLAP plugins too can only embed on X11. The host's process therefore creates a top-level window on XWayland and passes it as the parent. libxcb is linked dynamically as a library of the system, and its functions are declared by hand.
  - An event loop: VST3's `Linux::IRunLoop`, and CLAP's `posix-fd-support` and `timer-support`, on the main thread of the host's process, independent of MUTOS's UI toolkit.
  - Wayland: CLAP's floating windows on Wayland, and VST3 3.8's type for Wayland (`IWaylandHost`).
- The benefit: the UI process is a native Wayland client, so plugins on XWayland can neither snoop on the DAW's windows nor inject input into them. The lack of isolation between X11 clients is confined within XWayland.
- The limitation: an X11 window cannot be made a child (transient) of a Wayland window, so a plugin's window is a top-level window independent of the DAW's, and can be hidden behind it.
- Where there is no XWayland, X11 plugins run without GUIs (audio processing and the operation of parameters still work), and the user is told so.

### 10.6 Bringing the windows of plugins to the front

- The window of a plugin need not always stay on top. It may hide behind the DAW, but an operation in the DAW (a node's "Show GUI" and the like) can **always bring it to the front**.
- Bringing it to the front is done by the process that hosts the plugin, not by the UI process. Every system restricts bringing the windows of other processes to the front at will (the prevention of focus stealing). The UI process therefore obtains a "right to come to the front" on the ground of the user's operation, and passes it to the host's process through the core process.
  - **Linux (Wayland):** the UI process obtains an xdg-activation token tied to the user's input event (`requestXdgActivationToken` of KF6's KWindowSystem), and passes the token to the host's process through IPC.
    - A native Wayland window of a plugin comes to the front by passing the token to `xdg_activation_v1.activate`.
    - An X11 window uses the token as the ID of its startup notification (`_NET_STARTUP_ID`), and requests `_NET_ACTIVE_WINDOW`.
  - **Windows:** the UI process grants the right to the host's process with `AllowSetForegroundWindow`, and the host's process calls `SetForegroundWindow`.
  - **macOS:** the UI process yields activation to the helper with `NSApplication.yieldActivation(to:)`, and the helper calls `activate()` (cooperative app activation).

### 10.7 HiDPI

- Plugins are given the scale of their GUIs explicitly: VST3's `IPlugViewContentScaleSupport::setContentScaleFactor`, CLAP's `clap_plugin_gui.set_scale` (X11 and Win32 are APIs of physical pixels, so the host passes the scale). The sizes of parent windows are decided in physical pixels too, multiplied by the scale.
- **X11 plugins on Linux are given the scale that XWayland uses**, not the monitor's scale that the UI process knows on Wayland: XWayland decides the coordinate system of X11 windows. The host's process reads the X server's XSETTINGS (`Xft/DPI`) or the resource `Xft.dpi`, and divides it by 96 to get the scale.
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
  - Before its isolation begins, the process of a plugin installs its seccomp filter and passes the listener of user notifications (a file descriptor) to the core process (§8.4), through an IPC channel made before the isolation.
  - When a plugin calls `connect()` on a UNIX socket, the kernel stops the call and notifies the core process.
  - The core process uses the destination's address **only to classify it** (an X11 display, a Wayland display, or something else).
    - If no GUI has been opened, or the destination is not a display server (the session's D-Bus, PipeWire and so on), the core process returns a refusal (`ECONNREFUSED` or the like).
    - If a GUI has been opened and the destination is a display server, **the core process itself connects to the real display server**, and installs that socket into the process of the plugin at the same file descriptor number (`SETFD` and `SEND` of `SECCOMP_IOCTL_NOTIF_ADDFD`). To the plugin, `connect()` seems to have succeeded as usual.
  - The point of its safety: the arguments of a notification (the destination's address) lie in the plugin's memory, which can be rewritten while the core process reads it (TOCTOU). But the core process never connects to the address that the plugin gave. It connects only to the real display server that it chose itself, so however the address is rewritten, the result is either a refusal or a connection to the display server. After reading, `SECCOMP_IOCTL_NOTIF_ID_VALID` checks that the notification is still valid.
- The advantages over relaying bytes:
  - Nothing is copied for relaying: once connected, the plugin and the display server talk directly.
  - No implementation is needed to relay the passing of file descriptors (MIT-SHM, DRI3, Wayland's shared memory).
  - The gate holds even on kernels whose Landlock lacks `LANDLOCK_ACCESS_FS_RESOLVE_UNIX` (§10.2).
- X11 authentication: plugins may be allowed to read the Xauthority file. Knowing the cookie, they still reach the display server only through the gatekeeper, and only if it allows.

#### No revocation

- After a GUI is closed, the connection to the display server must not be cut. libX11's default error handler makes the process `exit()` when the connection is lost, and JUCE keeps its X connection for the lifetime of the module, after its editors are closed. Cutting the connection would therefore bring down every instance in the process. Plugins that use libwayland-client may abort when the connection is lost too.
- A process that has once opened a GUI may keep its connection to the display server until the process ends. It goes back to a process without the permission only while playback is stopped, or when the project is opened again.
- The risk that remains: after its GUI is closed, a plugin can still snoop on the other X11 applications on XWayland. The UI process is a native Wayland client, so its windows are not among them (§10.5).

#### Other permissions that GUIs need

- Besides the connection to the display server, the following permissions are given from the start. None of them is a means of showing a GUI without a connection to the display server.
  - ioctl on GPU render nodes (`/dev/dri/renderD*`), which plugins that draw their GUIs with OpenGL and the like need. Landlock restricts ioctl on devices (§10.2), so it is allowed explicitly.
  - Reading fonts and the settings of fontconfig, icon themes and the like.

#### Plugins that look for the display server when they are initialized

- Some plugins may try to connect to the display server when they are loaded, remember "no display" when refused, and be unable to open their GUIs later.
- For such plugins alone, the GUI is opened by opening them again, in a process allowed to connect to the display server from the start. The procedure of opening again (saving and loading the state, running side by side with a crossfade, sending the held notes again) is used in this case alone. Which plugins need it is recorded, and they are loaded into processes allowed from the start the next time.

### 10.9 Isolation by virtualization (later)

This layer runs plugins in a virtual machine, by the CPU's support for virtualization. The isolation of §10.2 can be broken by an attacker who exploits a flaw of the system's kernel. In a virtual machine, what the plugin touches is the guest's kernel, which reduces the attack surface of the host's. It is not part of the first implementation, but the following is assumed.

- **Its place:** it does not replace the isolation of §10.2, but is stacked on it. It is optional, chosen plugin by plugin, and not used by default. Where it cannot be used, nothing else in MUTOS changes.
  - The process that runs the virtual machine (the VMM) runs in the isolation of §10.2 itself: once a VMM has been taken over, the attacker in the guest gains the rights of that process on the host. `/dev/kvm` is opened before the isolation begins, and cannot be opened after.
  - A virtual machine does not protect what has been allowed. Folders and the network, once allowed, can be used from inside the virtual machine too. The design of permissions (§10.3) is needed all the same.
- **Linux (KVM) alone is covered.** The guest can use a Linux kernel and be shown the host's libraries read-only, so no image of a system has to be distributed.
  - The permissions of `/dev/kvm` differ between distributions, so MUTOS finds out by actually opening it. Where it cannot, it shows the reason, and goes on with the isolation of §10.2 alone.
  - A GUI takes away from the benefit of this layer. Showing the GPU to the guest makes the host's GPU driver and the relaying of the drawing a new attack surface. Unless a GUI is open, the GPU is not shown.
- **On Windows, it is not used for plugins.**
  - Running plugins for Windows takes Windows in the guest too. Windows Sandbox is not in the Home edition, and only one can run at a time.
  - VBS enclaves are not used, as they protect the other way round. An enclave guards the secrets inside it from the process outside, and the code inside can read and write the memory of the host process: it is no place for a plugin that is not trusted. The APIs that it can use are few and it needs a signature, so existing plugins would not run in one in the first place.
- **On macOS, it is not used for plugins.** The guest would have to be macOS, of which no more than two can run at a time.
- **The CPU's support for virtualization is not used directly.** Where virtualization is used, it is only through the APIs that the systems provide (KVM on Linux, the Windows Hypervisor Platform on Windows, Hypervisor.framework on macOS).
  - On Windows, where Hyper-V or VBS runs, the hypervisor occupies VT-x or AMD-V, and other software cannot use it directly. The Windows Hypervisor Platform is the official API for running on top of it.
  - MUTOS distributes no kernel drivers. It neither changes the optional features of Windows, VBS or the settings of the firmware by itself, nor asks the user to turn them off.
- **The compatibility of plugins:** some copy protection refuses to work once it detects a virtual machine, and as the identifiers of the devices change too, licenses may have to be activated again. When this layer is chosen, MUTOS shows that some plugins will not work.
- **A measurement decides whether it is adopted.** The time of a round trip for each block is compared with that of a process under §10.2 alone, with short blocks such as 64 samples, by the worst case and the 99.9th percentile rather than the mean. If it cannot be used in real time, it could still serve offline computation (export and prerendering). The first trial is made with libkrun: the round trip can be measured before a VMM is written.

### 10.10 Approving plugins

**To examine a plugin is to run it.** With CLAP, finding out which plugins a binary holds means loading it and calling its function of initialization. Were MUTOS to scan automatically at every start, putting a file into the plugin folder would be enough to run its code. A binary that has not been approved is therefore never loaded, not even for a scan.

- **Whether approval is needed is decided by who can write the file.**
  - Plugins in places that administrators alone can write are approved by default: whoever could put them there already has administrator rights.
  - Plugins in places that the user can write need approval when they are first found, and MUTOS shows their name, place and signer. At the first start, they can be approved together.
  - The name of the folder does not decide it. The actual permissions are examined, of every file in the bundle and of every folder on the way to it.
  - The default can be changed by settings (principle 5). Approving everything automatically is NOT RECOMMENDED, and is shown while it is on.
- **Scans are isolated too.** Even approved plugins are scanned in the isolation of §10.2, with no permissions at all. Each binary gets a throwaway process of its own, with a limit of time. Where it crashes or goes beyond the limit, this is recorded, and it is not tried again until its contents change or the user asks. The DAW can be used during a scan.
- **An approval is tied to the contents.** What is recorded is the SHA-512 of the names and the SHA-512 of all the files in the bundle, the identifiers that the plugin declares, and the signer of its code signature. Only a signer whose signature the system has verified is used (Authenticode on Windows, the Team ID of the code signature on macOS).
- **When the contents have changed (by an update and so on):**
  - Where the plugin lies in a place that administrators alone can write, or has a valid signature of the same signer as before, its approval and its permissions carry over, and MUTOS tells of the change.
  - Otherwise, approval is asked for again, and the permissions (§10.3) are taken away. On Linux, where signing code is not common, this happens at every update of a plugin in the user's folders.
- **Where several binaries declare the same identifier**, MUTOS does not choose silently. It uses the approved one that was used before, and shows the conflict. Where none was used before, the user chooses.
- **Lists that come with a bundle (VST3's `moduleinfo.json` and so on) decide nothing.** Nothing guarantees that they match the binary.
- **Approval does not lift the isolation.** A signature and an approval show only who made a plugin and that the user chose it, not that it is safe.
- **The limit:** a file could be swapped between its check and its loading. On Windows, it is kept open without letting other processes write while it is checked and loaded, which closes this gap. In places that the user can write, the gap cannot be closed entirely on Linux. The approval is not there to stop an attacker with the user's rights (§11.8), but to keep plugins that were put there unnoticed from running.
- **fs-verity (Linux) is not used.** It would make approved files unchangeable, so that installers that write over a file to update it would fail, and it works on few file systems. Checking the plugins to be loaded, when they are loaded, is enough.

### 10.11 Mandatory access control (SELinux and AppArmor)

**It is used where it is there, neither depended on nor forced.** The isolation still has to hold with the required layers of §10.2 alone, and this layer is no reason to leave one of them out or to loosen it.

Loading a policy needs administrator rights, so the policies come in the packages for the distributions. MUTOS itself never asks for administrator rights to install one. A MUTOS that the user has built, or keeps in the home folder, does not have this layer.

#### The division of roles

| Layer | What it decides |
| --- | --- |
| Landlock, seccomp | What the user **allows the plugin now**, decided for each process at run time |
| SELinux, AppArmor | The limit that no permission of any user **can go beyond**, decided at installation, the same for every plugin |

A policy is static, so it cannot express the permissions that the user adds plugin by plugin (§10.3). Too strict, it would refuse a folder that Landlock allows, without giving a reason. The policies therefore hold only what is never to be allowed, and let through everything that the user can allow.

The worth of this layer is that it is **independent of the bugs of MUTOS's implementation**: even if MUTOS puts the rules of Landlock together wrongly, the limit remains. On the other hand, all the layers are in the same kernel, and an exploited flaw of the kernel can break them all at once.

#### The policy of each process

| Process | Policy |
| --- | --- |
| The hosts of plugins | Forbids only what is never allowed, below |
| Scans of plugins (§10.10) | Allows only reading, and loading for execution. No writing, no network, no new processes |
| The media reader (`mutos-media-reader`, §11.7) | The strictest. It opens no files itself, and reads only the file descriptors that it is handed. SELinux can express it by allowing `read`, but not `open`, on the user's files |
| The core process, the audio process, the UI process | Not restricted: a static policy cannot be reconciled with opening projects in any folder (the strict package restricts only the libraries that they load) |

#### What the hosts of plugins are never allowed

- Writing to the places where §10.2 lets no plugin write: the protected record, the settings, the executables of MUTOS, the folders searched for plugins. The folder of the project can be anywhere, so this layer cannot protect it, and Landlock alone does.
- Reading the file of the key (§11.8).
- ptrace and signals to other processes, and reading or writing the memory of the core process, the audio process or the UI process.
- Executing new programs, kernel modules, bpf, mounting.
- `connect()` to UNIX sockets. With the gatekeeper of §10.8, the core process connects and the plugin only receives the connected socket, so the plugin's own `connect()` can be forbidden altogether. Even a bug in the gatekeeper stops here.
- Operations that Landlock cannot restrict yet (`chmod`, `chown`, `setxattr`, `utime` and so on) on the places above.
- Loading, as executable, files from the folders of its own that a plugin can write, so that a plugin cannot put new native code there and load it next. JIT in anonymous memory is not forbidden, as some plugins would break. Neither is loading ordinary files of the home folder (the pitfall of labels, below).

#### How the policies are applied

- **MUTOS does not depend on libselinux or libapparmor.** The policy applies by itself when a program starts, by the label (SELinux) or the path (AppArmor) of its executable. Reading `/proc/<pid>/attr/` is enough to check the state.
- **With AppArmor, the profile is given by its name as well.** Where MUTOS is updated while it runs, its old executables lose their paths (§8.7), and a profile that goes by the path no longer applies. The process that is being started therefore writes the name of its profile to `/proc/self/attr/apparmor/exec` before `execveat`. Where the profile is not installed, the write fails, and the process goes on without this layer. SELinux needs none of this, as its labels belong to the file itself.
- **The order matters.** A transition of policy can be refused from a process that has set `PR_SET_NO_NEW_PRIVS`. The core process does not set it for itself. A host restricts itself after it has started and its policy applies: first `PR_SET_NO_NEW_PRIVS`, then Landlock, then seccomp.
- **Files are handed over as open file descriptors under AppArmor too.** The kernel does not check the path again of a file that an unconfined process has opened, and the core process, which opens them, is not confined.
- **Creating the namespaces and loading the plugin have separate profiles** (AppArmor). Only the former may create user namespaces (`userns`), and it loads no libraries other than the system's. Were they one, a host that can load arbitrary code would become a tool with which other programs get around Ubuntu's restriction of namespaces. Profiles with `flags=(unconfined)` are not used, for the same reason.
- **It does not stand in the way of turning the isolation off** (principle 6). Where the user has turned it off, hosts can be started without this layer too. Otherwise, a restriction thought to be off would remain.
- **The pitfall of labels (SELinux):** a file moved with `mv` keeps the label of the place where it was. Were loading allowed only by the label of the folders searched for plugins, a plugin moved there from the downloads folder would not work. Loading is therefore allowed for files with the ordinary labels of the home folder too. Writing to the folders searched for plugins is forbidden by the labels of the folders themselves, and Landlock protects the contents of the files moved there.

#### What is shown

- The policy that actually applies to a host that has started is read, and shown on the screen of the state of the isolation. It is not inferred from whether SELinux or AppArmor is enabled: the policy may not be installed, or may be in a mode that only logs and stops nothing (permissive, complain).
- The lack of this layer gives no warning, unlike the lack of a required layer (§10.2).
- Where a failure seems to come from this layer (refused although Landlock allows it), MUTOS says so, and shows how to look into the logs.

#### What is not done

- **Plugins do not get SELinux categories (MCS) of their own.** Separate domains of Landlock isolate them from each other well enough. The labels of the user's files would have to be rewritten, which would break more than it would gain.
- **A strict package by BPF LSM** for systems without SELinux is not made. Loading its rules takes a service that runs with administrator rights, which would be a new attack surface itself.

#### The strict package (SELinux only, optional)

The ordinary policy does not protect the protected record (§11.8) from the user's ordinary applications. For users who want that too, there is `mutos-selinux-strict`, apart from the ordinary package (`mutos-selinux`). The ordinary package neither depends on it nor recommends it, and its description tells what is lost, as below.

- **Its structure:** the ordinary package defines all the types of labels, and the strict one **only takes permissions away** (by `deny` rules of CIL, from version 3.6 of SELinux's userspace). Once it is removed, everything is back in its ordinary state, without touching any file.
- **A type for each process:** the core process (`mutos_t`), the audio process (`mutos_engine_t`) and the UI process (`mutos_ui_t`) are apart. The core process alone can touch the record and the key. As the UI process can ask the core process to change the settings of trust and isolation in the user's name, the UI process and the audio process are protected from `ptrace`, `noatsecure`, `dyntransition`, `setcurrent` and `share` as the core process is.
- **What is taken away:** **every** type of process other than that of the core process (`mutos_t`) loses these permissions.
  - Writing, creating, deleting and renaming the record and its folder, and changing their attributes and labels. Reading remains: the record is no secret, and the user can then back it up.
  - Every access to the file of the key.
  - `ptrace`, `noatsecure` (injecting libraries through environment variables), `dyntransition`, `setcurrent` and `share` on the core process, the audio process and the UI process.
  - The use, by the core process, of file descriptors inherited from processes of types other than MUTOS's (`use` of `fd`). This one is taken from the core process itself. This also stops anybody who brings in a channel from outside to command the core process (§8.5).
- **The core process is the only exception.** The tools that restore labels (`setfiles_t`) are not excepted either. Under Fedora's policy, ordinary applications can move to `setfiles_t` with `runcon`, so an exception would open a way around: changing labels by a file of rules of one's own.
- **What the core process, the audio process and the UI process must keep to:** if someone else's code runs in them, all of it is in vain.
  - They can load as executable only libraries in places that administrators alone can write. Qt plugins and Vulkan layers in the home folder can no longer be loaded.
  - They start no other programs under MUTOS's types. Opening a URL in the browser and the like goes through the desktop portal.
  - There are no means to raise a trust level or to give an approval by command-line arguments, environment variables or D-Bus. This holds with or without the strict package.
- **Where the key lies:** the key and the latest generation number of the record (§11.8) are kept not in the Secret Service, whose contents ordinary applications can read too, but in a file with a label for the key.
- **False folders are not trusted.** An ordinary application can rename the **parent** of the record's folder and put a false one there. The core process checks that the labels of the folder and the files are right, and otherwise treats the record as absent (§11.8).
- **Whether it works** is not told by whether the package is installed. MUTOS asks the kernel (`/sys/fs/selinux/enforce` and `/sys/fs/selinux/access`) whether SELinux is enforcing and whether writes from the types of ordinary applications are actually refused, and shows the result.
- **When switching to it**, the record so far is not carried over, as it may have been rewritten. The user registers everything again, by the steps for a lost key in §11.8.
- **What is lost:**
  - Deleting and restoring the record and changing the settings of isolation can be done only from MUTOS's screens. Deleting or restoring the whole home folder fails for this folder alone.
  - A MUTOS that the user has built, or keeps in the home folder, cannot use this record. It then uses another folder, and shows that this other folder is not protected in this way.
- **What it still cannot prevent:** an attacker who has administrator rights, and attacks that operate MUTOS's screens in the user's place, through the means of accessibility and the like. Starting MUTOS connected to a false display server and operating its screens is one of them. Accessibility is not sacrificed to stop this. Together with the user's signature (§11.9), the settings of trust, approval and isolation cannot be changed even by operating the screens. The screens and the documents say that it "prevents rewriting", never that it is "safe".
- **It cannot be made with AppArmor**, which has no way to refuse, from the side of the file, programs that have no profile. The documents say that this option does not exist on Ubuntu.
- **Tests:** the package is compiled together with the distribution's policy, and a search of the policy (setools) checks that `mutos_t` is the only type that can rewrite the record and the only one that can read the key. This runs at every update of the distribution's policy. In a virtual machine, an ordinary application actually tries to write, delete, change labels, and to use `runcon`, ptrace, `LD_PRELOAD` and a swapped parent folder.

#### The order of the implementation, and its tests

- AppArmor comes first: the development environment and the CI run on Ubuntu, and it gives the layer of namespaces back there. SELinux (Fedora and openSUSE Tumbleweed) comes next. SELinux's policy is one source, built against the policy of each distribution. That of openSUSE is derived from Fedora's.
- The tests of the isolation run both with this layer and without it. With it, they also check that what is never allowed is refused to **a host without Landlock and seccomp**, as it could not be told otherwise whether this layer works.
- The tests of SELinux need a virtual machine rather than a container, whose kernel is the runner's.

### 10.12 Third-party code other than plugins

Even with plugins and ASIO kept apart, merely using the features of a system can load third-party code into MUTOS's processes. What can be separated is separated, and what cannot is let into the UI process or the audio process alone. **None is let into the core process.**

| What comes in | What is done |
| --- | --- |
| Plugins, ASIO drivers | Separate processes (§10, §8.2) |
| **File dialogs** (shell extensions on Windows, the platform theme on Linux) | On Windows, they are opened by a process of their own (`mutos-dialog-host`), as Chromium and Firefox do to be safe from the faults of shell extensions. On Linux, the desktop portal's file chooser is used. Neither has an owner relation with MUTOS's windows (§10.5) |
| **Thumbnails of files, opening folders and other operations of the shell** (Windows) | The dialog process does them |
| **ALSA's modules** (the exclusive mode on Linux) | Devices are opened with nothing but the configuration that MUTOS builds (§8.2) |
| **MIDI drivers** (Windows) | Windows MIDI Services is used, whose service does the exchange with the devices. No maker's DLL is loaded directly |
| **AUv3** (macOS) | Loading out of process is always asked for explicitly (`kAudioComponentInstantiation_LoadOutOfProcess`), and loading in process is not used. AUv2 plugins are never instantiated outside an isolated host |
| GPU drivers | The UI process alone has them. Where a plugin makes the GPU reset, the user interface loses its resources of drawing too, so **these are treated as if they could be lost at any time**, and made anew. Where this fails again and again, drawing moves to the CPU. The sound does not stop |
| Input methods, accessibility, overlays on the screen, security software, Qt's style plugins | The UI process alone has them (§8.4). Against what gets into every process (some security software), the recovery of the work (§11.11) is the provision |

- **On Linux, the desktop portal's file chooser is required.** The portals of KDE Plasma, GTK, LXQt, COSMIC and Hyprland all have it. MUTOS has no dialog of its own: it would be one more part that does the same, and would hand the contents of the user's folders to the UI process (§8.6).
  - Where no portal has it (as where there is only the one for wlroots), MUTOS shows this, and which packages would add it.
  - Even then, a project can be opened by an argument at the start or by drag and drop, and one that is open can be saved in its place.
- **The media browser is another feature than the file dialog.** This panel lists the folders that the user has registered, and lets media be heard before they are placed on the timeline. The core process makes the list, the media reader (§11.7) decodes, and the UI process only draws what it receives.
- **The clipboard and drag and drop:** where the application that provides the contents does not respond, the reader stops too. The threads of the user interface do not wait for it, and reading has limits of time and size.
- **Files of media and projects are not memory-mapped.** Once an external disk is pulled out, or another application truncates the file, the process would crash at the moment of reading. `pread` returns an error (§5.1).

### 10.13 Plugins for Windows on Linux (later, optional)

Most commercial plugins have no version for Linux. With those for Windows, the users of Linux gain many more plugins, and a project made on Windows opens on Linux with the same plugins, which also helps people who work together (§8.9). This is an option, for 64-bit plugins on Linux for x86-64.

| Way | For it | Against it |
| --- | --- | --- |
| Leaving it to an existing bridge (yabridge) | MUTOS has nothing to do | Its plugins start processes of their own, which the isolation of §10.2 forbids. It embeds the windows of plugins, which new versions of Wine have broken |
| Implementing the API of Windows in MUTOS | It needs no Wine | Plugins draw with GDI, Direct2D, Direct3D and OpenGL, and use COM, the registry and the activation of licenses. Even what they need alone would be Wine made anew |
| Bundling Wine | Its version is known | It adds about 600 MB, and its updates would be MUTOS's to look after |
| **Running MUTOS's host for Windows in the user's Wine (chosen)** | It adds only the host that MUTOS makes for Windows anyway | The isolation is weaker than that of plugins for Linux, and some plugins will not work |

**Plugins for macOS are not run.** Nearly all of them come for Windows too, and in the compatibility layer for macOS (Darling), GUIs are still experimental.

#### Dependencies

- **Wine is not required.** The packages name it as optional. The user chooses the Wine to use, and the environments (prefixes) in which plugins are installed. MUTOS neither installs nor configures Wine.
- **No 32-bit libraries are needed.** MUTOS asks for Wine 11.0 or later, whose new WoW64 runs on 64-bit libraries alone.

#### The box around Wine

In Wine, the programs of one prefix are connected to one server process (`wineserver`). A box that does not take it into account isolates nothing.

- **The server opens files in place of the programs.** Where it runs outside the box, a plugin inside can open any file of the user's.
- **The folder of the prefix alone decides which server a program joins.** Where the user runs another program in the same prefix, the inside and the outside share one server.
- **The server can make a program that has joined it start a thread at any address.** Once a server in the box is taken over, so is every program from outside that joins it.

| Rule | Reason |
| --- | --- |
| **MUTOS makes a prefix folder of its own, and runs a server of its own in the box** | The box and the user's programs never share a server |
| Its drive `C:` only points at that of the user's prefix. Of that, `users`, `ProgramData` and `windows/temp` alone may be written | The folders searched for plugins stay closed to writing (§10.2) inside the prefix too |
| There is no drive `Z:` | By default, Wine shows the whole file system there. Landlock does not allow it either |
| Only the files of Wine may be executed | The box has to allow new processes, but no other programs |
| The connection to the server is made before the isolation, and handed over | `connect()` and `bind()` stay forbidden to plugins, as they are to those for Linux |

- **The registry** is copied from the user's prefix. What plugins change in it, such as activations, stays in MUTOS's folder. When the user's prefix changes, its registry is copied anew, and those changes are laid over it. This is done in the box, before Wine starts, so that the core process does not interpret the format of the registry.
- **There is one box for each prefix.** Inside it, processes may be made, and may reach each other's memory. To separate plugins from each other, the user puts them into prefixes of their own. MUTOS shows that the protection is weaker than that of plugins for Linux.
- The approval (§10.10) and the trust levels (§11.7) are those of plugins for Linux. Signatures of Windows cannot be checked on Linux, so that the contents alone are approved. MUTOS does not run the installers of plugins.
- Where there is a version for Linux with the same identifier, it is used, and the user can choose otherwise.

#### The exchange with the host

- **The host for Windows runs in Wine as it is.** It uses the API of Windows alone, and none of Wine's insides, so that less breaks when Wine changes. The Linux side applies the isolation.
- **The channel is inherited as standard input and output.** A program for Windows in Wine can read a pipe of Linux that it has received this way. There are no named endpoints here either (§8.5).
- **Shared memory is sealed, as everywhere else (§10.2).** The host opens it by its path under `/proc`. In an ordinary file, a plugin could cut the memory short, and the audio process would crash as it reads.
- **Each side wakes the other by writing a byte into a pipe.** The API of Windows has no way to a futex (§10.4). Wine reads a pipe directly, without a detour through its server.
- **The real-time priority** is given from outside by the audio process, as to every plugin (§10.2). The API of Windows does not tell Linux's number of a thread, so the host gives its thread a name, by which the Linux side finds it.
- **GUIs are not embedded.** They are windows of their own, as those of all plugins (§10.5), so the part of such bridges that breaks most easily is not needed at all.
- Wine looks for the display server when it is initialized, and is treated as the plugins that do so (§10.8): to open a GUI, the box is opened again with the permission.

#### ntsync

- This driver of the kernel (`/dev/ntsync`, from Linux 6.14 on) does the work of Windows' synchronization. Wine uses it by itself from 11.0 on, and plugins with many threads wait less for one another.
- **It is not required.** The screen of the state of the isolation shows whether it is in use, and how to enable it where the distribution does not load the module by itself (by a file in `/etc/modules-load.d/`). Landlock allows the device in the box.

#### What is tested

- The box and the programs of Wine outside it never share a server, in either direction, even while the user runs programs in the same prefix.
- Nothing but the places allowed can be read or written from inside the box, whether through the API of Windows or by calling Linux directly.
- When the server crashes, the plugins of that prefix alone stop.
- The time of a round trip for each block is compared with that of the host for Linux, with 64 samples, by the 99.9th percentile and the worst case.
- The CI runs it with new versions of Wine, and with a plugin made for the tests.

## 11. Project files

### 11.1 Two forms with the same contents

- There are two forms of saving:
  - **The folder form:** the contents are individual files in a folder, which users can edit by hand.
  - **The single-file form:** everything in one file.
- The two forms have **exactly the same contents (the files and the format of each file)**, and differ only in how they are wrapped. The single-file form is the folder form put as it is into one container. Converting between them is lossless, and one reader serves both.

### 11.2 The contents

```
project.mutos/
  manifest.txt          the manifest: the hash of each file, the media, the states, the next number
  graph.txt             the graph (nodes, ports, edges, static parameter values)
  scales.txt            scales, lists of other values, and rows (§4.5)
  timelines/
    1/
      guides.txt        what the lanes go by: tempi, metres, harmonies, tunings, signs (§4.4)
      lanes/
        <number>.txt    a file for each lane, by its number
  canvas.txt            what the screen shows where: the order of the lanes, the places of the nodes
  settings.txt          the settings of the project
  meta.txt              what is told of the work (title, authors, date of creation and so on)
  media/
    sha512-<hex>.<extension>  media (named by the hash of their contents; the extension is that of the format told from the contents)
  states/
    sha512-<hex>        the states of plugins (named by the hash of their contents)
```

- **All files but the media and the states are text (§11.3),** and their names end with `.txt`, so that every system opens them with an editor.
- Each lane has a file of its own: edits by hand and the diffs of version control (git and the like) stay local. The places of nodes and the order of lanes have one too, so that what only moves things on the screen is no change of the music.
- Timelines have numbers, so that a project can come to hold several pieces. There is one so far. Where a later version has made several, this one reads the first and keeps the others.
- Nodes and lanes are referred to by **stable numbers** (§3.9), not by indices into arrays. Referring by index shifts every later reference when one node is deleted (the weakness of Pure Data's `.pd` format).
- Writing is **deterministic**. The order (by number and so on) is fixed, so that the same contents always give the same bytes, and version control shows no meaningless diffs.
- **The states of plugins are not embedded in the graph, but are files of their own.** A node of the graph holds only the identifier and the version of the plugin, and the hash of its state.
  - A state is a string of bytes that means nothing to MUTOS, which does not interpret it, but only hands it to the plugin.
  - Where a project is looked into without loading its plugins (the protected view of §11.7), the states need not be touched. The line-oriented graph (§11.3) has no huge strings of bytes in it, and its diffs stay readable.
  - As with media, addressing by content makes identical states one, and undo (the "from state A to state B" of §3.6) can point to a state by its hash. States that nothing refers to are listed and deleted as media are (§3.6).
- **The extensions of media:** the extension of a medium is **that of the format told from its contents** (`.wav`, `.flac`, `.mp3` and so on), not that of the original file, since the extension and the contents of a medium may not match.
  - The format is told at import by reading the headers strictly with the decoder of each format; the extension is not used. What cannot be read as any format is not imported (it could not be used, as it cannot be decoded).
  - The name of the original file (with its extension) is recorded in the manifest, for display and export. Where the original extension and the format found differ, the user is told at import.
  - Extensions are for people and outside tools, and MUTOS does not trust them when reading either. It decodes with the format recorded in the manifest, and contents that do not match it are an error (the files of a project are inputs that may have been rewritten, §13.1).
- **The version of the format, and unknown items** (the same policy as Keptone's format of states):
  - The manifest holds the name and the version of the format.
  - Later versions **only add** items, and never change the meaning of existing ones.
  - What a newer version adds, be it a line, a part of one or a file, is kept when read, and written back (§11.3). It is not lost when it passes through an older MUTOS.
  - Unknown kinds of node are kept with their ports and edges, and shown in the graph as "unknown nodes". Such a node cannot be computed. In playback it outputs silence, and MUTOS shows that it does. An export stops and lists all that cannot be computed, missing media and plugins among it. The user then chooses for each: silence, its input as it is, or only what is not known left out.
  - Where a meaning must change, the name of the format or its major version changes, and a conversion from older versions is written. An older MUTOS does not open a project of a major version that it does not know.

#### The settings of a project

By what everything in a project is computed, and with what something new in it begins, its settings tell. What a node has for itself is one of its parameters (§3.2).

| Setting | What it tells | What it can be | Default |
| --- | --- | --- | --- |
| `rate` | The sample rate of all that flows in the graph (§2.3) | A number of hertz above 0, also a fraction | None |
| `clip-basis` | On which basis of time new clips of audio stand (§4.1) | `beat`, `second` | `beat` |
| `flush-below` | The magnitude below which a recursive state is set to 0 (§5) | A number; by 0 none is | $`2^{-500}`$ |
| `nonfinite-state` | What becomes of a recursive state that is no finite number (docs/NODES.md §1.4) | `reset`, `carry` | `reset` |

- A setting of which a project does not tell has its default. So has one that is wrong, or whose value this version does not know.
- What the user likes, such as the colours of the screen, is no setting of a project.

#### What can be computed in spite of mistakes and unknown things

**Whatever is wrong or unknown keeps only that from being computed of which it speaks.** MUTOS leaves that out, computes all else, and tells what it has left out.

| What is found | Examples | What is not computed |
| --- | --- | --- |
| Unknown | A parameter, a port or a value that a later version has brought; a lane whose file is missing; an edge from a node that this version cannot read | That alone. A parameter has its default then |
| Wrong | An edge between ports that do not fit together, a subgraph without its definition, a note that ends before it begins | Likewise: the edge, the node, the lane |
| Wrong as a whole | Signals that go round without a delay, a subgraph within itself, a number that comes twice | All |

- **What has `!` before it is needed for the sound (§11.3).** Where this version does not know it, that with which it stands counts as something that cannot be computed: the node, all instances of the definition, the lane, the lanes that go by the tempo or the tuning, or the whole project where it stands among its settings.
- What is wrong in the definition of a subgraph is left out at all of its instances, though it may be right at some: where one of them is set to mono, an edge inside can begin at a second channel that is not there.
- A lane is silent as a whole where something in it is wrong. So it is where its tempo or its tuning is not there, as nothing tells then when or how high it sounds.

### 11.3 The format of the files of text

**The files of text have one format of MUTOS's own, made of lines,** after netlists. MUTOS reads and writes neither GraphML nor DOT. Several standard formats describe graphs, but none suffices for this use:

- GraphML (XML): the closest, as it can have ports and typed attributes. But it is verbose and hard to edit by hand, and it would need an XML parser of MUTOS's own (a wide attack surface).
- DOT (Graphviz): it can express ports with the notation `node:port`, and is easy to write by hand. But its attributes have no types, and its syntax is loose.
- GML, GEXF, the JSON Graph Format: general formats for exchanging graphs, with no means to express the types of ports (channel layouts, value spaces).
- SPICE netlists, Pure Data's `.pd`, ComfyUI's workflows in JSON: each is a format particular to its tool.

One line is one node, one edge or one note, easy to edit by hand, with readable diffs. One strict parser of lines serves all files, and it is fuzzed. If the documents of the future virtual chip (principle 3) take the same format, they can share it.

#### Lines and words

```
mutos lane 1

lane #1 notes name="Piano"
by tuning #55
layer #11
  // the pick-up
  note #12 0 1 D4 velocity=0.61
  note #13 1 1/2 F4 late=1/12 velocity=0.55
```

- The text is UTF-8, and each line ends with a line feed, the last one too. So a file that was cut off is noticed. A carriage return counts as a blank, as some editors put one before the line feed.
- The first line names the form of the file and its version.
- A line is made of words with blanks between them. The first word tells of which kind the line is, and the others follow in a fixed order. Attributes stand behind them, `name=value`, and one that is not there has its default.
- The names of kinds, ports, parameters, choices and the like have letters and digits of ASCII, `-` and `_`, and begin with a letter. A word that begins otherwise is a number.
- Texts stand in quotation marks. Within them, `"` and `\` have a `\` before them, and control characters are written by their codes, such as `\u{a}`.
- **To what a line belongs is told by its kind and by the lines above it,** and not by how far in it stands: a `note` belongs to the last `layer`. So a wrong number of blanks changes nothing.
- A line that begins with `//` is a comment. One that stands as far in as a thing with a number just below it belongs to that thing. A comment ends nothing, so that a row in the middle of a list can be made one, wherever the comment then stands.
- Things have their numbers (§3.9), written `#12`. In a file that is written by hand, those that nothing else refers to can go without: rows of mixers, layers, notes, clips, takes, marks, guides, scales. They get the next numbers that are free.
- **The same contents are written as the same bytes.** Things stand in the order of their numbers, points in that of their times, edges in that of the ports to which they lead, and the ports of a definition in that of their names. The attributes of each kind of line have an order of their own.

#### What is not known

**What a later version, a script or a user writes into a file is not lost when a version that does not know it reads and writes that file.**

| What is not known | What happens to it |
| --- | --- |
| The kind of a line | The line is kept as it stands, with all lines below it that stand further in, as these are part of it |
| A word of a line whose kind is known | The same. Values, ports and parameters that cannot be read are there all the same, as unknown ones (§11.2). The screen shows the line and why it cannot be read |
| An attribute | It stays at the end of its line, whatever else changes there |
| A kind or an attribute that begins with `!` | Without it, that with which it stands would not sound right (§11.2). It is kept as well, and the user is told of it when the project is opened. A line of a known kind may have the `!` too, and keeps it |
| A name that begins with `x-` | It belongs to users and scripts. MUTOS does not use it, and tells nobody of it |
| A file | It is kept unread, if the manifest has it and its path is one that a file of text can have |

- Lines that are kept are written behind the known ones of that in which they stand.
- A list of numbers, a curve and a metre whose groups have their own lines are kept as a whole where one of these lines cannot be read. Without that line they would be something else.
- The numbers of kept things are not given again, and what refers to one of them is unknown, not wrong.
- The path of a file of text has up to four words of small letters, digits and hyphens with slashes between them, and ends with `.txt`. Words that Windows has for devices, such as `con`, are not allowed.

**What cannot be right in any version is refused:** a first line of another form, a last line without its end, a number that comes twice, and a line of a known kind where nothing stands above it to which it could belong.

#### How values are written

| Value | How it is written | Examples |
| --- | --- | --- |
| Beats, seconds | A whole number or a fraction. Where either can stand, seconds end with `s` | `4`, `13/3`, `-1/2`, `1/100s` |
| Numbers | The shortest decimal from which the same binary64 comes back, with a point or an exponent. Silence is `-inf` | `800.0`, `-2.5`, `1e-300` |
| Whole numbers | Without a point. One that stands where a number belongs is taken for it, and stays as it is written | `48000` |
| Fractions | Two whole numbers with a slash between them, in lowest terms. A time or a rate is exactly that, and where another number belongs, it is taken for the nearest one | `1/3`, `48000000/1001` |
| Names of notes | A letter and its sign: up to three `#` or `b`, or in parentheses by how many semitones the sign raises the letter, and the name of the sign if one wants | `C#`, `Bbb`, `E(-0.5)`, `E(-0.5,koron)` |
| Pitches | A name and its octave (`C4` is middle C), or a number of semitones, which can have a name before it | `C#4`, `60.5`, `C#@60.774` |
| How the notes of a scale are written | A sign, and the number of the letter, that of the root being 1 | `b3`, `#4`, `(-0.5,koron)3` |
| Metres | Their groups, with `+` between them. A group without a unit has that of the next one | `3/4`, `2+2+3/8`, `3/4+1/16` |
| Switches, choices | `on`, `off`, or the name | `lowpass` |
| Nothing, only where a parameter has that by default | `none` | `none` |
| Positions, orientations | Three or four numbers in parentheses | `(1.0,2.0,0.0)` |
| Other things of the project | Their numbers | `#60` |
| Media, states | Their hashes, with all digits | `sha512-0c48…` |
| Lists of numbers, drawn curves | `numbers:` and how many columns there are, or `curve:`. The rows or the points stand on the lines below | `numbers:2`, `curve:` |
| Spaces | The kind, and the unit behind a slash | `log/Hz`, `level`, `choice(low,high)` |
| Layouts | A name, or the list of the channels | `stereo`, `[speaker(30.0,0.0),ambisonic(1,-1,sn3d)]` |
| Ports | The number of the node, a point and the name, and the number of the row where there are rows | `#7.in#8` |
| Outward parameters of a subgraph | `@` and the name | `@order` |

**A value is kept as it is written, and its space tells what it means.** The space may stand in another file, or be that of a node that this version does not know. `on` is a switch or a choice of that name, and `4` counts as 4.0 where numbers of any size belong. Whatever computes with a value takes it as one of its space, and the files stay the same whatever becomes of that.

Tempi, controls, the gestures of notes, and what changes within a clip have the same lines for their points: `point`, the beat or the second, the value from there on, and how it goes on (§4.4).

| Way | What stands behind the value |
| --- | --- |
| Held | Nothing |
| Straight | `line 880.0` |
| Curve | `curve 0.42,500.0 0.58,800.0 880.0`: two handles, each a place within the segment and a value, and the value at the end |
| Swell | `swell 0.0`, or the same with two handles before the level |
| Around the listener | `around (0.0,1.0,0.0)` |

#### The lines of the graph

| Line | Words | Attributes |
| --- | --- | --- |
| `node` | Number; `lane`, `subgraph` and the number of its definition, or the name of a built-in kind | `name` |
| `row`, in a node | Number | `name` |
| `by`, in a node | What for (`tempo`, `metre` and the others of §11.4), number of the guide, `none` or an outward parameter | |
| `set`, in a node | Parameter or input, value or outward parameter | |
| `numbers`, `point`, below a value | A row of a list, a point of a curve | |
| `edge` | Port from which it comes, port to which it leads | |
| `definition` | Number | `name` |
| `input`, `output`, in a definition | Name; `audio` and a layout if it is fixed, `notes`, or a space | `default` of an input of a control |
| `parameter`, in a definition | Name; a space, `numbers`, `curves`, `layouts`, `media`, `texts` or what else it takes | `default` |

- The uppermost network comes first, and after it the definitions with theirs. An edge names the ports of its own definition by the number of the definition.
- **The identifiers of plugins are written in a form that does not depend on the system.** An identifier of VST3 has 16 bytes, and builds for Windows order the first eight of them otherwise than builds for other systems. Written as bytes, a plugin would not be found again on another system. MUTOS writes the text form of the VST 3 SDK (`FUID::toString`), which is the same everywhere.

#### The other files

| File | Line | Words | Attributes |
| --- | --- | --- | --- |
| `scales.txt` | `scale` | Number | `name`; `period`, 12.0 if it does not tell, or `none`; `also`, other names with commas between them; `source`, where it is from; `note`, a remark |
| | `up`, `down`, in a scale | Height above the root; how the note is written, if one wants | `name` |
| | `steps` | Number, space | `name` |
| | `value`, in steps | Value | |
| | `row` | Number, that of a scale or of steps, the numbers in their order (`0,11,3,4`) | `name` |
| `canvas.txt` | `lanes` | The numbers of the lanes from the top down | |
| | `place` | Number of the node, how far to the right and how far down | |
| `settings.txt` | `set` | Name, value | |
| `meta.txt` | Any name, such as `title` or `author`, as often as one likes | Text | `role`, `lang` |
| | `created` | The time, as `1999-12-31T23:59:59Z` | |
| `manifest.txt` | `next` | The next number to be given | |
| | `file` | Path, hash | |
| | `medium` | Hash; its sort and format, such as `audio/wav` or `image/png` | `name` of the imported file; `channels`, `frames`, `rate` of a sound |
| | `state` | Hash | |
| | `end`, always the last line | Hash of all lines before it | |

### 11.4 The format of the timeline

- The timeline has files in the same format (§11.3). The Standard MIDI File (SMF) is not used for saving, as it cannot represent the following.
  - Rational times (§4). The times of SMF are integer ticks, at a resolution per quarter note.
  - Control lanes with value spaces (§3.1). Meta events could extend it, but other tools would not interpret them.
- Times are rational numbers. The contents of events such as notes take the meaning of MIDI 2.0's UMP (Universal MIDI Packet) as it is, so that the expressiveness of MIDI 2.0, such as per-note controllers, is kept. Their numbers are binary64, which has every value of MIDI 2.0 and what lies between (§4.4).
- What MIDI does not have is added to it: names of notes with any sign, marks, and when a note is played otherwise than it is written (§4.4); keys, scales, tunings and rows (§4.5). Clips that lie over one another at one place can form a set of takes (§3.8).
- SMF and MIDI 2.0's clip files are supported in import and export.

#### The lines of the guides

| Line | Words | Attributes |
| --- | --- | --- |
| `by` | Role (`tempo`, `metre`, `tuning`, `signs`, `key`, `scale`, `chord` or another name), number of the guide by which the lanes go that do not tell it | |
| `tempo` | Number | `name`; `origin`, the second of beat 0 |
| `point`, in a tempo | Beat, tempo, how it goes on | |
| `metres` | Number | `name` |
| `metre`, in metres | Beat; metre or `none`. Groups with a name or a level of their own stand on the lines below | |
| `group`, in a metre | How many notes of which unit (`3/8`) | `level`, `name` |
| `harmony` | Number | `name` |
| `notes`, in a harmony | Beat; root and number of the scale, or `none` | `bass` |
| `tuning` | Number | `name` |
| `tuned`, in a tuning | Beat; name of the root, number of the scale, a note and its frequency, or `none` | |
| `signs` | Number | `name` |
| `sign`, in signs | Name, by how many semitones it raises a note, names of its glyphs in SMuFL | |
| `statement` | Number, that of the row | `times`, `plus`, `first`, `backwards` |

#### The lines of a lane

| Line | Words | Attributes |
| --- | --- | --- |
| `lane` | Number; `notes`, `control` and a space, `audio` and a layout, or `marks` | `name`, `icon` |
| `by` | Role, number of the guide or `none` | |
| `layer` | Number | |
| `note`, in a layer | Number, beat, length, pitch or `-` | `key`, `late`, `held`, `channel`, `velocity`, `release`, `rows` |
| `own`, in a note | `pitch`, `pressure`, `registered/7`, or a name and a space | `base`, `seconds` if its points lie over seconds |
| `mark`, in a note | Name, value | |
| `control`, in a layer | Channel; `change/64`, `bend` and so on, or a name and a space | |
| `use`, in a lane of notes or in a clip | Beat or second, number of the layer or the take that is heard from there on | `fade` between takes |
| `clip` | Number; `beat` or `second`, and which one | `anchor`, `from`, `to`, `level`, `in`, `out` |
| `take`, in a clip | Number, second of the clip, length | `channels`, `from`, `medium` |
| `levels`, `values`, in a clip | Nothing, or the number of the lane of a control. The points follow | |
| `point`, in a control and wherever something changes | Beat or second, value, how it goes on | |
| `mark`, in a lane of marks | Number, beat, length, sort, what it says | |

A lane of a sort that is not known is kept as a whole.

### 11.5 Hashes and robustness

- The hash is SHA-512. It serves media, the states of plugins, the manifest, the keys of prerendered outputs, the approval of plugins and the authentication codes (§11.8), and is the one hash that MUTOS implements itself. Users can check it with standard tools such as `sha512sum`.
  - Why not SHA-256: on CPUs with instructions for SHA-256, SHA-512 takes about 2.3 times as long. But hashes are computed once when media are imported and once when they are saved, and several files are hashed in parallel, so this does not hold the work up. On CPUs without such instructions, SHA-512 is the faster of the two, as it computes on 64-bit words (by about 1.5 times, as a guide).
  - Its strength against collisions is 256 bits, in balance with the cryptography between people who work together (§8.9), where media that others hand over are checked by their hashes alone.
- **Media:** the name of a file is the hash of its contents (content addressing). The name itself is the check value, so it need not be recorded apart, and identical media become one by themselves. The file of a medium never changes once written.
  - Media that users import (WAV, FLAC, MP3 and so on) are stored **byte for byte, without encoding them again**. They have the same hash as the original files, which users can check against the files they have, and lossy formats are not degraded by conversion. (An audio track taken out of a container has a hash different from the original file's; the hash of the original file is recorded in the manifest as its provenance.)
  - **Media in lossy formats are stored as their encoded bits too.** Keeping only the decoded PCM would lose the information of the quantization inside the coding (the quantized values of the MDCT's coefficients, their steps, the shapes of windows and so on), and with it decoding that removes the degradation of lossy coding by those intervals (the extension of bit completion, docs/NODES.md §2.6). Decoded results are derived data, which can be made again from the bits.
  - **Where derived data is kept:**
    - The results of heavy optimization (bit completion, decoding by intervals, docs/NODES.md §2.6) **are saved in the project** (as audio that MUTOS makes, §11.6), as they take long to compute. The conditions they were made under (the hash of the original medium, the parameters, the version of MUTOS) are recorded in the manifest as their provenance, and they are made again when the parameters change.
    - What is light and can be made again by MUTOS itself, such as decoding as the standard specifies, is not saved but computed at every reading.
  - **Containers and codings are handled apart.**
    - From containers (MP4, MOV, MKV and so on), the access units of an audio track are taken out **without encoding them again**, and stored with the decoder's configuration (AAC's AudioSpecificConfig and the like) in a simple format of MUTOS's own (a sequence of access units with their lengths). The video as a whole is not stored. Taking a container apart is much simpler than decoding, so the parts needed to take out an audio track are written by MUTOS itself, and fuzzed (§13.1).
    - MUTOS has decoders of its own for the codings (MP3, AAC and so on). For decoding by intervals, the insides of the decoders are divided into stages, which are exposed (docs/NODES.md §2.6).
  - **Codings for which MUTOS has no decoder yet** can be decoded by an `ffmpeg` that the user provides (an optional feature), in the isolation of §10.2. It can read that one file, has no network, and writes raw PCM into a pipe.
    - It decodes once, at the import. The result is saved in the project as audio that MUTOS makes (§11.6), with the version of `ffmpeg` and its arguments as the provenance, as the output of a lossy decoder can change with its version and the CPU.
    - The encoded bits are stored all the same. Once MUTOS has a decoder of its own, they can be decoded anew.
- **Text files edited by hand (the graph, the timeline, the metadata):** their hashes are recorded in the manifest, but a mismatch is taken **not as damage but as a mark of "edited outside MUTOS"**. Reading is left to the checks of the strict parsers, and a mismatch gives a warning and goes on. The design does not make users fix the hash at every edit by hand.
- **The manifest:** damage to the manifest itself must be detectable, so the manifest ends with its own hash. All other files are checked by it. So it keeps lines of kinds that it does not know, but nothing is passed over that is wrong in one that it knows.

#### Files that are wrong or missing

**All files of a project are read together, and whatever is wrong with any of them is told at once:** the file, the line, and why it cannot be read.

| What is found | What MUTOS does |
| --- | --- |
| A file of text that cannot be read | It does not open the project, in which something would be missing. The user puts the file right |
| A lane whose file is missing | It opens the project without the lane. The manifest goes on to tell of the file, so that the lane is there again once the file is |
| Another missing file that every project has, such as `canvas.txt` | It takes the file for an empty one, and writes one with the next save |
| A lane of a sort that is not known | It keeps the file byte by byte |

- **A lane that is missing or not known can be deleted all the same.** Once neither a node nor the order of the lanes tells of it, the next save leaves its file out. Where the deletion is undone, the file is back.
- Things written by hand without a number get numbers that stand nowhere in the files, not even in a comment.
- What is not known of a thing, and the comments before it, go where the thing goes: they are gone where it is deleted, and back where that is undone.
- **Nothing is written that could not be read again.** This is tested with any steps on any project: after each of them, the project is written and read again, and comes to the same, in the same bytes.

#### Atomic writing

**Saving writes the new files first, and then replaces the manifest, the only point of commitment** (as git writes its objects before updating its references). At whatever moment the power fails, the folder holds the project as it was before or as it is after, whole, and never a mixture.

| Step | What is done | Where the save is cut short there |
| --- | --- | --- |
| 1 | The names in all directories are made durable, as a save before this one may have failed to do so | The project is as before |
| 2 | Media and states that the project did not have yet are written | As before. What is left over is listed with the other media that nothing refers to (§3.6), and is written anew where it is needed after all |
| 3 | Each text that changes is written beside the old one, as `graph.txt.mutos-new` | As before. The next one who opens or saves the project clears away what is left over |
| 4 | The manifest is kept as `manifest.old.txt`, the new one is written as `manifest.txt.mutos-new`, and all directories are made durable | As before |
| 5 | The new manifest takes the place of the old one, and that is made durable | One of the two projects, whole |
| 6 | The texts take their names, and the files of lanes that are gone are removed | The project as saved. Of two files the one counts whose hash the manifest has, and the next one who opens the project goes on with this step |

- Media are addressed by content and never change, so new ones are only added.
- **A medium that is nowhere is told, and not left out.** Where neither the project's folder nor that of the work (§11.11) has a medium or a state of which the project tells, nothing is saved, and the user decides whether to go without it. One that was missing when the project was opened is not asked about again.
- **Whoever saves elsewhere takes the media along.** They are read one after the other from the folder where the project has been and from that of the work, and compared with their hashes. The first folder stays as it is. No project is saved into a folder that has one already.
- The previous manifest is kept, one of it, and the project is restored from it where the manifest is damaged.
- This is tested on a model of a disk. On it, a name that has not been made durable may be the old one or the new one, in any combination, and what a file holds may be all, half or nothing. After every step of a save, each such state opens as one of the two projects.
- Replacing the manifest takes different steps on each system (in files of each system):
  - Linux: write to a temporary file, `fsync` it, `rename` it, and then `fsync` the **directory**.
  - macOS: `fsync` does not flush the disk's cache, so use **`fcntl(F_FULLFSYNC)`**, then `rename`.
  - Windows: `FlushFileBuffers`, then replace with `MoveFileExW` (`MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH`).

#### What others change in the folder

**MUTOS writes over nothing that someone else has changed, unless the user says so.** A folder can be edited by hand, by scripts and by Git while the project is open.

| What has changed | What a save does |
| --- | --- |
| A file that it would replace or remove | It writes nothing and asks. For each file, the user takes the change into the project, gives it up, or saves elsewhere. The user can look at the difference first, or leave all as it is |
| A file that MUTOS has not changed | It stays as it is, and is told to be changed when the project is opened next |
| The manifest, as where Git has gone to another commit or has left the signs of a conflict in it | It writes nothing and asks |
| A file that the user has put there | It stays. Only names that end with `.mutos-new` are MUTOS's own to clear away |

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
- The media inside a project need no check value inside their files: the name of a medium is the SHA-512 of the whole file (§11.5), a stronger check than FLAC's MD5.
  - FLAC's MD5 covers only the decoded audio, so it cannot detect damage to the metadata, and it can be checked only by decoding the whole. Content addressing by SHA-512 checks the whole file, headers included, without decoding.
  - In the single-file form, ZIP's CRC-32 of each entry is added to it.
  - FLAC media that users import are checked with FLAC's own MD5 as well when they are decoded, which costs nothing.
- Exported files (which leave the project) have no content address. Export therefore offers to write their SHA-512 into a separate file (in the format of `sha512sum`).

#### A reversible transform before compression

- To help the outer Zstandard, a reversible transform can be applied to the samples of WAV files when they are packed into the single-file form: the difference of each sample's bits from those of the sample before, and the grouping of the first bytes of all samples, the second bytes and so on. Both take a few dozen lines, and work on integers and floating point alike. They are adopted if real media become smaller by a tenth or more, measured when the single-file form is implemented.
- If a transform is applied, these invariants hold:
  - **The hash is always taken of the bytes of the WAV before the transform.** The transform is a representation inside the ZIP container alone, below the layer of hashes, so that one medium has the same hash in the folder form and in the single-file form.
  - The kind of transform is recorded in the manifest for each entry, and undone when the single-file form is turned back into the folder form. The conversion between the two forms is exact byte for byte.

### 11.7 Projects that are not trusted: the protected view

A project received from someone else is input that is not trusted. The main danger is not in MUTOS's parsers, but in **handing the states inside the project to third-party plugins that are not memory-safe**. Whoever made the project can plant a state aimed at a flaw of a plugin that the user has. In December 2026, a flaw of FL Studio was made public by which merely opening a crafted project runs arbitrary code. It lies in a parser of images that FL Studio and several plugins share ([an article of BleepingComputer](https://bleepingcomputer.com/news/security/fl-studio-tells-users-please-update-to-fix-code-execution-flaw)).

The basis of the defence is not to run dangerous code in isolation, but **not to run it until the user decides**. This needs no virtualization, and works the same on every system.

#### Three levels

| Level | Plugins | What can be done |
| --- | --- | --- |
| **Protected view** (the default for unknown projects) | Not loaded, and given no states | Looking and playing. No editing, saving or exporting |
| **Restricted** | Only those that the user chose are loaded. The saved permissions of §10.3 are not used: they start with none | Editing, saving, exporting |
| **Trusted** | As usual (§10) | Everything |

- **Trusting a project does not lift the isolation.** The level decides only whether plugins are loaded, and whether their saved permissions are used. The isolation of §10.2 works in the same way at every level. Even where the record of trust is broken, all that an attacker gains is to run inside an isolated plugin.
- **Playback in the protected view:** MUTOS's own nodes and the frozen parts (§5.2) sound. The nodes of other plugins are silent, and are shown to be. MUTOS also shows that frozen audio is what the sender bundled, and that nothing guarantees that it matches what the graph would compute.
- **Why the protected view does not export:** an export without the plugins would sound different from what is meant. As the trust level is not saved in the project (see the record of trust, below), one project would give different sounds, against principle 5.
- **Why the protected view neither edits nor saves:** saving would record an unknown project as one made in this environment, by the record of trust below.
- In the protected view, nothing is written into the folder of the project, and neither the network, device inputs nor external MIDI devices are used.
- **The protection against excessive amplitudes (§13.3) is enabled by default in the protected view and at the restricted level.** For trusted projects, it remains disabled by default.
- **Plugins at the restricted level** can write only to a temporary folder that may be thrown away. Were they to write to their folders of settings and presets, a takeover could last until the next start. When a GUI is to be opened, MUTOS shows that the plugin will connect to the display server (§10.8), and asks. The isolation by virtualization (§10.9), where it can be used, helps most at this level. They do not reach the GPU either, and draw their GUIs by the CPU, as GPU drivers are a large attack surface inside the kernel.
- **Projects that are not trusted send no system exclusive messages to external MIDI devices**, some of which let their settings or their firmware be rewritten. MUTOS shows that a project tried to, and the user can allow it.
- The user can raise and lower the level at any time. MUTOS tells of it not by a dialog that gets in the way, but by a bar that is always visible. From the bar, the user sees the names and makers of the plugins that the project contains and whether they are installed, and chooses the level.

#### The record of trust

- **The trust level is never put into the project.** Otherwise, whoever made the project could write "trusted" there. It is recorded in the local data of the application, and §11.8 sets the defences against tampering with it. It does not affect the sound. It is the judgement of the machine's owner, so the rule of principle 5 that settings which affect the sound are saved in the project does not cover it.
- What is recorded is not the path but a **fingerprint of the contents**: the SHA-512 of the names and the SHA-512, in the order of the names, of all the files of the manifest, the graph, the timeline, the metadata and the states of the plugins.
  - **The SHA-512 are computed from the files themselves. Those written in the manifest are not used.** Files that are edited by hand are read even where their hashes do not match (§11.5), so trusting the values of the manifest would open a project whose graph alone was exchanged as trusted still.
  - Each file is a line of the text of which the fingerprint is taken: its SHA-512 in 128 hexadecimal digits, two spaces and its path, as `sha512sum` writes them. So anyone can compute it with that alone.
  - A state that is missing counts with the hash that its name tells. That it is missing is told in another way (§11.2), and no one gains anything by taking it away.
  - Media are left out of the fingerprint, as the graph and the manifest point to them by the hashes of their contents. Their contents are compared with their names when they are read.
- When MUTOS saves a project that is trusted or restricted, the new fingerprint is recorded at the same level. Projects of one's own open without being asked about.
- **Trusted folders:** projects in the folders that the user has registered open as trusted even when they are unknown. This serves where the contents change outside MUTOS, as in projects under Git.
  - Files marked with `Zone.Identifier` on Windows or `com.apple.quarantine` on macOS are treated as unknown even in trusted folders. Linux has no mark that can be relied on, so **the lack of a mark is no ground for safety**.
- The default level for unknown projects can be changed by a setting (principle 5). Opening everything as trusted is NOT RECOMMENDED, in the same sense as in principle 6, and is always shown while it is on.
- `mutos-tools` has no screen to ask on. Where an unknown project contains plugins, it stops with an error unless the level is given explicitly by an argument.

#### The media reader

- Reading media ahead, decompression, decoding, and taking apart containers and ADM are done in **a process of its own, isolated by the same mechanisms as in §10.2**, and **always** in this process, whatever the trust level. Media are then decoded in one way only, and nothing behaves differently from one level to another.
  - The parsers are written in Safe Rust, so the main purpose is not to prevent the corruption of memory. A panic aborts in the release builds (§9), so decoding in the audio process would let one damaged medium stop playback. In a process of its own, only the reading of that medium fails. The process can also be given limits of memory and time, so that a decompression bomb does not take other processes with it.
  - This process is allowed nothing but the file descriptors that it is handed. It needs neither to open files, nor the network, nor the display server, so it can be isolated more strictly than plugins.
  - **Windows:** an LPAC with no capabilities at all. It needs neither a GUI nor third-party code, so it has all the restrictions that the hosts of plugins cannot use: forbidding the calls for the screen (win32k), forbidding dynamic code (ACG), forbidding DLLs without Microsoft's signature (CIG, once its own executable has been loaded), and forbidding child processes.
  - **macOS:** an Enhanced Security helper extension (macOS 26 and later). It is stricter than the usual isolation and meant for data that is not trusted: it reaches hardly any service of the system, and can show no GUI. Only the part that starts it and talks to it is written in Swift; the rest remains Rust. Where it cannot pass media fast enough, a helper in the App Sandbox with no entitlements takes its place.
  - Its results are PCM and short headers, which are simple for the receiver to check. The work is done while reading ahead (§5.1), so the audio thread is not affected.
  - **When it crashes:** the core process opens it again, stops only the medium that was being read, and goes on with the rest. If this is in time while the buffers that were read ahead last, the sound of the other media does not break off. On import, each medium is examined in a throwaway process of its own.
- The formats of the graph, the timeline and the manifest are read in the core process. Were they read in another process, the structure received would have to be checked in full once more, which is no different from writing the same parser twice. But an unknown project is first read by a trial opening (§11.12), and only once this has shown that nothing crashes does the core process read the same bytes.
- Images inside media (cover art and the like) are turned into pixels in this process too before they are handed over. Neither the core process nor the UI process interprets formats of images.
- **The media reader does not use virtualization.** It could run in a small virtual machine without a system in it. On Windows, however, the user would have to enable the Windows Hypervisor Platform, a dependency would be added, and little would be gained against parsers in Safe Rust.

#### What is tested

- Fuzzing that opens arbitrary projects in the protected view finds that these always hold: no process of a plugin starts, the folder of the project does not change, and the state of no plugin is handed to any process.
- Changing any one byte of the graph, the timeline, the metadata or a state changes the fingerprint, and the project is treated as unknown.

### 11.8 Protecting the local record

Tampering with what is listed here would loosen the defences. All of it is gathered in **one file**, apart from the ordinary settings: **the protected record**. It is one so that the authentication code, the generation number and the signature (§11.9) are each needed only once, for the whole.

- **Trust:** the record of trusted projects, and the trusted folders (§11.7). Projects in the trusted folders are trusted without a record, so they are not recorded one by one.
- **Isolation:**
  - The approvals of plugins, the permissions given to them, and the choices of which binary to use among those with the same identifier (§10.10, §10.3).
  - **All** the settings of isolation, those that make it stricter than the default included, not only those that loosen it:
    - turning the isolation off (principle 6), and whether to use the optional layers (namespaces, virtualization (§10.9) and so on);
    - the user's choice to go on with weak isolation on a kernel that lacks a required layer (§10.2);
    - the limits of resources of each plugin (memory, processes, CPU, §10.2);
    - the exceptions of single plugins: those that do not work in an LPAC and run in an ordinary AppContainer (§10.2), and those allowed to connect to the display server from the start (§10.8). What MUTOS records by itself is included, as it loosens the defences;
    - the list of the folders searched for plugins, as it decides the places where nothing may be written (§10.2);
    - the Wine to use and the prefixes for plugins for Windows on Linux (§10.13), as they decide what is executed.
  - The settings of trust: the default level for unknown projects, the automatic approval of plugins, and turning off the protection of amplitude for projects that are not trusted.
  - The choices not to show the warnings that the settings above are loosened.

Settings that do not loosen the defences when they are rewritten, such as the deadlines of responses and the scales of GUIs, belong to the ordinary settings.

#### Which settings go where

- **Whoever adds a setting must decide where it goes.** The type that defines a setting has a field for it, without a default, so that forgetting it does not compile. What is unclear goes to the protected side.
- **The core process alone reads and writes the protected record.** The UI process asks it for changes. The record is not kept in the mechanisms for settings of the frontends (KConfig, the registry, UserDefaults), which have ways to change values from outside, such as system-wide defaults and environment variables.
- **A project, command-line arguments and environment variables cannot loosen it.** Projects do not save settings of isolation. These do not affect the sound of the output, but are the judgement of the machine's owner, so the rule of principle 5 to save settings in the project does not cover them.
- **An item of the same name in the ordinary settings is not used.** Where an older version of MUTOS or an edit by hand has left one, MUTOS shows that it ignored it.
- What the screens show is not the value of the settings, but the isolation that actually holds for the running processes.

#### Against whom it is protected

| Who tries to rewrite it | Defence |
| --- | --- |
| A plugin that MUTOS runs | The isolation (§10.2). It cannot touch the record |
| Whoever can write files but not run arbitrary code (the flaw of another application, synchronization or backups, an isolated application that reaches only the home folder, and so on) | The authentication code, below. With SELinux's policy, a label of its own as well |
| Whoever can run arbitrary code with the user's rights (a malicious plugin loaded by another DAW without isolation included) | **None.** MUTOS does not claim any either |

The last of them need not deceive MUTOS: they can read and write the user's files, and exchange the environment in which MUTOS starts and the executables in places that the user can write. As MUTOS can use the key, whoever has the same rights can use it too, and cryptography cannot tell them apart. Where a system divides keys by the signature of applications, as macOS does, forging the record becomes hard, but attacks on the user's files, and starting a false MUTOS, remain.

#### What mandatory access control can protect (§10.11)

- The protected record, and the key where it is kept in a file, are gathered in **a folder of their own**. SELinux gives it a label of its own, and AppArmor names it by its path. None of MUTOS's processes other than the core process may ever write there.
- Under SELinux, this label does not count as that of an ordinary file of the home folder. Services and applications that SELinux confines, but lets write to the home folder, can then no longer write to the record. AppArmor does not have this effect, as it restricts only programs that have a profile, and cannot refuse others from the side of the file.
- **By default, the record is not protected from the user's ordinary applications.** Under Fedora's default policy, the user's applications run as `unconfined_t`, which can read and write files of every type. These are the reasons not to change this by default:
  - It would gain little. That attacker can already run anything with the user's rights. Forging the record gives a weaker power: running inside an isolated plugin (§11.7).
  - It would take away the user's freedom to delete and restore the record by hand, and to use it with a MUTOS that they have built.
- For users who want the protection all the same, there is the strict package where SELinux is used (§10.11).

#### Protecting the record from ordinary applications on macOS and Windows

- **macOS:** the protected record lies in **the container of an app group**, whose identifier starts with the developer's Team ID. From macOS 15 on, the system asks the user when an application outside the group tries to touch it. It comes near the strict package of SELinux (§10.11) without a further package or administrator rights, so it is used by default.
  - The limits: the user can let an application in on that screen, and an application with full disk access is not asked about. A MUTOS without the developer's signature, such as one that the user has built, cannot use it, and keeps the record in the usual place.
  - The core process alone belongs to this group.
- **Windows:** there is no suitable mechanism that does the same.
  - An ACL conditional on the identity of a package (MSIX) seems to serve, but is not used. The system has a feature for debugging that starts any program with the identity of the package (`Invoke-CommandInDesktopPackage`), so the identity alone does not show that a program is MUTOS.
  - Users who want to protect the record from code with their own rights therefore use their signature (§11.9).

#### The authentication code

- The protected record carries an authentication code by **HMAC-SHA-512**, with MUTOS's own implementation of SHA-512 (§11.5).
  - **It is in balance with a key of 256 bits.** Finding the key takes about $`2^{256}`$ tries. Forgery through a collision of the internal state takes about $`2^{256}`$ too, and each try needs an authentication code computed with the real key.
  - Why not SHA-3 (KMAC included): it is strong enough, but the weak point here is where the key lies, which another hash function does not change. SHA-3 is not open to length extension, but HMAC prevents it by its construction as well. Without instructions of its own, SHA3-512 takes about three times as long as SHA-512.
  - Should SHA-512 have to be replaced one day, the version of the format is raised. The name of the algorithm is never read from the record to choose by it, which would let an attacker choose a weak one.
  - Nothing is encrypted. The record is no secret, and what is to be prevented is tampering. It also remains readable by hand.
  - No public-key signature is used here. The same MUTOS writes and verifies, so an authentication code with a shared key is just as strong.
  - What it covers includes a fixed string that tells its use, and the version of the format.
  - **The authentication code itself needs no protection.** It lies beside the record, where anybody can read and write it. Rewriting or deleting it only makes the verification fail. To change the record and make a code that matches takes the key. The key is all that has to be guarded.
  - The verification compares the computed code with that of the record in a time that does not depend on their contents.
- The key is a value of 256 bits, made at the first start from the system's random numbers, and kept in the system's keystore: the Secret Service on Linux, the Credential Manager on Windows (encrypted by DPAPI, which has no store of its own), and the data protection keychain on macOS. The core process alone touches the keystore.
- Where there is no keystore, the key is kept in a file that the user alone can read, and the screen of the settings shows that the defence against tampering is weak. Against anybody who can read and write the home folder, this key does nothing.
- **No key is embedded in the executables or the source code.** Anybody could take it out, so it would not work as a key. Nor is it obfuscated.

#### How far one can say that MUTOS wrote it

What the authentication code shows is that **someone who could use the key wrote the record**. Whether MUTOS alone could is decided by whether the system can tie the key to the application.

| System | Who can use the key |
| --- | --- |
| macOS (a build signed with the developer's certificate) | In principle, MUTOS alone. The system checks the code signature |
| macOS (a build without that signature, such as one that the user has built) | It cannot be tied in this way. The key is kept in a file-based keychain, or in a file that the user alone can read |
| Windows, Linux | Any program with the user's rights is taken as able to, not MUTOS alone (with the strict package (§10.11) under SELinux, in principle MUTOS alone) |

- On macOS, the access group of the key belongs to MUTOS alone, and only the executable of the core process has it. The core process, the audio process and the UI process have the Hardened Runtime enabled, and neither library validation nor the restriction of `DYLD_` environment variables is lifted. Otherwise, other code could get into MUTOS and use the key as MUTOS. Plugins run in other processes, so nothing needs to be lifted for these three. Only the helpers that load plugins need it, and they do not get the access group of the key.
- **On Windows and Linux, no service with administrator rights holds the key.** Such a service would have to make sure that its caller is the real MUTOS, but an attacker with the user's rights can put code into the real MUTOS and call from there. It would only add to the attacker's work, and with it a new attack surface: code that runs with administrator rights. Sealing the key in a VBS enclave on Windows is no better, as an attacker can load the enclave and ask it to compute the authentication code.
- **MUTOS does not merely check the user, by biometrics and the like, at every change.** MUTOS is what receives the result of the check, so nothing of it stays in the record, which can be rewritten afterwards. What does stay in the record, **a signature with a key of the user's**, is offered as an optional feature (§11.9).
- On every system, users can build MUTOS themselves and use it. That "only a genuine MUTOS can write the record" is not a goal.

#### When the verification fails

- **It fails safe:** the record is treated as absent. Unknown projects open in the protected view, plugins in places that the user can write count as not approved, there are no permissions, and the settings that loosen the defences have their defaults.
- MUTOS shows the failure. It does not silently give a broken record a new authentication code.
- **Until the user has confirmed, no plugin is loaded.** For a user whose settings were stricter than the defaults, going back to the defaults loosens the defences in itself. MUTOS shows which settings were lost, and runs plugins only after the user has confirmed.
- **A missing record is a failure too.** Where the keystore has the key but there is no record, it counts as deleted, not as the first start. Where the key was deleted as well, this cannot be told from the first start. MUTOS then starts with nothing trusted and nothing allowed.
- A lost key (after the system was installed again, or the keystore was reset) leads to the same state. The contents of the old record are listed, plainly marked as not verified, and the user can register again those that they choose. Registering many at once does not include the settings that loosen the defences, nor the permissions of plugins.
- **A rollback to an old record is detected.** Were an earlier, correct record put back as a file, an isolation that was turned off once, or trust and permissions since withdrawn, would come back. The record holds a generation number, and the latest one is kept in the same keystore as the key. A record whose number is older than the keystore's counts as a failure of the verification.
  - The record is written first, and the number in the keystore after it. A crash between the two leaves the number of the record one ahead. Such a record is accepted if its authentication code is correct, and the number of the keystore is brought up to it. Two or more ahead is a failure.
  - A lock on a file keeps several MUTOS from writing at the same time.
  - Every save of a project outside the trusted folders writes to the record and the keystore. The threads of the user interface do not wait for it.
  - The contents of a keystore are mostly files in the home folder too. Where the keystore (or the key kept in a file) is put back together with the record, the rollback cannot be detected.

#### What is tested

- Changing any one byte of the record or of the authentication code, or deleting the code, makes the verification fail, and MUTOS fails safe.
- In the builds distributed for macOS, the entitlements of the core process, the audio process and the UI process neither disable library validation, nor allow `DYLD_` environment variables, nor let a debugger attach (`get-task-allow`).
- A record put back to an earlier one counts as a failure. Wherever a write is interrupted by a crash, a correct record does not count as a failure.
- Deleting the record counts as a failure, not as the first start, and no plugin is loaded.
- Settings of isolation written into a project, command-line arguments, environment variables or the file of the ordinary settings have no effect.
- In the tests of isolation (§10.2), the process of a plugin can write neither to the protected record, nor to the settings, nor to any folder searched for plugins.
- Another binary that declares the same identifier takes over neither the approval nor the permissions.
- A binary that has not been approved is not loaded, not even by a scan.

### 11.9 Protection by the user's signature (optional)

A signature with a key of the user's own can be required for the whole of the protected record (§11.8). It is not used by default. With a hardware key whose private key cannot be taken out and which has to be touched at every use (a YubiKey and the like), not even an attacker who can run arbitrary code with the user's rights can forge the record.

#### What it prevents

| Attack | The authentication code alone (§11.8) | A signature | Strict SELinux (§10.11) | A signature and strict SELinux |
| --- | --- | --- | --- | --- |
| Rewriting the file alone | Prevented | Prevented | Prevented | Prevented |
| Code with the user's rights forges the record | No | **Prevented** | Prevented | Prevented |
| Operating MUTOS's screens in the user's place to loosen the isolation | No | **Prevented** | No | Prevented |
| Getting into a running MUTOS and making it skip the verification | No | No | Prevented | Prevented |
| Gaining administrator rights | No | No | No | No |

"A signature" in the table is one by a key that is touched outside the PC (a security key, a smartphone). For keys inside the same PC, this much cannot be said (see where the key lies, below).

Signatures do not depend on SELinux, so they can be used on Ubuntu, Windows and macOS too.

#### Where the trusted public keys lie

- **The list of public keys, and the setting that requires a signature, lie in a place that administrators alone can write**: `/etc/mutos/` on Linux, a folder under `%ProgramData%` with an ACL that lets administrators alone write on Windows, and one under `/Library/Application Support/` on macOS. This is what the whole feature rests on.
  - In a place that the user can write, an attacker would exchange the list for one with their own public key, and sign with their own key. So it is with the setting that requires a signature: once deleted, a record without a signature would pass.
  - The permissions of the file and of every folder on the way to it are checked in the same way as in §10.10. Where the user can write them, the list is not used, and MUTOS shows it.
- MUTOS does not write there itself. It shows what to put there and how, and the user does so with administrator rights.
- Several keys can be registered, and MUTOS **advises registering a spare one**. FIDO2 keys differ from device to device, so the key of the spare device is registered apart.
- A key is revoked by taking it off this list. Key servers and expiry dates are not relied on.
- Where the executables of MUTOS lie in a place that the user can write (such as those that the user has built), they can be exchanged as a whole, so MUTOS shows that the effect is limited.

#### What is signed

- **One signature covers the whole of the protected record.** Were only a part covered, the rest would be a way around, and it would be hard to explain how far the protection goes.
- **Projects of one's own are handled by the trusted folders.** While a signature is required, the trust of a project is not recorded at every save (§11.7). Instead, the folder where the works are kept is registered as a trusted folder, and that list is signed once. Saving inside it then needs no signature.
  - Saving outside the trusted folders is not prevented. While the project is open, it remains trusted; once closed, it is an unknown project. When it is saved, the user can choose to register that folder, or to sign for that project alone.
  - A project received from someone else becomes trusted when it is put into a trusted folder. MUTOS advises, when a folder is registered, keeping what is received elsewhere.
  - Code with the user's rights can put a crafted project into a trusted folder. That is the same as rewriting the user's works directly, and a signature cannot prevent it. The isolation of plugins still holds (§11.7).
- What is signed includes a fixed string that tells its use, the version of the format, the identifiers of the machine and the user, and the generation number, so that neither a signature for another use nor the record of another machine can be reused. The namespace in the format of SSH is `protected-record@mutos.yumakakei.jp`.
- The authentication code and the generation number (§11.8) remain when signatures are used. **A signature does not prevent a rollback:** the signature of an old record is a correct signature too.

#### The formats of keys

These two are supported. The format of SSH comes first, and WebAuthn after it.

| Format | Whether the touch can be verified | How uses are told apart |
| --- | --- | --- |
| **SSH signatures** (`ssh-keygen -Y sign`), with FIDO2 keys (`ed25519-sk`, `ecdsa-sk`) | Whether the key was touched, and whether the PIN was checked, **is written in the signature**, and the verifier can check it | The format has namespaces |
| **WebAuthn signatures** (passkeys): smartphones, authenticators built into the system, security keys | Whether the user acted, and whether the person was verified, is written in the signature | By a domain of its own (the RP ID) |

- In the formats that say whether the key was touched and the person verified, signatures that do not say so are refused. How much is required is set under where the key lies, below.
- Signatures in the format of SSH by keys that are not of FIDO2 do not tell whether the key was touched, and MUTOS shows it.
- Keys on the disk are not refused (principle 5). But MUTOS shows that they do not protect as hardware keys do, since code with the user's rights can use them.
- **The format of OpenPGP is not supported.**
  - Its signatures tell neither whether the key was touched nor what they were made for.
  - There are two standards of it, RFC 9580 and LibrePGP, and neither can read the other's new keys (versions 6 and 5). Supporting one of them would shut out the users of the other. Supporting both would put two more formats, which go on diverging, into the core process.
  - **The keys of OpenPGP can still be used.** GnuPG's `gpg-agent`, and agents for OpenPGP cards, offer an authentication key as a key of SSH, with which `ssh-keygen` signs in the format of SSH.

#### Where the key lies, and how strong it is

How strong the protection is depends less on the format than on **whether the private key and the user's action are outside the PC that is attacked**.

| Where the key lies | Against malware on the same PC | What is required |
| --- | --- | --- |
| **A security key** (YubiKey and the like) | Strong: software cannot touch it in the user's place | The touch. A PIN can be chosen as well (it helps mainly when the key is stolen) |
| **A passkey on a smartphone** (connected by a QR code) | Strong: the confirmation takes place on the smartphone | Verifying the person (biometrics or a PIN) |
| **The TPM or the Secure Enclave of the same PC** (Windows Hello and the like) | **Limited.** The key cannot be stolen, but it may be made to sign | Verifying the person. As written below, this alone is not enough |
| **A passkey in a password manager** | Weak: software on the same PC handles both the key and the confirmation | Verifying the person. As above |

- **The mark that the person was verified is the authenticator's own claim.** With a security key, the mark too is written inside the key. The TPM of the same PC only guards the key: the software of the PC writes the mark and asks for the signature, so the mark does not always prove that a screen to confirm was shown. In August 2026, it was shown that code with the rights of a signed-in user can obtain WebAuthn signatures with the keys of Windows Hello for Business without the user being asked for a PIN or biometrics again. A PIN typed on the PC can be taken by logging the keys.
- **The last two are not refused either** (principle 5). They make forging harder than with the authentication code alone, but MUTOS does not let them look as strong as a security key.
- **The user chooses the kind of key when registering it, and it is written in the list of public keys.** A signature does not tell it reliably. MUTOS does not guess: what it requires and what its screens say follow the kind that is written.
- **Synchronized passkeys:** passkeys on a smartphone are mostly synchronized to the other devices of the same account. Where these include the PC on which MUTOS is used, the strength falls to that of the same PC, and a takeover of the account becomes a danger too. A mark in the signature (BE) tells whether a key can be synchronized. MUTOS shows it, and a setting in the administrators' place can limit the keys to those that cannot be.

#### Requests and verification with WebAuthn

- The request to sign (the challenge) is the hash of the whole protected record. The verification checks all of these: the challenge, the type, the RP ID, the marks of the user's action and of the verification of the person, and the registered public key and its algorithm. The count of signatures (signCount) is not used, as it is of no use with synchronized passkeys.
- The passkeys of the iPhone use P-256 (ES256), so the verification needs P-256 besides Ed25519.
- **The RP ID is `mutos.yumakakei.jp`.** Changing it later would make every registered key useless, so it does not change.
  - This domain and its subdomains serve this alone, and hold no web pages: whoever can put a page there can make a screen that asks the same keys to sign. The pages that present MUTOS and the like go elsewhere (a path under `yumakakei.jp` and so on). Pages of the parent `yumakakei.jp` cannot use this RP ID.
  - The one exception is the file that associates the domain with the application on macOS (`/.well-known/apple-app-site-association`). The file that lets other domains use this RP ID (`/.well-known/webauthn`) is not put there.
  - The domain is not allowed to lapse, and the DNS does not keep pointing to hosting that is no longer used. Either would let someone else put pages there.
- Only signing needs Bluetooth, to check that the smartphone is near, and the Internet, to relay. Verifying needs neither.
- **On each system:**
  - Windows: native applications can call the system's API (`webauthn.dll`).
  - macOS: the system's API asks for the association between the domain and the application's signature. It can be used in the distributed builds, but not in those that users build.
  - Linux: the way through a smartphone is still being made, by credentialsd and the desktop portal. MUTOS does not make its own, and supports it once the portal is stable. Until then, security keys (in the format of SSH) are used on Linux.
- The smartphone too shows only the RP ID and the like, not what is signed. That a key has no screen, below, holds for passkeys as well.

#### Signing and verifying

- **Signing is left to external tools and the systems' APIs** (`ssh-keygen`, the APIs of WebAuthn), which already handle PINs, touches and agents. The output of a tool is not trusted, and is always verified. Requests that come with a screen (WebAuthn and so on) are made by the UI process, which hands the signature that comes back to the core process.
- **Verifying is done inside the core process.** An external program would run outside the protection of the strict package (§10.11), and its result could be forged. The cryptography is not MUTOS's own: well-tried crates compute it, and are recorded in `docs/DEPENDENCIES.md` when they are adopted. The standards of FIDO2 and WebAuthn use SHA-256, which comes from these crates too (§11.5).
- **A key has no screen.** It does not show what is signed at the moment of the touch, so an attacker may slip a request of their own over the genuine one. MUTOS shows the changes before the request, and verifies the signature that comes back against what it showed. Where it does not match, MUTOS warns that something else may have been signed.
- Starting MUTOS only verifies, and does not ask for the key.

#### The key of the authentication code is not put on a security key

The key of the authentication code of §11.8, a shared key that MUTOS uses by itself, is not moved to a security key. The signature with the user's private key serves the purpose.

- **Every verification needs the key.** An authentication code is made and verified with the same shared key. Every start would ask for the device to be plugged in and touched, and MUTOS would start with nothing trusted where it was forgotten. A signature is verified with the public key, so the device is needed only for changes.
- **In some schemes, the key comes out into the PC.** FIDO2's `hmac-secret` returns the secret value that it computed to the PC. Once stolen, from the memory of a running process or on its way, it lets the record be forged without the device until the key is made anew.
- **Even where it does not come out, every verification needs a touch**, as with the challenge-response by HMAC-SHA1 of a YubiKey. Few devices support it, too.
- **It does not prove that MUTOS wrote the record.** A security key does not know which program asked. It shows only that the user touched it (§11.8).

#### Ease of use

- A signature is asked for only when the user confirms changes on the screen. Several changes can be signed together, once.
- The exceptions that MUTOS records by itself (§11.8) have no effect until they are signed, which is asked for together with the user's next confirmation.
- Where there is no signature, or its verification fails, it is treated as a failed verification in §11.8.
- Losing every key does not lose any work. MUTOS can be used with nothing allowed, and with administrator rights, keys can be registered anew, or the feature given up.

#### What is tested

- Signatures for another use, records of another machine, signatures by keys that are not registered, signatures without the marks required (the action, the verification of the person), signatures for another RP ID or challenge, and contents that were tampered with are all refused.
- Where the user can write the list of public keys or a folder above it, the list is not used.
- Where a signature is required, a record without one is refused. Neither the user's settings, environment variables nor command-line arguments can lift the requirement.

### 11.10 The chain of trust from the boot

By combining Secure Boot, a TPM, Intel TXT, IMA and the like, the owner of a machine can extend a chain of trust from the boot to MUTOS's files. MUTOS **neither depends on them, nor hinders them, nor replaces them**.

What the chain shows is that MUTOS **started from the right files**, not that it behaves rightly once it runs. Those whom MUTOS mainly guards against (malicious plugins, projects, code with the user's rights) can attack without breaking this chain.

| Mechanism | What it verifies | What it does for MUTOS |
| --- | --- | --- |
| Secure Boot | The boot loader and the kernel | Supports the premise of the isolation by the kernel (§10.2) |
| Intel TXT | The start of the kernel. The firmware need no longer be trusted | The same. It does not reach applications, and few models support it |
| Measurement by a TPM | Records how the machine booted. Ties a secret to a certain state of the boot | Malware on the same system has the same state of the boot, and cannot be told apart. It serves for the encryption of disks and the like |
| IMA appraisal, dm-verity, IPE | **Files that do not change**, such as executables and libraries | Can extend the chain to MUTOS's executables, libraries and the list of trusted public keys (§11.9) |
| EVM | The attributes of files (SELinux's labels and the like) | Detects labels that were rewritten while the machine was off |

- **IMA does not guard the protected record.** By the method of hashes, the kernel updates the hash when the file is written in the regular way, and does so for an attacker too. The method of signatures needs a key that the kernel trusts, and does not suit a file that the user rewrites day by day. §11.8 and §11.9 protect the record.
- **The whole chain:** Secure Boot → a signed kernel, initramfs and boot parameters → the parts of the system verified by IMA or dm-verity → MUTOS's executables and the list of public keys → the record signed with a hardware key (§11.9). MUTOS takes on the last part alone. What comes before it is up to the owner of the machine and the distribution.
- **What remains outside the chain:** environment variables, the user's settings, plugins in the home folder, the memory of running processes. For these, the strict package (§10.11) and the isolation are needed.
- **What MUTOS keeps to, so as not to hinder the chain:**
  - MUTOS never rewrites its installed files by itself. It has no feature to update itself: updates are left to the packages.
  - It never unpacks executables or libraries into places that the user can write to run them.
- **MUTOS does not judge the chain by itself and show it as "safe".** Were the system taken over, the answer could be forged too. A judgement means something only where another machine verifies the TPM's signature (remote attestation), which MUTOS does not need.
- **The counters of a TPM are not used.** They can only go up, so they could detect even a rollback of the whole keystore (§11.8). But on Linux, ordinary users often have no access to the TPM, and Macs have none.

### 11.11 Recovering the work

Neither the crash of a process nor a power failure is to lose the work. The release builds abort on a panic (§9), and some third-party code cannot be avoided (§10.12), so MUTOS does not rely on never crashing.

- **Every edit operation is appended to the recovery journal as it is made.** All changes go through one function as typed edit operations (§3.6), so writing them in order is enough to rebuild the state from the last save.
- It lies not in the project but in the local data of the application, and is deleted when the project is saved. That MUTOS keeps no history (§11.5) does not change.

#### No half-done state, even where it is cut off

- **One operation is one entry.** An entry has its length, a serial number, its contents and an authentication code. What appears as one operation, such as deleting many nodes together (the coalescing of §3.6), goes into one entry as a whole. An entry is either valid as a whole or not at all.
- **The authentication code covers that of the entry before it too** (the key is that of §11.8). Entries that are cut off, missing, exchanged or from another journal are all found by the same check.
- **The recovery checks from the head on, and stops at the first entry that does not match.** That entry and all after it are not used. The recovered state is always one right after some operation. A wrong state is never filled in by guessing.
- **An operation is written after it has been applied.** Written first, an operation that crashes the core process while it is applied would remain in the journal, and every recovery would crash. Written after, it never enters the journal, and the recovery goes back to right before it.
- **Nothing is ever appended to an old journal.** After a recovery, a new journal is made. Operations written behind an end that was cut off could not be read.

#### The files of a journal

**A work has a folder of its own in the local data.** In it lie its journals, `1.journal`, `2.journal` and so on, of which the one with the greatest number counts, and the media and states that are not saved yet, named by their hashes.

- No other user can open these folders. On Linux and macOS MUTOS gives them the rights 0700, and on Windows the folder of the local data has such rights already.
- Each folder of a work has a file `lock`, which MUTOS keeps locked as long as the work is open. So another MUTOS of the same user does not offer it for recovery. The system frees the lock when the process ends, in whatever way.
- Room is set aside for a journal before it is needed, by default 1 MiB at a time (`fallocate`, `F_PREALLOCATE` and `FileAllocationInformation`), which does not make the file longer.

| Part of a journal | What it is |
| --- | --- |
| Its beginning | The line `mutos journal 1`, and 64 random bytes. These stand in the place of a code before the first entry, so that nothing which an older file has left on the disk is taken for an entry |
| The length and the number of an entry | 8 bytes each, the least first. Numbers begin with 0 |
| The contents | As many bytes as the length tells |
| The authentication code | 64 bytes: HMAC-SHA-512 over the first line, the code before it, the length, the number and the contents |

| First word of the contents | What the entry tells |
| --- | --- |
| `whole` | The first entry alone: where the project's folder is, by what the project there is known again, whether something had been done to it already, and all files of the project |
| `made`, `undone`, `redone` | A step, as below |
| `saving` | By what the project is known that a save is about to make of the one in the folder |
| `given-up` | That the user has given up what is not saved |

#### How a step is told

**The contents of an entry are lines of text, the same as in the files of the project (§11.3, §11.4).** So what reads and writes the files serves the journal too, and people can read what was done.

```
made "Two notes for one"
notes #1 #11
-note #13
+  note #64 1 1/4 F4 velocity=0.55
+  note #65 5/4 1/4 F4 velocity=0.55
```

- The first line tells what was done: `made` with the name of the step, and with the number of its gesture where it belongs to one (`movement=7`, §3.6), `undone`, or `redone`.
- Each operation begins with a line that names its table, and that in which this lies. Below it stand the lines of what comes to stand there, with `+` before them, and what goes, with `-`: no more than the kind and the number, the name or the place. They stand in the order of these keys.
- What is undone is told by the values that come back, and not just as "undone". So it can be followed where the step was made before the journal began.
- What a thing has that MUTOS does not know (§11.3) is told with it, so that it comes back with the thing. It is taken in once the step has been followed: a step that cannot be followed leaves nothing.
- **Each operation has one form.** MUTOS tells what it has read once more, and takes only lines that come out the same. So no line is read as something else than it tells, and none is passed over.

| First line | What the operation changes |
| --- | --- |
| `nodes`, `edges` | The uppermost network, or with `of=#40` that of a definition |
| `node-rows #8`, `settings #8`, `node-by #8` | The rows and the settings of a node, and what it goes by, with `of` as well |
| `definitions`, `inputs #40`, `outputs #40`, `parameters #40` | The definitions of subgraphs, and the ports and parameters of one |
| `names`, `places` | The names of nodes, rows and definitions (`name #8 "Piano"`), and the places of nodes |
| `scales`, `steps`, `rows`, `guides`, `statements`, `by` | What `scales.txt` and `guides.txt` hold |
| `order`, `project`, `work`, `media`, `states` | What `canvas.txt`, `settings.txt`, `meta.txt` and the manifest hold |
| `lanes` | Whole lanes. The number of each stands behind `=` (`=lane #3`), and all of its file follows |
| `lane-name #1`, `lane-by #1` | The name and the icon of a lane, and the guides by which it goes |
| `layers #1`, `layer-choices #1` | The layers of a lane of notes, and which of them is heard |
| `notes #1 #11`, `controls #1 #11`, `control-points #1 #11 0 change/64` | The notes and the controls of a layer, and the points of one of these |
| `points #2`, `marks #59` | The points of a lane of a control, and the marks of a lane of marks |
| `clips #3` | The clips of a lane of audio |
| `frame #3 #30`, `takes #3 #30`, `take-choices #3 #30` | Of a clip, its place, ends, level and fades; its takes; and which of them is heard |
| `clip-controls #3 #30`, `clip-points #3 #30 levels` | What a clip has for other lanes, and the points of its level, or of what it has for one of these (`values #2`) |

#### What can be lost

| What happened | What is lost |
| --- | --- |
| A process crashed | Only the operation that was being applied. What has been written is with the system, and remains when the process crashes |
| The power failed, or the system crashed | The operations after the last commit to the disk (`fsync` and the like). The interval of the commits is a setting, by default 1 second |

- When the power fails, later parts may have reached the disk while earlier ones are missing. As the check goes from the head and stops, the recovery ends in this case too in the correct state before the gap.
- `fsync` on macOS does not commit what is in the cache inside the disk. `F_FULLFSYNC` is used to commit.
- Where a commit fails, that journal is not trusted, and a new one is made from the whole of the present state. Where it cannot be written, for lack of space and the like, MUTOS shows that the recovery does not work. Editing is not hindered.

#### When memory runs short, the commits come sooner

Entries that have been written remain even when a process is ended. The danger is that the whole machine hangs afterwards, and the user switches it off. The next to be ended are probably the plugins (§8.4). MUTOS therefore prepares in two stages, the sign and the event.

| Stage | How it is noticed | What is done |
| --- | --- | --- |
| **The sign** | PSI on Linux (with the user's rights, its window has to be a multiple of 2 seconds), the notifications of memory pressure on macOS, `CreateMemoryResourceNotification` on Windows | The journal is committed at once, and at every operation while the pressure lasts. Next, the states of the plugins that may have changed since they were last taken are taken one by one, with a limit of time, and recorded |
| **The event** | On Linux, the counts of `oom_kill` in `memory.events` of MUTOS's own cgroup and in `/proc/vmstat` of the whole machine; for `systemd-oomd`, the signal `Killed` on D-Bus. On Windows and macOS, failed allocations and the unexpected end of external processes | Only the journal is committed, at once. The plugins are not asked |

- **`sync` is not used.** It waits for the writes of every application to every disk, external disks included. Only the journal and the files that it points to are committed (`fdatasync` on Linux, `F_FULLFSYNC` on macOS, `FlushFileBuffers` on Windows).
- **No memory is allocated at this time.** The buffers, the thread that commits and the space of the journal's file are prepared beforehand. A thread of its own commits, and neither the editing nor the audio waits for it.
- **The project itself is not saved automatically by default**, as this would overwrite it with edits that the user did not mean to save. The journal holds the same. Automatic saving can be chosen (principle 5). It then takes place after the journal has been committed, with the last states received from the plugins (§10.1).
- MUTOS shows the user what was ended, and up to where the work was committed.

#### How a journal starts, and how it matches the project

- The head of a journal holds **the whole graph and timeline at that time**, so that the journal suffices for the recovery, even where the project has changed. When it has grown long, a new journal that starts from the present whole is written into another file, and whatever is done after that goes there. The old one is not deleted before the new one is on the disk. How long it may grow is a setting, by default 16 MiB beside the project itself.
- The states of plugins and imported media are written and committed **first**, as files named by the hash of their contents, and the entry that points to them after. The recovery checks the hashes.
- **Where a save was interrupted:** a save writes the fingerprint (§11.7) of the project to come into the journal, replaces the manifest (§11.5), commits, and then deletes the journal. Where the fingerprint of the project matches that of the journal at the next start, the save was completed, and only the operations after it are left to recover. Where it does not match, the save did not take place.
- Where the project has been changed outside MUTOS (by Git and so on) and matches neither, nothing is merged automatically: what was recovered opens as another project.

| What stands in the folder at the next start | What MUTOS offers |
| --- | --- |
| What the last save was about to make, and nothing has been done since | Nothing, as all is saved. The manifest alone tells this, so that it stays so where a hand has changed another file since |
| What stood there when the journal began, or what one of the saves was about to make | To go on with the work, which is not saved yet |
| Something else, or nothing | To open what was recovered as another project |

**What is built upon is committed first.** The end of a process leaves everything as it was, but not everything on the disk, and the power may fail soon after. The steps are taken in such an order that this loses nothing either:

| Step | What could happen otherwise |
| --- | --- |
| At the start, the manifest in the folder and the journal that was read are committed before anything goes by them | A save that was completed is lost, or a recovered work that the user has seen |
| What is recovered is written whole into a new journal and committed, before the user goes on with it | The same, where a commit had failed before. The system may still give the contents then, and call a later commit a success, though they never reach the disk |
| The last journal that is on the disk stays until a later one is there | Everything is lost, as the new journal alone is not on the disk yet |
| The names in the folder of the work are committed before a new work begins there | A deleted journal could come back, and count for more than the new one |
| When all is saved, the journals are deleted in the order of their numbers, and each deletion is committed before the next one | An older one, which knows nothing of the save, would offer what is saved already |
| A medium gets its name when all of it has been committed | Half a medium could be taken for a whole one |
| Where a save cannot be told in the journal, a new journal begins before the project is saved | The project in the folder would not be known again |
| Where it is not known whether a save has come to its end, every later journal tells of both projects from its first entry on | The same |

#### The steps of a recovery

- Where a journal remains at the next start, MUTOS asks whether to recover. What was recovered opens as unsaved, and the original files are not changed. The old journal is not deleted either until the user saves or discards the work, so a recovery that crashes can be tried again.
- An end that is cut off is normal, and gives no warning. Where an entry in the middle is broken, the work is recovered up to it, and MUTOS shows that something was lost.
- Without the key of the authentication code, the recovered project opens in the protected view (§11.7), as an unknown one.
- **Where a recovery crashes again:** once it is known that the crash came while opening, the next time a throwaway process tries before the core process opens anything, and the project opens with only the cause stopped. Where the cause cannot be narrowed down, MUTOS recommends safe mode (§11.12).

#### What is tested

- The journals of arbitrary sequences of edit operations are cut at **every position**, have **every byte** broken one at a time, and lose random sectors after the last commit. In every case, the recovered state matches, byte for byte, the state after some number of the operations, applied from the first, and no committed operation is lost.
- Processes that work on real files are killed at random moments during edits, the change to a new journal, and saves, over and over in the same folders, with the same result.
- The folder of the project and that of the work lie on a model of a disk together (§11.5). Someone does anything there, some of which fails, and at any moment MUTOS ends or the power fails. The work is taken up again, over and over. Where MUTOS has ended, only what it was about to do may be lost, and where the power has failed, only what was done since the last commit.
- With the notifications of a memory shortage simulated, no operation made so far is lost, even if the power failed right after the commit. The core process allocates no memory during a commit (checked by the detection of allocations of §5).

### 11.12 Safe mode and finding the cause

As the processes are separate (§8.4), it is always known which one crashed. When a plugin, the media reader or a rendering process crashes, the core process still runs, so the basis is to **stop only the cause and go on**. Safe mode, which stops everything, is the last resort.

#### Three ways to open

| Way | What is stopped | When it is used |
| --- | --- | --- |
| **Normal** | Nothing | By default |
| **With a part stopped** | Only what is known to be the cause | Where the cause has been narrowed down. MUTOS recommends it by itself |
| **Safe mode** | Everything listed below as what can be stopped | Where the cause cannot be narrowed down, or the user chooses it |

- **The count starts anew once things have run for a while.** Where nothing crashes for 60 seconds (a setting) after opening, a crash no longer counts as "again".
- The user can choose safe mode at any time: by an argument (`--safe-mode`), by the menu that the system has for applications (desktop actions on Linux, jump lists on Windows and so on), or by "Open again in safe mode" in a running MUTOS.
- At the start, the user is asked which way to open. MUTOS never enters safe mode silently.

#### What can be stopped

Each can be stopped and brought back by itself.

| Item | What happens when it is stopped |
| --- | --- |
| Plugins (all, by binary, by instance) | They are not loaded. Their nodes are silent, and the bytes of their states are kept as they are |
| The GUIs of plugins | They do not open. The sound goes on, and parameters are changed in MUTOS's own list |
| MUTOS's own nodes (one by one) | They are not computed, and are silent |
| The audio process | It does not start. Editing and saving work. It starts when playback is asked for |
| The exclusive mode, ASIO, MIDI devices | They are not opened. When playback is asked for, the default device is used in the shared mode |
| The cache of prerendering | It is not used, and not deleted either |
| The UI's decorations and the GPU | The system's standard appearance, drawn by the CPU. Qt's plugins of styles and platform themes are not loaded |
| The ordinary settings and the arrangement of windows | They are not read, and the defaults are used. The files are not changed |

- **The defences are not loosened.** Isolation, the approval of plugins and the trust levels (§11.7) are the same however MUTOS is opened. The protected record (§11.8) is used too, not ignored. MUTOS does not loosen the isolation by itself to try a plugin that does not work under it. The protected view is for trust and safe mode for stability, and where both apply, the restrictions of both hold.
- **Safe mode can edit and save.** What is stopped is not saved in the project, but in the local data of the machine. Stopping a plugin does not lose its state (§10.1).
- **Where what is stopped affects the output, an export shows it and asks first**, as the sound differs from what is meant. No prerendering is made.
- The delay of a node that is stopped stays at the value last known. Where none is known it is taken as 0, and MUTOS shows it.
- While anything is stopped, a bar that is always visible shows what.

#### Recording where a crash happened

- **The stages of opening:** the core process writes each stage into a local file before it enters it: reading the protected record, reading the manifest, applying the recovery journal (with the number of the operation), starting the audio process, starting the UI process, loading plugins (with which one). The file is deleted once everything is open. Where it remains at the next start, the crash came at that stage.
- **The node being computed:** each thread of the audio process writes the node that it computes into shared memory. The hosts of plugins write the instance and the kind of call (loading, initializing, loading the state, computing, GUI, releasing). One write takes less than a nanosecond, and needs neither a system call nor a lock. The contents remain when the process crashes, and the core process reads them.
  - Endless loops are located too, by a value that no longer changes.
  - On a panic in the audio process, the thread's own entry is marked, and the place of the panic is written into memory prepared beforehand. For other crashes, all the nodes being computed are candidates.
- **The reason of the end counts as well.** An end for lack of memory (§8.4), or by the core process at a limit of time, is distinguished from the fault of a node.
- **What is shown is where the crash happened, which is not always the cause.** Another instance in the same process may have corrupted the memory before. Until stopping it is seen to end the crashes, it is not said to be the cause.

#### What is done for each process that crashes

| What crashed | The first time | When it happens again |
| --- | --- | --- |
| A plugin, while loading or initializing | It is opened again | That binary is stopped |
| A plugin, while loading its state | It is opened again | That instance is stopped, and the user chooses: leaving it stopped, using the state before, or opening it in its initial state. **The original state is not deleted** |
| A plugin, while computing | It is opened again | That instance is stopped |
| A plugin, in its GUI | It is opened again, without its GUI | The GUI of that plugin is stopped |
| The media reader | It is opened again, with that medium stopped | The same |
| The audio process | It is opened again | The nodes that were being computed are narrowed down by trial openings and stopped. Where this is not possible, the audio process is stopped |
| The UI process | It is opened again | It is opened without decorations and without the GPU. If it crashes even then, the recovery journal is committed and MUTOS ends |
| The core process | The next start opens the project after a trial opening | Safe mode is recommended |

- The limits of times and the intervals follow the rules of §10.1.
- **The instances of one binary share one process** (§10.4), so it may not be known which of them is the cause. They then run in **a process for each instance**, only while the cause is being found.
- Where the crash came while reading the protected record, the next start does not read it, and treats it as a failed verification (§11.8). A broken record then cannot keep MUTOS from starting.

#### Trial openings

After a crash of the core process, **a throwaway, isolated process (`mutos-probe`) tries before the core process opens anything.** However often it crashes, the core process does not.

- An unknown project (§11.7) is read by it first too, when it is opened for the first time (§8.6).
- It uses no plugins, no devices and no user interface. It reads the project, applies the operations, compiles the schedule and computes a few seconds. It has limits of time and memory, and an endless loop counts as a failure too. Its isolation is that of the media reader (§11.7).
- **Which operation leads to the crash is narrowed down by a binary search.** Trying different numbers of applied operations takes 17 trials even for 100,000 of them. It finds one boundary where the project still opens up to an operation and crashes with the next.
- The state right before the boundary is offered as the one to recover. **The operations left out are not thrown away:** the original recovery journal is kept, and they are listed. MUTOS does not skip only an operation in the middle and go on with the later ones, as this would give a state that the user has never seen (§11.11).
- Where nothing crashes in any trial, the cause is thought to lie not in the project but in the environment (devices, the GPU, a lack of memory and so on), and MUTOS says so.
- The results are tied to the build of MUTOS, and are tried anew after an update.
- The same mechanism is offered as `mutos-tools check`, for the CI and for reports of faults.

#### Bringing things back one by one

- What is stopped can be brought back one by one on the screen, still in safe mode. MUTOS need not be started again.
- The recovery journal is committed before something is brought back. If it crashes, it alone stops again, and the core process and the rest go on.
- With "Find the cause automatically", MUTOS brings things back in turn and looks for what crashes. Plugins are tried one by one, on a copy of the user's project.
- The records of what the isolation refused (§10.2, §10.3) are shown beside, as the cause of a crash can be a missing permission. Whether to add it is up to the user.

#### Reports

- The process that crashed, the stage, the kind of node, the kind of call, the reason of the end, the versions of MUTOS and the plugins, what is stopped, and the system are written into a file of readable text.
- By default, neither the contents of the project, its title nor the paths of files are included. **Nothing is sent automatically.** The user looks at the contents and hands them on.

#### What is tested

- Each process is made to crash at each stage of opening, while computing and during the use of a GUI, and what the table says happens. The core process does not crash twice for the same cause.
- In projects with nodes and plugins that crash on purpose, what is stopped matches what was made to crash.
- With a journal made to crash only after a certain operation, the trial openings find the state right before it.
- Opening and saving in safe mode does not change a byte of the states of the plugins that are stopped. The tests of isolation (§10.2) pass however MUTOS is opened.

### 11.13 Opening files, and strings from outside

#### The files in a project

A project arrives as a folder, a ZIP or a repository of Git. Neither the contents nor **the names and kinds** of its files can therefore be trusted.

- **Only the names in the layout of §11.2 can be opened.** Absolute paths, `..`, names of drives, the reserved names of Windows (`CON` and so on), alternate data streams (`name:other`) and names that contain separators are refused. The same rules apply to the names inside a ZIP. Names that clash by nothing but the case of letters or by the normalization of Unicode are refused too.
- **Links are not followed.** A repository of Git can contain symbolic links. Followed, one that poses as a medium of the project could make MUTOS read another file of the user's, and let it out by an export or by sharing.
  - Each path is looked up below the folder that was opened with the project, by a function that fails at the first link. So no one can put a link into the way between a check and what it is for.
  - Linux uses `openat2` (`RESOLVE_BENEATH`, `RESOLVE_NO_SYMLINKS`, `RESOLVE_NO_MAGICLINKS`), and macOS `openat` with `O_NOFOLLOW_ANY`. Windows uses `NtCreateFile` with `OBJ_DONT_REPARSE`, as Win32 has no function that opens a path below a folder.
  - A user who wants links, to keep media on another disk, can register where they lead, for trusted projects alone (principle 5). This lies in the protected record (§11.8).
- **Only regular files are read.** Opened in the usual way, a named pipe blocks until somebody writes to it. The kind of a file is looked at before it is opened, as to open a device can do something already, and once more when it is open. It is opened so that nothing blocks.
- **A file is written anew, and never into what is there.** What has its name is taken away first. That may be a link, or the same file as one elsewhere (a hard link), which would be written into otherwise.
- **Paths and URLs written in a project are never opened automatically.** On Windows, merely opening a path of the form `\\server\share` sends the user's credentials to the other side. Before a link is opened, MUTOS shows the whole of it and asks, and only `https` is allowed.
- **What is used is what was checked.** A file opened again after its fingerprint (§11.7) or its hash was computed could have been exchanged in between. Both the computation and the interpretation work on the bytes that were read once.
- The recovery journal, the protected record, the caches and the reports are made with permissions that let the user alone read them.

#### Strings from outside

The names of plugins, parameters, devices, media and signers, and the text of projects are all shown as **nothing but text**.

- **They are never interpreted as markup.** Qt's `QLabel`, `QToolTip` and `QMessageBox` interpret by themselves a string that looks like HTML. The tag of an image in the name of a plugin is enough to have a file of the user's loaded. A false message, such as "the signature is valid", can be made in this way too.
  - The format is set to `Qt::PlainText` explicitly. For `QToolTip`, where it cannot be chosen, the string is escaped by `toHtmlEscaped` and enclosed in `<qt>`, as an escaped `&` can otherwise be shown as `&amp;`. The components that take strings from outside are gathered in one place, and the CI finds other uses.
  - SwiftUI uses `Text(verbatim:)`. The body of desktop notifications is escaped too, as some environments interpret markup in it.
- **Characters that fake an appearance are shown.** Control characters, line breaks, characters that change the direction of text and characters without width are replaced by symbols. This matters most on the screens where the user decides by a name, such as the approval of plugins (§10.10). A long name must not hide important information behind it either.
- **Terminals and logs:** escape sequences and line breaks are taken out of what `mutos-tools` prints and of the files of logs. They could be used to operate the terminal or to write false lines.
- Strings from outside are never used as format strings, commands, search expressions or keys of translations.

#### External tools

The signing tools (§11.9) and the like are started by their absolute paths, from places that administrators alone can write. No shell is involved, and the names of files cannot be taken for options. The environment variables are cut down (§8.6), and time and the amount of output are limited.

#### A look before handing a project on

- When a project is put into the single-file form (§11.6), or when the user asks, MUTOS shows the personal information in it: the name of the author, the names of the original files of the media, and the list of the plugins' states.
- MUTOS does not know what the state of a plugin contains. It shows that it may hold the user's name, paths of folders and information on licenses.

#### What is tested

- With projects that contain the names, links and kinds of files listed above, no file outside the project is ever opened, and nothing blocks.
- Names with the tags of images and with characters that change the direction are shown on every screen. Neither files nor the network are used, and the characters are seen as they are.

## 12. The repository

The layout follows kiral's.

```
Cargo.toml              the workspace (its dependencies only those recorded in docs/DEPENDENCIES.md)
.cargo/config.toml      the linker (LLD) and the baseline instruction sets
crates/
  mutos-graph/          the data model of the graph, type checks (channel layouts included), the check of cycles, delay compensation
  mutos-hash/           SHA-512 and HMAC-SHA-512
  mutos-timeline/       lanes, rational time, the tempo map
  mutos-engine/         the compilation into a schedule, parallel execution, publication and reclamation; it holds the executables of the audio process and of rendering
  mutos-mixer/          the kinds of mixer (stereo, and spatial in the future)
  mutos-math/           the elementary functions of signals and of plans (docs/ALGORITHMS.md §2.9), portable and as naked functions, and the levels of instruction set (§7.3). It depends on nothing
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
  mutos-sandbox/        isolation on each system (seccomp, Landlock, AppContainer and so on), used by the hosts of plugins, the media reader and others
  mutos-plugin-host/    the executable that hosts plugins (in an isolated process), the ABIs of CLAP, VST3 and AUv2 declared by hand in Rust
  mutos-edit/           edit operations, steps, and the history of undo and redo (§3.6)
  mutos-project/        reading and writing project files
  mutos-core/           the core process (§8.4): applying and handing out edit operations, saving, the recovery journal, watching the external processes
  mutos-media/          importing media: telling formats, decoders, taking audio tracks out of containers (§11.5)
  mutos-tools/          tools without a user interface: export (mutos-tools render), checks, benchmarks (mutos-tools bench)
  mutos-canvas/         layout, hit testing, display lists, accessibility trees
  mutos-capi/           the C ABI built into the UI process: the communication with the core process, the copy of the project, the canvases. It shares no pointers, and passes values alone
ci/                     setup.sh, rust.sh, targets.sh, reuse.sh, fuzz.sh, kani.sh, python.sh: the scripts of the CI; measure.sh and loops/: measurements
docs/                   DESIGN, NODES and ALGORITHMS (each with its Japanese version), DEPENDENCIES
fuzz/                   the fuzz targets (libfuzzer/, a crate outside the workspace), their seed inputs, and the inputs that once made them fail
scripts/                the scripts that derive constants and write the references of the tests, with mpmath, and that make tables of measurements (ruff.toml checks them)
```

Directories to come:

```
crates/
  mutos-proc/           what the processes share: starting, noticing the end, non-blocking exchange, shared memory
  mutos-asio-host/      the executable that loads ASIO drivers (Windows, §8.2), their ABI declared by hand in Rust
  mutos-dialog-host/    the executable that opens file dialogs and does operations of the shell (Windows, §10.12)
  mutos-probe/          the executable of trial openings (in an isolated process, §11.12)
  mutos-media-reader/   the executable that reads ahead, decompresses and decodes in an isolated process (§11.7)
  mutos-theory/         the theory of music: rules and changes of chords, their evaluation, and the making and improving of voices and chords (§3.7)
  mutos-net/            the network process of people who work together (§8.9)
  mutos-session/        the session processes: the cryptography of a connection, the interpretation of its messages (§8.9)
shell/
  winui/                C# / WinUI (Fluent 2)
  macos/                Swift / SwiftUI (HIG, Liquid Glass), and the host of AUv3
  qt/                   C++26 / Qt (KDE HIG)
policy/
  apparmor/             the profiles of AppArmor (§10.11), installed by the packages for the distributions
  selinux/              the policy modules of SELinux (likewise): the ordinary one, and that of the strict package
packaging/              the packages for the Linux distributions: deb, rpm and PKGBUILD (§8.3)
tests/layout/           the checks of the plugins' ABI layouts, in C23
thirdparty/             submodules (the headers of CLAP and of the VST 3 C API and so on), pinned to commits
```

## 13. Tests and fuzzing

Principle 7, made concrete.

### 13.1 The attack surfaces

Everything below is fuzzed. When a new input path is added, this list and the fuzz targets are updated together.

- **Project files:** the formats of the manifest, the graph, the timeline and the metadata (§11), each by itself, and all files of a project together, on which any steps are then made and undone.
- **The folder of a project (§11.5):** whatever someone else writes into it at any time, such as texts, manifests of other projects, files by the names that a save uses on its way, and media that are not what their names say. Any operation may fail there, and the power at any moment.
- **Containers and compression:** ZIP (ZIP64 included) and the decompression of Zstandard (§11.6).
- **Audio media:** every decoder of media that users import, WAV and BW64, FLAC, MP3 and the rest (§11.5). The parser of ADM's XML (§11.6).
- **Containers of video:** the parts that take audio tracks out of MP4, MOV, MKV and the like, and MUTOS's format for the access units taken out (§11.5). The output of an isolated `ffmpeg`, where one is used.
- **Inputs to come:** head-related transfer functions in SOFA, the communication with a video editor (§2.5), and files with sets of rules for counterpoint (§3.7). They are added to this list when implemented.
- **People who work together, and what arrives on the line (§8.9):** the text of invitations, messages before and after the authentication, operations with gaps or doubled numbers, operations beyond the permissions, broken records of the order, news of revocations and lists of members, media that break off. Even someone who is rightly authenticated is treated as one who may have been taken over.
- **The boundary with the processes of plugins:** IPC messages, the contents of shared memory, and the latencies, parameter information and name strings (invalid UTF-8 included) that plugins report (§10.1).
- **seccomp's user notifications:** their contents, and the destination addresses read through them (§10.8).
- **Values received from the display server:** XSETTINGS, `Xft.dpi` and the like (§10.7).
- **Input from external devices:** MIDI and UMP messages, and the results of negotiating formats with audio devices.
- **The cache of prerendering:** the files in the cache's folder are taken as inputs that other processes can rewrite. Reading checks the key against the hash of the file, and what does not match is not used but made again (§5.2). The index of the cache and every chunk of BW64 are fuzzed.
- **The boundaries between the core process, the audio process and the UI process (§8.4, §8.5):** edit operations, their copies, the hashes that compare them, and connecting again after a restart. Messages of types that may not be sent, answers of an old generation or not asked for, and starting the core process with arbitrary file descriptors and environment variables.
- **The recovery journal (§11.11):** entries that are cut off, broken, out of order, or from another journal, and entries of any contents, with a code that is right. Someone who works for a while, in whose folder and journal any operation may fail, while MUTOS ends or the power fails at any moment: nothing is lost that is kept. The lines that tell of steps: a copy of the project follows any steps by them, and has the same files after each; and any other lines are refused, or lead to a project that can be written and read.
- **The names and kinds of files (§11.13):** any operations by any paths, among which are locks and files that grow, in a folder that someone else changes meanwhile. Paths that lead outside, links, named pipes, devices, reserved names, names that clash by normalization.
- **The strings that are shown (§11.13):** tags of markup, control characters, characters that change the direction, escape sequences, extremely long names.
- **Nesting and expansion (§13.3):** extremely deep nesting, subgraphs that grow exponentially.
- **The records of where a crash happened (§11.12):** the file of the stages, and the nodes being computed in shared memory. Neither broken values nor those that a plugin has faked crash the core process or loosen the defences.
- **The files of plugins' states:** MUTOS does not interpret their contents, so what is covered is the comparison of name and hash, missing files, and extreme sizes (§11.2).
- **The boundary with the media reader:** it is taken as a process that could be taken over, and its messages and the contents of its shared memory are checked (§11.7).
- **The protected record (§11.8):** a broken record, one whose authentication code does not match, and one of an old format count as no record. It never fails towards trust. In a build without the verification of the authentication code (§13.2), the parser behind it is fuzzed too.
- **The bundles of plugins:** before the approval, only the names of the files, their permissions, the hashes of their contents and the signer that the system returns are read. Extremely many files, cycles of symbolic links and links that lead outside the bundle are given (§10.10).
- **The user's signature (§11.9):** the parsers of the signatures of SSH and WebAuthn (clientDataJSON and authenticatorData included) and of the list of public keys, and the output of external tools. In a build without the verification of signatures (§13.2), what lies behind is fuzzed too. The results of the verification are compared with a reference implementation (`ssh-keygen -Y verify`).
- **ASIO drivers (§8.2):** a driver for tests is made to misbehave on purpose: numbers and sizes out of range, long strings without a terminator, callbacks after stopping, a crash on release, functions that do not return, changes of the floating-point environment. With each, the DAW does not stop, no memory is corrupted, and the prerendered outputs stay within their bounds of error.
- **The faults of external processes (§10.1):** plugins that break on purpose are made for each of CLAP, VST3 and AU: crashes and endless loops at each stage (loading, initializing, processing, saving and loading the state, opening and closing the GUI, releasing), memory allocated without end, ever more threads, huge output, runaway threads of high priority, a reset of the GPU.
  - In addition, external processes are killed at every boundary between IPC messages and at random moments, during playback, export, prerendering, saving and editing.
  - In every case, the following holds: neither the core process, the audio process nor the UI process crashes. The threads of the user interface do not stop. The core process remains even when memory is used up. The output of the paths that do not depend on the broken node stays within its bounds of error, as without the fault. The project can be saved, and the state of the broken plugin is not lost. Nothing of the fault remains in the prerendered outputs.
  - The core process, the audio process and the UI process are killed at random moments as well. What the table of §8.4 says for a crash happens, and the recovered state meets the conditions of §11.11.
- **What the clipboard and drag and drop deliver.**
- **The space of settings** (principle 5).
- **The model of the user interface:** the generation of display lists and accessibility trees (§8.1). Arbitrary sequences of edit operations are given, and after each operation the invariants of the graph and the timeline (a DAG, types, one rate and so on) are checked to hold.
- **The DSP kernels:** infinities, NaN, subnormal numbers, extreme amplitudes, and buffers of length 0 or of extreme length are given (§6.1).

### 13.2 Reaching deep without restricting the inputs

- Entirely random bytes are mostly rejected by the identifiers or checksums at the head of a file, and do not reach the code beyond, the more so with the SHA-512 of the manifest and the CRC-32 of ZIP. To raise the coverage without restricting the inputs, the following are combined:
  - **Inputs as they are:** testing the checks themselves too.
  - **Builds without the checks:** in builds for fuzzing alone, mismatches of hashes and checksums are not errors (they are only recorded), as libpng and others do for fuzzing. Random inputs then reach the parsers beyond the checksums.
  - **Mutation that knows the structure:** valid projects are generated, and mutators break them, mutations that follow the grammar of the line-oriented format (§11.3) included.
- **Extreme sizes:** fuzzing tools often have a default limit on the length of inputs, so runs without the limit are made too. The paths of BW64 and ZIP64 beyond 4 GiB are tested with sparse files (files mostly made of holes), without using the disk.
- **Inputs that lie about sizes:** inputs whose headers claim huge lengths (decompression bombs included) are given.

### 13.3 What fuzzing asks of the implementation

- **Allocations whose size an input decides are fallible.** Rust's usual allocation aborts the process when it fails. A process that crashes on an input claiming a huge length is a fault against principle 5 (no abort, but an error shown). Allocations whose size an input decides use `try_reserve` and the like, and return failure as an error.
- **Parsers and decoders are separate from I/O.** Their input is a string of bytes, or an abstraction that can only read and seek. The parser itself opens no files, calls no functions of the system and has no global state. It can then be fuzzed as it is, and moved into an isolated process (§11.7) without being rewritten.
- **Nothing recurses in proportion to the depth of its input.** A stack overflow aborts the process even in Safe Rust, and cannot be returned as an error. What has no limit on its depth (the nesting of subgraphs, §3.4) is read, checked, expanded and also **dropped** by iteration. By default, dropping nested `Box`es recurses.
- **The size after an expansion is computed before anything is expanded.** Where each subgraph contains the next one twice, 40 short definitions become about two trillion nodes. The numbers of each definition are found by arithmetic that checks for overflow. There is no fixed limit of depth or number (principle 5): what decides is whether the memory needed can be allocated, and where it cannot, an error is shown.
- **Shared memory is read once.** The process of a plugin can rewrite shared memory even while the receiving process reads it. Reading the same value twice (once to check it and once to use it) lets the checks be bypassed. The contents of shared memory are copied once, and the copy is checked and used. Fuzzing reads while another thread keeps rewriting the shared memory.
- **Non-finite values on audio edges.** NaN or infinities from a plugin or a computation, passed on downstream as they are, would make everything NaN through the sums of the mixers, and could send an abnormal signal to the device.
  - Non-finite values mostly make no physical sense, so by default they are set back to 0. But some users may use non-finite signals on purpose, so it is not forced (all of it can be turned off by settings).
  - **The internal states of MUTOS's own nodes:** a recursive state that becomes non-finite is set back to 0 by default (docs/NODES.md §1.4). Settings that diverge (an IIR filter with poles outside the unit circle and the like) are not refused, by principle 5, and this keeps infinities and NaN from staying in a state and polluting what is downstream.
  - By default, non-finite values are detected at the boundary of the output of a plugin, **replaced with 0, and a warning shown on the node**.
  - How they are handled is a setting (principle 5). The choices are replacing them with 0 (the default), passing them on as they are (for investigating faults), and stopping the node's output to make it silent.
  - Where they are checked is a setting too. By default, at the boundary of the outputs of plugins and **just before file outputs and device outputs**. MUTOS's own nodes accept extreme parameters too, by principle 5, so they can output non-finite values; the check just before the outputs is the last defence against that.
  - The replacement goes by the value alone, so that it depends neither on the block length nor on timing (§6.2).
- **Against finite but excessive amplitudes.** Even without non-finite values, extreme parameters or the faults of plugins can output huge finite values, such as $`10^{30}`$. Handed to a device in floating point, depending on how the system and the driver treat it, it can become a signal at full volume, which can harm loudspeakers and hearing.
  - A protection of amplitude can be placed just before a device output. **It is disabled by default**, and enabled in the settings, so as not to stand in the way of raising loudness up to just below 0 dBFS. For projects that are not trusted (§11.7), however, it is enabled by default.
  - The limit is a setting (principle 5).
  - What happens beyond the limit can be chosen too: limiting the amplitude at the limit, or muting the output and telling the user.
  - File outputs are records, not playback, so they are not covered.

### 13.4 Comparison and measurement

- **Differential fuzzing:** the same input is given to MUTOS's implementation and to a reference implementation, and the results are compared.
  - The kernels, portable forms and those in assembly alike, each against a reference of higher precision (§6.1).
  - MUTOS's own decoders against reference implementations (libFLAC, FFmpeg and so on), used in the CI alone.
  - MUTOS's own decompression of Zstandard against the reference zstd, and its own SHA-512 against `sha512sum`.
- **Fuzzing of prerendering:** for projects that fuzzing generates, each of the following outputs is checked to lie within its bounds of a rendering of the same project by the references of its parts (§5.2, §6.1). The parts covered are those made of MUTOS's own nodes alone.
  - Playback with prerendered outputs, and playback without them.
  - Exports with different block lengths (one sample included).
  - Prerendered outputs made again partly after an edit at an arbitrary time, and made again from the start.
  - The output after a snapshot of the internal states is taken at an arbitrary time and restored, and the output that goes on without it.
- **Round-trip fuzzing:** writing, reading and writing again gives the same bytes (the deterministic writing of §11.2). The conversion between the folder form and the single-file form is exact byte for byte (§11.6).
- **Coverage:** fuzzing is guided by coverage, and reports of coverage are made regularly to find the branches not reached (after ADLplug-Next's `ci/coverage.sh`).
- **Sanitizers:** the parts in C and C++ (the Qt frontend, the layout checks) are fuzzed under AddressSanitizer, UndefinedBehaviorSanitizer and MemorySanitizer (after ADLplug-Next's `ci/msan-libraries.sh`). Where fuzzing Rust needs a nightly Rust for sanitizers or fuzzing tools, it is used in the CI of fuzzing alone, with its version pinned and recorded in `docs/DEPENDENCIES.md` (§9).
- **Checking the Rust code:** the tests of the crates that contain unsafe code run under Miri. Miri cannot execute assembly, so the kernels (§7.2) run in their portable forms there. Shared memory and lock-free exchanges are checked with loom, which goes through the orders of threads exhaustively. Kani proves, for every input up to a set size, that the parsers and the computations of sizes and indices neither panic nor overflow. Its proofs lie beside the code, in modules that are built for it alone, and run at every push (`ci/kani.sh`). Adding a dependency follows the rules of §9.
- **Checking the assembly:** the tests give the kernels buffers that end at pages without access, so that any read or write past an end crashes at once. This works at every level of the instruction set. Valgrind is not used, as it does not support AVX-512.
- **Checking the procedures:** the synchronization of the copies in the core process, the audio process and the UI process (§8.4), the steps of the recovery journal and of saving (§11.11), and the order of the operations of people who work together (§8.9), are made into small models in Rust, and the moments of a crash and the orders of arrival are tried exhaustively. Killing processes at random moments alone does not reach the rare combinations.
- **Regressions:** the inputs that fuzzing finds are kept in `fuzz/regressions/` under names that say what they are, and run as ordinary tests every time (as in ADLplug-Next).
- **Fuzzing in the CI:** every push fuzzes each target for a minute, and once a day each target is fuzzed for half an hour in a job of its own, from the corpus that was kept last, after replaying the inputs that failed before (`ci/fuzz.sh`, `.github/workflows/fuzz.yml`). What a run has come to is kept even where it is stopped. The targets are built with the address sanitizer by a nightly Rust pinned for the fuzzing alone.

## 14. Milestones

A tool that exports without a user interface comes before the user interface, built so that what §5.2 and §6 promise can be checked (the same idea as Keptone's M3). Each stage ends when its tests pass in the CI and the documents are updated.

| Stage | Contents | Done when |
| --- | --- | --- |
| M0 | The scaffolding: the workspace, lints, pinned toolchains, REUSE, `docs/DEPENDENCIES.md`, and the skeleton of the CI (three systems). | With empty crates, the CI passes on the three systems. |
| M1 | The first shared computational parts (docs/ALGORITHMS.md): the FFT (real, Bluestein), the design of IIR filters and running them as second-order sections, halfband and multistage resampling, the sum over a binary tree of fixed shape. References, and tests of accuracy. | Each part keeps its bounds of error in every form and at each level of instruction set (under SDE for the levels that no runner has), each measured against the reference itself (§6.1). |
| M2 | The graph, the timeline and the project: type checks, the check of cycles, the expansion of subgraphs, rational time and the tempo map, reading and writing the folder form (the manifest, hashes, atomic saving, versions and unknown items, where the states of plugins lie, §11), edit operations and undo (§3.6). Fuzzing of each parser and of the edit operations. Parsers separate from I/O, which do not recurse in proportion to depth (§13.3). The checks of the names and kinds of files (§11.13). Computing the size of subgraphs after the expansion (§13.3). The spelling of notes and the lanes of the key (§3.7), takes (§3.8), the names and icons of instruments (§8.8), the value space of positions (§2.4). Reading and writing the recovery journal (§11.11), which takes the key of the authentication code from outside; M6 connects it to the keystore (§11.8). | Round trips match byte for byte. Arbitrary sequences of edit operations keep the invariants, and undoing them gives back the original. The recovery journal passes the tests of cutting and breaking it (§11.11). A day of fuzzing in the CI finds nothing. |
| M3 | The engine without a user interface: the compilation into a schedule, parallel execution, delay compensation, the first nodes (clip playback, gain, mixer, a single filter, delay, file output), reading WAV and BW64 (`mutos-media`), and the tool that exports (`mutos-tools render`). | Exports lie within their bounds of error at any block length (one sample and random lengths included) and with any timing of the threads (§6.2). No subnormal number is carried over. |
| M4 | Prerendering (§5.2): snapshots of internal states, keys, invalidation, rendering in the background. | The fuzzing of prerendering (§13.4) finds the outputs with and without it within their bounds of error. |
| M5 | Device input and output (§8.2): starting with Linux (PipeWire, ALSA's `hw`), then WASAPI (shared and exclusive) and Core Audio. ASIO needs the exchange between processes (§10.4), and comes in M6. Real-time priorities, the detection of allocations, RTSan. The protection against excessive amplitudes (§13.3). The separation of the core process and the audio process, the protection of the communication between them, and the isolation of the audio process (§8.4 to §8.6). Waking from sleep (§8.7). Recording (§3.8). | RTSan reports nothing. In exclusive mode, 32-bit integer samples are checked to reach the device bit for bit (through a digital loopback or the like). Killing the audio process does not lose the project, and the process can be opened again. |
| M6 | Hosting plugins (§10), starting with the isolation on Linux. The management of external processes, and the rules that keep faults from spreading (§10.1). The approval of plugins (§10.10). The trust levels and their record (§11.7). The protection of the local record (§11.8). The records of where a crash happened, and trial openings (§11.12). The processes that read media and render (§8.4). Noticing a shortage of memory, and committing the journal sooner (§11.11). The ASIO host (§8.2). After the tests of the required layers pass, AppArmor and then SELinux as optional layers (§10.11). | The tests of the faults of external processes (§13.1) pass on the three systems. IPC and seccomp's notifications are fuzzed. The tests of isolation (forbidden operations are refused) pass both with the optional layers and without them. In the fuzzing of the protected view (§11.7), no process of a plugin starts. No binary that has not been approved is loaded. Tampering with the record does not loosen the defences. |
| M7 | The frontends: the model of the canvases (§8.1), Qt first (the development environment is Kubuntu), then WinUI and SwiftUI. The separation of the UI process, the protection of its communication, and its isolation (§8.4 to §8.6). What is done against updates, hangs and a project open in two places (§8.7). Showing strings from outside (§11.13). The bar of the protected view, and changing the level (§11.7). The screens of the recovery (§11.11). Safe mode, and the screens that find the cause (§11.12). The main screen (§8.8), with recording (§3.8). | The fuzzing of sequences of edit operations passes on the model of the user interface too. Each system's design guidelines are checked to be followed. Killing the UI process does not interrupt playback. |
| M8 | The rest of the initial nodes (docs/NODES.md), decoders of FLAC and MP3, the export dialog (dither, §2.2), the single-file form (§11.6). | Each node lies within its bounds of error of its reference. The conversion between the single-file form and the folder form is exact byte for byte. |
| M9 | The counterpoint mode (§3.7): the screen of the voices, the rules and their evaluation, making one voice, improving a voice with a set number of changed notes, making two voices at once. Then the suggestion and the analysis of chords, and the help with rows (§3.7). | On short examples, the least penalty and the number of melodies that reach it are those of an exhaustive search. The evaluation of Fux's examples agrees with the literature. The computation can be stopped midway. |
| M10 | Working together (§8.9): the two kinds of processes, invitations and check numbers, the orderer and its exchange, permissions, revocations, handing over media and prerendered outputs. | All that §8.9 lists as tested passes. The messages that arrive are fuzzed. Whichever process is ended by force, the project is not lost. |

These belong to the conditions of none of the stages, and come after M6.

- Isolation by virtualization (§10.9): it is tried and measured on Linux, and the results decide whether it is adopted.
- Plugins for Windows on Linux (§10.13): they are tried once the host for Windows exists, and the measurements decide whether they become part of MUTOS.
- The strict package of SELinux (§10.11): it is made once the ordinary policy of SELinux is stable.
- Protection by the user's signature (§11.9): the format of the protected record (§11.8), when M6 sets it, leaves room for a signature to be added later.

The parts of M1 and M2 are in place, and M3, the engine, is the present stage.
