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

//! Class `MGMT`: sessions, log messages, rejected packets, restart and boot
//! loader (section 7.1 of the specification).

use std::fmt;

use crate::error::DecodeError;
use crate::fields::{Fields, lossy};
use crate::identity::Identity;
use crate::operation::{Operation, ReplyError};
use crate::packet::{Call, Class};

/// Protocol version of this crate.
pub const VERSION: u8 = 1;

/// Packet size that every device accepts.
pub const MIN_MAX_PACKET: u16 = 128;

/// Opens or refreshes a session, or ends it with the ID 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionId(pub u32);

/// Reply to [`SessionId`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionReply {
    /// The session was open and is refreshed, or is ended.
    Confirmed,
    /// The device opened the session.
    Opened(SessionInformation),
    /// The device opened the session, with another protocol version.
    OtherVersion(u8),
}

/// What the device reports when it opens a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInformation {
    /// Maximum packet size of the device, header and payload, 128 or more.
    pub max_packet: u16,
    pub identity: Identity,
}

impl Operation for SessionId {
    type Reply = SessionReply;
    const CLASS: Class = Class::MGMT;
    const OP: u8 = 0;
    const NAME: &'static str = "MGMT SESSION_ID";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.extend(self.0.to_be_bytes());
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<SessionReply, ReplyError> {
        if payload.is_empty() {
            return Ok(SessionReply::Confirmed);
        }
        let mut fields = Fields::new(payload);
        // Another version may lay out the rest differently.
        let version = fields.u8()?;
        if version != VERSION {
            return Ok(SessionReply::OtherVersion(version));
        }
        let max_packet = fields.u16()?;
        if max_packet < MIN_MAX_PACKET {
            return Err(ReplyError::Decode(DecodeError::UnknownValue {
                field: "maximum packet size",
                value: max_packet.into(),
            }));
        }
        // Later fields follow the identity block and are ignored.
        Ok(SessionReply::Opened(SessionInformation {
            max_packet,
            identity: Identity::decode(&mut fields)?,
        }))
    }
}

/// Restarts the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reset;

/// Reason of a device not to restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetRefusal {
    NoSession,
    /// The prohibit-write input of the device is true.
    Blocked,
    /// Result that the specification reserves.
    Unknown(u8),
}

impl fmt::Display for ResetRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSession => f.write_str("Missing session"),
            Self::Blocked => f.write_str("Blocked by prohibit-write input"),
            Self::Unknown(result) => write!(f, "Unknown result {result}"),
        }
    }
}

impl Operation for Reset {
    /// `Ok` when the device restarts.
    type Reply = Result<(), ResetRefusal>;
    const CLASS: Class = Class::MGMT;
    const OP: u8 = 4;
    const NAME: &'static str = "MGMT RESET";

    fn encode_payload(&self, _payload: &mut Vec<u8>) {}

    fn decode_reply(&self, payload: &[u8]) -> Result<Self::Reply, ReplyError> {
        let mut fields = Fields::new(payload);
        let result = fields.u8()?;
        fields.end()?;
        Ok(match result {
            0 => Ok(()),
            1 => Err(ResetRefusal::NoSession),
            2 => Err(ResetRefusal::Blocked),
            result => Err(ResetRefusal::Unknown(result)),
        })
    }
}

/// Restarts the device in the boot loader of its chip.
///
/// The request is sent once: a repeated one can get
/// [`NoSession`](BootLoaderRefusal::NoSession) although the first took effect.
/// [`Session::start_boot_loader`](crate::Session::start_boot_loader) does so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootLoader;

/// Reason of a device not to start its boot loader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootLoaderRefusal {
    NoSession,
    /// The prohibit-write input of the device is true. The request works once
    /// the input is false.
    Blocked,
    /// The device has no way into a boot loader.
    Unsupported,
    /// Result that the specification reserves.
    Unknown(u8),
}

impl fmt::Display for BootLoaderRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSession => f.write_str("Missing session"),
            Self::Blocked => f.write_str("Blocked by prohibit-write input"),
            Self::Unsupported => f.write_str("Not supported by device"),
            Self::Unknown(result) => write!(f, "Unknown result {result}"),
        }
    }
}

impl Operation for BootLoader {
    /// `Ok` when the device restarts in the boot loader.
    type Reply = Result<(), BootLoaderRefusal>;
    const CLASS: Class = Class::MGMT;
    const OP: u8 = 5;
    const NAME: &'static str = "MGMT BOOTLOADER";

    fn encode_payload(&self, _payload: &mut Vec<u8>) {}

    fn decode_reply(&self, payload: &[u8]) -> Result<Self::Reply, ReplyError> {
        let mut fields = Fields::new(payload);
        let result = fields.u8()?;
        fields.end()?;
        Ok(match result {
            0 => Ok(()),
            1 => Err(BootLoaderRefusal::NoSession),
            2 => Err(BootLoaderRefusal::Blocked),
            3 => Err(BootLoaderRefusal::Unsupported),
            result => Err(BootLoaderRefusal::Unknown(result)),
        })
    }
}

/// Line of the device log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogMessage {
    /// Line of a task.
    Task { task: String, text: String },
    /// Line without the name of a task.
    Text(String),
    /// Message of a context that the specification does not define.
    Unknown { context: u8, data: Vec<u8> },
}

/// Part of a packet that the device rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectionKind {
    Class,
    Operation,
}

/// Report of a packet that the device rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rejection {
    pub kind: RejectionKind,
    /// Header of the packet; the sequence number is 0 for an information
    /// packet.
    pub header: [u8; 3],
}

impl Rejection {
    /// Reports whether the packet was the request `call`.
    pub fn names(&self, call: Call) -> bool {
        self.header == call.request_header()
    }
}

/// Information packet of the class `MGMT`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Information {
    Log(LogMessage),
    Rejection(Rejection),
}

impl Information {
    /// Decodes the payload of the operation `op`.
    pub fn decode(op: u8, payload: &[u8]) -> Result<Self, DecodeError> {
        let mut fields = Fields::new(payload);
        let kind = match op {
            1 => return decode_log(fields).map(Self::Log),
            2 => RejectionKind::Class,
            3 => RejectionKind::Operation,
            op => {
                return Err(DecodeError::UnknownValue {
                    field: "information operation",
                    value: op.into(),
                });
            }
        };
        let header = fields.array()?;
        fields.end()?;
        Ok(Self::Rejection(Rejection { kind, header }))
    }
}

fn decode_log(mut fields: Fields<'_>) -> Result<LogMessage, DecodeError> {
    let context = fields.u8()?;
    let data = fields.data();
    if context != 0 {
        return Ok(LogMessage::Unknown {
            context,
            data: data.to_vec(),
        });
    }
    Ok(match data.iter().position(|&byte| byte == b'\t') {
        Some(tab) => LogMessage::Task {
            task: lossy(&data[..tab]),
            text: lossy(&data[tab + 1..]),
        },
        None => LogMessage::Text(lossy(data)),
    })
}
