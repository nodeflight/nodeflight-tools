// NodeFlight - platform for embedded control systems
// Copyright (C) Max Sikström
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! Changes of a real directory, as the operating system reports them.
//!
//! No test waits for the absence of a change. Events keep their order, so a
//! test that expects none changes another target afterwards, waits for that
//! one, and looks at everything given until then.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use nf_watch::{Change, DiskWatcher, QUIET, Status, Target, Watch};
use tempfile::TempDir;

/// Longest wait for a change, for a machine under heavy load.
const PATIENCE: Duration = Duration::from_secs(60);

/// Target that is changed after what a test looks at.
const LAST: &str = "last.nfproj";

struct Bench {
    directory: TempDir,
    watcher: DiskWatcher,
    wakes: Receiver<()>,
}

impl Bench {
    fn new() -> Self {
        let (sender, wakes) = mpsc::channel();
        let wake = move || {
            let _ = sender.send(());
        };
        Self {
            directory: tempfile::tempdir().expect("directory is writable"),
            watcher: DiskWatcher::new(wake),
            wakes,
        }
    }

    /// Watches files, beside [`LAST`], and waits until the watch is active.
    fn with_files(paths: &[&str]) -> Self {
        let mut bench = Self::new();
        bench.write(LAST, "");
        for path in paths {
            bench.write(path, "old");
        }
        bench.set_files(paths);
        bench
    }

    fn path(&self, path: &str) -> PathBuf {
        self.directory.path().join(path)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.path(path);
        let parent = path.parent().expect("path has a parent");
        fs::create_dir_all(parent).expect("directory is writable");
        fs::write(path, text).expect("directory is writable");
    }

    fn set_files(&mut self, paths: &[&str]) {
        let files = paths.iter().chain([&LAST]);
        let files = files.map(|path| Target::File(self.path(path)));
        self.set_targets(files.collect());
    }

    /// Sets targets with at least one new one and waits for its change.
    fn set_targets(&mut self, targets: BTreeSet<Target>) {
        self.watcher.set_targets(targets);
        self.next();
        assert_eq!(self.watcher.status(), Status::Watching);
    }

    /// Waits for the next change.
    fn next(&mut self) -> BTreeSet<PathBuf> {
        let deadline = Instant::now() + PATIENCE;
        loop {
            match self.watcher.poll() {
                Some(Change::Paths(paths)) => return self.relative(paths),
                Some(Change::All) => panic!("events are lost"),
                None => {}
            }
            let left = deadline.saturating_duration_since(Instant::now());
            self.wakes.recv_timeout(left).expect("a change arrives");
        }
    }

    fn relative(&self, paths: BTreeSet<PathBuf>) -> BTreeSet<PathBuf> {
        let root = self.directory.path();
        let paths = paths.into_iter();
        let relative = |path: PathBuf| path.strip_prefix(root).map(Path::to_owned);
        paths
            .map(|path| relative(path).expect("path is a target"))
            .collect()
    }

    /// Waits until a change names `path`, and returns every path until then.
    fn until(&mut self, path: &str) -> BTreeSet<PathBuf> {
        let mut paths = self.next();
        while !paths.contains(Path::new(path)) {
            paths.extend(self.next());
        }
        paths
    }

    /// Returns every path that is given for the events so far, without
    /// [`LAST`].
    fn rest(&mut self) -> BTreeSet<PathBuf> {
        self.write(LAST, "new");
        let mut paths = self.until(LAST);
        paths.remove(Path::new(LAST));
        paths
    }
}

fn set(paths: &[&str]) -> BTreeSet<PathBuf> {
    paths.iter().map(PathBuf::from).collect()
}

#[test]
fn a_write_in_place_is_a_change() {
    let mut bench = Bench::with_files(&["a.nfgraph", "b.nfgraph"]);
    bench.write("a.nfgraph", "new");
    assert_eq!(bench.rest(), set(&["a.nfgraph"]));
}

#[test]
fn each_save_by_rename_is_a_change() {
    let mut bench = Bench::with_files(&["a.nfgraph"]);
    for text in ["1", "2", "3"] {
        bench.write(".a.nfgraph.tmp", text);
        fs::rename(bench.path(".a.nfgraph.tmp"), bench.path("a.nfgraph"))
            .expect("directory is writable");
        assert_eq!(bench.until("a.nfgraph"), set(&["a.nfgraph"]));
    }
}

