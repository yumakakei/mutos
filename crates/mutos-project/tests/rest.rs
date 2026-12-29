// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What a later version has put into a project keeps nothing from being computed but that with which it stands, and that only
//! where the later version tells that it would not sound right without it.

mod documents;

use documents::Parts;
use documents::edits::graphs::kinds::TestKinds;
use mutos_graph::Weight;
use mutos_project::Document;

const GRAPH: &str = "mutos graph 1

node #1 lane
node #2 lane
node #3 source
node #4 gain
  set level -3.0
node #5 mixer
  row #6
node #7 subgraph #20
node #8 delay
edge #2.out #4.level
edge #3.out #4.in
edge #4.out #5.in#6
edge #3.out #7.in

definition #20
  input in audio
  output out audio
  node #21 gain
  node #22 delay
  edge #20.in #21.in
  edge #21.out #20.out
";
const GUIDES: &str = "mutos guides 1

by tempo #10
by tuning #11
tempo #10
  point 0 120.0
tuning #11
  tuned 0 C #12 A4 440.0
tempo #13
  point 0 90.0
";
const SCALES: &str = "mutos scales 1

scale #12
  up 0.0 1
  up 7.0 5
scale #14
  up 0.0 1
";
const NOTES: &str = "mutos lane 1

lane #1 notes
layer #15
  note #16 0 1 C4 velocity=0.5
";
const LEVELS: &str = "mutos lane 1

lane #2 control level
point 0 -3.0
";

/// A project with something else in the place of a piece of its files: the numbers of what cannot be computed as it is meant,
/// and what the reasons weigh for which something is left out.
fn computed(old: &str, new: &str) -> (Vec<u64>, Vec<Weight>) {
    computed_with(GUIDES, old, new)
}

/// The same, with these guides.
fn computed_with(guides: &str, old: &str, new: &str) -> (Vec<u64>, Vec<Weight>) {
    let files = [
        ("graph.txt", GRAPH),
        ("scales.txt", SCALES),
        ("canvas.txt", "mutos canvas 1\n\nlanes #1 #2\n"),
        ("settings.txt", "mutos settings 1\n\nset rate 48000\n"),
        ("meta.txt", "mutos meta 1\n\n"),
        ("timelines/1/guides.txt", guides),
        ("timelines/1/lanes/1.txt", NOTES),
        ("timelines/1/lanes/2.txt", LEVELS),
    ];
    assert_eq!(files.iter().filter(|(_, text)| text.contains(old)).count(), 1, "{old}");
    let texts = files.map(|(path, text)| (path.to_owned(), text.replacen(old, new, 1).into_bytes()));
    let manifest = "mutos project 1\nnext #100\n".to_owned();
    let texts = texts.to_vec();
    let (manifest, texts) = Parts { manifest, texts }.sealed().expect("a manifest");
    let (document, _) = documents::read(manifest, &texts).expect("a project");
    computed_of(&document)
}

fn computed_of(document: &Document) -> (Vec<u64>, Vec<Weight>) {
    let rest = document.rest(&TestKinds).expect("something");
    let weights = rest.aside.iter().map(|(weight, _)| *weight).collect();
    (rest.silent.iter().map(|id| id.get()).collect(), weights)
}

