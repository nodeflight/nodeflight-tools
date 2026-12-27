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

//! Watch of the file system of the host.
//!
//! The operating system reports events on a thread of `notify`, which hands
//! them to the thread of this module. That thread alone holds the state. After
//! the events have settled, it looks at the file system again, brings the
//! watches in line with it, and only then gives the change. An entry that is
//! created before its directory is watched is therefore covered by the change,
//! and any later one gives an event.

use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use notify::{EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};

use crate::burst::{Burst, Extent};
use crate::index::{Index, Role};
use crate::{Cause, Change, Problem, Status, Target, Watch, add};

/// Longest time that a drop waits for the thread of `notify`.
const STOP_LIMIT: Duration = Duration::from_secs(1);

/// [`Watch`] of the file system of the host.
///
/// A change follows [`QUIET`](crate::QUIET) after the last event of a save or a
/// checkout, at the latest [`LIMIT`](crate::LIMIT) after the first one. Reading
/// a file gives no change.
///
/// Failures never reach the caller as errors: the program goes on without some
/// or all changes, and [`status`](Watch::status) has the reasons. Directories
/// that refuse a watch are tried again with the next change of a target or of
/// the set of targets.
///
/// A drop ends the threads and waits for them.
#[derive(Debug)]
pub struct DiskWatcher(State);

#[derive(Debug)]
enum State {
    Off(Problem),
    Running(Connection),
}

impl DiskWatcher {
    /// Starts to watch, without targets.
    ///
    /// `wake` runs on another thread whenever there is something to poll or the
    /// status changes. It must not wait for the thread that owns the watcher,
    /// because a drop waits for `wake` to return.
    pub fn new(wake: impl Fn() + Send + 'static) -> Self {
        Self(match Connection::open(wake) {
            Ok(connection) => State::Running(connection),
            Err(cause) => State::Off(Problem::Start(cause)),
        })
    }
}

impl Watch for DiskWatcher {
    fn set_targets(&mut self, targets: BTreeSet<Target>) {
        if let State::Running(connection) = &self.0 {
            connection.send(Message::Targets(targets));
        }
    }

    fn poll(&mut self) -> Option<Change> {
        match &self.0 {
            State::Off(_) => None,
            State::Running(connection) => lock(&connection.output).change.take(),
        }
    }

    fn status(&self) -> Status {
        match &self.0 {
            State::Off(problem) => Status::Off(problem.clone()),
            State::Running(connection) => {
                let problems = lock(&connection.output).problems.clone();
                if problems.is_empty() {
                    Status::Watching
                } else {
                    Status::Partial(problems)
                }
            }
        }
    }
}

/// What the thread leaves for the program.
#[derive(Debug, Default)]
struct Output {
    change: Option<Change>,
    problems: Vec<Problem>,
}

/// Locks the output. Each write leaves it valid, so a panic elsewhere does not
/// matter.
fn lock(output: &Mutex<Output>) -> MutexGuard<'_, Output> {
    output.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug)]
enum Message {
    Targets(BTreeSet<Target>),
    Event(notify::Result<notify::Event>),
    Stop,
}

/// Program's end of the thread.
#[derive(Debug)]
struct Connection {
    messages: Sender<Message>,
    output: Arc<Mutex<Output>>,
    /// `None` only during the drop, which consumes the handle.
    thread: Option<JoinHandle<()>>,
}

impl Connection {
    fn open(wake: impl Fn() + Send + 'static) -> Result<Self, Cause> {
        let (messages, inbox) = mpsc::channel();
        let system = System::new(messages.clone())?;
        let output = Arc::new(Mutex::new(Output::default()));
        let shared = Arc::clone(&output);
        let run = move || {
            let mut worker = Worker::new(system);
            worker.run(&inbox, |change, problems| {
                let mut output = lock(&shared);
                let news = change.is_some() || output.problems != problems;
                output.problems = problems;
                if let Some(change) = change {
                    add(&mut output.change, change);
                }
                drop(output);
                if news {
                    wake();
                }
            });
            worker.backend.close();
        };
        let thread = thread::Builder::new().name("nf-watch".to_owned());
        let thread = thread.spawn(run).map_err(cause_of)?;
        Ok(Self {
            messages,
            output,
            thread: Some(thread),
        })
    }

