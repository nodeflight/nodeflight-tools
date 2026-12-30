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
//! Launcher: a program that takes care of the end of the firmware, and then becomes it.
//!
//! The kernel ends a process with its parent when the process has asked for it. The
//! firmware does not ask, and what a process has asked for outlasts the change of its
//! program.

use std::io;
use std::os::unix::process::{CommandExt, parent_id};
use std::path::Path;
use std::process::{self, Command};

use rustix::process::{Signal, set_parent_process_death_signal};

use super::RunError;

/// Program that starts the firmware in place of [`Batch::start`](super::Batch::start). It
/// gets the arguments, then the process ID of its parent and the path of the firmware, and
/// calls [`become_firmware`] with these two.
#[derive(Debug, Clone, Copy)]
pub struct Launcher<'a> {
    pub program: &'a Path,
    pub arguments: &'a [&'a str],
}

impl Launcher<'_> {
    /// Returns the command that starts `firmware`, an absolute path.
    pub(super) fn command(&self, firmware: &Path) -> Command {
        let mut command = Command::new(self.program);
        command
            .args(self.arguments)
            .arg(process::id().to_string())
            .arg(firmware);
        command
    }
}

/// Replaces this program by the firmware, which ends with the thread that has started this
/// process, however that one ends. Returns only when that fails.
pub fn become_firmware(parent: u32, firmware: &Path) -> RunError {
    let set = set_parent_process_death_signal(Some(Signal::KILL));
    if let Err(error) = set {
        return RunError::host("tie firmware to parent process")(error.into());
    }
    // The parent can have ended before the request.
    if parent_id() != parent {
        let error = io::Error::other("parent process has ended");
        return RunError::host("start firmware")(error);
    }
    RunError::Start {
        program: firmware.to_owned(),
        error: Command::new(firmware).exec(),
    }
}
