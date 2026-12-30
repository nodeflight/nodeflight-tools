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

//! Reader of records.

use std::io::{self, ErrorKind, Read};
use std::num::NonZeroU32;

use crate::error::{ChannelsError, Problem, ReadError};
use crate::header::{BuildId, Channel, Channels, Digest, Header, Name, Period};
use crate::sample::{Sample, Type, Value, check_sequence};
use crate::{
    DIGEST_BYTES, FIXED_HEADER_BYTES, FIXED_SAMPLE_BYTES, MAGIC, MAX_BUILD_ID_BYTES,
    MAX_NAME_BYTES, VALUE_BYTES, VERSION,
};

/// Reads a record front to back. The samples are those of the iterator, which
/// ends after the first error.
///
/// A sample that the end of the file cuts is left out, and
/// [`is_cut`](Self::is_cut) tells of it. [`missing`] tells the size of a gap
/// between two samples.
///
/// [`missing`]: crate::missing
#[derive(Debug)]
pub struct Reader<R> {
    input: Input<R>,
    header: Header,
    /// Number of the last sample; `None` before the first one.
    last: Option<u32>,
    is_done: bool,
    /// The file has ended within a sample.
    is_cut: bool,
    /// Bytes of one sample.
    buffer: Vec<u8>,
}

impl<R: Read> Reader<R> {
    /// Reads the header.
    pub fn new(input: R) -> Result<Self, ReadError> {
        let mut input = Input { input, offset: 0 };
        let header = read_header(&mut input)?;
        let size = FIXED_SAMPLE_BYTES + VALUE_BYTES * header.channels.len();
        Ok(Self {
            input,
            header,
            last: None,
            is_done: false,
            is_cut: false,
            buffer: vec![0; size],
        })
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    /// Returns whether the file has ended within a sample, as one does whose
    /// writer was stopped. `false` until the iterator has ended.
    pub fn is_cut(&self) -> bool {
        self.is_cut
    }

    /// Reads the next sample; `None` at the end of the file.
    fn sample(&mut self) -> Result<Option<Sample>, ReadError> {
        let start = self.input.offset;
        let count = self.input.fill(&mut self.buffer)?;
        if count < self.buffer.len() {
            self.is_cut = count > 0;
            return Ok(None);
        }
        let (fields, _) = self.buffer.as_chunks::<VALUE_BYTES>();
        let mut fields = fields.iter().map(|bytes| u32::from_be_bytes(*bytes));
        let mut field = || fields.next().unwrap_or_default();
        let (number, time_us) = (field(), field());
        check_sequence(self.last, number, time_us).map_err(|error| {
            // The time is the problem of the first sample, the number that of
            // the others.
            let field = if self.last.is_none() { 4 } else { 0 };
            malformed(start + field, Problem::Sequence(error))
        })?;
        let first = start + to_u64(FIXED_SAMPLE_BYTES);
        let mut values = Vec::with_capacity(self.header.channels.len());
        for (index, channel) in self.header.channels.iter().enumerate() {
            let bits = field();
            values.push(match (channel.value_type, bits) {
                (Type::Float, _) => Value::Float(f32::from_bits(bits)),
                (Type::Int, _) => Value::Int(bits.cast_signed()),
                (Type::Bool, 0 | 1) => Value::Bool(bits == 1),
                (Type::Bool, _) => {
                    let offset = first + to_u64(VALUE_BYTES * index);
                    return Err(malformed(offset, Problem::Bool(bits)));
                }
            });
        }
        self.last = Some(number);
        Ok(Some(Sample {
            number,
            time_us,
            values,
        }))
    }
}

impl<R: Read> Iterator for Reader<R> {
    type Item = Result<Sample, ReadError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.is_done {
            return None;
        }
        let sample = self.sample().transpose();
        self.is_done = !matches!(sample, Some(Ok(_)));
        sample
    }
}

/// File with the position of the next byte.
#[derive(Debug)]
struct Input<R> {
    input: R,
    offset: u64,
}

