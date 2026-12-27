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

//! Output of a process, up to a size.

use std::io::{self, Read};
use std::mem;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

/// Most bytes kept of each output of a process.
pub const MAX_CAPTURED_BYTES: usize = 1 << 20;

/// Time to wait for the end of an output after the process has ended. A process
/// that the program started can keep it open.
const GRACE: Duration = Duration::from_millis(500);

/// End of the output of a process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Captured {
    /// The last bytes, at most [`MAX_CAPTURED_BYTES`]. Bytes that are not UTF-8
    /// are replaced.
    pub text: String,
    /// Bytes before them.
    pub omitted: u64,
}

impl Captured {
    /// Returns the last line that is not blank; empty without one.
    pub(super) fn last_line(&self) -> &str {
        let mut lines = self.text.lines().rev().map(str::trim);
        lines.find(|line| !line.is_empty()).unwrap_or_default()
    }
}

/// Thread that reads an output of a process, so that the process never waits
/// for its reader.
#[derive(Debug)]
pub(super) struct Capture {
    tail: Arc<Mutex<Tail>>,
    /// Disconnected at the end of the output.
    end: Receiver<()>,
}

#[derive(Debug, Default)]
struct Tail {
    /// Up to twice the bytes to keep, so that a byte moves at most once per
    /// limit.
    bytes: Vec<u8>,
    omitted: u64,
}

impl Tail {
    fn push(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
        if self.bytes.len() > 2 * MAX_CAPTURED_BYTES {
            self.trim();
        }
    }

    fn trim(&mut self) {
        let excess = self.bytes.len().saturating_sub(MAX_CAPTURED_BYTES);
        self.bytes.drain(..excess);
        self.omitted += excess as u64;
    }
}

impl Capture {
    /// Reads `output` to its end. `None` has no bytes.
    pub(super) fn start(output: Option<impl Read + Send + 'static>) -> io::Result<Self> {
        let tail = Arc::new(Mutex::new(Tail::default()));
        let (sender, end) = mpsc::channel::<()>();
        if let Some(mut output) = output {
            let tail = Arc::clone(&tail);
            thread::Builder::new()
                .name("nf-sim output".to_owned())
                .spawn(move || {
                    let _sender = sender;
                    let mut buffer = vec![0; 1 << 16];
                    loop {
                        match output.read(&mut buffer) {
                            Ok(0) => break,
                            Ok(count) => lock(&tail).push(&buffer[..count]),
                            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                            Err(_) => break,
                        }
                    }
                })?;
        }
        Ok(Self { tail, end })
    }

    /// Returns the end of the output, after the process has ended.
    pub(super) fn finish(self) -> Captured {
        // The error is the end of the output or of the wait.
        let _ = self.end.recv_timeout(GRACE);
        let mut tail = mem::take(&mut *lock(&self.tail));
        tail.trim();
        Captured {
            text: String::from_utf8_lossy(&tail.bytes).into_owned(),
            omitted: tail.omitted,
        }
    }
}

/// Locks the bytes, which are valid also after a panic of the other thread.
fn lock(tail: &Mutex<Tail>) -> std::sync::MutexGuard<'_, Tail> {
    tail.lock().unwrap_or_else(PoisonError::into_inner)
}
