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

//! Packet header (section 5.1 of the specification).

use crate::error::DecodeError;

const CALL: u8 = 0b10;
const RESP: u8 = 0b01;

/// Functional area of a packet, 0 to 63.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Class(u8);

impl Class {
    pub const MGMT: Self = Self(0);
    pub const CAP: Self = Self(1);
    pub const FILE: Self = Self(2);
    pub const MONITOR: Self = Self(3);
    pub const STATE: Self = Self(4);
    pub const PARAM: Self = Self(5);

    /// Returns the class `number`; `None` above 63.
    pub fn new(number: u8) -> Option<Self> {
        (number < 64).then_some(Self(number))
    }

    /// Returns the class number.
    pub fn number(self) -> u8 {
        self.0
    }
}

/// Class, operation and sequence number of a request, repeated by its reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Call {
    pub class: Class,
    pub op: u8,
    pub seq: u8,
}

impl Call {
    /// Returns the header of the request.
    pub fn request_header(self) -> [u8; 3] {
        [self.class.0 << 2 | CALL, self.op, self.seq]
    }
}

/// Packet, split into header and payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Packet<'a> {
    Request {
        call: Call,
        payload: &'a [u8],
    },
    Response {
        call: Call,
        payload: &'a [u8],
    },
    Information {
        class: Class,
        op: u8,
        payload: &'a [u8],
    },
}

impl<'a> Packet<'a> {
    /// Splits the bytes of a packet.
    pub fn decode(bytes: &'a [u8]) -> Result<Self, DecodeError> {
        let (&[first, op], rest) = bytes.split_first_chunk().ok_or(DecodeError::TooShort)?;
        let class = Class(first >> 2);
        let with_call = || {
            let (&seq, payload) = rest.split_first().ok_or(DecodeError::TooShort)?;
            Ok((Call { class, op, seq }, payload))
        };
        match first & (CALL | RESP) {
            CALL => with_call().map(|(call, payload)| Self::Request { call, payload }),
            0 => Ok(Self::Information {
                class,
                op,
                payload: rest,
            }),
            RESP => Err(DecodeError::ReservedPacketType),
            _ => with_call().map(|(call, payload)| Self::Response { call, payload }),
        }
    }

    /// Returns the bytes of the packet.
    pub fn encode(&self) -> Vec<u8> {
        match *self {
            Self::Request { call, payload } => [&call.request_header(), payload].concat(),
            Self::Response { call, payload } => {
                let [first, op, seq] = call.request_header();
                [&[first | RESP, op, seq], payload].concat()
            }
            Self::Information { class, op, payload } => [&[class.0 << 2, op], payload].concat(),
        }
    }
}
