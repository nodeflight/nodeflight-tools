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

//! Errors of the protocol and the client.

use std::{fmt, io};

use crate::file::{DevicePath, PathError};
use crate::mgmt::{BootLoaderRefusal, RejectionKind, ResetRefusal, SessionId};
use crate::monitor::Source;
use crate::operation::Operation;
use crate::state::ChipId;

/// Status code of a response other than `OK` (section 6 of the
/// specification).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Invalid,
    NotFound,
    Exists,
    ReadOnly,
    Denied,
    Busy,
    NotOpen,
    Range,
    Type,
    Checksum,
    Io,
    Full,
    NoSession,
    Blocked,
    /// Code that the specification reserves.
    Unknown(u8),
}

impl Failure {
    /// Returns the failure of a status code; `None` for `OK`.
    pub fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => return None,
            1 => Self::Invalid,
            2 => Self::NotFound,
            3 => Self::Exists,
            4 => Self::ReadOnly,
            5 => Self::Denied,
            6 => Self::Busy,
            7 => Self::NotOpen,
            8 => Self::Range,
            9 => Self::Type,
            10 => Self::Checksum,
            11 => Self::Io,
            12 => Self::Full,
            13 => Self::NoSession,
            14 => Self::Blocked,
            code => Self::Unknown(code),
        })
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Invalid => "Malformed request",
            Self::NotFound => "Not found",
            Self::Exists => "Target exists",
            Self::ReadOnly => "Read-only volume or file",
            Self::Denied => "Not allowed for this object",
            Self::Busy => "In use",
            Self::NotOpen => "Not open",
            Self::Range => "Offset or value outside range",
            Self::Type => "Value type differs from parameter or without monitor",
            Self::Checksum => "Chunk checksum mismatch",
            Self::Io => "Storage error",
            Self::Full => "Storage full",
            Self::NoSession => "Missing session",
            Self::Blocked => "Blocked by prohibit-write input",
            Self::Unknown(code) => return write!(f, "Unknown status {code}"),
        })
    }
}

/// Packet or payload that does not follow the specification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    TooShort,
    /// The response ends before a field that the firmware does not know yet.
    OldFirmware,
    TooLong {
        extra: usize,
    },
    ReservedPacketType,
    /// A field holds a value outside its defined set.
    UnknownValue {
        field: &'static str,
        value: u32,
    },
    InvalidText,
    /// A `CAP` response repeats another object reference than the request.
    OtherObject,
    /// The CRC-32 of a chunk does not match its data.
    ChunkChecksum,
}

impl DecodeError {
    pub(crate) fn unknown_value_type(code: u8) -> Self {
        Self::UnknownValue {
            field: "value type",
            value: code.into(),
        }
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[protocol error]: ")?;
        match self {
            Self::TooShort => f.write_str("Packet too short"),
            Self::OldFirmware => f.write_str("Firmware too old for this program"),
            Self::TooLong { extra } => write!(f, "Unexpected {extra} bytes at end of packet"),
            Self::ReservedPacketType => f.write_str("Reserved packet type"),
            Self::UnknownValue { field, value } => write!(f, "Unknown {field} {value}"),
            Self::InvalidText => f.write_str("Invalid UTF-8 in name"),
            Self::OtherObject => f.write_str("Response for other object"),
            Self::ChunkChecksum => f.write_str("Chunk checksum mismatch"),
        }
    }
}

impl std::error::Error for DecodeError {}

/// Failure of a client operation.
#[derive(Debug)]
pub enum Error {
    /// The byte stream failed. [`Client::reconnect`](crate::Client::reconnect)
    /// opens it again.
    Transport(io::Error),
    /// The device did not answer a request in any of the attempts. Whether it
    /// executed the request is unknown.
    NoReply { operation: &'static str },
    /// Nothing answered the request that opens a session. A device with another protocol
    /// version can be silent as well, and the client cannot tell the causes apart.
    NotOpened,
    /// The device did not answer the requests that keep the session alive.
    LinkLost,
    /// The device opened the session anew, after a restart or a timeout. The
    /// state of the old session, such as its open file, is gone. The session
    /// is usable again.
    SessionRestarted,
    /// The device confirmed each new session without its information.
    NoSessionInformation,
    /// The device speaks another protocol version.
    Version(u8),
    /// The device does not know the class or the operation.
    Rejected {
        operation: &'static str,
        kind: RejectionKind,
    },
    /// The device reports a failure.
    Failure {
        operation: &'static str,
        failure: Failure,
    },
    /// The device refused to restart.
    Reset(ResetRefusal),
    /// The device refused to start its boot loader.
    BootLoader(BootLoaderRefusal),
    /// The device did not return from a restart in time.
    RestartTimeout,
    /// Another chip answers after a reconnection.
    OtherChip {
        expected: ChipId,
        found: Option<ChipId>,
    },
    /// The stream has no further samples: its session ended, or another stream
    /// took its monitor.
    StreamEnded,
    /// The configuration was still loading at the timeout.
    LoadTimeout,
    /// The response does not follow the specification.
    Decode {
        operation: &'static str,
        error: DecodeError,
    },
    /// The device sent no data before the end of the file.
    FileEnded { offset: u32 },
    /// The data exceeds the largest file size of the protocol.
    FileTooLarge,
    /// The stored file differs from the written data, in the range that starts
    /// at `offset`.
    ContentDiffers { offset: u32 },
    /// The directory has more entries than indexes.
    DirectoryTooLong,
    /// A path cannot be used.
    Path(PathError),
}

impl Error {
    /// Returns the status that the device answered.
    pub fn failure(&self) -> Option<Failure> {
        match self {
            Self::Failure { failure, .. } => Some(*failure),
            _ => None,
        }
    }

