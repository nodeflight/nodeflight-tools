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

//! End of the threads. A program of its own, because it counts the threads and
//! open files of the process.
#![cfg(target_os = "linux")]

use std::fs;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use nf_watch::{DiskWatcher, Target, Watch};

const PATIENCE: Duration = Duration::from_secs(60);

fn count(directory: &str) -> usize {
    let entries = fs::read_dir(directory).expect("directory is readable");
    entries.count()
}

fn threads_and_files() -> (usize, usize) {
    (count("/proc/self/task"), count("/proc/self/fd"))
}

#[test]
fn a_drop_ends_threads_and_closes_files() {
    let directory = tempfile::tempdir().expect("directory is writable");
    let file = directory.path().join("a.nfgraph");
    let before = threads_and_files();
    for round in 0..20 {
        let (sender, wakes) = mpsc::channel();
        let mut watcher = DiskWatcher::new(move || {
            let _ = sender.send(());
        });
        watcher.set_targets([Target::File(file.clone())].into());
        // Also dropped before it has started to watch, and with a change that
        // is not given yet.
        if round % 2 == 0 {
            wakes.recv_timeout(PATIENCE).expect("a change arrives");
            assert!(count("/proc/self/task") > before.0);
            fs::write(&file, "new").expect("directory is writable");
        }
        drop(watcher);
        assert!(wakes.try_iter().count() <= 1);
        // The callback is gone with the thread that ran it.
        assert_eq!(wakes.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        assert_eq!(count("/proc/self/fd"), before.1);
    }
    // A thread leaves the list shortly after its last instruction.
    let deadline = Instant::now() + PATIENCE;
    while threads_and_files() != before {
        assert!(Instant::now() < deadline, "threads or files stay behind");
        thread::sleep(Duration::from_millis(1));
    }
}
