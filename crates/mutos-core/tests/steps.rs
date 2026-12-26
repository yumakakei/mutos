// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What a user meets who works on a project: what is told where something fails, what is offered after MUTOS has come to an end, and
//! what is left once all is saved.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use mutos_core::{Base, NotSaved, Recovered, Settings, Stand, Unread, Work, recover};
use mutos_edit::{Changes, Edit, Step};
use mutos_graph::{Digest, Id, Name, Real};
use mutos_project::folder::{self, Folder as _, Last, Saved, Unsaved};
use mutos_project::journal::{End, Key};
use mutos_project::{Document, Written};
use mutos_timeline::Medium;

mod world;

use world::disk::{Broken, Disk};
use world::documents::edits::graphs::kinds::TestKinds;
use world::{Both, Drawer, Fails, KEY, World, base_of, documents, in_folder};

type Shared = Rc<RefCell<World>>;

/// A world with the song in the folder, and nothing on the shelf.
fn with_a_song() -> Shared {
    let (manifest, texts) = documents::song().sealed().expect("a manifest");
    let missing = vec![];
    let song = Written {
        manifest,
        texts,
        missing,
    };
    let mut disk = Disk::new();
    folder::save(&mut disk, Last::Nothing, &song, &[], &[]).expect("no failure");
    World::new(disk, Drawer::default())
}

fn begin(world: &Shared, settings: Settings) -> Work<Both> {
    let mut disk = world.borrow().disk.clone();
    let base = base_of(&mut disk);
    let document = in_folder(&mut disk).map_or_else(Document::default, |(document, ..)| document);
    Work::new(document, base, Both(Rc::clone(world)), KEY, settings).expect("no failure")
}

/// The step that moves a node to a place, by its name.
fn step(name: &str, right: f64) -> Step {
    let id = Id::new(6).expect("a number");
    let place = [right, 0.0].map(|x| Real::new(x).expect("a number"));
    Step {
        name: name.to_owned(),
        edits: vec![Edit::Places(Changes::one(id, Some(place)))],
        movement: None,
    }
}

fn make(work: &mut Work<Both>, name: &str, right: f64) {
    work.make(step(name, right), &TestKinds).expect("a step");
}

/// Brings a medium into the project, and tells its digest.
fn bring(work: &mut Work<Both>, bytes: &[u8]) -> Digest {
    let own = work.medium(bytes).expect("no failure");
    tell_of(work, own);
    own
}

/// Tells of a medium, which may be nowhere.
fn tell_of(work: &mut Work<Both>, own: Digest) {
    let name = |text| Name::new(text).expect("a name");
    let medium = Medium {
        kind: name("audio"),
        format: name("wav"),
        name: "a.wav".to_owned(),
        sound: None,
    };
    let edits = vec![Edit::Media(Changes::one(own, Some(medium)))];
    let (name, movement) = ("import".to_owned(), None);
    work.make(Step { name, edits, movement }, &TestKinds).expect("a step");
}

fn journals(world: &Shared) -> Vec<String> {
    let names = world.borrow().drawer.names().into_iter();
    names.filter(|name| name.ends_with(".journal")).collect()
}

fn recovered(world: &Shared) -> Option<Recovered> {
    recover(&mut Both(Rc::clone(world)), Some(&KEY)).expect("no failure")
}

/// What is recovered, and how it stands to the folder.
fn offered(world: &Shared) -> Option<(Recovered, Stand)> {
    let recovered = recovered(world)?;
    let imprint = in_folder(&mut world.borrow_mut().disk).map(|(_, imprint, _)| imprint);
    let stand = recovered.stand(imprint.as_ref());
    Some((recovered, stand))
}

fn files(document: &Document) -> Written {
    document.write().expect("memory for small files")
}

#[test]
fn nothing_is_left_of_what_is_saved() {
    let world = with_a_song();
    let mut work = begin(&world, Settings::default());
    // What has not been changed is not kept.
    assert!(!work.is_unsaved() && journals(&world).is_empty());
    make(&mut work, "a", 1.0);
    make(&mut work, "b", 2.0);
    assert!(work.is_unsaved() && work.trouble().is_none());
    assert_eq!(journals(&world), ["1.journal"]);
    let mut folder = Both(Rc::clone(&world));
    assert_eq!(work.save(&mut folder, &[], &[]), Ok(Saved::Whole));
    assert!(!work.is_unsaved() && journals(&world).is_empty());
    let (saved, ..) = in_folder(&mut world.borrow_mut().disk).expect("a project");
    assert_eq!(files(&saved), files(work.document()));
    // What was done before that can be undone still, and is unsaved then.
    assert!(work.undo().is_some() && work.is_unsaved());
    assert_eq!(journals(&world), ["2.journal"]);
    let shelf = work.close().expect("no failure");
    assert_eq!(shelf.0.borrow().drawer.names(), [""; 0]);
    assert!(offered(&world).is_none());
}

