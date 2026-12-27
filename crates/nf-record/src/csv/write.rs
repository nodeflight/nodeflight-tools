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

//! Writer of tables.

use std::io::{self, Write};

use super::number::float_text;
use crate::header::Channels;
use crate::sample::{Sample, Value};

/// Writes a table front to back.
#[derive(Debug)]
pub struct TableWriter<W> {
    output: W,
    /// Time from the first sample to the last one written.
    time_us: u64,
}

impl<W: Write> TableWriter<W> {
    /// Writes the line with the names of the columns.
    pub fn new(mut output: W, channels: &Channels) -> io::Result<Self> {
        let mut line = "number,time_us".to_owned();
        for channel in channels.iter() {
            line.push(',');
            line.push_str(&quoted(channel.name.as_str()));
        }
        writeln!(output, "{line}")?;
        Ok(Self { output, time_us: 0 })
    }

    /// Writes a sample of a [`Reader`](crate::Reader). A float has the fewest
    /// digits that give the same value back, a bool is 0 or 1.
    pub fn write(&mut self, sample: &Sample) -> io::Result<()> {
        self.time_us += u64::from(sample.time_us);
        let mut line = format!("{},{}", sample.number, self.time_us);
        for value in &sample.values {
            line.push(',');
            line.push_str(&match value {
                Value::Float(value) => float_text(*value),
                Value::Bool(value) => u8::from(*value).to_string(),
                Value::Int(value) => value.to_string(),
            });
        }
        writeln!(self.output, "{line}")
    }

    /// Flushes and returns the output.
    pub fn finish(mut self) -> io::Result<W> {
        self.output.flush()?;
        Ok(self.output)
    }
}

/// Returns a name as a field of a table.
fn quoted(name: &str) -> String {
    if name.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", name.replace('"', "\"\""))
    } else {
        name.to_owned()
    }
}
