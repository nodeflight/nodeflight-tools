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
//! Signals that end the program: it ends its firmware processes and removes its files first.

use std::process::{self, ExitCode};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use std::{fs, io, thread};

use nf_sim::Stop;
use tokio::runtime::Builder;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc::unbounded_channel;
use tokio::time::timeout;

/// Longest time from a signal to the end of the program. A run ends in less than that,
/// but a scenario can wait for a file.
const PATIENCE: Duration = Duration::from_secs(5);

/// Signals of the program.
pub struct Signals {
    /// Exit code for the first signal.
    code: Arc<OnceLock<u8>>,
}

impl Signals {
    /// Requests `stop` at the first signal. The second one ends the program at once.
    pub fn watch(stop: &Stop) -> io::Result<Self> {
        let runtime = Builder::new_current_thread().enable_all().build()?;
        let kinds = [
            SignalKind::hangup(),
            SignalKind::interrupt(),
            SignalKind::terminate(),
        ];
        let ignored = ignored()?;
        let kinds = kinds.into_iter().filter(|kind| {
            let bit = kind.as_raw_value() - 1;
            ignored >> bit & 1 == 0
        });
        let guard = runtime.enter();
        let (sender, mut arrived) = unbounded_channel();
        for kind in kinds {
            let mut signals = signal(kind)?;
            let sender = sender.clone();
            runtime.spawn(async move {
                while signals.recv().await.is_some() {
                    // The receiver is there until the program ends.
                    let _ = sender.send(kind);
                }
            });
        }
        drop(guard);
        let code = Arc::new(OnceLock::new());
        let (first, stop) = (code.clone(), stop.clone());
        let watch = async move {
            let Some(kind) = arrived.recv().await else {
                return;
            };
            // The code of a shell for a program that a signal has ended.
            let code = 128 + kind.as_raw_value();
            first.get_or_init(|| code as u8);
            stop.request();
            let _ = timeout(PATIENCE, arrived.recv()).await;
            process::exit(code);
        };
        let thread = thread::Builder::new().name("signals".to_owned());
        thread.spawn(move || runtime.block_on(watch))?;
        Ok(Self { code })
    }

    /// Returns the exit code after the request to stop.
    pub fn exit_code(&self) -> ExitCode {
        let code = self.code.get().expect("a signal requests the stop");
        ExitCode::from(*code)
    }
}

/// Returns the signals that the program ignores from its start on, one per bit. `nohup`
/// and a shell without job control set this, and a handler would undo it.
fn ignored() -> io::Result<u64> {
    let status = fs::read_to_string("/proc/self/status")?;
    let mut lines = status.lines();
    let mask = lines.find_map(|line| line.strip_prefix("SigIgn:"));
    let mask = mask.and_then(|mask| u64::from_str_radix(mask.trim(), 16).ok());
    mask.ok_or_else(|| io::Error::other("no signals in /proc/self/status"))
}