#[test]
fn a_work_goes_on_where_it_came_to_an_end() {
    let world = with_a_song();
    let mut work = begin(&world, Settings::default());
    ["a", "b", "c"]
        .iter()
        .zip([1.0, 2.0, 3.0])
        .for_each(|(name, x)| make(&mut work, name, x));
    assert!(work.undo().is_some());
    let last = files(work.document());
    drop(work);
    let (recovered, stand) = offered(&world).expect("a work");
    assert_eq!((stand, recovered.deeds, recovered.end), (Stand::Unsaved, 4, End::Whole));
    assert_eq!(recovered.place.as_deref(), Some("a/b.mutos"));
    assert!(recovered.is_proven);
    assert_eq!(files(&recovered.document), last);
    // The user can undo and make again what was done before.
    assert_eq!(recovered.history.next_to_undo(), Some("b"));
    assert_eq!(recovered.history.next_to_redo(), Some("c"));
    let base = base_of(&mut world.borrow_mut().disk);
    let mut work = Work::resume(recovered, base, Both(Rc::clone(&world)), KEY, Settings::default());
    // What was recovered is unsaved, and stays by its own journal until it is saved.
    assert!(work.is_unsaved());
    assert_eq!(journals(&world), ["1.journal", "2.journal"]);
    let (again, stand) = offered(&world).expect("a work");
    assert_eq!((stand, again.deeds, again.is_changed), (Stand::Unsaved, 0, true));
    assert_eq!(files(&again.document), last);
    assert!(work.redo().is_some() && work.undo().is_some() && work.undo().is_some());
    let mut folder = Both(Rc::clone(&world));
    assert_eq!(work.save(&mut folder, &[], &[]), Ok(Saved::Whole));
    assert!(journals(&world).is_empty() && offered(&world).is_none());
}

#[test]
fn journals_make_way_for_new_ones_and_do_not_pile_up() {
    // How long a journal may be, and how many there are of 200 steps then.
    for (most, expected) in [(1_000, 20..80), (0, 200..201)] {
        let world = with_a_song();
        let mut work = begin(&world, Settings { most });
        let mut names = BTreeSet::new();
        for x in 0..200 {
            make(&mut work, "a", f64::from(x));
            let there = journals(&world);
            // Beside the last one, that one stays which was on the medium before.
            assert!(there.len() < 3, "{there:?}");
            names.extend(there);
            if x % 20 == 0 {
                work.commit_now();
                assert_eq!(journals(&world).len(), 1);
            }
            let (recovered, _) = offered(&world).expect("a work");
            assert_eq!(files(&recovered.document), files(work.document()));
        }
        assert!(expected.contains(&names.len()), "{names:?}");
    }
}

#[test]
fn trouble_is_told_until_it_is_over() {
    let world = with_a_song();
    let mut work = begin(&world, Settings::default());
    make(&mut work, "a", 1.0);
    let kept = files(work.document());
    // The shelf takes nothing any more: the step itself, and a new journal, fail alike.
    let is_full = |is_full: bool| world.borrow_mut().fails = is_full.then_some(Fails::Add);
    is_full(true);
    make(&mut work, "b", 2.0);
    assert_eq!(work.trouble(), Some(&Broken));
    make(&mut work, "c", 3.0);
    work.commit_now();
    assert_eq!(work.trouble(), Some(&Broken));
    // What was kept before that is there still.
    let (recovered, stand) = offered(&world).expect("a work");
    assert_eq!((files(&recovered.document), stand), (kept, Stand::Unsaved));
    assert_eq!(recovered.end, End::CutOff);
    is_full(false);
    work.commit_now();
    assert_eq!(work.trouble(), None);
    let (recovered, _) = offered(&world).expect("a work");
    assert_eq!(files(&recovered.document), files(work.document()));
    // It can be saved in trouble as well.
    is_full(true);
    make(&mut work, "d", 4.0);
    let mut folder = Both(Rc::clone(&world));
    assert_eq!(work.save(&mut folder, &[], &[]), Ok(Saved::Whole));
    assert!(work.trouble().is_none() && !work.is_unsaved());
}

