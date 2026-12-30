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

//! Class `MONITOR`: streams of module outputs and parameters (section 7.4 of the
//! specification).

use std::fmt;
use std::num::NonZeroU16;
use std::time::Duration;

use crate::error::DecodeError;
use crate::fields::{Fields, lossy};
use crate::operation::{Operation, ReplyError, after_status, status_only};
use crate::packet::Class;
use crate::param::{Value, ValueType};

/// Name of a value that a monitor samples: `<instance>.<output>` of a module
/// output, or `@<name>` of a parameter. The instance can hold `/` and further
/// dots.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Source(String);

/// Text that is no [`Source`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidSource;

impl fmt::Display for InvalidSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[source error]: Invalid source, expected <instance>.<output> or @<parameter>")
    }
}

impl std::error::Error for InvalidSource {}

impl Source {
    /// Most bytes of a source: a packet of 128 bytes, which every device
    /// accepts, without the header and the fields of `SET_CHANNEL`.
    pub const MAX: usize = 128 - 3 - 2;

    /// Checks and creates a source.
    pub fn new(name: impl Into<String>) -> Result<Self, InvalidSource> {
        let name = name.into();
        let has_shape = match name.strip_prefix('@') {
            Some(parameter) => !parameter.is_empty(),
            None => name
                .rsplit_once('.')
                .is_some_and(|(instance, output)| !instance.is_empty() && !output.is_empty()),
        };
        let fits = name.len() <= Self::MAX && !name.chars().any(char::is_control);
        (has_shape && fits)
            .then_some(Self(name))
            .ok_or(InvalidSource)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// State of a monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonitorState {
    /// No link has the monitor.
    Free,
    /// A link has the monitor and sets its channels.
    Open,
    Streaming,
}

/// Monitor of the configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Monitor {
    pub index: u8,
    /// Instance name, empty for an unnamed instance. The device cuts a name
    /// that does not fit the packet.
    pub name: String,
    /// Most channels of a stream.
    pub channels: u8,
    /// Size of the buffer in bytes.
    pub buffer: u32,
    pub state: MonitorState,
}

/// Requests a monitor by number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListMonitor {
    pub index: u8,
}

/// Reply to [`ListMonitor`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorReply {
    /// Number of monitors.
    pub count: u8,
    pub monitor: Monitor,
}

impl Operation for ListMonitor {
    type Reply = MonitorReply;
    const CLASS: Class = Class::MONITOR;
    const OP: u8 = 0;
    const NAME: &'static str = "MONITOR LIST";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.push(self.index);
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<MonitorReply, ReplyError> {
        let mut fields = after_status(payload)?;
        let count = fields.u8()?;
        let channels = fields.u8()?;
        let buffer = fields.u32()?;
        let state = match fields.u8()? {
            0 => MonitorState::Free,
            1 => MonitorState::Open,
            2 => MonitorState::Streaming,
            state => {
                return Err(ReplyError::Decode(DecodeError::UnknownValue {
                    field: "monitor state",
                    value: state.into(),
                }));
            }
        };
        Ok(MonitorReply {
            count,
            monitor: Monitor {
                index: self.index,
                name: lossy(fields.data()),
                channels,
                buffer,
                state,
            },
        })
    }
}

/// Takes a monitor and sets its schedule. Ends a stream of the monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenMonitor<'a> {
    pub index: u8,
    /// Samples every n-th run of the schedule.
    pub decimation: NonZeroU16,
    pub schedule: &'a str,
}

impl Operation for OpenMonitor<'_> {
    /// Nominal period of the schedule before the decimation, more than zero;
    /// `None` for a schedule without a period source.
    type Reply = Option<Duration>;
    const CLASS: Class = Class::MONITOR;
    const OP: u8 = 1;
    const NAME: &'static str = "MONITOR OPEN";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.push(self.index);
        payload.extend(self.decimation.get().to_be_bytes());
        payload.extend(self.schedule.as_bytes());
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<Option<Duration>, ReplyError> {
        let mut fields = after_status(payload)?;
        let bits = fields.u32()?;
        fields.end()?;
        let seconds = f32::from_bits(bits);
        if seconds == 0.0 {
            return Ok(None);
        }
        match Duration::try_from_secs_f32(seconds) {
            Ok(period) if !period.is_zero() => Ok(Some(period)),
            _ => Err(ReplyError::Decode(DecodeError::UnknownValue {
                field: "period with bits",
                value: bits,
            })),
        }
    }
}

/// Sets the source of a channel of an open monitor. The reply is the type of
/// its values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetChannel<'a> {
    pub index: u8,
    pub channel: u8,
    pub source: &'a Source,
}

impl Operation for SetChannel<'_> {
    type Reply = ValueType;
    const CLASS: Class = Class::MONITOR;
    const OP: u8 = 2;
    const NAME: &'static str = "MONITOR SET_CHANNEL";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.extend([self.index, self.channel]);
        payload.extend(self.source.0.as_bytes());
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<ValueType, ReplyError> {
        let mut fields = after_status(payload)?;
        let value_type = ValueType::decode(&mut fields)?;
        fields.end()?;
        Ok(value_type)
    }
}

/// Starts the stream of an open monitor. The first [`Frame`] can arrive before
/// the reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartMonitor {
    pub index: u8,
    /// Number of channels, from channel 0 on.
    pub channels: u8,
}

impl Operation for StartMonitor {
    type Reply = ();
    const CLASS: Class = Class::MONITOR;
    const OP: u8 = 3;
    const NAME: &'static str = "MONITOR START";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.extend([self.index, self.channels]);
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<(), ReplyError> {
        status_only(payload)
    }
}

/// Stops the stream of a monitor and frees it. No [`Frame`] of the monitor
/// follows the reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopMonitor {
    pub index: u8,
}

impl Operation for StopMonitor {
    type Reply = ();
    const CLASS: Class = Class::MONITOR;
    const OP: u8 = 4;
    const NAME: &'static str = "MONITOR STOP";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.push(self.index);
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<(), ReplyError> {
        status_only(payload)
    }
}

/// Information packet with consecutive samples of a monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame<'a> {
    pub index: u8,
    /// Number of the first sample; wraps after 2^32 − 1.
    pub number: u32,
    samples: &'a [u8],
}

/// Sample of a [`Frame`].
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    /// Time since the previous sample that the device stored; zero for the
    /// first one of a stream.
    pub elapsed: Duration,
    /// One value per channel.
    pub values: Vec<Value>,
}

impl<'a> Frame<'a> {
    /// Operation number of the packet.
    pub const OP: u8 = 5;

    /// Decodes the payload of the packet, apart from the samples.
    pub fn decode(payload: &'a [u8]) -> Result<Self, DecodeError> {
        let mut fields = Fields::new(payload);
        Ok(Self {
            index: fields.u8()?,
            number: fields.u32()?,
            samples: fields.data(),
        })
    }

    /// Decodes the samples of a stream whose channels have the value types
    /// `types`. Fails unless the frame holds one or more whole samples.
    pub fn samples(
        &self,
        types: impl IntoIterator<Item = ValueType> + Clone,
    ) -> Result<Vec<Sample>, DecodeError> {
        let mut fields = Fields::new(self.samples);
        let mut samples = Vec::new();
        while samples.is_empty() || !fields.is_empty() {
            let elapsed = Duration::from_micros(fields.u32()?.into());
            let values = types
                .clone()
                .into_iter()
                .map(|value_type| Value::decode_as(value_type, &mut fields))
                .collect::<Result<_, _>>()?;
            samples.push(Sample { elapsed, values });
        }
        Ok(samples)
    }
}
