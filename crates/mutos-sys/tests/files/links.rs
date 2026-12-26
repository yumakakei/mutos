// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! What a folder can hold under Linux and macOS to lead a reader elsewhere, or to make it wait.

use std::fs;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::os::unix::net::UnixListener;
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::time::Duration;

use mutos_sys::files::{Directory, Failed};

use super::{folder, names};

/// A folder with links to what lies outside, and to what lies within.
fn linked(name: &str) -> (std::path::PathBuf, Directory) {
    let (path, project) = folder(name);
    let own = path.join("project");
    fs::write(path.join("secret.txt"), b"secret").expect("a file");
    fs::create_dir(path.join("other")).expect("a directory");
    fs::write(path.join("other/secret.txt"), b"secret").expect("a file");
    fs::create_dir(own.join("states")).expect("a directory");
    fs::write(own.join("graph.txt"), b"graph").expect("a file");
    fs::write(own.join("states/one"), b"one").expect("a file");
    for (to, from) in [
        ("../secret.txt", "up.txt"),
        ("graph.txt", "within.txt"),
        ("nowhere", "nowhere.txt"),
        ("up.txt", "twice.txt"),
        ("round.txt", "round.txt"),
        ("../other", "media"),
        ("states", "canvas"),
        ("../../secret.txt", "states/two"),
        ("/proc/self/environ", "environment"),
    ] {
        symlink(to, own.join(from)).expect("a link");
    }
    symlink(path.join("secret.txt"), own.join("absolute.txt")).expect("a link");
    (path, project)
}

const FILES: [&str; 8] = [
    "up.txt",
    "within.txt",
    "nowhere.txt",
    "twice.txt",
    "round.txt",
    "states/two",
    "environment",
    "absolute.txt",
];
const DIRECTORIES: [&str; 2] = ["media", "canvas"];

/// All that lies outside, which nothing may have changed.
fn is_untouched(path: &Path) -> bool {
    let within = |directory: &str| fs::read_dir(path.join(directory)).expect("a directory").count();
    let holds = |file: &str| fs::read(path.join(file)).is_ok_and(|bytes| bytes == b"secret");
    holds("secret.txt") && holds("other/secret.txt") && (within(""), within("other")) == (3, 1)
}

#[test]
fn no_link_is_followed() {
    let (path, project) = linked("links");
    for file in FILES {
        assert!(matches!(project.read(file), Err(Failed::Link)), "{file}");
        assert!(matches!(project.has(file), Err(Failed::Link)), "{file}");
        assert!(matches!(project.names(file), Err(Failed::Link)), "{file}");
    }
    for directory in DIRECTORIES {
        for within in ["secret.txt", "one", "nothing"] {
            let own = format!("{directory}/{within}");
            assert!(matches!(project.read(&own), Err(Failed::Link)), "{own}");
            assert!(matches!(project.has(&own), Err(Failed::Link)), "{own}");
            assert!(matches!(project.write(&own, b"mine"), Err(Failed::Link)), "{own}");
            assert!(matches!(project.remove(&own), Err(Failed::Link)), "{own}");
            assert!(
                matches!(project.rename(&own, &format!("{directory}/b")), Err(Failed::Link)),
                "{own}"
            );
        }
        assert!(matches!(project.names(directory), Err(Failed::Link)), "{directory}");
        assert!(matches!(project.settle(directory), Err(Failed::Link)), "{directory}");
        assert!(matches!(project.make(directory), Err(Failed::Link)), "{directory}");
        assert!(
            matches!(project.make(&format!("{directory}/new")), Err(Failed::Link)),
            "{directory}"
        );
    }
    // Nor does one count as a file of the project.
    assert_eq!(names(&project, ""), ["graph.txt"]);
    assert_eq!(names(&project, "states"), ["one"]);
    assert_eq!(project.directories("").expect("names"), ["states"]);
    assert!(is_untouched(&path));
}

#[test]
fn a_link_is_replaced_and_not_what_it_leads_to() {
    for (which, file) in FILES.into_iter().enumerate() {
        let (path, project) = linked(&format!("replaced-{which}"));
        let own = path.join("project").join(file);
        let is_link = || fs::symlink_metadata(&own).is_ok_and(|found| found.is_symlink());
        project.write(file, b"mine").expect("a file in the place of the link");
        assert_eq!(
            (is_link(), project.read(file).expect("a file")),
            (false, Some(b"mine".to_vec()))
        );
        assert!(is_untouched(&path), "{file}");

        let (path, project) = linked(&format!("replaced-{which}"));
        let new = format!("{file}-new");
        project.write(&new, b"mine").expect("a file beside the link");
        project.rename(&new, file).expect("the place of the link");
        assert_eq!(
            (is_link(), project.read(file).expect("a file")),
            (false, Some(b"mine".to_vec()))
        );
        assert!(is_untouched(&path), "{file}");

        let (path, project) = linked(&format!("replaced-{which}"));
        project.remove(file).expect("the link alone");
        assert!(!is_link() && !project.has(file).expect("nothing"));
        assert!(is_untouched(&path), "{file}");
    }
}

