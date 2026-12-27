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

use nf_core::model::{ProjectPath, Real, Waveform};
use nf_record::{Name, Reader};

use crate::playback::{Playback, PlaybackError};
use crate::signal::{Chirp, Signal, Swing, Window};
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

/// Returns the signal of a waveform in a simulation. `open` returns the content
/// of the record to play back.
pub fn signal<R: Read>(
    waveform: &Waveform,
    duration: SimulatedTime,
    open: impl FnOnce(&ProjectPath) -> io::Result<R>,
) -> Result<Signal, WaveformError> {
    let time = |value: &Real| Time::from_seconds(value.exact());
    let level = |value: &Real| Level::new(value.exact());
    let frequency = |value: &Real| Frequency::from_hertz(value.exact());
    let swing = |amplitude: &Real, offset: &Real| Swing::new(amplitude.exact(), offset.exact());
    Ok(match waveform {
        Waveform::Constant(value) => Signal::Constant(level(&value.value)?),
        Waveform::Step { at, from, to } => Signal::Step {
            at: time(&at.value)?,
            from: level(&from.value)?,
            to: level(&to.value)?,
        },
        Waveform::Ramp {
            at,
            until,
            from,
            to,
        } => Signal::Ramp {
            window: Window::new(time(&at.value)?, time(&until.value)?)?,
            from: level(&from.value)?,
            to: level(&to.value)?,
        },
        Waveform::Sine {
            frequency: hertz,
            amplitude,
            offset,
        } => Signal::Sine {
            frequency: frequency(&hertz.value)?,
            swing: swing(&amplitude.value, &offset.value)?,
        },
        Waveform::Chirp {
            first,
            last,
            amplitude,
            offset,
        } => Signal::Chirp(Chirp {
            from: frequency(&first.value)?,
            to: frequency(&last.value)?,
            duration,
            swing: swing(&amplitude.value, &offset.value)?,
        }),
        Waveform::Playback {
            path,
            channel,
            start,
        } => {
            let path = &path.value;
            let record = open(path).map_err(|error| WaveformError::Open {
                path: path.clone(),
                error,
            })?;
            let failed = |error| WaveformError::Playback {
                path: path.clone(),
                error,
            };
            let record = Reader::new(record).map_err(|error| failed(PlaybackError::Read(error)))?;
            let channel = Name::new(channel.value.as_str()).expect("names of channels agree");
            let playback = Playback::read(record, &channel, time(&start.value)?);
            Signal::Playback(playback.map_err(failed)?)
        }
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
