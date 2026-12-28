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

//! One editor per project.
//!
//! An editor holds a lock of the operating system on a file of the project in the state
//! directory. The system releases it when the process ends, however that happens, so the
//! existence of the file says nothing. The holder listens on a [`Channel`], through which
//! another editor asks it to come to the front.

use std::fmt;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use crate::channel::{self, Answer, Channel, Visit};
use crate::host::Wake;
use crate::kept::{KeepError, Kept, ProjectKey};
use crate::start::Destination;

/// Time for the other editor to answer.
const PATIENCE: Duration = Duration::from_secs(2);
/// Time between two attempts. The other editor can be between lock and channel, or have
/// closed the project.
const RETRY: Duration = Duration::from_millis(40);

/// Suffixes of the files of a project.
const LOCK: &str = "lock";
const SOCKET: &str = "socket";

/// Result of an attempt to get a project.
#[derive(Debug)]
pub enum Attempt {
    Leased(Lease),
    /// Another editor has the project open.
    Elsewhere(Holder),
}

/// Right to open a project, which ends with the value.
#[derive(Debug)]
pub enum Lease {
    Locked(ProjectLock),
    /// The state directory takes no lock, and nothing keeps other editors away.
    Unlocked(ProjectKey),
}

/// Lock of a project.
#[derive(Debug)]
pub struct ProjectLock {
    /// Goes before the lock, so that the next holder finds no socket of this one.
    channel: Option<Channel>,
    file: File,
    key: ProjectKey,
    socket: PathBuf,
}

/// Editor that has a project open.
#[derive(Debug)]
pub struct Holder {
    key: ProjectKey,
    kept: Kept,
    /// Lock file.
    path: PathBuf,
}

/// What the editor that has the project open did with the request to show it.
/// `Display` writes the message for the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Elsewhere {
    InFront,
    /// The editor has the request, and its window has not come to the front.
    Behind {
        process: u32,
    },
    /// The system has no way to ask the editor.
    Unasked {
        /// `None` when it is unknown.
        process: Option<u32>,
    },
    Silent {
        /// `None` when it is unknown.
        process: Option<u32>,
    },
}

impl fmt::Display for Elsewhere {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let process = match self {
            Self::InFront => return f.write_str("[project info]: Shown in other editor"),
            Self::Behind { process } => {
                f.write_str("[project info]: Already open in other editor")?;
                &Some(*process)
            }
            Self::Unasked { process } => {
                f.write_str("[project info]: Already open in other editor")?;
                process
            }
            Self::Silent { process } => {
                f.write_str("[project error]: Already open in other editor without answer")?;
                process
            }
        };
        match process {
            Some(process) => write!(f, ", process {process}"),
            None => Ok(()),
        }
    }
}

/// Tries to get a project, without waiting.
pub fn attempt(kept: &Kept, project: &Path) -> Attempt {
    attempt_key(kept, ProjectKey::of(project))
}

fn attempt_key(kept: &Kept, key: ProjectKey) -> Attempt {
    // A path without a project, which fails to open, leaves no files behind.
    let paths = key.path().is_file().then(|| {
        let path = |suffix| kept.project_file(&key, suffix);
        Some((path(LOCK)?, path(SOCKET)?))
    });
    let Some((path, socket)) = paths.flatten() else {
        return Attempt::Leased(Lease::Unlocked(key));
    };
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let Ok(file) = options.open(&path) else {
        return Attempt::Leased(Lease::Unlocked(key));
    };
    match file.try_lock() {
        Ok(()) => {
            write_process(&file);
            Attempt::Leased(Lease::Locked(ProjectLock {
                channel: None,
                file,
                key,
                socket,
            }))
        }
        Err(TryLockError::WouldBlock) => Attempt::Elsewhere(Holder {
            key,
            kept: kept.clone(),
            path,
        }),
        // The file system has no locks.
        Err(TryLockError::Error(_)) => Attempt::Leased(Lease::Unlocked(key)),
    }
}