    /// Reports whether the device is out of reach, so that further requests
    /// fail as well.
    pub(crate) fn is_unreachable(&self) -> bool {
        matches!(self, Self::Transport(_) | Self::LinkLost)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(error) => write!(f, "[transport error]: {error}"),
            Self::NoReply { operation } => write!(f, "[timeout error]: No reply to {operation}"),
            Self::NotOpened => write!(
                f,
                "[timeout error]: No reply to {}: other protocol version possible, \
                 try tool of firmware release",
                SessionId::NAME
            ),
            Self::LinkLost => f.write_str("[link error]: No reply from device"),
            Self::SessionRestarted => {
                f.write_str("[session error]: Session state lost, device restarted or timed out")
            }
            Self::NoSessionInformation => {
                f.write_str("[session error]: Missing session information")
            }
            Self::Version(version) => {
                write!(f, "[version error]: Unsupported protocol version {version}")
            }
            Self::Rejected { operation, kind } => {
                let kind = match kind {
                    RejectionKind::Class => "class",
                    RejectionKind::Operation => "operation",
                };
                write!(f, "[device error]: {operation}: Unknown {kind}")
            }
            Self::Failure { operation, failure } => {
                write!(f, "[device error]: {operation}: {failure}")
            }
            Self::Reset(refusal) => write!(f, "[reset error]: {refusal}"),
            Self::BootLoader(refusal) => write!(f, "[boot loader error]: {refusal}"),
            Self::RestartTimeout => f.write_str("[timeout error]: Device not back after restart"),
            Self::OtherChip { expected, found } => {
                write!(f, "[device error]: Expected chip ID {expected}, found ")?;
                match found {
                    Some(found) => found.fmt(f),
                    None => f.write_str("none"),
                }
            }
            Self::StreamEnded => f.write_str("[stream error]: Stream ended"),
            Self::LoadTimeout => f.write_str("[timeout error]: Configuration still loading"),
            // The text of the source has the code.
            Self::Decode { error, .. } => error.fmt(f),
            Self::FileEnded { offset } => {
                write!(f, "[file error]: Unexpected end of file at offset {offset}")
            }
            Self::FileTooLarge => f.write_str("[file error]: File larger than 4 GiB"),
            Self::ContentDiffers { offset } => write!(
                f,
                "[file error]: Stored file differs in range from offset {offset}"
            ),
            Self::DirectoryTooLong => f.write_str("[file error]: Too many directory entries"),
            Self::Path(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Transport(error) => Some(error),
            Self::Decode { error, .. } => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Transport(error)
    }
}

impl From<PathError> for Error {
    fn from(error: PathError) -> Self {
        Self::Path(error)
    }
}

/// Failure of [`Session::replace_file`](crate::Session::replace_file), with
/// what it left on the device.
#[derive(Debug)]
pub struct ReplaceError {
    pub cause: Error,
    pub outcome: ReplaceOutcome,
}

/// Files on the device after a failed replacement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplaceOutcome {
    /// The target is as before. `leftover` is the temporary file if it could
    /// not be removed.
    Unchanged { leftover: Option<DevicePath> },
    /// The target holds the new content: the device renamed the file, but the
    /// reply did not arrive.
    Replaced,
    /// The device removed the old target and did not rename. `temporary` holds
    /// the new content, checked.
    TargetMissing { temporary: DevicePath },
    /// The device became unreachable during the rename.
    Unknown { temporary: DevicePath },
}

impl fmt::Display for ReplaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.cause.fmt(f)?;
        match &self.outcome {
            ReplaceOutcome::Unchanged { leftover: None } => f.write_str(", target unchanged"),
            ReplaceOutcome::Unchanged {
                leftover: Some(path),
            } => write!(f, ", target unchanged, temporary file {path} left"),
            ReplaceOutcome::Replaced => f.write_str(", target replaced"),
            ReplaceOutcome::TargetMissing { temporary } => {
                write!(f, ", target missing, new content in {temporary}")
            }
            ReplaceOutcome::Unknown { temporary } => {
                write!(f, ", target unknown, temporary file {temporary}")
            }
        }
    }
}

impl std::error::Error for ReplaceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.cause)
    }
}

/// Failure of [`Session::start_stream`](crate::Session::start_stream).
#[derive(Debug)]
pub struct StreamError {
    pub cause: Error,
    pub step: StreamStep,
}

/// Request that failed at the start of a stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamStep {
    /// `MONITOR OPEN` with the schedule.
    Open { schedule: String },
    /// `MONITOR SET_CHANNEL` with the source.
    SetChannel { source: Source },
    /// `MONITOR START`.
    Start,
}

impl fmt::Display for StreamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.cause.fmt(f)?;
        match &self.step {
            StreamStep::Open { schedule } => write!(f, ", schedule {schedule}"),
            StreamStep::SetChannel { source } => write!(f, ", source {source}"),
            StreamStep::Start => Ok(()),
        }
    }
}

impl std::error::Error for StreamError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.cause)
    }
}
