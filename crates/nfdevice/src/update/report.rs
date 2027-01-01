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

//! State of a device after an update that did not end well, and the ways back.

use std::path::Path;

use nf_device::update::{Changed, Left, Program, Recovery};

use crate::console::Console;

const POWER: &str = "device: reset or power cycle starts firmware";
const BUTTON: &str = "device: after loss of power, first start boot loader with boot button";

/// Prints the state and what to do. `content` has the arguments that name the
/// content of the command.
pub fn print(left: &Left, content: &str, console: &mut Console<'_>) {
    let command = |what: &str, content: &str, target: &str| {
        Some(format!(
            "device: {what}: nfdevice update {content} --dfu --target {target}"
        ))
    };
    let repeat = |target: &Option<String>| command("repeat", content, target.as_deref()?);
    let restore = |what: &str, recovery: &Recovery| {
        let backup = recovery.backup.as_ref()?;
        let content = format!("--restore {}", quoted(backup));
        command(what, &content, &recovery.target)
    };
    let line = |text: &str| Some(text.to_owned());
    let lines = match left {
        Left::Absent => vec![],
        Left::Silent => vec![line("device: not changed")],
        Left::Running => vec![line("device: not changed, firmware runs")],
        Left::Refused { target } => vec![
            line("device: not changed, firmware runs"),
            command(
                "or start boot loader with boot button, then",
                content,
                target,
            ),
        ],
        Left::Requested { target } => vec![
            line("device: flash not changed, boot loader requested and not found"),
            line("device: check USB cable, and disconnect receivers from UARTs"),
            line(POWER),
            command("once boot loader is found", content, target),
        ],
        Left::BootLoader {
            program: Program::Missing,
            target,
        } => vec![
            line("device: flash not changed, program incomplete before this command"),
            repeat(target),
            line(BUTTON),
        ],
        Left::BootLoader {
            program: Program::Unread | Program::Present,
            target,
        } => vec![
            line("device: flash not changed, boot loader runs"),
            line(POWER),
            repeat(target),
        ],
        Left::Unanswered {
            program: Program::Present,
            target,
        } => vec![
            line("device: flash not changed, boot loader does not answer"),
            line(POWER),
            repeat(target),
        ],
        Left::Unanswered {
            program: Program::Unread | Program::Missing,
            target,
        } => vec![
            line("device: flash not changed, boot loader does not answer"),
            line("device: keep power on, program possibly incomplete"),
            repeat(target),
            line(BUTTON),
        ],
        Left::Restarted => vec![line("device: flash not changed, old firmware started")],
        Left::Changing { changed, recovery } => vec![
            line(match changed {
                Changed::Unknown => "device: program possibly incomplete",
                Changed::Incomplete => "device: program incomplete, only boot loader runs",
            }),
            command("repeat", content, &recovery.target),
            restore("or restore old firmware", recovery),
            line(BUTTON),
        ],
        Left::Complete => vec![
            line("device: flash complete, boot loader runs"),
            line(POWER),
        ],
        Left::Mute(recovery) => vec![
            line("device: firmware written and checked, but no reply after start"),
            line("device: other protocol version possible, try nfdevice of firmware release"),
            line("device: or check USB cable, reset or power cycle starts firmware again"),
            restore(
                "or start boot loader with boot button, and restore old firmware",
                recovery,
            ),
        ],
        Left::Started(recovery) => vec![
            line("device: flash complete, firmware started"),
            line("device: check USB cable, reset or power cycle starts firmware again"),
            restore(
                "or start boot loader with boot button, and restore old firmware",
                recovery,
            ),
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
