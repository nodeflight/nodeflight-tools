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

//! What a device has after an update that did not end well, and the ways back.

use std::path::{Path, PathBuf};

use crate::console::Console;

/// Last known state of the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// No device was found in the boot loader, and none was asked to start it.
    Absent,
    /// No firmware has answered over NFCP.
    Silent,
    /// The firmware runs.
    Running,
    /// The firmware runs, and refused to start the boot loader.
    Refused,
    /// The boot loader was requested and is not found.
    Requested,
    /// In the boot loader, with a flash that this command did not change.
    BootLoader(Program),
    /// In a boot loader that does not answer, with a flash that this command did
    /// not change.
    Unanswered(Program),
    /// Left the boot loader for the old firmware.
    Restarted,
    /// In the boot loader, after a change of the program that failed.
    Changing(Changed),
    /// In the boot loader, with the new content.
    Complete,
    /// Left the boot loader for the new content.
    Started,
}

/// Program in a flash that this command did not change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    Unread,
    /// The program is whole, by its start or because it ran before.
    Present,
    /// The start is erased, as after an interrupted update.
    Missing,
}

/// Program after a change that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Changed {
    /// The device did not tell whether the change happened.
    Unknown,
    /// The start is erased.
    Incomplete,
}

/// Facts for the ways back.
#[derive(Debug, Default)]
pub struct Progress {
    /// Target of the device, once it is known and fits the content.
    pub target: Option<String>,
    /// Backup of this command, with a complete program.
    pub backup: Option<PathBuf>,
}

const POWER: &str = "device: reset or power cycle starts firmware";
const BUTTON: &str = "device: after loss of power, first start boot loader with boot button";

/// Prints the state and what to do. `content` has the arguments that name the
/// content of the command.
pub fn print(state: State, progress: &Progress, content: &str, console: &mut Console<'_>) {
    let command = |what: &str, content: &str| {
        let target = progress.target.as_ref()?;
        Some(format!(
            "device: {what}: nfdevice update {content} --dfu --target {target}"
        ))
    };
    let restore = |what: &str| {
        let backup = progress.backup.as_ref()?;
        command(what, &format!("--restore {}", quoted(backup)))
    };
    let line = |text: &str| Some(text.to_owned());
    let lines = match state {
        State::Absent => vec![],
        State::Silent => vec![line("device: not changed")],
        State::Running => vec![line("device: not changed, firmware runs")],
        State::Refused => vec![
            line("device: not changed, firmware runs"),
            command("or start boot loader with boot button, then", content),
        ],
        State::Requested => vec![
            line("device: flash not changed, boot loader requested and not found"),
            line("device: check USB cable, and disconnect receivers from UARTs"),
            line(POWER),
            command("once boot loader is found", content),
        ],
        State::BootLoader(Program::Missing) => vec![
            line("device: flash not changed, program incomplete before this command"),
            command("repeat", content),
            line(BUTTON),
        ],
        State::BootLoader(Program::Unread | Program::Present) => vec![
            line("device: flash not changed, boot loader runs"),
            line(POWER),
            command("repeat", content),
        ],
        State::Unanswered(Program::Present) => vec![
            line("device: flash not changed, boot loader does not answer"),
            line(POWER),
            command("repeat", content),
        ],
        State::Unanswered(Program::Unread | Program::Missing) => vec![
            line("device: flash not changed, boot loader does not answer"),
            line("device: keep power on, program possibly incomplete"),
            command("repeat", content),
            line(BUTTON),
        ],
        State::Restarted => vec![line("device: flash not changed, old firmware started")],
        State::Changing(changed) => vec![
            line(match changed {
                Changed::Unknown => "device: program possibly incomplete",
                Changed::Incomplete => "device: program incomplete, only boot loader runs",
            }),
            command("repeat", content),
            restore("or restore old firmware"),
            line(BUTTON),
        ],
        State::Complete => vec![
            line("device: flash complete, boot loader runs"),
            line(POWER),
        ],
        State::Started => vec![
            line("device: flash complete, firmware started"),
            line("device: check USB cable, reset or power cycle starts firmware again"),
            restore("or start boot loader with boot button, and restore old firmware"),
        ],
    };
    for line in lines.into_iter().flatten() {
        console.message(line);
    }
}

/// Returns a path as a word of a shell.
pub fn quoted(path: &Path) -> String {
    let text = path.display().to_string();
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+:\\".contains(c);
    if !text.is_empty() && text.chars().all(plain) {
        text
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}