/// What is left on the shelf in the worst cases where the power fails now.
fn at_worst(world: &Shared) -> Option<Written> {
    let left = world::at_worst(&world.borrow().now())
        .map(|worst| recovered(&World::new(worst.disk, worst.drawer)).map(|found| files(&found.document)));
    let [first, others @ ..] = left;
    assert!(
        others.iter().all(|other| *other == first),
        "it is the same in each case"
    );
    first
}

/// A journal that was taken away right before MUTOS has ended may be back where the power fails. It does not count for more than one
/// that has begun since then.
#[test]
fn a_journal_that_is_back_does_not_count() {
    let world = with_a_song();
    let mut work = begin(&world, Settings { most: 0 });
    (0..3).for_each(|x| make(&mut work, "a", f64::from(x)));
    let from = world.borrow().moments.len();
    let mut folder = Both(Rc::clone(&world));
    assert_eq!(work.save(&mut folder, &[], &[]), Ok(Saved::Whole));
    let mut begun = 0;
    for moment in &world.borrow().moments[from..] {
        let world = World::new(moment.disk.clone(), moment.drawer.clone());
        if offered(&world).is_some_and(|(_, stand)| stand != Stand::Done) {
            continue;
        }
        begun += usize::from(journals(&world).is_empty());
        let mut work = begin(&world, Settings::default());
        make(&mut work, "b", 9.0);
        work.commit_now();
        assert_eq!(at_worst(&world), Some(files(work.document())));
    }
    assert!(begun > 0);
}

/// What the power has left of a journal may have a greater number than the one that counts. It does not count for that, nor does it make
/// the older ones count once the work is saved.
#[test]
fn what_is_left_of_a_journal_does_not_count() {
    let world = with_a_song();
    let mut work = begin(&world, Settings { most: 0 });
    make(&mut work, "a", 1.0);
    work.commit_now();
    drop(work);
    assert_eq!(journals(&world), ["2.journal"]);
    world.borrow_mut().drawer.put("7.journal", b"mutos journal 1\n");
    let (found, stand) = offered(&world).expect("a work");
    assert_eq!((stand, found.deeds), (Stand::Unsaved, 0));
    let base = base_of(&mut world.borrow_mut().disk);
    let mut work = Work::resume(found, base, Both(Rc::clone(&world)), KEY, Settings::default());
    // No number comes a second time.
    assert_eq!(journals(&world), ["2.journal", "7.journal", "8.journal"]);
    make(&mut work, "b", 2.0);
    let from = world.borrow().moments.len();
    let mut folder = Both(Rc::clone(&world));
    assert_eq!(work.save(&mut folder, &[], &[]), Ok(Saved::Whole));
    let mut stands = vec![];
    for moment in &world.borrow().moments[from..] {
        for left in world::at_worst(moment) {
            stands.push(offered(&World::new(left.disk, left.drawer)).map(|(_, stand)| stand));
        }
    }
    assert!(
        !stands.contains(&Some(Stand::Apart)) && stands.last() == Some(&None),
        "{stands:?}"
    );
}

/// Where someone has waited in vain, no one knows what the journal has on the medium, and waiting once more does not tell.
#[test]
fn a_journal_for_which_someone_waits_in_vain_makes_way() {
    let world = with_a_song();
    let is_vain = |is_vain: bool| world.borrow_mut().fails = is_vain.then_some(Fails::Wait);
    let mut work = begin(&world, Settings::default());
    make(&mut work, "a", 1.0);
    work.commit_now();
    let first = files(work.document());
    assert_eq!(
        (journals(&world), at_worst(&world).as_ref()),
        (vec!["1.journal".to_owned()], Some(&first))
    );
    make(&mut work, "b", 2.0);
    is_vain(true);
    let done = work.commit().expect("something to wait for").wait();
    assert!(!done.is_certain());
    work.committed(done);
    // The new one has all, and the last one stays until that is on the medium.
    assert_eq!(journals(&world), ["1.journal", "2.journal"]);
    assert_eq!((work.trouble(), at_worst(&world).as_ref()), (None, Some(&first)));
    // Where a new one is not there either, that is told.
    let done = work.commit().expect("something to wait for").wait();
    work.committed(done);
    assert_eq!(
        (work.trouble(), at_worst(&world).as_ref()),
        (Some(&Broken), Some(&first))
    );
    work.commit_now();
    assert!(work.trouble().is_some() && journals(&world).len() < 4);
    is_vain(false);
    make(&mut work, "c", 3.0);
    // That a new one has begun is not enough: it has to be there.
    let asked = work.commit().expect("something to wait for");
    assert_eq!(work.trouble(), Some(&Broken));
    work.committed(asked.wait());
    assert_eq!(work.trouble(), None);
    work.commit_now();
    assert_eq!((work.trouble(), at_worst(&world)), (None, Some(files(work.document()))));
    assert_eq!(journals(&world).len(), 1);
}

