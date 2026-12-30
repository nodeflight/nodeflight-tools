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

//! Histories for the tests.

// Every test binary compiles the module and uses a part of it.
#![allow(dead_code)]

use std::num::{NonZeroU32, NonZeroUsize};
use std::ops::RangeInclusive;
use std::time::Duration;

use nf_record::{Channel, Channels, Header, Name, Type, Value};
use nf_trace::{Cause, Gap, History, Live, Piece, Sample};

/// The whole time axis.
pub const ALL: RangeInclusive<Duration> = Duration::ZERO..=Duration::MAX;

pub fn header(channels: &[(&str, Type)]) -> Header {
    let channels = channels.iter().map(|(text, value_type)| Channel {
        name: Name::new(*text).expect("name is valid"),
        value_type: *value_type,
    });
    Header::new(Channels::new(channels.collect()).expect("channels are valid"))
}

pub fn ms(time: u64) -> Duration {
    Duration::from_millis(time)
}

pub fn limit(samples: usize) -> NonZeroUsize {
    NonZeroUsize::new(samples).expect("limit is not 0")
}

pub fn columns(count: u32) -> NonZeroU32 {
    NonZeroU32::new(count).expect("number is not 0")
}

pub fn device(missing: u32) -> Option<Gap> {
    let missing = NonZeroU32::new(missing)?;
    let cause = Cause::Device;
    Some(Gap { missing, cause })
}

/// Returns a sample of one `float`.
pub fn float(time: Duration, value: f32) -> Sample {
    Sample {
        time,
        values: vec![Value::Float(value)],
        gap: None,
    }
}

pub fn after(gap: Option<Gap>, sample: Sample) -> Sample {
    Sample { gap, ..sample }
}

/// Returns a trace with a run at 0 of the channel `a` of type `float`.
pub fn floats(limit_samples: usize, samples: &[Sample]) -> Live {
    let mut live = Live::new(limit(limit_samples));
    live.begin(header(&[("a", Type::Float)]), Duration::ZERO);
    push(&mut live, samples);
    live
}

pub fn push(live: &mut Live, samples: &[Sample]) {
    for sample in samples {
        live.push(sample).expect("sample follows");
    }
}

/// Returns the times in milliseconds and the values of lines.
pub fn points(pieces: &[Piece]) -> Vec<Vec<(u128, f64)>> {
    let points = |piece: &Piece| {
        let points = piece.iter();
        points
            .map(|point| (point.time.as_millis(), point.value))
            .collect()
    };
    pieces.iter().map(points).collect()
}

pub fn numbers(history: &History) -> Vec<u32> {
    let samples = history.runs().flat_map(|run| run.samples(ALL));
    samples.map(|sample| sample.number()).collect()
}
