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

//! Waveforms of a scenario as signals.

use std::error::Error;
use std::fmt;
use std::io::{self, Read};

use nf_core::compile::scenario::{InputValues, ValueSource};
use nf_core::model::{BoolWaveform, FloatWaveform, ProjectPath, Real, RecordedChannel};
use nf_record::{Name, Reader};

use crate::playback::{Playback, PlaybackError};
use crate::signal::{BoolSignal, Chirp, FloatSignal, Signal, Swing, Window};
use crate::value::{Frequency, Level, SimulatedTime, Time, ValueError};

/// Reason why a waveform gives no signal.
#[derive(Debug)]
pub enum WaveformError {
    Value(ValueError),
    /// The record to play back cannot be opened.
    Open {
        path: ProjectPath,
        error: io::Error,
    },
    Playback {
        path: ProjectPath,
        error: PlaybackError,
    },
}

impl From<ValueError> for WaveformError {
    fn from(error: ValueError) -> Self {
        Self::Value(error)
    }
}

/// Returns the signal of an input in a simulation. `open` returns the content of
/// the record to play back.
pub fn signal<R: Read>(
    values: &InputValues<'_>,
    duration: SimulatedTime,
    open: impl FnOnce(&ProjectPath) -> io::Result<R>,
) -> Result<Signal, WaveformError> {
    Ok(match values {
        InputValues::Float(ValueSource::Waveform(waveform)) => {
            float_signal(waveform, duration)?.into()
        }
        InputValues::Float(ValueSource::Playback(channel)) => {
            FloatSignal::Playback(playback(channel, open, Playback::<f32>::read)?).into()
        }
        InputValues::Bool(ValueSource::Waveform(waveform)) => bool_signal(waveform)?.into(),
        InputValues::Bool(ValueSource::Playback(channel)) => {
            BoolSignal::Playback(playback(channel, open, Playback::<bool>::read)?).into()
        }
    })
}

/// Opens a record, and reads a channel of it with `read`.
fn playback<R: Read, T>(
    source: &RecordedChannel,
    open: impl FnOnce(&ProjectPath) -> io::Result<R>,
    read: impl FnOnce(Reader<R>, &Name, Time) -> Result<Playback<T>, PlaybackError>,
) -> Result<Playback<T>, WaveformError> {
    let path = &source.path.value;
    let record = open(path).map_err(|error| WaveformError::Open {
        path: path.clone(),
        error,
    })?;
    let failed = |error| WaveformError::Playback {
        path: path.clone(),
        error,
    };
    let record = Reader::new(record).map_err(|error| failed(PlaybackError::Read(error)))?;
    let channel = Name::new(source.channel.value.as_str()).expect("names of channels agree");
    let start = Time::from_seconds(source.start.value.exact())?;
    read(record, &channel, start).map_err(failed)
}

fn bool_signal(waveform: &BoolWaveform) -> Result<BoolSignal, ValueError> {
    Ok(match waveform {
        BoolWaveform::Constant(value) => BoolSignal::Constant(value.value),
        BoolWaveform::Switch { from, times } => {
            let times = times.iter();
            let times = times.map(|time| Time::from_seconds(time.value.exact()));
            BoolSignal::Switch {
                from: from.value,
                times: times.collect::<Result<_, _>>()?,
            }
        }
    })
}

fn float_signal(
    waveform: &FloatWaveform,
    duration: SimulatedTime,
) -> Result<FloatSignal, ValueError> {
    let time = |value: &Real| Time::from_seconds(value.exact());
    let level = |value: &Real| Level::new(value.exact());
    let frequency = |value: &Real| Frequency::from_hertz(value.exact());
    let swing = |amplitude: &Real, offset: &Real| Swing::new(amplitude.exact(), offset.exact());
    Ok(match waveform {
        FloatWaveform::Constant(value) => FloatSignal::Constant(level(&value.value)?),
        FloatWaveform::Step { at, from, to } => FloatSignal::Step {
            at: time(&at.value)?,
            from: level(&from.value)?,
            to: level(&to.value)?,
        },
        FloatWaveform::Ramp {
            at,
            until,
            from,
            to,
        } => FloatSignal::Ramp {
            window: Window::new(time(&at.value)?, time(&until.value)?)?,
            from: level(&from.value)?,
            to: level(&to.value)?,
        },
        FloatWaveform::Sine {
            frequency: hertz,
            amplitude,
            offset,
        } => FloatSignal::Sine {
            frequency: frequency(&hertz.value)?,
            swing: swing(&amplitude.value, &offset.value)?,
        },
        FloatWaveform::Chirp {
            first,
            last,
            amplitude,
            offset,
        } => FloatSignal::Chirp(Chirp {
            from: frequency(&first.value)?,
            to: frequency(&last.value)?,
            duration,
            swing: swing(&amplitude.value, &offset.value)?,
        }),
    })
}

impl fmt::Display for WaveformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Value(error) => error.fmt(f),
            Self::Open { path, error } => write!(f, "[io error]: Cannot read {path}: {error}"),
            Self::Playback { path, error } => write!(f, "{error} in {path}"),
        }
    }
}

impl Error for WaveformError {}