/// While someone waits for a journal, others may begin.
#[test]
fn what_someone_waits_for_is_there_as_soon_as_that_is_told() {
    for is_vain in [false, true] {
        let world = with_a_song();
        // Each step begins a journal.
        let mut work = begin(&world, Settings { most: 0 });
        make(&mut work, "a", 1.0);
        work.commit_now();
        let first = files(work.document());
        make(&mut work, "b", 2.0);
        let asked = work.commit().expect("something to wait for");
        let second = files(work.document());
        make(&mut work, "c", 3.0);
        make(&mut work, "d", 4.0);
        // The one on the medium, the one for which someone waits, and the last one.
        assert_eq!(journals(&world).len(), 3);
        assert_eq!(at_worst(&world).as_ref(), Some(&first));
        world.borrow_mut().fails = is_vain.then_some(Fails::Wait);
        let done = asked.wait();
        assert_eq!(done.is_certain(), !is_vain);
        work.committed(done);
        assert_eq!(at_worst(&world), Some(if is_vain { first } else { second }));
        assert!(work.trouble().is_none());
        world.borrow_mut().fails = None;
        work.commit_now();
        assert_eq!(at_worst(&world), Some(files(work.document())));
        assert_eq!(journals(&world).len(), 1);
    }
}

#[test]
fn a_long_journal_goes_on_where_no_new_one_can_begin() {
    let world = with_a_song();
    let mut work = begin(&world, Settings { most: 1_000 });
    make(&mut work, "a", 0.0);
    let before = world.borrow().begun;
    world.borrow_mut().fails = Some(Fails::Begin);
    for x in 1..60 {
        make(&mut work, "a", f64::from(x));
        assert_eq!(work.trouble(), None);
        assert_eq!(
            recovered(&world).map(|found| files(&found.document)),
            Some(files(work.document()))
        );
    }
    assert_eq!(journals(&world), ["1.journal"]);
    // It is not tried at each step, as each time all of the project is written.
    let tried = world.borrow().begun - before;
    assert!((3..20).contains(&tried), "{tried}");
    world.borrow_mut().fails = None;
    (0..10).for_each(|x| make(&mut work, "a", f64::from(x)));
    work.commit_now();
    assert_eq!(journals(&world).len(), 1);
    assert_ne!(journals(&world), ["1.journal"]);
}

/// Whichever step of a save fails, what is done after it is recovered, whether the folder has the project of before or of after.
#[test]
fn what_is_done_after_a_save_that_fails_is_kept_too() {
    // In the same journal, or in a new one.
    for most in [1 << 24, 0] {
        whichever_step_of_a_save_fails(Settings { most });
    }
}

fn whichever_step_of_a_save_fails(settings: Settings) {
    let mut came = BTreeSet::new();
    for left in 0.. {
        let world = with_a_song();
        let mut work = begin(&world, settings);
        make(&mut work, "a", 1.0);
        bring(&mut work, b"some samples");
        world.borrow_mut().left = Some(left);
        let mut folder = Both(Rc::clone(&world));
        let ended = match work.save(&mut folder, &[], &[]) {
            Ok(Saved::Whole) => "whole",
            Ok(Saved::Unfinished(Broken)) => "unfinished",
            Err(NotSaved::Folder(Unsaved::Failed(Broken))) => "failed",
            Err(NotSaved::Folder(Unsaved::Unsure(Broken))) => "unsure",
            Err(NotSaved::Medium(_, Some(Unread::Shelf(Broken)))) => "a medium",
            other => panic!("{other:?}"),
        };
        came.insert(ended);
        let has_failed = world.borrow_mut().left.take().is_none();
        make(&mut work, "b", 2.0);
        let (found, stand) = offered(&world).expect("a work");
        assert_eq!(
            (stand, files(&found.document)),
            (Stand::Unsaved, files(work.document())),
            "{left}: {ended}"
        );
        if !has_failed {
            break;
        }
    }
    assert_eq!(
        came.into_iter().collect::<Vec<_>>(),
        ["a medium", "failed", "unfinished", "unsure", "whole"]
    );
}

