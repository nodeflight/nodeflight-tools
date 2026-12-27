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

//! Records of samples, files `.nfrec` of format version 1, and their form as
//! CSV tables.
//!
//! A record has the samples of one schedule. [`Reader`] and [`Writer`] hold one
//! sample in memory, so a record can be larger than the memory. Both read and
//! write in small parts: a file goes through a [`BufReader`](std::io::BufReader)
//! or a [`BufWriter`](std::io::BufWriter).

pub mod csv;
mod error;
mod header;
mod reader;
mod sample;
mod writer;

pub use error::{ChannelsError, Problem, ReadError, SequenceError, WriteError};
pub use header::{BuildId, Channel, Channels, Digest, Header, Name, Period};
pub use reader::Reader;
pub use sample::{Sample, Type, Value, missing};
pub use writer::Writer;

/// Longest name of a schedule or a channel, in bytes.
pub const MAX_NAME_BYTES: usize = 64;

/// Largest number of channels of a record.
pub const MAX_CHANNELS: usize = 255;

/// Longest build ID, in bytes.
pub const MAX_BUILD_ID_BYTES: usize = 20;

const MAGIC: [u8; 8] = *b"\x89NFREC\r\n";
const VERSION: u16 = 1;
/// Bytes of the header before the name of the schedule.
const FIXED_HEADER_BYTES: usize = 107;
const DIGEST_BYTES: usize = 32;
/// Bytes of a sample before its values.
const FIXED_SAMPLE_BYTES: usize = 8;
const VALUE_BYTES: usize = 4;