impl<R: Read> Input<R> {
    /// Reads until `buffer` is full or the file ends. Returns the number of
    /// bytes.
    fn fill(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let mut count = 0;
        while count < buffer.len() {
            match self.input.read(&mut buffer[count..]) {
                Ok(0) => break,
                Ok(read) => count += read,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        self.offset += to_u64(count);
        Ok(count)
    }

    /// Reads bytes of the header.
    fn header_bytes(&mut self, buffer: &mut [u8]) -> Result<(), ReadError> {
        if self.fill(buffer)? < buffer.len() {
            return Err(malformed(self.offset, Problem::CutHeader));
        }
        Ok(())
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], ReadError> {
        let mut bytes = [0; N];
        self.header_bytes(&mut bytes)?;
        Ok(bytes)
    }

    fn byte(&mut self) -> Result<u8, ReadError> {
        self.array().map(|[byte]| byte)
    }

    /// Reads a name of `length` bytes, whose length is in the byte before it.
    fn name(&mut self, length: u8) -> Result<Name, ReadError> {
        let start = self.offset;
        let mut bytes = vec![0; usize::from(length)];
        self.header_bytes(&mut bytes)?;
        let text = String::from_utf8(bytes).map_err(|_| malformed(start, Problem::NameText))?;
        Name::new(text).ok_or(malformed(start, Problem::NameByte))
    }
}

/// Position of the field with the header size.
const HEADER_SIZE_OFFSET: u64 = 10;

fn read_header<R: Read>(input: &mut Input<R>) -> Result<Header, ReadError> {
    // The bytes that a short file lacks count as right: a file of another format
    // is told by its first ones.
    let mut magic = MAGIC;
    let count = input.fill(&mut magic)?;
    if magic != MAGIC {
        return Err(malformed(0, Problem::Magic));
    }
    if count < MAGIC.len() {
        return Err(malformed(input.offset, Problem::CutHeader));
    }
    let at = input.offset;
    let version = u16::from_be_bytes(input.array()?);
    if version != VERSION {
        return Err(malformed(at, Problem::Version(version)));
    }
    let size = u16::from_be_bytes(input.array()?);
    let end = u64::from(size);
    // Checks that the next part ends before the samples.
    let check_size = |offset: u64, length: usize| {
        if offset + to_u64(length) > end {
            return Err(malformed(HEADER_SIZE_OFFSET, Problem::HeaderSize(size)));
        }
        Ok(())
    };
    check_size(0, FIXED_HEADER_BYTES)?;

    let at = input.offset;
    let build_id_length = input.byte()?;
    let build_id: [u8; MAX_BUILD_ID_BYTES] = input.array()?;
    let build_id = build_id
        .get(..usize::from(build_id_length))
        .ok_or(malformed(at, Problem::BuildIdLength(build_id_length)))?;
    let config_digest: [u8; DIGEST_BYTES] = input.array()?;
    let parameter_digest: [u8; DIGEST_BYTES] = input.array()?;
    let at = input.offset;
    let seconds = f32::from_be_bytes(input.array()?);
    let period = Period::from_seconds(seconds);
    if period.is_none() && seconds != 0.0 {
        return Err(malformed(at, Problem::Period(seconds)));
    }
    let at = input.offset;
    let decimation = NonZeroU32::new(u32::from_be_bytes(input.array()?));
    let decimation = decimation.ok_or(malformed(at, Problem::Decimation))?;
    let count_at = input.offset;
    let count = input.byte()?;
    if count == 0 {
        let problem = Problem::Channels(ChannelsError::Count(0));
        return Err(malformed(count_at, problem));
    }
    let at = input.offset;
    let length = input.byte()?;
    if usize::from(length) > MAX_NAME_BYTES {
        return Err(malformed(at, Problem::ScheduleLength(length)));
    }
    check_size(input.offset, usize::from(length))?;
    let schedule = match length {
        0 => None,
        _ => Some(input.name(length)?),
    };

    let mut channels: Vec<Channel> = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        check_size(input.offset, 2)?;
        let at = input.offset;
        let code = input.byte()?;
        let value_type = Type::from_code(code).ok_or(malformed(at, Problem::Type(code)))?;
        let at = input.offset;
        let length = input.byte()?;
        if !(1..=MAX_NAME_BYTES).contains(&usize::from(length)) {
            return Err(malformed(at, Problem::NameLength(length)));
        }
        check_size(input.offset, usize::from(length))?;
        let at = input.offset;
        let name = input.name(length)?;
        if channels.iter().any(|channel| channel.name == name) {
            let problem = Problem::Channels(ChannelsError::Duplicate(name));
            return Err(malformed(at, problem));
        }
        channels.push(Channel { name, value_type });
    }
    let channels = Channels::new(channels);
    let channels = channels.map_err(|error| malformed(count_at, Problem::Channels(error)))?;

    // Fields that a later writer adds.
    let mut rest = vec![0; usize::try_from(end - input.offset).unwrap_or_default()];
    input.header_bytes(&mut rest)?;
    Ok(Header {
        build_id: BuildId::new(build_id),
        config_digest: Digest::new(config_digest),
        parameter_digest: Digest::new(parameter_digest),
        period,
        decimation,
        schedule,
        channels,
    })
}

fn malformed(offset: u64, problem: Problem) -> ReadError {
    ReadError::Format { offset, problem }
}

fn to_u64(size: usize) -> u64 {
    u64::try_from(size).unwrap_or(u64::MAX)
}
