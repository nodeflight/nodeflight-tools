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

//! Output of the commands.

use std::fmt::Display;
use std::io::Write;

use nf_core::Shown;

use crate::failure::Failure;

/// Standard output for results, and standard error for messages.
///
/// Control characters of a line are escaped, so that text of the device or of
/// a file cannot drive the terminal.
pub struct Console<'a> {
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
}

impl<'a> Console<'a> {
    pub fn new(out: &'a mut dyn Write, err: &'a mut dyn Write) -> Self {
        Self { out, err }
    }

    /// Writes a line of the result, and passes it on at once.
    pub fn line(&mut self, line: impl Display) -> Result<(), Failure> {
        let line = line.to_string();
        writeln!(self.out, "{}", Shown(&line)).map_err(Failure::Output)?;
        self.out.flush().map_err(Failure::Output)
    }

    /// Writes bytes of the result as they are.
    pub fn bytes(&mut self, bytes: &[u8]) -> Result<(), Failure> {
        self.out.write_all(bytes).map_err(Failure::Output)?;
        self.out.flush().map_err(Failure::Output)
    }

    /// Writes a message. Without a working standard error, the exit code is
    /// all that is left.
    pub fn message(&mut self, message: impl Display) {
        let _ = writeln!(self.err, "{}", Shown(&message.to_string()));
    }

    pub fn failure(&mut self, failure: &Failure) {
        for message in failure.messages() {
            self.message(message);
        }
    }

    /// Writes a help text or a usage of several lines. Returns whether the
    /// output works.
    pub fn text(&mut self, text: &str, is_result: bool) -> bool {
        let target = if is_result {
            &mut self.out
        } else {
            &mut self.err
        };
        target.write_all(text.as_bytes()).is_ok()
    }
}