/// Writes the process ID, which another editor names when this one does not answer. On a
/// failure, the file is empty and the ID unknown.
fn write_process(mut file: &File) {
    if file.set_len(0).is_ok() {
        let _ = write!(file, "{}", std::process::id());
    }
}

impl Lease {
    pub fn key(&self) -> &ProjectKey {
        match self {
            Self::Locked(lock) => &lock.key,
            Self::Unlocked(key) => key,
        }
    }

    /// Begins to take the requests of other editors. `wake` runs after each one in
    /// `inbox`. Without a lock, nobody asks.
    pub fn listen(&mut self, inbox: Sender<Visit>, wake: Wake) -> Result<(), KeepError> {
        let Self::Locked(lock) = self else {
            return Ok(());
        };
        let channel = Channel::open(&lock.socket, &lock.key, inbox, wake);
        lock.channel = channel.map_err(|error| KeepError {
            path: lock.socket.clone(),
            kind: error.kind(),
        })?;
        Ok(())
    }
}

impl Drop for ProjectLock {
    fn drop(&mut self) {
        // The file stays: when it went, a process with the old file and one with a new
        // file would both have a lock.
        let _ = self.file.set_len(0);
    }
}

impl Holder {
    /// Asks the other editor to come to the front and to show `destination`, for 2 s at
    /// most. Returns a lease when that editor closes the project in the meantime.
    pub fn ask(self, destination: Option<&Destination>) -> Result<Lease, Elsewhere> {
        let end = Instant::now() + PATIENCE;
        let mut key = self.key.clone();
        loop {
            match self.request(destination, end) {
                Ok(Answer::Front) => return Err(Elsewhere::InFront),
                Ok(Answer::Behind(process)) => return Err(Elsewhere::Behind { process }),
                Err(error) if error.kind() == io::ErrorKind::Unsupported => {
                    let process = self.process();
                    return Err(Elsewhere::Unasked { process });
                }
                Ok(Answer::Gone) | Err(_) => {}
            }
            if Instant::now() + RETRY >= end {
                let process = self.process();
                return Err(Elsewhere::Silent { process });
            }
            std::thread::sleep(RETRY);
            match attempt_key(&self.kept, key) {
                Attempt::Leased(lease) => return Ok(lease),
                Attempt::Elsewhere(holder) => key = holder.key,
            }
        }
    }

    fn request(&self, destination: Option<&Destination>, end: Instant) -> io::Result<Answer> {
        let socket = self.path.with_extension(SOCKET);
        channel::ask(&socket, &self.key, destination, end)
    }

