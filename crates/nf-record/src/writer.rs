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

//! Writer of records.

use std::io::{self, Write};

use crate::error::WriteError;
use crate::header::{Digest, Header, Name};
use crate::sample::{Sample, Type, Value, check_sequence};
use crate::{DIGEST_BYTES, FIXED_HEADER_BYTES, MAGIC, MAX_BUILD_ID_BYTES, VERSION};

/// Writes a record front to back. A sample that would make the record malformed
/// is refused and leaves the record as it is.
#[derive(Debug)]
pub struct Writer<W> {
    output: W,
    types: Vec<Type>,
    progress: Progress,
    /// Bytes of one sample.
    buffer: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
enum Progress {
    /// The samples up to the one with the number are written; `None` without
    /// samples.
    Complete(Option<u32>),
    /// A write failed, maybe within a sample.
    Stopped,
}

impl<W: Write> Writer<W> {
    /// Writes the header.
    pub fn new(mut output: W, header: &Header) -> io::Result<Self> {
        output.write_all(&header_bytes(header))?;
        let types = header.channels.iter().map(|channel| channel.value_type);
        Ok(Self {
            output,
            types: types.collect(),
            progress: Progress::Complete(None),
            buffer: Vec::new(),
        })
    }

    /// Writes a sample.
    pub fn write(&mut self, sample: &Sample) -> Result<(), WriteError> {
        let Progress::Complete(last) = self.progress else {
            return Err(WriteError::Stopped);
        };
        let types = sample.values.iter().map(|value| value.value_type());
        if !types.eq(self.types.iter().copied()) {
            return Err(WriteError::Values);
        }
        check_sequence(last, sample.number, sample.time_us).map_err(WriteError::Sequence)?;
        self.buffer.clear();
        self.buffer.extend(sample.number.to_be_bytes());
        self.buffer.extend(sample.time_us.to_be_bytes());
        let values = sample.values.iter().copied();
        self.buffer.extend(values.flat_map(Value::to_bytes));
        if let Err(error) = self.output.write_all(&self.buffer) {
            self.progress = Progress::Stopped;
            return Err(WriteError::Io(error));
        }
        self.progress = Progress::Complete(Some(sample.number));
        Ok(())
    }

    /// Flushes and returns the output.
    pub fn finish(mut self) -> io::Result<W> {
        self.output.flush()?;
        Ok(self.output)
    }
}

fn header_bytes(header: &Header) -> Vec<u8> {
    let schedule = header.schedule.as_ref().map_or("", Name::as_str);
    let mut channels = Vec::new();
    for channel in header.channels.iter() {
        channels.push(channel.value_type.code());
        push_length(&mut channels, channel.name.as_str().len());
        channels.extend(channel.name.as_str().as_bytes());
    }
    let size = FIXED_HEADER_BYTES + schedule.len() + channels.len();

    let mut bytes = MAGIC.to_vec();
    bytes.extend(VERSION.to_be_bytes());
    // 255 channels with the longest names stay below 2^16.
    bytes.extend(u16::try_from(size).unwrap_or(u16::MAX).to_be_bytes());
    let build_id = header.build_id.as_ref().map_or(&[][..], |id| id.as_bytes());
    push_length(&mut bytes, build_id.len());
    let mut padded = [0; MAX_BUILD_ID_BYTES];
    padded[..build_id.len()].copy_from_slice(build_id);
    bytes.extend(padded);
    for digest in [&header.config_digest, &header.parameter_digest] {
        let missing = [0; DIGEST_BYTES];
        bytes.extend(digest.as_ref().map_or(&missing, Digest::as_bytes));
    }
    let period = header.period.map_or(0.0, |period| period.seconds());
    bytes.extend(period.to_be_bytes());
    bytes.extend(header.decimation.get().to_be_bytes());
    push_length(&mut bytes, header.channels.len());
    push_length(&mut bytes, schedule.len());
    bytes.extend(schedule.as_bytes());
    bytes.extend(channels);
    bytes
}

/// Adds a length whose type keeps it within one byte.
fn push_length(bytes: &mut Vec<u8>, length: usize) {
    bytes.push(u8::try_from(length).unwrap_or(u8::MAX));
}