/// Someone else may change the folder while no one works there.
#[test]
fn what_stands_in_the_folder_tells_what_is_offered() {
    let unsaved = with_a_song();
    let mut work = begin(&unsaved, Settings::default());
    make(&mut work, "a", 1.0);
    let mut own = Both(Rc::clone(&unsaved));
    let saved = Rc::new(RefCell::new(World::copy_of(&unsaved.borrow())));
    let stand = |world: &Shared| offered(world).map(|(_, stand)| stand);
    assert_eq!(stand(&unsaved), Some(Stand::Unsaved));
    // By hand, before that was saved: the two are not mixed.
    let by_hand = |world: &Shared| {
        let text = b"mutos settings 1\n\nset rate 96000\n";
        world.borrow_mut().disk.write("settings.txt", text).expect("no failure");
    };
    by_hand(&unsaved);
    assert_eq!(stand(&unsaved), Some(Stand::Apart));
    // Nor is there anything of the project any more.
    for path in ["manifest.txt", "manifest.old.txt"] {
        own.remove(path).expect("no failure");
    }
    assert_eq!(stand(&unsaved), Some(Stand::Apart));
    // MUTOS comes to its end right before it has cleared the shelf.
    drop(work);
    let base = base_of(&mut saved.borrow_mut().disk);
    let (recovered, _) = offered(&saved).expect("a work");
    let mut work = Work::resume(recovered, base, Both(Rc::clone(&saved)), KEY, Settings::default());
    let moments = saved.borrow().moments.len();
    let mut folder = Both(Rc::clone(&saved));
    assert_eq!(work.save(&mut folder, &[], &[]), Ok(Saved::Whole));
    let mut looked = [0; 3];
    for moment in &saved.borrow().moments[moments..] {
        let world = World::new(moment.disk.clone(), moment.drawer.clone());
        let stand = stand(&world);
        looked[match stand {
            Some(Stand::Unsaved) => 0,
            Some(Stand::Done) => 1,
            None => 2,
            Some(Stand::Apart) => panic!("no one else has changed the folder"),
        }] += 1;
        // What a hand has changed since the project was saved has nothing to do with what is on the shelf.
        by_hand(&world);
        if stand == Some(Stand::Done) {
            assert_eq!(offered(&world).map(|(_, stand)| stand), Some(Stand::Done));
        }
    }
    assert!(looked.iter().all(|count| *count > 0), "{looked:?}");
}

/// Of a new project there is no folder.
#[test]
fn a_new_project_is_recovered_too() {
    let world = World::new(Disk::new(), Drawer::default());
    let mut work = begin(&world, Settings::default());
    let name = Name::new("rate").expect("a name");
    let rate = mutos_graph::Constant::Value(mutos_graph::Value::Whole(48_000));
    let edits = vec![Edit::Project(Changes::one(name, Some(rate)))];
    let (name, movement) = ("rate".to_owned(), None);
    work.make(Step { name, edits, movement }, &TestKinds).expect("a step");
    let last = files(work.document());
    drop(work);
    let (recovered, stand) = offered(&world).expect("a work");
    assert_eq!((stand, recovered.place.as_deref()), (Stand::Unsaved, None));
    assert_eq!(files(&recovered.document), last);
    // Where the user gives it up, nothing is offered any more, not even in the midst of that.
    let work = Work::resume(
        recovered,
        Base::default(),
        Both(Rc::clone(&world)),
        KEY,
        Settings::default(),
    );
    let moments = world.borrow().moments.len();
    work.close().expect("no failure");
    let world = world.borrow();
    let mut told = [vec![], vec![]];
    for moment in &world.moments[moments..] {
        // As MUTOS leaves it where it ends then, and as it is where the power fails.
        for (told, moment) in told.iter_mut().zip([moment, &world::at_worst(moment)[0]]) {
            let world = World::new(moment.disk.clone(), moment.drawer.clone());
            told.push(offered(&world).map(|(_, stand)| stand));
        }
    }
    for mut told in told {
        told.dedup();
        assert_eq!(told, [Some(Stand::Unsaved), Some(Stand::Done), None]);
    }
}