    fn send(&self, message: Message) {
        // Without the thread there is nobody to tell.
        let _ = self.messages.send(message);
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.send(Message::Stop);
        if let Some(thread) = self.thread.take() {
            // The panic hook has reported a panic of the thread.
            let _ = thread.join();
        }
    }
}

/// Reason why a directory is not watched.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Refusal {
    /// The directory is gone since the look at the file system. The directory
    /// that contained it reports when it is back.
    Missing,
    Cause(Cause),
}

/// Watches of single directories.
trait Backend {
    /// Reports changes of the entries directly in a directory.
    fn watch(&mut self, directory: &Path) -> Result<(), Refusal>;

    /// Ends a watch. The directory can be gone.
    fn unwatch(&mut self, directory: &Path);
}

/// Watches of the operating system.
struct System {
    watcher: RecommendedWatcher,
    /// Disconnected when the thread of `notify` drops its [`Handler`].
    end: Receiver<Infallible>,
}

/// Receiver of the events, owned by the thread of `notify`.
struct Handler {
    messages: Sender<Message>,
    _end: Sender<Infallible>,
}

impl notify::EventHandler for Handler {
    fn handle_event(&mut self, event: notify::Result<notify::Event>) {
        // The receiver is gone during a drop only.
        let _ = self.messages.send(Message::Event(event));
    }
}

impl System {
    fn new(messages: Sender<Message>) -> Result<Self, Cause> {
        let (sender, end) = mpsc::channel();
        let handler = Handler {
            messages,
            _end: sender,
        };
        // Without access events: a program that reads a file after a change
        // would cause the next one.
        let config = notify::Config::default().with_event_kinds(EventKindMask::CORE);
        let watcher = RecommendedWatcher::new(handler, config);
        let watcher = watcher.map_err(|error| cause_of_watch(error.kind))?;
        Ok(Self { watcher, end })
    }

    /// Ends the thread of `notify`, whose drop does not wait for it.
    fn close(self) {
        drop(self.watcher);
        let _ = self.end.recv_timeout(STOP_LIMIT);
    }
}

impl Backend for System {
    fn watch(&mut self, directory: &Path) -> Result<(), Refusal> {
        let result = self.watcher.watch(directory, RecursiveMode::NonRecursive);
        result.map_err(|error| match error.kind {
            notify::ErrorKind::PathNotFound => Refusal::Missing,
            kind => Refusal::Cause(cause_of_watch(kind)),
        })
    }

    fn unwatch(&mut self, directory: &Path) {
        // The watch of a removed directory has ended already.
        let _ = self.watcher.unwatch(directory);
    }
}

fn cause_of(error: io::Error) -> Cause {
    match error.kind() {
        io::ErrorKind::PermissionDenied => Cause::PermissionDenied,
        _ => Cause::System(error.to_string()),
    }
}

fn cause_of_watch(kind: notify::ErrorKind) -> Cause {
    match kind {
        notify::ErrorKind::MaxFilesWatch => Cause::WatchLimit,
        notify::ErrorKind::Io(error) => cause_of(error),
        kind => Cause::System(notify::Error::new(kind).to_string()),
    }
}

/// State of the thread.
struct Worker<B> {
    backend: B,
    targets: BTreeSet<Target>,
    index: Index,
    watched: BTreeSet<PathBuf>,
    refused: BTreeMap<PathBuf, Refusal>,
    burst: Option<Burst>,
}

impl<B: Backend> Worker<B> {
    fn new(backend: B) -> Self {
        Self {
            backend,
            targets: BTreeSet::new(),
            index: Index::default(),
            watched: BTreeSet::new(),
            refused: BTreeMap::new(),
            burst: None,
        }
    }