#[test]
fn what_a_later_version_knows_of_a_thing_keeps_that_alone_from_sounding() {
    let unknown = || vec![Weight::Unknown];
    assert_eq!(computed("tempo #13", "tempo #13"), (vec![], vec![]));
    for (old, new, silent, weights) in [
        // A parameter, a value and a port of a kind that this version knows. Without a mark it can do without them.
        (
            "  set level -3.0\n",
            "  set level -3.0\n  set later 5\n",
            vec![],
            unknown(),
        ),
        (
            "  set level -3.0\n",
            "  set level -3.0\n  !set later 5\n",
            vec![4],
            unknown(),
        ),
        ("level -3.0", "level 5:4", vec![], unknown()),
        ("set level -3.0", "!set level 5:4", vec![4], unknown()),
        ("edge #3.out #4.in\n", "edge #3.out #4.side\n", vec![], unknown()),
        ("edge #3.out #4.in\n", "!edge #3.out #4.side\n", vec![4], unknown()),
        ("edge #3.out #4.in\n", "edge #3.side #4.in\n", vec![], unknown()),
        ("edge #3.out #4.in\n", "!edge #3.side #4.in\n", vec![4], unknown()),
        // A line that it knows may be marked, and then it is right.
        ("set level", "!set level", vec![], vec![]),
        ("edge #3.out #4.in\n", "!edge #3.out #4.in\n", vec![], vec![]),
        // Lines and attributes that it does not know.
        ("node #4 gain\n", "node #4 gain\n  later 1\n", vec![], vec![]),
        ("node #4 gain\n", "node #4 gain\n  !later 1\n", vec![4], vec![]),
        ("node #4 gain\n", "node #4 gain later=1\n", vec![], vec![]),
        ("node #4 gain\n", "node #4 gain name=\"a !b=1\"\n", vec![], vec![]),
        ("node #4 gain\n", "node #4 gain x-a=1 !later=1\n", vec![4], vec![]),
        ("level -3.0", "level -3.0 !later=1", vec![4], vec![]),
        ("row #6", "row #6 !later=1", vec![5], vec![]),
        ("edge #3.out #4.in\n", "edge #3.out #4.in !later=1\n", vec![4], vec![]),
        ("node #1 lane\n", "!later 1\nnode #1 lane\n", vec![], vec![]),
        // Of a definition, all instances. Of what stands in it, that alone.
        (
            "input in audio\n",
            "input in audio\n  input side scene\n",
            vec![],
            vec![],
        ),
        (
            "input in audio\n",
            "input in audio\n  !input side scene\n",
            vec![7],
            vec![],
        ),
        (
            "input in audio\n",
            "input in audio\n  input side scene 5 x-a=1 !places=5\n",
            vec![7],
            vec![],
        ),
        (
            "input in audio\n",
            "input in audio\n  input side scene name=\"a !places=5\"\n",
            vec![],
            vec![],
        ),
        (
            "output out audio\n",
            "output out audio\n  !output side scene\n",
            vec![7],
            vec![],
        ),
        (
            "output out audio\n",
            "output out audio\n  !parameter side scene\n",
            vec![7],
            vec![],
        ),
        ("definition #20\n", "definition #20\n  !later 1\n", vec![7], vec![]),
        ("node #21 gain", "node #21 gain !later=1", vec![21], vec![]),
        ("edge #21.out #20.out", "edge #21.out #20.out !later=1", vec![7], vec![]),
        ("edge #20.in #21.in", "edge #20.in #21.in !later=1", vec![21], vec![]),
        // In a lane, that lane; in what tells when its notes sound and how high, all lanes that go by it.
        ("layer #15", "later 1\nlayer #15", vec![], vec![]),
        ("layer #15", "!later 1\nlayer #15", vec![1], vec![]),
        ("velocity=0.5", "velocity=0.5 !tie=1", vec![1], vec![]),
        ("point 0 -3.0", "point 0 -3.0 !later=1", vec![2], vec![]),
        ("point 0 120.0", "point 0 120.0 !later=1", vec![1, 2, 8, 22], vec![]),
        ("lane #1 notes\n", "lane #1 notes\nby tempo #13\n", vec![], vec![]),
        ("point 0 90.0", "point 0 90.0 !later=1", vec![], vec![]),
        ("\ntuning #11\n", "\ntuning #11 !later=1\n", vec![1], vec![]),
        ("by tuning #11\n", "by tuning #11 !later=1\n", vec![1], vec![]),
        ("by tempo #10\n", "by tempo #10 !later=1\n", vec![1, 2, 8, 22], vec![]),
        ("up 7.0 5", "up 7.0 5 !later=1", vec![1], vec![]),
        ("scale #14", "scale #14 !later=1", vec![], vec![]),
        // A lane of another sort: its node, and its place among the others on the screen. Of what comes from it, no one knows.
        (
            "lane #2 control level",
            "lane #2 shapes",
            vec![2],
            vec![Weight::Unknown; 2],
        ),
    ] {
        assert_eq!(computed(old, new), (silent, weights), "{new}");
    }
}

