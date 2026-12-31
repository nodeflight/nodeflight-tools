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

//! Samples of a record.

use std::io::Read;
use std::num::{NonZeroU32, NonZeroUsize};
use std::time::Duration;

use nf_record::{ReadError, Reader, missing};

use crate::history::History;
use crate::sample::{Cause, Gap, Sample};

/// Samples of a record, from its first one on.
#[derive(Debug)]
pub struct File {
    name: String,
    history: History,
    ending: Ending,
}

/// Reason why the samples of a file end.
#[derive(Debug)]
pub enum Ending {
    /// The file has no further samples.
    Complete,
    /// The file has more samples than the limit.
    Limit,
    /// The file ends within a sample, which is left out.
    Cut,
    /// The file is damaged after the samples, or cannot be read further.
    Damaged(ReadError),
}

impl File {
    /// Reads a record up to `limit` samples. An error after the header ends the
    /// samples and keeps those before it.
    ///
    /// Reading happens in small parts: a file goes through a
    /// [`BufReader`](std::io::BufReader).
    pub fn read(
        name: impl Into<String>,
        input: impl Read,
        limit: NonZeroUsize,
    ) -> Result<Self, ReadError> {
        let mut reader = Reader::new(input)?;
        let mut history = History::new(limit);
        let ending = fill(&mut history, &mut reader, limit);
        Ok(Self {
            name: name.into(),
            history,
            ending,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Places the first sample at a time of the axis. A record does not tell when its
    /// source has begun.
    #[must_use]
    pub fn begin_at(mut self, start: Duration) -> Self {
        self.history.begin_at(start);
        self
    }

    /// Returns a history of one run, which starts at 0 unless
    /// [`begin_at`](Self::begin_at) has placed it.
    pub fn history(&self) -> &History {
        &self.history
    }

    pub fn ending(&self) -> &Ending {
        &self.ending
    }
}

fn fill(history: &mut History, reader: &mut Reader<impl Read>, limit: NonZeroUsize) -> Ending {
    let header = reader.header().clone();
    let mut samples = reader.by_ref().peekable();
    // A record can start at any number.
    let first = match samples.peek() {
        Some(Ok(sample)) => sample.number,
        Some(Err(_)) | None => 0,
    };
    history.begin(header, Duration::ZERO, first);
    let mut last = None;
    let mut time = Duration::ZERO;
    for (index, sample) in samples.enumerate() {
        let sample = match sample {
            Ok(_) if index == limit.get() => return Ending::Limit,
            Ok(sample) => sample,
            Err(error) => return Ending::Damaged(error),
        };
        time += Duration::from_micros(sample.time_us.into());
        let missing = last.and_then(|last| missing(last, sample.number));
        let gap = missing.and_then(NonZeroU32::new).map(|missing| Gap {
            missing,
            cause: Cause::Unknown,
        });
        last = Some(sample.number);
        let result = history.push(&Sample {
            time,
            values: sample.values,
            gap,
        });
        debug_assert_eq!(result, Ok(()), "the reader checks the samples");
    }
    if reader.is_cut() {
        Ending::Cut
    } else {
        Ending::Complete
    }
}
