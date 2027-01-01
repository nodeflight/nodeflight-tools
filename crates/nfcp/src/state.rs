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

//! Class `STATE`: what the device runs and how it runs (section 7.5 of the
//! specification).

use std::fmt;
use std::num::NonZeroU32;
use std::time::Duration;

use crate::error::DecodeError;
use crate::fields::{Fields, lossy};
use crate::identity::Identity;
use crate::operation::{Operation, ReplyError, after_status};
use crate::packet::Class;

/// Requests the identity block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetIdentity;

impl Operation for GetIdentity {
    type Reply = Identity;
    const CLASS: Class = Class::STATE;
    const OP: u8 = 0;
    const NAME: &'static str = "STATE GET_IDENTITY";

    fn encode_payload(&self, _payload: &mut Vec<u8>) {}

    fn decode_reply(&self, payload: &[u8]) -> Result<Identity, ReplyError> {
        let mut fields = after_status(payload)?;
        let identity = Identity::decode(&mut fields)?;
        fields.end()?;
        Ok(identity)
    }
}

/// Requests the load status of the configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetLoad;

/// Load of the configuration, with the number of its stages that started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Load {
    pub status: LoadStatus,
    /// Stages whose schedules have started, without the one that failed. A stopped load with a
    /// started stage is a degraded run: the started stages go on.
    pub stages: u16,
}

/// Load status of the configuration. The device cuts a path that does not fit
/// the packet at its end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadStatus {
    Loading,
    Complete,
    /// The file could not be opened.
    StoppedAtFile {
        path: String,
        reason: String,
    },
    /// The line was rejected.
    StoppedAtLine {
        path: String,
        line: NonZeroU32,
        reason: String,
    },
    /// A link does not resolve at the end of its stage.
    StoppedAtLink {
        reason: String,
    },
    /// A schedule has no period source at the end of its stage.
    StoppedAtSchedule {
        reason: String,
    },
}

impl Operation for GetLoad {
    type Reply = Load;
    const CLASS: Class = Class::STATE;
    const OP: u8 = 1;
    const NAME: &'static str = "STATE GET_LOAD";

    fn encode_payload(&self, _payload: &mut Vec<u8>) {}

    fn decode_reply(&self, payload: &[u8]) -> Result<Load, ReplyError> {
        let mut fields = after_status(payload)?;
        let state = fields.u8()?;
        let stages = fields.u16()?;
        let line = fields.u32()?;
        let split = |fields: Fields<'_>| {
            let text = fields.data();
            let end = text.iter().position(|&byte| byte == 0);
            let end = end.ok_or(DecodeError::TooShort)?;
            Ok::<_, DecodeError>((lossy(&text[..end]), lossy(&text[end + 1..])))
        };
        let status = match state {
            0 => {
                fields.end()?;
                LoadStatus::Loading
            }
            1 => {
                fields.end()?;
                LoadStatus::Complete
            }
            2 => {
                let (path, reason) = split(fields)?;
                match NonZeroU32::new(line) {
                    Some(line) => LoadStatus::StoppedAtLine { path, line, reason },
                    None => LoadStatus::StoppedAtFile { path, reason },
                }
            }
            3 => LoadStatus::StoppedAtLink {
                reason: split(fields)?.1,
            },
            4 => LoadStatus::StoppedAtSchedule {
                reason: split(fields)?.1,
            },
            state => {
                return Err(ReplyError::Decode(DecodeError::UnknownValue {
                    field: "load state",
                    value: state.into(),
                }));
            }
        };
        Ok(Load { status, stages })
    }
}

/// Requests uptime and heap use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetHealth;

/// Reply to [`GetHealth`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Health {
    /// Time since the start of the device; wraps after 49.7 days.
    pub uptime: Duration,
    /// Size of the heap in bytes.
    pub heap_size: u32,
    /// Bytes of the heap in use.
    pub heap_used: u32,
    pub reset_cause: ResetCause,
}

/// Reason of the last start of the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetCause {
    /// The device cannot tell, or the specification does not define its number.
    Unknown,
    PowerOn,
    BrownOut,
    Pin,
    Software,
    Watchdog,
}

impl From<u8> for ResetCause {
    fn from(code: u8) -> Self {
        match code {
            1 => Self::PowerOn,
            2 => Self::BrownOut,
            3 => Self::Pin,
            4 => Self::Software,
            5 => Self::Watchdog,
            _ => Self::Unknown,
        }
    }
}