#[test]
fn removal_and_creation_are_changes() {
    let mut bench = Bench::with_files(&["a.nfgraph"]);
    fs::remove_file(bench.path("a.nfgraph")).expect("file exists");
    assert_eq!(bench.until("a.nfgraph"), set(&["a.nfgraph"]));
    bench.write("a.nfgraph", "new");
    assert_eq!(bench.until("a.nfgraph"), set(&["a.nfgraph"]));
}

#[test]
fn a_directory_can_be_missing_at_first() {
    let mut bench = Bench::with_files(&[]);
    bench.set_files(&["lib/wave/a.nflib"]);
    fs::create_dir(bench.path("lib")).expect("directory is writable");
    bench.until("lib/wave/a.nflib");
    bench.write("lib/wave/a.nflib", "new");
    bench.until("lib/wave/a.nflib");
    // Drops what is left of the events before.
    bench.rest();
    bench.write("lib/wave/a.nflib", "newer");
    bench.until("lib/wave/a.nflib");
}

#[test]
fn a_directory_can_be_removed_and_come_back() {
    let mut bench = Bench::with_files(&["lib/wave/a.nflib"]);
    for text in ["1", "2"] {
        fs::remove_dir_all(bench.path("lib")).expect("directory exists");
        bench.until("lib/wave/a.nflib");
        bench.write("lib/wave/a.nflib", text);
        bench.until("lib/wave/a.nflib");
        bench.rest();
        bench.write("lib/wave/a.nflib", "in place");
        bench.until("lib/wave/a.nflib");
        bench.rest();
    }
}

#[test]
fn a_directory_can_be_replaced_at_once() {
    let mut bench = Bench::with_files(&["deep/lib/wave/a.nflib"]);
    bench.write("other/wave/a.nflib", "other");
    fs::rename(bench.path("deep/lib"), bench.path("deep/former")).expect("directory exists");
    fs::rename(bench.path("other"), bench.path("deep/lib")).expect("directory exists");
    bench.until("deep/lib/wave/a.nflib");
    bench.rest();
    // The former directory no longer matters, the present one does.
    bench.write("deep/former/wave/a.nflib", "new");
    assert_eq!(bench.rest(), set(&[]));
    bench.write("deep/lib/wave/a.nflib", "new");
    bench.until("deep/lib/wave/a.nflib");
}

#[test]
fn a_file_outside_the_project_directory_is_watched() {
    let mut bench = Bench::with_files(&["project/main.nfproj", "lib/a.nflib"]);
    bench.set_files(&["project/../lib/a.nflib"]);
    bench.write("lib/a.nflib", "new");
    assert_eq!(bench.rest(), set(&["project/../lib/a.nflib"]));
}

#[test]
fn unrelated_files_give_no_change() {
    let mut bench = Bench::with_files(&["lib/a.nflib"]);
    bench.write("b.nfgraph", "new");
    bench.write("lib/b.nflib", "new");
    bench.write("lib/a.nflib.tmp", "new");
    bench.write("lib/deep/a.nflib", "new");
    bench.write("deep/a.nflib", "new");
    fs::remove_file(bench.path("lib/b.nflib")).expect("file exists");
    assert_eq!(bench.rest(), set(&[]));
}

#[test]
fn reading_gives_no_change() {
    let mut bench = Bench::with_files(&["lib/a.nflib"]);
    for _ in 0..10 {
        fs::read(bench.path("lib/a.nflib")).expect("file is readable");
        fs::read_dir(bench.path("lib"))
            .expect("directory is readable")
            .count();
    }
    assert_eq!(bench.rest(), set(&[]));
}

#[test]
fn a_directory_target_covers_new_files_of_its_extension() {
    let mut bench = Bench::with_files(&["lib/a.nflib"]);
    let directory = Target::Directory {
        path: bench.path("lib"),
        extension: "nfgraph".to_owned(),
    };
    let last = Target::File(bench.path(LAST));
    bench.set_targets([directory, last].into());
    bench.write("lib/a.nflib", "new");
    bench.write("lib/note.txt", "new");
    bench.write("lib/nfgraph", "new");
    bench.write("lib/deep/c.nfgraph", "new");
    assert_eq!(bench.rest(), set(&[]));
    bench.write("lib/b.nfgraph", "new");
    assert_eq!(bench.rest(), set(&["lib/b.nfgraph"]));
    fs::remove_file(bench.path("lib/b.nfgraph")).expect("file exists");
    assert_eq!(bench.rest(), set(&["lib/b.nfgraph"]));

    fs::remove_dir_all(bench.path("lib")).expect("directory exists");
    assert!(bench.until("lib").contains(Path::new("lib")));
    fs::create_dir(bench.path("lib")).expect("directory is writable");
    bench.until("lib");
    bench.rest();
    bench.write("lib/d.nfgraph", "new");
    assert_eq!(bench.rest(), set(&["lib/d.nfgraph"]));
}