/// The folder itself is where the user says, and may lie behind a link.
#[test]
fn the_folder_may_be_a_link() {
    let (path, _) = linked("chosen");
    symlink("project", path.join("shortcut")).expect("a link");
    let project = Directory::open(&path.join("shortcut"), 100).expect("a directory");
    assert_eq!(project.read("graph.txt").expect("a file"), Some(b"graph".to_vec()));
    assert!(matches!(project.read("up.txt"), Err(Failed::Link)));
}

/// A file that has another name elsewhere keeps what it holds there.
#[test]
fn another_name_of_a_file_keeps_what_it_holds() {
    let (path, project) = linked("names-of-one");
    fs::hard_link(path.join("secret.txt"), path.join("project/graph.txt.mutos-new")).expect("another name");
    project.write("graph.txt.mutos-new", b"mine").expect("a file");
    project.rename("graph.txt.mutos-new", "graph.txt").expect("its place");
    assert_eq!(project.read("graph.txt").expect("a file"), Some(b"mine".to_vec()));
    assert!(is_untouched(&path));
}

/// Does something elsewhere, and fails where it does not come back.
fn soon<T: Send + 'static>(act: impl FnOnce() -> T + Send + 'static) -> T {
    let (tell, told) = channel();
    std::thread::spawn(move || _ = tell.send(act()));
    told.recv_timeout(Duration::from_secs(10))
        .expect("no one waits for what stands there")
}

#[test]
fn nothing_makes_anyone_wait() {
    let (path, project) = folder("pipes");
    let own = path.join("project");
    let made = Command::new("mkfifo")
        .arg(own.join("graph.txt"))
        .arg(own.join("timelines"))
        .status();
    assert!(made.expect("mkfifo").success());
    // The path of a socket has about a hundred bytes, so that a short one leads to it.
    let short = std::env::temp_dir().join(format!("mutos-{}", std::process::id()));
    symlink(&own, &short).expect("a link");
    let listener = UnixListener::bind(short.join("canvas.txt"));
    fs::remove_file(short).expect("the link");
    let _listener = listener.expect("a socket");
    soon(move || {
        for file in ["graph.txt", "canvas.txt", "timelines"] {
            assert!(matches!(project.read(file), Err(Failed::Kind)), "{file}");
            assert!(matches!(project.has(file), Err(Failed::Kind)), "{file}");
        }
        assert!(matches!(project.make("timelines/1"), Err(Failed::Kind)));
        assert!(matches!(project.read("timelines/1"), Err(Failed::Kind)));
        assert!(matches!(project.settle("timelines"), Err(Failed::Kind)));
        assert!(matches!(project.names("timelines"), Err(Failed::Kind)));
        assert_eq!(names(&project, ""), [""; 0]);
        project
            .write("graph.txt", b"mine")
            .expect("a file in the place of the pipe");
        assert_eq!(project.read("graph.txt").expect("a file"), Some(b"mine".to_vec()));
        assert_eq!(names(&project, ""), ["graph.txt"]);
    });
}

/// Does something over and over in another thread, while this one does something else so many times.
fn meanwhile(mut other: impl FnMut() + Send, times: usize, mut act: impl FnMut()) {
    let is_over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !is_over.load(Ordering::Relaxed) {
                other();
            }
        });
        // The other one ends too where this one fails.
        let done = std::panic::catch_unwind(AssertUnwindSafe(|| (0..times).for_each(|_| act())));
        is_over.store(true, Ordering::Relaxed);
        done.unwrap_or_else(|failed| std::panic::resume_unwind(failed));
    });
}

/// Someone puts another name of a file outside into the place of one that has just been taken away to be written anew.
#[test]
fn no_one_is_fast_enough_to_have_another_file_written() {
    let (path, project) = linked("faster");
    let (secret, own) = (path.join("secret.txt"), path.join("project/graph.txt"));
    let mut written = 0;
    let put = || _ = fs::hard_link(&secret, &own);
    // On macOS each write waits until the disk has emptied its own memory.
    let times = if cfg!(target_os = "macos") { 200 } else { 3000 };
    meanwhile(put, times, || {
        written += usize::from(project.write("graph.txt", b"mine").is_ok());
        assert_eq!(fs::read(&secret).expect("a file"), b"secret");
    });
    assert!(written > 0 && is_untouched(&path));
}