    /// Handles messages until [`Message::Stop`]. After each burst, `report`
    /// gets the change and the present problems.
    fn run(
        &mut self,
        inbox: &Receiver<Message>,
        mut report: impl FnMut(Option<Change>, Vec<Problem>),
    ) {
        loop {
            let message = match &self.burst {
                None => inbox.recv().map_err(RecvTimeoutError::from),
                Some(burst) => {
                    inbox.recv_timeout(burst.due().saturating_duration_since(Instant::now()))
                }
            };
            let message = match message {
                Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(message) => Some(message),
                Err(RecvTimeoutError::Timeout) => None,
            };
            if let Some(extent) = self.step(message, Instant::now()) {
                let change = self.settle(extent);
                report(change, self.problems());
            }
        }
    }

    /// Handles a message, if there is one, and returns the extent of the burst
    /// that is due. A queue that never empties does not delay it.
    fn step(&mut self, message: Option<Message>, now: Instant) -> Option<Extent> {
        match message {
            Some(Message::Targets(targets)) => self.set_targets(targets, now),
            Some(Message::Event(event)) => self.receive(event, now),
            Some(Message::Stop) | None => {}
        }
        let due = self.burst.take_if(|burst| burst.due() <= now);
        due.map(Burst::into_extent)
    }

    fn set_targets(&mut self, targets: BTreeSet<Target>, now: Instant) {
        if targets == self.targets {
            return;
        }
        let added = targets.difference(&self.targets);
        let affected = added.map(|target| target.path().clone()).collect();
        self.targets = targets;
        let touched = BTreeSet::new();
        self.note(Extent::Paths { affected, touched }, now);
    }

    fn receive(&mut self, event: notify::Result<notify::Event>, now: Instant) {
        let paths = match event {
            Ok(event) if !event.need_rescan() && !event.paths.is_empty() => event.paths,
            _ => return self.note(Extent::All, now),
        };
        let mut affected = BTreeSet::new();
        let mut touched = BTreeSet::new();
        for path in paths {
            let targets = self.index.affected(&path);
            if !targets.is_empty() {
                affected.extend(targets);
                touched.insert(path);
            }
        }
        if !touched.is_empty() {
            self.note(Extent::Paths { affected, touched }, now);
        }
    }

    fn note(&mut self, extent: Extent, now: Instant) {
        match &mut self.burst {
            Some(burst) => burst.extend(extent, now),
            None => self.burst = Some(Burst::new(extent, now)),
        }
    }

    /// Brings the watches in line with the file system and returns the change.
    fn settle(&mut self, extent: Extent) -> Option<Change> {
        let change = match extent {
            Extent::All => {
                self.unwatch(|_| true);
                Some(Change::All)
            }
            Extent::Paths { affected, touched } => {
                // The directory at such a path can be another one than before,
                // with the watch still on the old one.
                self.unwatch(|directory| directory.ancestors().any(|path| touched.contains(path)));
                (!affected.is_empty()).then_some(Change::Paths(affected))
            }
        };
        self.watch();
        change
    }

    fn unwatch(&mut self, stale: impl Fn(&Path) -> bool) {
        for directory in self.watched.extract_if(.., |directory| stale(directory)) {
            self.backend.unwatch(&directory);
        }
    }

    /// Watches the directories that the targets lead through at present.
    fn watch(&mut self) {
        self.refused.clear();
        // The look at the file system is repeated once every directory in it is
        // watched: what changes after it gives an event.
        loop {
            self.index = Index::new(&self.targets);
            let directories = self.index.directories();
            let missing = directories.filter(|directory| {
                !self.watched.contains(*directory) && !self.refused.contains_key(*directory)
            });
            let missing: Vec<PathBuf> = missing.cloned().collect();
            if missing.is_empty() {
                break;
            }
            for directory in missing {
                match self.backend.watch(&directory) {
                    Ok(()) => drop(self.watched.insert(directory)),
                    Err(refusal) => drop(self.refused.insert(directory, refusal)),
                }
            }
        }
        let index = std::mem::take(&mut self.index);
        self.unwatch(|directory| index.role(directory).is_none());
        self.index = index;
    }