#[test]
fn media_are_there_until_they_are_saved() {
    let world = with_a_song();
    let mut work = begin(&world, Settings::default());
    let bytes = b"some samples";
    let own = work.medium(bytes).expect("no failure");
    assert_eq!(own, world::digest(bytes));
    let name = |text| Name::new(text).expect("a name");
    let medium = Medium {
        kind: name("audio"),
        format: name("wav"),
        name: "a.wav".to_owned(),
        sound: None,
    };
    let step = Step {
        name: "import".to_owned(),
        edits: vec![Edit::Media(Changes::one(own, Some(medium)))],
        movement: None,
    };
    work.make(step, &TestKinds).expect("a step");
    let mut folder = Both(Rc::clone(&world));
    let path = format!("media/sha512-{own:?}.wav");
    let on_shelf = |world: &Shared| world.borrow().drawer.names().contains(&format!("sha512-{own:?}"));
    // A medium that has been undone may come back after the project has been saved.
    assert!(work.undo().is_some());
    assert_eq!(work.save(&mut folder, &[], &[]), Ok(Saved::Whole));
    assert!(on_shelf(&world) && !world.borrow().disk.files().contains_key(&path));
    assert!(work.redo().is_some());
    // One that is broken on the shelf is not saved, unless the user goes without it.
    let whole = world.borrow().drawer.clone();
    world
        .borrow_mut()
        .drawer
        .put(&format!("sha512-{own:?}"), b"something else");
    assert_eq!(work.save(&mut folder, &[], &[]), Err(NotSaved::Medium(own, None)));
    assert!(work.is_unsaved());
    world.borrow_mut().drawer = whole;
    assert_eq!(work.save(&mut folder, &[], &[]), Ok(Saved::Whole));
    assert_eq!(
        world.borrow().disk.files().get(&path).map(Vec::as_slice),
        Some(bytes.as_slice())
    );
    assert!(!on_shelf(&world));
    let other = work.medium(b"others").expect("no failure");
    world
        .borrow_mut()
        .drawer
        .put(&format!("sha512-{other:?}"), b"something else");
    let edits = vec![Edit::States(Changes::one(other, Some(())))];
    let (name, movement) = ("a state".to_owned(), None);
    work.make(Step { name, edits, movement }, &TestKinds).expect("a step");
    assert_eq!(work.save(&mut folder, &[], &[]), Err(NotSaved::Medium(other, None)));
    assert_eq!(work.save(&mut folder, &[], &[other]), Ok(Saved::Whole));
    // It stays, as it may be read some other time.
    assert_eq!(world.borrow().drawer.names(), [format!("sha512-{other:?}")]);
}

/// What is told of and is nowhere, is not left out without a word.
#[test]
fn a_medium_that_no_one_has_is_told_before_anything_is_saved() {
    let world = with_a_song();
    let mut work = begin(&world, Settings::default());
    let nowhere = world::digest(b"never brought");
    tell_of(&mut work, nowhere);
    let (before, mut folder) = (world.borrow().disk.files(), Both(Rc::clone(&world)));
    assert_eq!(work.save(&mut folder, &[], &[]), Err(NotSaved::Medium(nowhere, None)));
    assert!(work.is_unsaved() && offered(&world).is_some_and(|(_, stand)| stand == Stand::Unsaved));
    assert_eq!(world.borrow().disk.files(), before);
    // The user can save the project nonetheless. It tells of it still, and is not asked again.
    assert_eq!(work.save(&mut folder, &[], &[nowhere]), Ok(Saved::Whole));
    make(&mut work, "a", 1.0);
    assert_eq!(work.save(&mut folder, &[], &[]), Ok(Saved::Whole));
    let (saved, ..) = in_folder(&mut world.borrow_mut().disk).expect("a project");
    assert!(saved.project.media.get(&nowhere).is_some());
}

/// What the project has had once, and no longer, lies in its folder still. It can be had again, unless it is broken there.
#[test]
fn a_medium_of_long_ago_is_there_still() {
    for is_broken in [false, true] {
        let world = with_a_song();
        let mut work = begin(&world, Settings::default());
        let own = bring(&mut work, b"some samples");
        let mut folder = Both(Rc::clone(&world));
        assert_eq!(work.save(&mut folder, &[], &[]), Ok(Saved::Whole));
        assert!(work.undo().is_some());
        // Neither of the last two manifests tells of it.
        for x in [1.0, 2.0] {
            make(&mut work, "a", x);
            assert_eq!(work.save(&mut folder, &[], &[]), Ok(Saved::Whole));
        }
        let path = format!("media/sha512-{own:?}.wav");
        assert!(world.borrow().disk.files().contains_key(&path) && world.borrow().drawer.names().is_empty());
        if is_broken {
            world.borrow_mut().disk.write(&path, b"others").expect("no failure");
        }
        tell_of(&mut work, own);
        let saved = work.save(&mut folder, &[], &[]);
        if is_broken {
            assert_eq!(saved, Err(NotSaved::Medium(own, None)));
            continue;
        }
        assert_eq!(saved, Ok(Saved::Whole));
        for left in world::at_worst(&world.borrow().now()) {
            assert_eq!(
                left.disk.files().get(&path).map(Vec::as_slice),
                Some(&b"some samples"[..])
            );
        }
    }
}