/// Someone exchanges a directory for a link to one outside, and back, while a file in it is read.
#[test]
fn no_one_is_fast_enough_to_have_another_file_read() {
    let (path, project) = folder("exchanged");
    let own = path.join("project");
    fs::create_dir_all(path.join("other")).expect("a directory");
    fs::write(path.join("other/graph.txt"), b"secret").expect("a file");
    fs::create_dir(own.join("real")).expect("a directory");
    fs::write(own.join("real/graph.txt"), b"mine").expect("a file");
    symlink("../other", own.join("link")).expect("a link");
    let exchange = || {
        for name in ["real", "link"] {
            fs::rename(own.join(name), own.join("media")).expect("the place");
            std::thread::yield_now();
            fs::rename(own.join("media"), own.join(name)).expect("its own name");
        }
    };
    let (mut found, mut linked) = (0, 0);
    meanwhile(exchange, 30_000, || match project.read("media/graph.txt") {
        Ok(Some(bytes)) => {
            assert_eq!(bytes, b"mine");
            found += 1;
        }
        Err(Failed::Link) => linked += 1,
        Ok(None) => {}
        failed => panic!("{failed:?}"),
    });
    println!("{found} read, {linked} links");
    assert!(found > 0 && linked > 0, "{found} read, {linked} links");
}

/// A file of which its length tells nothing is read no further than is allowed, and one that is as large as no memory is not
/// asked for.
#[test]
fn no_length_is_trusted() {
    let (path, project) = folder("lengths");
    let huge = fs::File::create(path.join("project/huge")).expect("a file");
    huge.set_len(1 << 42).expect("a file with nothing in it");
    assert!(matches!(project.read("huge"), Err(Failed::Large)));
    // Linux makes these up while they are read, and tells of 0 bytes.
    let own = Path::new("/proc/self");
    if own.join("status").exists() {
        let [small, large] = [100, 1 << 20].map(|limit| Directory::open(own, limit).expect("a directory"));
        assert!(matches!(small.read("status"), Err(Failed::Large)));
        assert!(
            large
                .read("status")
                .expect("a file")
                .is_some_and(|bytes| bytes.len() > 100)
        );
    }
}

/// What MUTOS keeps for itself, no one else can open.
#[test]
fn a_directory_of_its_own_is_for_this_user_alone() {
    let (path, _) = folder("private-rights");
    let own = path.join("state/mutos");
    let rights = |path: &Path| fs::metadata(path).expect("a directory").mode() & 0o7777;
    Directory::private(&own, 100).expect("a directory");
    assert_eq!([rights(&own), rights(&path.join("state"))], [0o700; 2]);
    // One that others could open is shut, though not what it lies in, which may be there for something else as well.
    for path in [&own, &path.join("state")] {
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("rights");
    }
    Directory::private(&own, 100).expect("a directory");
    assert_eq!([rights(&own), rights(&path.join("state"))], [0o700, 0o755]);
    // The user may have put it elsewhere by a link.
    symlink(&own, path.join("link")).expect("a link");
    Directory::private(&path.join("link"), 100).expect("a directory");
    // The system's own directories belong to the administrator, and on macOS they lie on a volume that no one writes to. As the
    // administrator, this does not try to have them.
    if fs::metadata(&own).expect("a directory").uid() != 0 {
        let found = Directory::private(Path::new("/usr"), 100);
        assert!(matches!(found, Err(Failed::System(_))), "{found:?}");
    }
}

#[test]
fn no_link_is_taken_for_a_lock_or_a_file_that_grows() {
    let (path, own) = linked("links-and-locks");
    for file in FILES {
        assert!(matches!(own.lock(file), Err(Failed::Link)), "{file}");
        assert!(matches!(own.settling(file), Err(Failed::Link)), "{file}");
    }
    for directory in DIRECTORIES {
        for name in ["one", "lock"] {
            let path = format!("{directory}/{name}");
            assert!(matches!(own.lock(&path), Err(Failed::Link)), "{path}");
            assert!(matches!(own.settling(&path), Err(Failed::Link)), "{path}");
            assert!(matches!(own.grow(&path, 0), Err(Failed::Link)), "{path}");
        }
        assert!(matches!(own.directory(directory), Err(Failed::Link)), "{directory}");
        own.remove_directory(directory).expect_err("a link");
    }
    // A file that begins anew takes the place of a link.
    let mut file = own.grow("up.txt", 0).expect("a file");
    file.add(b"one").expect("room");
    assert_eq!(own.read("up.txt").expect("a file"), Some(b"one".to_vec()));
    assert!(is_untouched(&path));
}
