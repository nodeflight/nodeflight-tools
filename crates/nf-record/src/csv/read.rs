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

//! Reader of tables.

use std::error::Error;
use std::fmt;
use std::io::{self, BufRead};

use super::number::{parse_float, parse_integer, parse_seconds};
use super::rows::{Field, Rows};
use crate::MAX_NAME_BYTES;
use crate::error::{ChannelsError, shown};
use crate::header::{Channel, Channels, Name};
use crate::sample::{Sample, Type, Value, missing};

/// Place in a table, both from 1. The column counts characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

/// Reason why a table cannot be read. `Display` writes
/// `[<code>]: <headline>`.
#[derive(Debug)]
pub enum TableError {
    Io(io::Error),
    /// The table is malformed.
    Format {
        /// Start of the field with the problem, or of its line.
        position: Position,
        problem: TableProblem,
    },
}

/// Violation of the form of a table. `Display` writes the headline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableProblem {
    /// The field is not UTF-8.
    Encoding,
    /// The first columns are not those of a table, or no channel follows.
    Columns,
    /// The name of a column is no name of a channel.
    Name(String),
    Channels(ChannelsError),
    /// The line has another number of fields than the first one.
    FieldCount {
        expected: usize,
        found: usize,
    },
    Number(String),
    /// The number does not follow the one of the line before.
    NumberOrder {
        previous: u32,
        number: u32,
    },
    Time(String),
    /// The time of the first sample is not 0.
    FirstTime,
    /// The time is before that of the previous sample.
    TimeOrder,
    /// The time since the previous sample does not fit in a record.
    TimeStep(u64),
    Value {
        value_type: Type,
        text: String,
    },
}

/// Columns before the channels.
#[derive(Debug, Clone, Copy)]
struct Columns {
    /// The first column has the numbers. Without it, they count from 0.
    has_number: bool,
    unit: Unit,
}

/// Unit of the times.
#[derive(Debug, Clone, Copy)]
enum Unit {
    Microseconds,
    Seconds,
}

/// Number and time of the last sample.
#[derive(Debug, Clone, Copy)]
struct Last {
    number: u32,
    /// Since the first sample.
    time_us: u64,
}

/// Reads a table front to back. The samples are those of the iterator, which
/// ends after the first error. A [`Writer`](crate::Writer) with the channels
/// accepts each of them.
///
/// Empty lines do not count. Times and numbers may have space around them.
#[derive(Debug)]
pub struct TableReader<R: BufRead> {
    rows: Rows<R>,
    columns: Columns,
    channels: Channels,
    last: Option<Last>,
    is_done: bool,
}

impl<R: BufRead> TableReader<R> {
    /// Reads the names of the columns. `type_of` gives the type of a channel by
    /// its name.
    pub fn new(input: R, type_of: impl Fn(&str) -> Type) -> Result<Self, TableError> {
        let mut rows = Rows::new(input);
        let start = Position { line: 1, column: 1 };
        let fields = rows.row()?.unwrap_or_default();
        let names = fields.iter().map(text).collect::<Result<Vec<_>, _>>()?;
        let has_number = names.first() == Some(&"number");
        let mut columns = names.iter().zip(&fields).skip(usize::from(has_number));
        let unit = match columns.next() {
            Some((&"time_us", _)) => Unit::Microseconds,
            Some((&"time", _)) => Unit::Seconds,
            _ => return Err(malformed(start, TableProblem::Columns)),
        };
        let channels = columns.map(|(name, field)| {
            let value_type = type_of(name);
            let name = Name::new(*name)
                .ok_or_else(|| malformed(field.position, TableProblem::Name(shown(name))))?;
            Ok(Channel { name, value_type })
        });
        let channels = channels.collect::<Result<Vec<_>, TableError>>()?;
        if channels.is_empty() {
            return Err(malformed(start, TableProblem::Columns));
        }
        let channels = Channels::new(channels)
            .map_err(|error| malformed(start, TableProblem::Channels(error)))?;
        Ok(Self {
            rows,
            columns: Columns { has_number, unit },
            channels,
            last: None,
            is_done: false,
        })
    }

    pub fn channels(&self) -> &Channels {
        &self.channels
    }