const ELSEWHERE: &str = "c/d.mutos";

/// The media go with the project, be they in the folder where it has been or on the shelf.
#[test]
fn a_project_goes_elsewhere_with_its_media() {
    let world = with_a_song();
    let mut work = begin(&world, Settings::default());
    let saved = bring(&mut work, b"saved before");
    let mut folder = Both(Rc::clone(&world));
    assert_eq!(work.save(&mut folder, &[], &[]), Ok(Saved::Whole));
    let unsaved = bring(&mut work, b"on the shelf");
    let before = world.borrow().disk.clone();
    // The media of the song itself have never been anywhere, which is told of each.
    let mut without = Vec::new();
    let mut other = Disk::new();
    loop {
        let place = Some(ELSEWHERE.to_owned());
        match work.save_elsewhere(Some(&mut before.clone()), &mut other, place, &without) {
            Err(NotSaved::Medium(own, None)) => without.push(own),
            saved => break assert_eq!(saved, Ok(Saved::Whole)),
        }
        assert!(work.is_unsaved() && in_folder(&mut other).is_none());
    }
    without.sort_unstable();
    let mut never = world::never_there(work.document());
    never.sort_unstable();
    never.retain(|own| ![saved, unsaved].contains(own));
    assert_eq!(without, never);
    let path = |own: Digest| format!("media/sha512-{own:?}.wav");
    let files = other.files();
    assert_eq!(files.get(&path(saved)).map(Vec::as_slice), Some(&b"saved before"[..]));
    assert_eq!(files.get(&path(unsaved)).map(Vec::as_slice), Some(&b"on the shelf"[..]));
    let (found, imprint, _) = in_folder(&mut other).expect("a project");
    assert_eq!(self::files(&found), self::files(work.document()));
    assert!(!work.is_unsaved() && journals(&world).is_empty());
    assert_eq!(world.borrow().disk.files(), before.files());
    // The work goes on there.
    make(&mut work, "a", 1.0);
    let recovered = recovered(&world).expect("a work");
    assert_eq!(recovered.place.as_deref(), Some(ELSEWHERE));
    assert_eq!(recovered.stand(Some(&imprint)), Stand::Unsaved);
    assert_eq!(work.save(&mut other, &[], &[]), Ok(Saved::Whole));
    // No project is written over there, nor is one that comes to no end taken for saved.
    make(&mut work, "b", 2.0);
    let again = work.save_elsewhere(None, &mut before.clone(), None, &[]);
    assert_eq!(again, Err(NotSaved::Folder(Unsaved::Another)));
    assert!(work.is_unsaved());
}

/// Someone else has changed the folder meanwhile, so that what is recovered is another project. Its media lie there still.
#[test]
fn what_stands_apart_is_saved_elsewhere() {
    let world = with_a_song();
    let mut work = begin(&world, Settings::default());
    let mut folder = Both(Rc::clone(&world));
    let saved = bring(&mut work, b"saved before");
    assert_eq!(work.save(&mut folder, &[], &[]), Ok(Saved::Whole));
    make(&mut work, "a", 1.0);
    let last = files(work.document());
    drop(work);
    let text = b"mutos settings 1\n\nset rate 96000\n";
    world.borrow_mut().disk.write("settings.txt", text).expect("no failure");
    let (recovered, stand) = offered(&world).expect("a work");
    assert_eq!(stand, Stand::Apart);
    let mut work = Work::resume(
        recovered,
        Base::default(),
        Both(Rc::clone(&world)),
        KEY,
        Settings::default(),
    );
    let mut without = world::never_there(work.document());
    without.retain(|own| *own != saved);
    // Without the folder where it has been, the medium is nowhere.
    let mut other = Disk::new();
    let ended = work.save(&mut other, &[], &without);
    assert_eq!(ended, Err(NotSaved::Medium(saved, None)));
    let before = world.borrow().disk.files();
    let mut disk = world.borrow().disk.clone();
    let ended = work.save_elsewhere(Some(&mut disk), &mut other, None, &without);
    assert_eq!(ended, Ok(Saved::Whole));
    assert_eq!(files(&in_folder(&mut other).expect("a project").0), last);
    assert!(other.files().contains_key(&format!("media/sha512-{saved:?}.wav")));
    assert_eq!(world.borrow().disk.files(), before);
    assert_eq!(journals(&world), [""; 0]);
}