    /// Returns the process ID from the lock file. Windows does not let others read a
    /// locked file.
    fn process(&self) -> Option<u32> {
        std::fs::read_to_string(&self.path).ok()?.parse().ok()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::sync::{Arc, Barrier, mpsc};
    use std::thread;

    use super::*;

    /// State directory and a project.
    struct Place {
        directory: tempfile::TempDir,
        kept: Kept,
    }

    impl Place {
        fn new() -> Self {
            let directory = tempfile::tempdir().expect("directory is new");
            let kept = Kept::new(Some(directory.path().join("state")));
            let place = Self { directory, kept };
            fs::write(place.project(), "").expect("directory is writable");
            place
        }

        fn project(&self) -> PathBuf {
            self.directory.path().join("a.nfproj")
        }

        fn attempt(&self) -> Attempt {
            attempt(&self.kept, &self.project())
        }
    }

    fn locked(attempt: Attempt) -> Lease {
        match attempt {
            Attempt::Leased(lease @ Lease::Locked(_)) => lease,
            other => panic!("lock is free: {other:?}"),
        }
    }

    fn holder(attempt: Attempt) -> Holder {
        match attempt {
            Attempt::Elsewhere(holder) => holder,
            other => panic!("lock is held: {other:?}"),
        }
    }

    #[test]
    fn a_project_has_one_lease() {
        let place = Place::new();
        let lease = locked(place.attempt());
        assert_eq!(holder(place.attempt()).process(), Some(std::process::id()));
        // The file of the lock stays, and does not keep anybody away.
        drop(lease);
        drop(locked(place.attempt()));
        locked(place.attempt());
    }

    #[test]
    fn attempts_at_the_same_time_give_one_lease() {
        let place = Arc::new(Place::new());
        for _ in 0..50 {
            let barrier = Arc::new(Barrier::new(8));
            let threads: Vec<_> = (0..8)
                .map(|_| {
                    let (place, barrier) = (place.clone(), barrier.clone());
                    thread::spawn(move || {
                        barrier.wait();
                        place.attempt()
                    })
                })
                .collect();
            let attempts = threads.into_iter().map(|t| t.join().expect("thread ends"));
            // Each result lives until all are there.
            let attempts: Vec<Attempt> = attempts.collect();
            let is_leased = |attempt: &&Attempt| matches!(attempt, Attempt::Leased(_));
            assert_eq!(attempts.iter().filter(is_leased).count(), 1);
        }
    }

    #[test]
    fn a_request_waits_until_the_holder_listens() {
        let place = Place::new();
        let mut lease = locked(place.attempt());
        let asked = thread::spawn({
            let holder = holder(place.attempt());
            move || holder.ask(None)
        });
        thread::sleep(3 * RETRY);
        let (inbox, visits) = mpsc::channel();
        lease
            .listen(inbox, Arc::new(|| {}))
            .expect("socket is free");
        let visit = visits.recv_timeout(PATIENCE).expect("request comes");
        assert!(visit.is_about(lease.key()));
        visit.answer(Answer::Behind(7));
        let behind = Elsewhere::Behind { process: 7 };
        let answer = asked.join().expect("thread ends");
        assert_eq!(answer.expect_err("lock is held"), behind);
    }

    #[test]
    fn a_request_gets_the_lease_of_a_closed_project() {
        let place = Place::new();
        let mut lease = locked(place.attempt());
        let (inbox, visits) = mpsc::channel();
        lease
            .listen(inbox, Arc::new(|| {}))
            .expect("socket is free");
        let asked = thread::spawn({
            let holder = holder(place.attempt());
            move || holder.ask(None)
        });
        let visit = visits.recv_timeout(PATIENCE).expect("request comes");
        drop(lease);
        visit.answer(Answer::Gone);
        let lease = asked.join().expect("thread ends");
        assert!(matches!(lease, Ok(Lease::Locked(_))), "{lease:?}");
    }

    #[test]
    fn a_holder_without_a_channel_is_silent() {
        let place = Place::new();
        let _lease = locked(place.attempt());
        let holder = holder(place.attempt());
        fs::write(&holder.path, "12x").expect("file is writable");
        let silent = holder.ask(None).expect_err("lock is held");
        assert_eq!(silent, Elsewhere::Silent { process: None });
    }

    #[test]
    fn a_path_without_a_project_leaves_no_file() {
        let place = Place::new();
        for path in [place.directory.path().join("none"), PathBuf::from("/")] {
            let attempt = attempt(&place.kept, &path);
            assert!(matches!(attempt, Attempt::Leased(Lease::Unlocked(_))));
        }
        assert!(!place.directory.path().join("state").exists());
    }

    #[test]
    fn messages_name_a_known_process() {
        let text = |elsewhere: Elsewhere| elsewhere.to_string();
        assert_eq!(
            text(Elsewhere::Behind { process: 12 }),
            "[project info]: Already open in other editor, process 12"
        );
        assert_eq!(
            text(Elsewhere::Silent { process: Some(12) }),
            "[project error]: Already open in other editor without answer, process 12"
        );
        assert_eq!(
            text(Elsewhere::Unasked { process: None }),
            "[project info]: Already open in other editor"
        );
    }
}
