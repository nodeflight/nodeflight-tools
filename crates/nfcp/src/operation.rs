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

//! Requests and their replies.

use crate::error::{DecodeError, Failure};
use crate::fields::Fields;
use crate::packet::{Call, Class};

/// Request of a class, with the type of its reply.
pub trait Operation {
    /// Contents of a successful reply.
    type Reply;

    const CLASS: Class;
    const OP: u8;
    /// Class and operation as the specification writes them, such as
    /// `FILE OPEN`.
    const NAME: &'static str;

    /// Appends the payload of the request.
    fn encode_payload(&self, payload: &mut Vec<u8>);

    /// Decodes the payload of the response.
    fn decode_reply(&self, payload: &[u8]) -> Result<Self::Reply, ReplyError>;

    /// Returns what identifies the request with the sequence number `seq`.
    fn call(&self, seq: u8) -> Call {
        Call {
            class: Self::CLASS,
            op: Self::OP,
            seq,
        }
    }

    /// Returns the packet of the request.
    fn encode(&self, seq: u8) -> Vec<u8> {
        let mut packet = self.call(seq).request_header().to_vec();
        self.encode_payload(&mut packet);
        packet
    }
}

/// Response without a result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyError {
    /// The device reports a failure.
    Failure(Failure),
    /// The payload does not follow the specification.
    Decode(DecodeError),
}

impl From<DecodeError> for ReplyError {
    fn from(error: DecodeError) -> Self {
        Self::Decode(error)
    }
}

/// Reads the status byte and returns the fields after it.
pub(crate) fn after_status(payload: &[u8]) -> Result<Fields<'_>, ReplyError> {
    let mut fields = Fields::new(payload);
    match Failure::from_code(fields.u8()?) {
        None => Ok(fields),
        Some(failure) => Err(ReplyError::Failure(failure)),
    }
}

/// Decodes a response that holds a status only.
pub(crate) fn status_only(payload: &[u8]) -> Result<(), ReplyError> {
    Ok(after_status(payload)?.end()?)
}