#[test]
fn whichever_step_fails_elsewhere_the_work_is_kept() {
    for left in 0.. {
        let world = with_a_song();
        let mut work = begin(&world, Settings::default());
        bring(&mut work, b"on the shelf");
        let without = world::never_there(work.document());
        let mut without: Vec<_> = without;
        without.retain(|own| *own != world::digest(b"on the shelf"));
        let mut other = Disk::new();
        other.left = Some(left);
        let mut before = world.borrow().disk.clone();
        let ended = work.save_elsewhere(Some(&mut before), &mut other, None, &without);
        let is_over = other.left.take() != Some(0);
        make(&mut work, "a", 1.0);
        let last = files(work.document());
        let found = recovered(&world).expect("a work");
        assert_eq!(files(&found.document), last, "{left}");
        if ended.is_err() {
            assert_eq!(found.place.as_deref(), Some("a/b.mutos"), "{left}");
            assert_eq!(offered(&world).map(|(_, stand)| stand), Some(Stand::Unsaved), "{left}");
        }
        if is_over {
            assert_eq!(ended, Ok(Saved::Whole));
            break;
        }
    }
}

/// What someone else has changed in the folder is not written over, and the work is kept.
#[test]
fn a_work_that_is_not_saved_is_kept() {
    let world = with_a_song();
    let mut work = begin(&world, Settings::default());
    make(&mut work, "a", 1.0);
    let mut folder = Both(Rc::clone(&world));
    folder.write("canvas.txt", b"mutos canvas 1\n\n").expect("no failure");
    let Err(NotSaved::Folder(Unsaved::Changed(changed))) = work.save(&mut folder, &[], &[]) else {
        panic!("a file has changed");
    };
    make(&mut work, "b", 2.0);
    let recovered = recovered(&world).expect("a work");
    assert_eq!(
        (recovered.deeds, files(&recovered.document)),
        (2, files(work.document()))
    );
    assert_eq!(work.save(&mut folder, &changed, &[]), Ok(Saved::Whole));
    assert!(offered(&world).is_none());
}

/// The key has been lost, or is another one.
#[test]
fn without_the_key_no_one_can_tell_who_wrote_it() {
    let world = with_a_song();
    let mut work = begin(&world, Settings::default());
    make(&mut work, "a", 1.0);
    let mut shelf = Both(Rc::clone(&world));
    let found = recover(&mut shelf, None).expect("no failure").expect("a work");
    assert!(!found.is_proven);
    assert_eq!(files(&found.document), files(work.document()));
    let other = Key([1; 32]);
    assert!(recover(&mut shelf, Some(&other)).expect("no failure").is_none());
}

/// What a journal tells that does not fit is not followed, and nothing behind it either.
#[test]
fn a_journal_is_followed_as_far_as_it_fits() {
    use mutos_project::journal::{About, Journal, of_whole};
    let world = with_a_song();
    let (song, ..) = in_folder(&mut world.borrow_mut().disk).expect("a project");
    let whole = of_whole(&files(&song), &About::default()).expect("memory");
    let place = |x: &str| format!("made \"a\"\nplaces\n+place #6 {x} 0.0\n");
    for (told, deeds) in [
        (vec![place("1.0"), "made \"a\"\nlater #1\n".to_owned(), place("2.0")], 1),
        (
            vec![
                place("1.0"),
                "made \"a\"\nnotes #99 #98\n-note #97\n".to_owned(),
                place("2.0"),
            ],
            1,
        ),
        (
            vec![
                place("1.0"),
                place("2.0"),
                String::from_utf8(whole.clone()).expect("a text"),
            ],
            2,
        ),
        (vec![place("1.0"), place("2.0"), place("3.0")], 3),
    ] {
        let (mut journal, begins) = Journal::begin(KEY, [5; 64]);
        let mut bytes = begins.to_vec();
        bytes.extend(journal.entry(&whole).expect("memory"));
        for told in &told {
            bytes.extend(journal.entry(told.as_bytes()).expect("memory"));
        }
        world.borrow_mut().drawer.put("1.journal", &bytes);
        let found = recovered(&world).expect("a work");
        let end = if deeds == told.len() { End::Whole } else { End::Broken };
        assert_eq!((found.deeds, found.end), (deeds, end));
    }
    // A later one without its beginning does not count, nor a file of another name.
    let mut drawer = world.borrow().drawer.clone();
    for name in ["2.journal", "03.journal", "x.journal", "4", "-5.journal"] {
        drawer.put(name, b"mutos journal 1\n");
    }
    world.borrow_mut().drawer = drawer;
    assert_eq!(recovered(&world).map(|found| found.deeds), Some(3));
}
