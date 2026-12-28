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

//! Requests between the editors of one user.
//!
//! The channel is a Unix socket beside the lock of a project. One line asks, and one line
//! answers:
//!
//! | Request | Answer |
//! | - | - |
//! | `raise <digest of the project path>` | `front`, `behind <process ID>` or `gone` |

#[cfg(not(unix))]
pub use other::{Channel, Visit, ask};
#[cfg(unix)]
pub use unix::{Channel, Visit, ask};

/// Answer of the editor that has a project open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// The window has the focus.
    Front,
    /// The window does not get the focus, in the process with this ID.
    Behind(u32),
    /// The project is not open any more.
    Gone,
}

#[cfg(unix)]
mod unix {
    use std::fs::{self, File, Permissions};
    use std::io::{self, ErrorKind, Read as _, Write as _};
    use std::os::fd::AsRawFd as _;
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::Sender;
    use std::thread;
    use std::time::{Duration, Instant};

    use nf_core::digest::Digest;

    use super::Answer;
    use crate::host::Wake;
    use crate::kept::ProjectKey;

    /// Bytes of a line at most.
    const MAX_LINE: usize = 100;
    /// Time for a client to send its request.
    const REQUEST_TIME: Duration = Duration::from_millis(200);

    impl Answer {
        fn line(self) -> String {
            match self {
                Self::Front => "front\n".to_owned(),
                Self::Behind(process) => format!("behind {process}\n"),
                Self::Gone => "gone\n".to_owned(),
            }
        }

        fn parse(line: &str) -> Option<Self> {
            match line {
                "front" => Some(Self::Front),
                "gone" => Some(Self::Gone),
                _ => {
                    let process = line.strip_prefix("behind ")?;
                    process.parse().ok().map(Self::Behind)
                }
            }
        }
    }

    /// Editor that waits for an answer. Dropping it ends the connection, after which the
    /// other editor tries to get the project again.
    #[derive(Debug)]
    pub struct Visit {
        stream: UnixStream,
        project: Digest,
    }

    impl Visit {
        /// Returns whether the request is about a project.
        pub fn is_about(&self, project: &ProjectKey) -> bool {
            self.project == project.digest()
        }

        /// Answers without waiting for the other side, which can be gone.
        pub fn answer(mut self, answer: Answer) {
            // The buffer of the socket is empty and takes the line at once.
            if self.stream.set_nonblocking(true).is_ok() {
                let _ = self.stream.write_all(answer.line().as_bytes());
            }
        }

        /// Reads the request of a client.
        fn receive(mut stream: UnixStream) -> Option<Self> {
            let line = read_line(&mut stream, Instant::now() + REQUEST_TIME).ok()?;
            let project = Digest::parse(line.strip_prefix("raise ")?)?;
            Some(Self { stream, project })
        }
    }

    /// Socket on which an editor takes requests, with a thread of its own.
    #[derive(Debug)]
    pub struct Channel {
        path: PathBuf,
        is_closed: Arc<AtomicBool>,
    }

    impl Channel {
        /// Listens at `path`, in place of what a crash has left there. Only the holder of
        /// the lock may do that.
        pub fn open(
            path: &Path,
            project: &ProjectKey,
            inbox: Sender<Visit>,
            wake: Wake,
        ) -> io::Result<Option<Self>> {
            match fs::remove_file(path) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            let listener = UnixListener::bind(&Reachable::new(path)?.path)?;
            // The directory keeps other users away as well.
            fs::set_permissions(path, Permissions::from_mode(0o600))?;
            let is_closed = Arc::new(AtomicBool::new(false));
            let (closed, project) = (is_closed.clone(), project.clone());
            let serve = move || {
                for stream in listener.incoming() {
                    if closed.load(Ordering::Acquire) {
                        return;
                    }
                    let Ok(stream) = stream else {
                        // Without free descriptors, the next call fails at once.
                        thread::sleep(REQUEST_TIME);
                        continue;
                    };
                    let Some(visit) = Visit::receive(stream) else {
                        continue;
                    };
                    if !visit.is_about(&project) {
                        visit.answer(Answer::Gone);
                    } else if inbox.send(visit).is_err() {
                        return;
                    } else {
                        wake();
                    }
                }
            };
            thread::Builder::new()
                .name("channel".to_owned())
                .spawn(serve)?;
            Ok(Some(Self {
                path: path.to_owned(),
                is_closed,
            }))
        }
    }

    impl Drop for Channel {
        fn drop(&mut self) {
            self.is_closed.store(true, Ordering::Release);
            // The connection wakes the thread, which then ends.
            if let Ok(reachable) = Reachable::new(&self.path) {
                let _ = UnixStream::connect(&reachable.path);
            }
            let _ = fs::remove_file(&self.path);
        }
    }

    /// Asks the editor at the socket `path` to show a project, and waits for its answer
    /// until `end`.
    pub fn ask(path: &Path, project: &ProjectKey, end: Instant) -> io::Result<Answer> {
        let mut stream = UnixStream::connect(&Reachable::new(path)?.path)?;
        stream.set_write_timeout(Some(left(end)?))?;
        stream.write_all(format!("raise {}\n", project.digest()).as_bytes())?;
        let line = read_line(&mut stream, end)?;
        Answer::parse(&line).ok_or_else(|| ErrorKind::InvalidData.into())
    }

    fn left(end: Instant) -> io::Result<Duration> {
        let left = end.saturating_duration_since(Instant::now());
        // A socket takes a time of zero for no limit.
        if left.is_zero() {
            Err(ErrorKind::TimedOut.into())
        } else {
            Ok(left)
        }
    }

