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

//! Tells a program when files of an open project may have changed on disk.
//!
//! A [`Watch`] takes a set of [`Target`]s and gives a [`Change`] when one of
//! them may differ. [`DiskWatcher`] watches the file system of the host.
//! [`ManualWatcher`] gives the changes that a test hands to it.
//!
//! ```no_run
//! use std::path::Path;
//! use nf_watch::{DiskWatcher, Status, Target, Watch};
//!
//! struct Editor {
//!     watcher: Box<dyn Watch>,
//! }
//!
//! impl Editor {
//!     // With egui: `let ctx = ctx.clone(); move || ctx.request_repaint()`.
//!     fn new(wake: impl Fn() + Send + 'static) -> Self {
//!         Self { watcher: Box::new(DiskWatcher::new(wake)) }
//!     }
//!
//!     // After the project is open, and when its set of files changes.
//!     fn watch(&mut self, project: &Path, files: &[&str], library: &str) {
//!         let files = files.iter().map(|file| Target::File(project.join(file)));
//!         let added = Target::Directory {
//!             path: project.join(library),
//!             extension: "nfgraph".to_owned(),
//!         };
//!         self.watcher.set_targets(files.chain([added]).collect());
//!     }
//!
//!     // Once per frame.
//!     fn poll(&mut self) {
//!         if self.watcher.poll().is_some() {
//!             // Compare with `Workspace::changed_in_storage`.
//!         }
//!         if let Status::Off(problem) = self.watcher.status() {
//!             println!("{problem}");
//!         }
//!     }
//! }
//! ```
//!
//! # Changes are hints
//!
//! A [`Change`] means "look again". The content of the files can be the same as
//! before: a save by the program itself gives a change like a save by another
//! program does. The caller compares the contents with those that it knows, for
//! example with `Workspace::changed_in_storage` of `nf-app`, and so tells its
//! own saves from foreign ones.
//!
//! The other direction has limits as well. Network file systems report no
//! changes of other computers, and give no error. A program that must not miss
//! a change compares the contents before it writes, as `Workspace::save` does.
//!
//! # Watched directories
//!
//! Programs save by renaming a temporary file, which ends a watch on the file
//! itself. [`DiskWatcher`] therefore watches directories: each one that the path
//! of a target leads through, from the root on and through every symbolic link.
//! A target can be missing, and any directory of its path can be removed,
//! renamed and created again. Each directory costs one watch, whatever the
//! number of targets in it.

mod burst;
mod disk;
mod index;
mod manual;

use std::collections::BTreeSet;
use std::fmt;
use std::path::PathBuf;

pub use burst::{LIMIT, QUIET};
pub use disk::DiskWatcher;
pub use manual::ManualWatcher;

/// Source of changes of a set of files, polled by the program.
pub trait Watch {
    /// Replaces the targets.
    ///
    /// Each new target counts as changed once, because its content can have
    /// changed between the moment when the caller read it and the start of the
    /// watch. A call with the present targets has no effect.
    fn set_targets(&mut self, targets: BTreeSet<Target>);

    /// Returns what may have changed since the last call. Does not wait.
    fn poll(&mut self) -> Option<Change>;

    /// Returns whether changes are noticed.
    fn status(&self) -> Status;
}

/// Part of the file system that matters to the program. It need not exist.
///
/// Paths are absolute, such as the directory of the project joined with a
/// project path. They may contain `..` and lead through symbolic links. A
/// relative path starts at the current directory.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    /// Content and existence of one file.
    File(PathBuf),
    /// Every file directly in a directory whose name ends with `.` and
    /// `extension`, including files that do not exist yet.
    Directory { path: PathBuf, extension: String },
}

impl Target {
    pub fn path(&self) -> &PathBuf {
        match self {
            Self::File(path) | Self::Directory { path, .. } => path,
        }
    }
}

/// What may have changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// The files or directories at these paths, spelled as in the targets: the
    /// path of a target, or the path of a [`Target::Directory`] joined with the
    /// name of a file in it.
    Paths(BTreeSet<PathBuf>),
    /// Any target. Events are lost.
    All,
}

impl Change {
    /// Adds another change.
    pub fn merge(&mut self, other: Self) {
        match (self, other) {
            (Self::Paths(paths), Self::Paths(other)) => paths.extend(other),
            (all, _) => *all = Self::All,
        }
    }
}

/// Merges a change into those that wait for a poll.
fn add(waiting: &mut Option<Change>, change: Change) {
    match waiting {
        Some(waiting) => waiting.merge(change),
        None => *waiting = Some(change),
    }
}

/// Coverage of the targets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Every target is watched.
    Watching,
    /// Changes in some directories go unnoticed. There is at least one problem.
    Partial(Vec<Problem>),
    /// No change is noticed.
    Off(Problem),
}

/// Reason why changes go unnoticed. `Display` writes `[watch error]:` and a
/// headline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The watcher does not start.
    Start(Cause),
    /// One directory is not watched.
    Directory(PathBuf, Cause),
}

/// Answer of the operating system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cause {
    /// The user has no watches left.
    WatchLimit,
    PermissionDenied,
    /// Text of any other error.
    System(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Start(cause) => write!(f, "[watch error]: Cannot watch files: {cause}"),
            Self::Directory(path, cause) => {
                let path = path.display();
                write!(f, "[watch error]: Cannot watch directory {path}: {cause}")
            }
        }
    }
}

impl std::error::Error for Problem {}

impl fmt::Display for Cause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WatchLimit => f.write_str("limit of watches reached"),
            Self::PermissionDenied => f.write_str("permission denied"),
            Self::System(text) => f.write_str(text),
        }
    }
}