#[test]
fn new_targets_replace_the_former_ones() {
    let mut bench = Bench::with_files(&["one/a.nfgraph", "two/b.nfgraph"]);
    // Without a wait: a set without a new target gives no change.
    let one = ["one/a.nfgraph", LAST].map(|path| Target::File(bench.path(path)));
    bench.watcher.set_targets(one.into());
    bench.set_files(&["two/b.nfgraph"]);
    bench.write("one/a.nfgraph", "new");
    assert_eq!(bench.rest(), set(&[]));
    bench.write("two/b.nfgraph", "new");
    assert_eq!(bench.rest(), set(&["two/b.nfgraph"]));
}

#[test]
fn a_new_target_counts_as_changed_once() {
    let mut bench = Bench::with_files(&["a.nfgraph"]);
    let targets = ["a.nfgraph", "b.nfgraph", LAST].map(|path| Target::File(bench.path(path)));
    let targets = BTreeSet::from(targets);
    bench.watcher.set_targets(targets.clone());
    assert_eq!(bench.next(), set(&["b.nfgraph"]));
    bench.watcher.set_targets(targets);
    assert_eq!(bench.rest(), set(&[]));
}

#[test]
fn many_changes_give_few_signals() {
    let names: Vec<String> = (0..50).map(|index| format!("{index}.nfgraph")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut bench = Bench::with_files(&names);
    while bench.wakes.try_recv().is_ok() {}
    let start = Instant::now();
    for round in 0..40 {
        for name in &names {
            bench.write(name, &round.to_string());
        }
    }
    bench.write(LAST, "new");
    let mut paths = BTreeSet::new();
    let mut signals = 0;
    while !paths.contains(Path::new(LAST)) {
        let wake = bench.wakes.recv_timeout(PATIENCE);
        wake.expect("a change arrives");
        signals += 1;
        if let Some(Change::Paths(more)) = bench.watcher.poll() {
            paths.extend(bench.relative(more));
        }
    }
    assert_eq!(paths.len(), names.len() + 1);
    // Each signal follows a quiet time, also when the machine is slow.
    let most = start.elapsed().as_millis() / QUIET.as_millis();
    assert!(
        signals <= most,
        "{signals} signals, expected at most {most}"
    );
}

#[test]
fn a_constant_stream_of_changes_gives_signals_meanwhile() {
    let mut bench = Bench::with_files(&["a.nfgraph"]);
    let stop = Arc::new(AtomicBool::new(false));
    let writer = thread::spawn({
        let (stop, path) = (Arc::clone(&stop), bench.path("a.nfgraph"));
        move || {
            let start = Instant::now();
            while !stop.load(Ordering::Relaxed) {
                assert!(start.elapsed() < PATIENCE, "no signal");
                fs::write(&path, "new").expect("directory is writable");
                thread::sleep(QUIET / 20);
            }
        }
    });
    bench.until("a.nfgraph");
    stop.store(true, Ordering::Relaxed);
    writer
        .join()
        .expect("a signal arrives while the writer runs");
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_and_its_destination_are_watched() {
    use std::os::unix::fs::symlink;

    let mut bench = Bench::with_files(&["one/a.nflib", "two/a.nflib"]);
    symlink("one", bench.path("lib")).expect("directory is writable");
    bench.set_files(&["lib/a.nflib"]);
    bench.write("one/a.nflib", "new");
    assert_eq!(bench.rest(), set(&["lib/a.nflib"]));

    symlink("two", bench.path("lib.tmp")).expect("directory is writable");
    fs::rename(bench.path("lib.tmp"), bench.path("lib")).expect("directory is writable");
    assert_eq!(bench.rest(), set(&["lib/a.nflib"]));
    bench.write("one/a.nflib", "newer");
    assert_eq!(bench.rest(), set(&[]));
    bench.write("two/a.nflib", "newer");
    assert_eq!(bench.rest(), set(&["lib/a.nflib"]));
}