/// By the settings of a project all is computed. So what is marked there and not known keeps all from sounding.
#[test]
fn a_marked_setting_that_is_not_known_silences_the_whole_project() {
    let unknown = || vec![Weight::Unknown];
    let all = || vec![1, 2, 3, 4, 5, 7, 8];
    for (old, new, silent, weights) in [
        ("rate 48000", "rate 48000/1001", vec![], vec![]),
        ("set rate 48000\n", "set rate 48000\nset later 1\n", vec![], unknown()),
        ("set rate 48000\n", "set rate 48000\nset x-later 1\n", vec![], vec![]),
        ("set rate 48000\n", "set rate 48000\n!set later 1\n", all(), unknown()),
        ("set rate 48000", "!set rate 48000", vec![], vec![]),
        ("rate 48000", "rate 0", vec![], vec![Weight::Part]),
        ("rate 48000", "rate 4:8", vec![], unknown()),
        ("set rate 48000", "!set rate 4:8", all(), unknown()),
        ("rate 48000", "rate 48000 later=1", vec![], vec![]),
        ("rate 48000", "rate 48000 !later=1", all(), vec![]),
        ("set rate 48000\n", "!later 1\nset rate 48000\n", all(), vec![]),
    ] {
        assert_eq!(computed(old, new), (silent, weights), "{new}");
    }
}

/// Nodes go by guides as lanes do, and so do those of definitions, each by that of its instance.
#[test]
fn a_node_is_silent_without_what_it_goes_by() {
    let unknown = || vec![Weight::Unknown];
    for (old, new, silent, weights) in [
        // What a kind does not go by, it can do without.
        ("node #4 gain\n", "node #4 gain\n  by tempo #13\n", vec![], unknown()),
        ("node #4 gain\n", "node #4 gain\n  !by tempo #13\n", vec![4], unknown()),
        ("node #8 delay\n", "node #8 delay\n  by tempo #13\n", vec![], vec![]),
        (
            "node #8 delay\n",
            "node #8 delay\n  by tempo #13 !later=1\n",
            vec![8],
            vec![],
        ),
        (
            "node #8 delay\n",
            "node #8 delay\n  by tempo #14\n",
            vec![8],
            vec![Weight::Part],
        ),
        (
            "node #8 delay\n",
            "node #8 delay\n  by tempo #11\n",
            vec![8],
            vec![Weight::Part],
        ),
        (
            "  node #22 delay\n",
            "  node #22 delay\n    by tempo #13\n",
            vec![22],
            vec![Weight::Part],
        ),
        (
            "  node #22 delay\n",
            "  node #22 delay\n    by tempo none\n",
            vec![],
            vec![],
        ),
    ] {
        assert_eq!(computed(old, new), (silent, weights), "{new}");
    }
    // A tempo of which a later version tells more: whoever goes by it, by itself or in an instance that does.
    let marked = GUIDES.replace("point 0 90.0", "point 0 90.0 !later=1");
    for (old, new, silent) in [
        ("node #8 delay\n", "node #8 delay\n", vec![]),
        ("node #8 delay\n", "node #8 delay\n  by tempo #13\n", vec![8]),
        (
            "node #7 subgraph #20\n",
            "node #7 subgraph #20\n  by tempo #13\n",
            vec![22],
        ),
    ] {
        assert_eq!(computed_with(&marked, old, new), (silent, vec![]), "{new}");
    }
    let marked = GUIDES.replace("point 0 120.0", "point 0 120.0 !later=1");
    let told = "node #8 delay\n  by tempo none\n";
    assert_eq!(
        computed_with(&marked, "node #8 delay\n", told),
        (vec![1, 2, 22], vec![])
    );
}