    fn problems(&self) -> Vec<Problem> {
        let refused = self.refused.iter();
        let problems = refused.filter_map(|(directory, refusal)| {
            let cause = match (refusal, self.index.role(directory)?) {
                (Refusal::Missing, _) => return None,
                // Common for directories above those of the user, such as
                // `/home`. No change of a file goes unnoticed.
                (Refusal::Cause(Cause::PermissionDenied), Role::Passage) => return None,
                (Refusal::Cause(cause), _) => cause.clone(),
            };
            Some(Problem::Directory(directory.clone(), cause))
        });
        problems.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Backend, Message, Refusal, Worker};
    use crate::burst::{LIMIT, QUIET};
    use crate::{Cause, Change, Problem, Target};
    use notify::event::{CreateKind, Event, EventKind, Flag};
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};
    use tempfile::TempDir;

    /// Records watches, and refuses those of some directories.
    #[derive(Default)]
    struct Fake {
        watched: BTreeSet<PathBuf>,
        refusals: BTreeMap<PathBuf, Refusal>,
        /// Directories that another program creates right after the watch of
        /// their parent.
        late: BTreeSet<PathBuf>,
        /// Watches since the start, including repeated ones.
        count: usize,
    }

    impl Backend for Fake {
        fn watch(&mut self, directory: &Path) -> Result<(), Refusal> {
            if let Some(refusal) = self.refusals.get(directory) {
                return Err(refusal.clone());
            }
            self.count += 1;
            assert!(self.watched.insert(directory.to_owned()), "watched twice");
            for late in &self.late {
                if late.parent() == Some(directory) {
                    fs::create_dir(late).expect("directory is writable");
                }
            }
            Ok(())
        }

        fn unwatch(&mut self, directory: &Path) {
            assert!(self.watched.remove(directory), "not watched");
        }
    }

    struct Bench {
        _directory: TempDir,
        root: PathBuf,
        worker: Worker<Fake>,
    }

    impl Bench {
        /// Watches `lib/a.nflib` in an existing directory.
        fn new(refusals: &[(&str, Refusal)]) -> Self {
            let directory = tempfile::tempdir().expect("directory is writable");
            let root = directory.path().canonicalize().expect("path exists");
            fs::create_dir(root.join("lib")).expect("directory is writable");
            let refusals = refusals.iter();
            let refusals = refusals.map(|(path, refusal)| (root.join(path), refusal.clone()));
            let backend = Fake {
                refusals: refusals.collect(),
                ..Fake::default()
            };
            let mut bench = Self {
                _directory: directory,
                worker: Worker::new(backend),
                root,
            };
            let targets = [Target::File(bench.root.join("lib/a.nflib"))];
            bench.worker.set_targets(targets.into(), Instant::now());
            assert_eq!(bench.settle(), Some(bench.change("lib/a.nflib")));
            bench
        }

        fn change(&self, path: &str) -> Change {
            Change::Paths([self.root.join(path)].into())
        }

        fn settle(&mut self) -> Option<Change> {
            let burst = self.worker.burst.take().expect("events are noted");
            self.worker.settle(burst.into_extent())
        }

        fn receive(&mut self, path: &str) {
            let event = Event::new(EventKind::Create(CreateKind::Any));
            let event = event.add_path(self.root.join(path));
            self.worker.receive(Ok(event), Instant::now());
        }

        fn problems(&self) -> Vec<String> {
            let problems = self.worker.problems();
            problems.iter().map(Problem::to_string).collect()
        }
    }

    #[test]
    fn lost_events_change_everything_and_renew_every_watch() {
        let rescan = Event::new(EventKind::Other).set_flag(Flag::Rescan);
        let failure = notify::Error::generic("read failed");
        for event in [Ok(rescan), Err(failure)] {
            let mut bench = Bench::new(&[]);
            let watches = bench.worker.backend.count;
            assert_eq!(bench.worker.backend.watched.len(), watches);
            bench.worker.receive(event, Instant::now());
            assert_eq!(bench.settle(), Some(Change::All));
            assert_eq!(bench.worker.backend.count, 2 * watches);
        }
    }

    #[test]
    fn an_event_renews_the_watches_below_it_only() {
        let mut bench = Bench::new(&[]);
        let watches = bench.worker.backend.count;
        bench.receive("lib/a.nflib");
        assert_eq!(bench.settle(), Some(bench.change("lib/a.nflib")));
        assert_eq!(bench.worker.backend.count, watches);
        bench.receive("lib");
        assert_eq!(bench.settle(), Some(bench.change("lib/a.nflib")));
        assert_eq!(bench.worker.backend.count, watches + 1);
        bench.receive("lib/b.nflib");
        assert!(bench.worker.burst.is_none());
    }

    #[test]
    fn a_directory_created_during_the_start_is_watched() {
        let mut bench = Bench::new(&[]);
        let present = bench.root.join("lib/one");
        fs::create_dir(&present).expect("directory is writable");
        let late = present.join("two");
        bench.worker.backend.late = [late.clone()].into();
        let targets = [Target::File(late.join("a.nflib"))];
        bench.worker.set_targets(targets.into(), Instant::now());
        bench.settle();
        assert!(bench.worker.backend.watched.contains(&late));
    }

    #[test]
    fn present_targets_have_no_effect_and_removed_ones_give_no_change() {
        let mut bench = Bench::new(&[]);
        let targets = bench.worker.targets.clone();
        bench.worker.set_targets(targets, Instant::now());
        assert!(bench.worker.burst.is_none());
        bench.worker.set_targets(BTreeSet::new(), Instant::now());
        assert_eq!(bench.settle(), None);
        assert_eq!(bench.worker.backend.watched, BTreeSet::new());
    }

    #[test]
    fn a_refused_watch_is_a_problem_until_it_succeeds() {
        let limit = Refusal::Cause(Cause::WatchLimit);
        let mut bench = Bench::new(&[("lib", limit)]);
        let path = bench.root.join("lib");
        let problem = format!(
            "[watch error]: Cannot watch directory {}: limit of watches reached",
            path.display()
        );
        assert_eq!(bench.problems(), [problem]);
        bench.worker.backend.refusals.clear();
        bench.receive("lib");
        assert_eq!(bench.settle(), Some(bench.change("lib/a.nflib")));
        assert_eq!(bench.problems(), [""; 0]);
        assert!(bench.worker.backend.watched.contains(&path));
    }

    #[test]
    fn an_unreadable_directory_is_a_problem_where_it_holds_a_target() {
        let denied = Refusal::Cause(Cause::PermissionDenied);
        let bench = Bench::new(&[("", denied.clone())]);
        assert_eq!(bench.problems(), [""; 0]);
        let bench = Bench::new(&[("lib", denied)]);
        assert_eq!(bench.problems().len(), 1);
        let bench = Bench::new(&[("lib", Refusal::Missing)]);
        assert_eq!(bench.problems(), [""; 0]);
    }

    #[test]
    fn a_queue_that_never_empties_does_not_delay_the_change() {
        let mut bench = Bench::new(&[]);
        let path = bench.root.join("lib/a.nflib");
        let start = Instant::now();
        let mut step = |after| {
            let event = Event::new(EventKind::Create(CreateKind::Any));
            let message = Message::Event(Ok(event.add_path(path.clone())));
            bench.worker.step(Some(message), start + after)
        };
        let mut after = Duration::ZERO;
        while after < LIMIT {
            assert_eq!(step(after), None);
            after += QUIET / 2;
        }
        assert!(step(after).is_some());
    }
}