/// Writes the name that the log of the device has.
impl fmt::Display for ResetCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unknown => "unknown",
            Self::PowerOn => "power-on",
            Self::BrownOut => "brown-out",
            Self::Pin => "pin",
            Self::Software => "software",
            Self::Watchdog => "watchdog",
        })
    }
}

impl Operation for GetHealth {
    type Reply = Health;
    const CLASS: Class = Class::STATE;
    const OP: u8 = 2;
    const NAME: &'static str = "STATE GET_HEALTH";

    fn encode_payload(&self, _payload: &mut Vec<u8>) {}

    fn decode_reply(&self, payload: &[u8]) -> Result<Health, ReplyError> {
        let mut fields = after_status(payload)?;
        let uptime = Duration::from_millis(fields.u32()?.into());
        let heap_size = fields.u32()?;
        let heap_used = fields.u32()?;
        // The first firmware versions have no cause of the last start.
        if fields.is_empty() {
            return Err(DecodeError::OldFirmware.into());
        }
        let health = Health {
            uptime,
            heap_size,
            heap_used,
            reset_cause: fields.u8()?.into(),
        };
        fields.end()?;
        Ok(health)
    }
}

/// Requests the timing of a schedule by number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetSchedule {
    pub index: u16,
}

/// Reply to [`GetSchedule`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleReply {
    /// Number of schedules.
    pub count: u16,
    pub schedule: Schedule,
}

/// Schedule with its timing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    /// The device cuts a name that does not fit the packet.
    pub name: String,
    pub timing: Timing,
}

/// Timing of a schedule. An execution time exists from the first run on, a
/// period from the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timing {
    NotRun,
    RunOnce {
        execution: Spans,
    },
    Running {
        /// Number of runs, 2 or more.
        runs: u32,
        period: Spans,
        execution: Spans,
    },
}

/// Last and largest value of a duration, with a resolution of 1 µs. Durations
/// of 2^32 µs or more wrap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spans {
    pub last: Duration,
    pub max: Duration,
}

impl Spans {
    fn decode(fields: &mut Fields<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            last: Duration::from_micros(fields.u32()?.into()),
            max: Duration::from_micros(fields.u32()?.into()),
        })
    }
}

impl Operation for GetSchedule {
    type Reply = ScheduleReply;
    const CLASS: Class = Class::STATE;
    const OP: u8 = 3;
    const NAME: &'static str = "STATE GET_SCHEDULE";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.extend(self.index.to_be_bytes());
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<ScheduleReply, ReplyError> {
        let mut fields = after_status(payload)?;
        let count = fields.u16()?;
        let runs = fields.u32()?;
        let period = Spans::decode(&mut fields)?;
        let execution = Spans::decode(&mut fields)?;
        Ok(ScheduleReply {
            count,
            schedule: Schedule {
                name: lossy(fields.data()),
                timing: match runs {
                    0 => Timing::NotRun,
                    1 => Timing::RunOnce { execution },
                    runs => Timing::Running {
                        runs,
                        period,
                        execution,
                    },
                },
            },
        })
    }
}

/// Requests the unique ID of the chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetChipId;

/// Unique ID of a chip, not empty. `Display` writes the USB serial number of the device:
/// the bytes from the last to the first, in capital hexadecimal digits.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChipId(Vec<u8>);

impl ChipId {
    /// Creates an ID; `None` without bytes.
    pub fn new(bytes: &[u8]) -> Option<Self> {
        (!bytes.is_empty()).then(|| Self(bytes.to_vec()))
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Display for ChipId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut bytes = self.0.iter().rev();
        bytes.try_for_each(|byte| write!(f, "{byte:02X}"))
    }
}

impl Operation for GetChipId {
    /// `None` on the native target, which has no chip.
    type Reply = Option<ChipId>;
    const CLASS: Class = Class::STATE;
    const OP: u8 = 4;
    const NAME: &'static str = "STATE GET_CHIP_ID";

    fn encode_payload(&self, _payload: &mut Vec<u8>) {}

    fn decode_reply(&self, payload: &[u8]) -> Result<Option<ChipId>, ReplyError> {
        Ok(ChipId::new(after_status(payload)?.data()))
    }
}