    /// Reads a line until `end`, however slowly it comes.
    fn read_line(stream: &mut UnixStream, end: Instant) -> io::Result<String> {
        let mut line = Vec::new();
        let mut buffer = [0; MAX_LINE];
        loop {
            stream.set_read_timeout(Some(left(end)?))?;
            let count = match stream.read(&mut buffer) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(count) => count,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            line.extend_from_slice(&buffer[..count]);
            if let Some(length) = line.iter().position(|byte| *byte == b'\n') {
                line.truncate(length);
                return String::from_utf8(line).map_err(|_| ErrorKind::InvalidData.into());
            }
            if line.len() > MAX_LINE {
                return Err(ErrorKind::InvalidData.into());
            }
        }
    }

    /// Path that fits into the address of a socket, which has about 100 bytes.
    struct Reachable {
        path: PathBuf,
        /// Keeps the path valid when it leads through a descriptor.
        _directory: Option<File>,
    }

    impl Reachable {
        fn new(path: &Path) -> io::Result<Self> {
            if SocketAddr::from_pathname(path).is_ok() {
                return Ok(Self {
                    path: path.to_owned(),
                    _directory: None,
                });
            }
            let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
                return Err(ErrorKind::InvalidInput.into());
            };
            // Linux leads through the descriptor of the directory to the same file, so
            // both editors meet without a second place. Other systems have no such path,
            // and there the channel does not open.
            let directory = File::open(parent)?;
            let through = format!("/proc/self/fd/{}", directory.as_raw_fd());
            Ok(Self {
                path: Path::new(&through).join(name),
                _directory: Some(directory),
            })
        }
    }

    #[cfg(test)]
    mod tests {
        use std::sync::mpsc::channel;

        use super::*;

        fn key(name: &str) -> ProjectKey {
            ProjectKey::of(Path::new(name))
        }

        fn soon() -> Instant {
            Instant::now() + Duration::from_secs(5)
        }

        #[test]
        fn a_request_gets_its_answer() {
            let directory = tempfile::tempdir().expect("directory is new");
            let path = directory.path().join("a.socket");
            // A crash leaves a file that nobody listens on.
            drop(UnixListener::bind(&path).expect("directory is writable"));
            let (inbox, visits) = channel();
            let (wakes, woken) = channel();
            let wake: Wake = Arc::new(move || {
                let _ = wakes.send(());
            });
            let opened = Channel::open(&path, &key("/a"), inbox, wake).expect("socket is free");
            let mode = fs::metadata(&path).expect("socket is there").permissions();
            assert_eq!(mode.mode() & 0o777, 0o600);
            for answer in [Answer::Front, Answer::Behind(7), Answer::Gone] {
                let asked = thread::spawn({
                    let path = path.clone();
                    move || ask(&path, &key("/a"), soon())
                });
                woken.recv().expect("thread runs");
                visits.recv().expect("request is there").answer(answer);
                let answered = asked.join().expect("thread ends");
                assert_eq!(answered.expect("answer comes"), answer);
            }
            // The editor does not hear of a request for another project.
            let answered = ask(&path, &key("/b"), soon());
            assert_eq!(answered.expect("answer comes"), Answer::Gone);
            assert!(visits.try_recv().is_err());
            drop(opened);
            assert!(!path.exists());
            assert!(ask(&path, &key("/a"), soon()).is_err());
            // The thread has ended and dropped its sender.
            assert!(visits.recv().is_err());
        }

        #[test]
        fn a_bad_client_does_not_keep_others_waiting() {
            let directory = tempfile::tempdir().expect("directory is new");
            let path = directory.path().join("a.socket");
            let (inbox, visits) = channel();
            let _opened = Channel::open(&path, &key("/a"), inbox, Arc::new(|| {}));
            let connect = || UnixStream::connect(&path).expect("editor listens");
            let _hanging = connect();
            let mut endless = connect();
            let _ = endless.write_all(&[b'x'; 10 * MAX_LINE]);
            let mut wrong = connect();
            let _ = wrong.write_all(b"quit\n");
            let asked = thread::spawn(move || ask(&path, &key("/a"), soon()));
            let visit = visits.recv_timeout(Duration::from_secs(3));
            visit.expect("request is there").answer(Answer::Front);
            let answered = asked.join().expect("thread ends");
            assert_eq!(answered.expect("answer comes"), Answer::Front);
        }

        #[test]
        fn an_editor_that_hangs_costs_limited_time() {
            let directory = tempfile::tempdir().expect("directory is new");
            let path = directory.path().join("a.socket");
            let _listener = UnixListener::bind(&path).expect("directory is writable");
            let begin = Instant::now();
            let answered = ask(&path, &key("/a"), begin + Duration::from_millis(100));
            assert!(answered.is_err());
            assert!(begin.elapsed() >= Duration::from_millis(100));
        }
    }
}

/// Systems without Unix sockets in the standard library, where nobody can ask.
#[cfg(not(unix))]
mod other {
    use std::io;
    use std::path::Path;
    use std::sync::mpsc::Sender;
    use std::time::Instant;

    use super::Answer;
    use crate::host::Wake;
    use crate::kept::ProjectKey;

    #[derive(Debug)]
    pub enum Visit {}

    impl Visit {
        pub fn is_about(&self, _project: &ProjectKey) -> bool {
            match *self {}
        }

        pub fn answer(self, _answer: Answer) {
            match self {}
        }
    }

    #[derive(Debug)]
    pub enum Channel {}

    impl Channel {
        pub fn open(
            _path: &Path,
            _project: &ProjectKey,
            _inbox: Sender<Visit>,
            _wake: Wake,
        ) -> io::Result<Option<Self>> {
            Ok(None)
        }
    }

    pub fn ask(_path: &Path, _project: &ProjectKey, _end: Instant) -> io::Result<Answer> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