    fn sample(&mut self) -> Result<Option<Sample>, TableError> {
        let row = loop {
            match self.rows.row()? {
                None => return Ok(None),
                Some(row) if row.is_empty() => {}
                Some(row) => break row,
            }
        };
        let Columns { has_number, unit } = self.columns;
        let expected = usize::from(has_number) + 1 + self.channels.len();
        let (Some(first), true) = (row.first(), row.len() == expected) else {
            let start = row.first().map(|field| field.position);
            let start = start.unwrap_or(Position { line: 1, column: 1 });
            let found = row.len();
            return Err(malformed(
                start,
                TableProblem::FieldCount { expected, found },
            ));
        };
        let (numbers, rest) = row.split_at(usize::from(has_number));
        let number = match (numbers, self.last) {
            ([field, ..], last) => read_number(field, last)?,
            ([], Some(last)) => last.number.wrapping_add(1),
            ([], None) => 0,
        };
        let (times, values) = rest.split_at(1);
        let field = times.first().unwrap_or(first);
        let time_us = read_time(field, unit)?;
        let step = match self.last {
            None if time_us != 0 => Err(TableProblem::FirstTime),
            None => Ok(0),
            Some(last) => match time_us.checked_sub(last.time_us) {
                None => Err(TableProblem::TimeOrder),
                Some(step) => u32::try_from(step).map_err(|_| TableProblem::TimeStep(step)),
            },
        };
        let step = step.map_err(|problem| malformed(field.position, problem))?;
        let values = values.iter().zip(self.channels.iter());
        let values = values.map(|(field, channel)| read_value(field, channel.value_type));
        let values = values.collect::<Result<_, _>>()?;
        self.last = Some(Last { number, time_us });
        Ok(Some(Sample {
            number,
            time_us: step,
            values,
        }))
    }
}

impl<R: BufRead> Iterator for TableReader<R> {
    type Item = Result<Sample, TableError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.is_done {
            return None;
        }
        let sample = self.sample().transpose();
        self.is_done = !matches!(sample, Some(Ok(_)));
        sample
    }
}

fn text(field: &Field) -> Result<&str, TableError> {
    let text = std::str::from_utf8(&field.content);
    text.map_err(|_| malformed(field.position, TableProblem::Encoding))
}

fn read_number(field: &Field, last: Option<Last>) -> Result<u32, TableError> {
    let text = text(field)?;
    let error = |problem| malformed(field.position, problem);
    let number = parse_integer(text).ok_or_else(|| error(TableProblem::Number(shown(text))))?;
    if let Some(Last {
        number: previous, ..
    }) = last
        && missing(previous, number).is_none()
    {
        return Err(error(TableProblem::NumberOrder { previous, number }));
    }
    Ok(number)
}

/// Returns a time in microseconds, rounded down.
fn read_time(field: &Field, unit: Unit) -> Result<u64, TableError> {
    let text = text(field)?;
    let time = match unit {
        Unit::Microseconds => text.trim().parse().ok(),
        Unit::Seconds => parse_seconds(text),
    };
    time.ok_or_else(|| malformed(field.position, TableProblem::Time(shown(text))))
}

fn read_value(field: &Field, value_type: Type) -> Result<Value, TableError> {
    let text = text(field)?;
    let value = match value_type {
        Type::Float => parse_float(text).map(Value::Float),
        Type::Int => parse_integer(text).map(Value::Int),
        Type::Bool => match parse_integer::<u8>(text) {
            Some(0) => Some(Value::Bool(false)),
            Some(1) => Some(Value::Bool(true)),
            _ => None,
        },
    };
    value.ok_or_else(|| {
        let text = shown(text);
        malformed(field.position, TableProblem::Value { value_type, text })
    })
}

fn malformed(position: Position, problem: TableProblem) -> TableError {
    TableError::Format { position, problem }
}

impl fmt::Display for TableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "[io error]: Cannot read table: {error}"),
            Self::Format { position, problem } => {
                let Position { line, column } = position;
                write!(f, "[format error]: {problem}, line {line}, column {column}")
            }
        }
    }
}

impl fmt::Display for TableProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Encoding => f.write_str("Invalid text, expected UTF-8"),
            Self::Columns => f.write_str(
                "Invalid columns, expected number (optional), time_us or time, and channels",
            ),
            Self::Name(name) if name.is_empty() => f.write_str("Missing channel name"),
            Self::Name(name) => write!(
                f,
                "Invalid channel name {name}, expected 1 to {MAX_NAME_BYTES} bytes without 0x00"
            ),
            Self::Channels(error) => error.fmt(f),
            Self::FieldCount { expected, found } => {
                write!(f, "Expected {expected} fields, found {found}")
            }
            Self::Number(text) => write!(f, "Invalid sample number {text}"),
            Self::NumberOrder { previous, number } => {
                write!(f, "Invalid sample number {number} after {previous}")
            }
            Self::Time(text) => write!(f, "Invalid time {text}"),
            Self::FirstTime => f.write_str("Invalid time of first sample, expected 0"),
            Self::TimeOrder => f.write_str("Invalid time, before that of previous sample"),
            Self::TimeStep(step) => write!(
                f,
                "Invalid time, {step} us after previous sample, expected at most {}",
                u32::MAX
            ),
            Self::Value { value_type, text } => write!(f, "Invalid {value_type} {text}"),
        }
    }
}

impl Error for TableError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Format { .. } => None,
        }
    }
}

impl From<io::Error> for TableError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
