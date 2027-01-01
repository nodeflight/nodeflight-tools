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

//! Framing of packets on a byte stream: CRC-16, byte stuffing and frame
//! boundaries (section 4 of the specification).

/// Byte that ends a frame.
const BOUNDARY: u8 = 0x7e;
/// Byte before an escaped byte.
const ESCAPE: u8 = 0x7d;
/// Difference between a byte and its escaped form.
const ESCAPE_XOR: u8 = 0x20;
const XON: u8 = 0x17;
const XOFF: u8 = 0x19;
const CRC_SIZE: usize = 2;

/// Bytes that end the current frame of the receiver as invalid.
pub const ABORT: [u8; 2] = [ESCAPE, BOUNDARY];

/// Largest packet that a host accepts, without CRC and framing.
pub const MAX_PACKET: usize = 65535;

const CRC_TABLE: [u16; 256] = {
    let mut table = [0; 256];
    let mut index = 0;
    while index < table.len() {
        let mut crc = (index as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
            bit += 1;
        }
        table[index] = crc;
        index += 1;
    }
    table
};

/// Computes the CRC-16/IBM-3740 of `data`.
///
/// Its start value is not 0. The CRC of a packet and its CRC is 0, so a lost
/// boundary or 0x00 before a frame would pass the check otherwise.
pub fn crc16(data: &[u8]) -> u16 {
    data.iter().fold(0xffff, |crc: u16, byte| {
        let [high, _] = crc.to_be_bytes();
        (crc << 8) ^ CRC_TABLE[usize::from(high ^ byte)]
    })
}

/// Returns the frame of `packet`: the packet and its CRC, stuffed, and the
/// boundary.
pub fn encode(packet: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(packet.len() + packet.len() / 16 + 8);
    for &byte in packet.iter().chain(&crc16(packet).to_be_bytes()) {
        match byte {
            BOUNDARY | ESCAPE | XON | XOFF => frame.extend([ESCAPE, byte ^ ESCAPE_XOR]),
            _ => frame.push(byte),
        }
    }
    frame.push(BOUNDARY);
    frame
}

/// Outcome of the bytes up to a frame boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Received {
    /// Packet with a correct CRC, without the CRC.
    Packet(Vec<u8>),
    /// Bytes without a packet.
    Dropped(Dropped),
}

/// Reason to drop the bytes up to a frame boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dropped {
    /// The bytes before the first boundary, whose start is unknown.
    Unsynchronized,
    /// The abort sequence.
    Aborted,
    /// Fewer bytes than a CRC.
    Short,
    /// The CRC does not match.
    Checksum,
    /// A packet of more than [`MAX_PACKET`] bytes.
    Oversized,
}

#[derive(Debug)]
enum State {
    Unsynchronized,
    Frame { bytes: Vec<u8>, escaped: bool },
    Oversized,
}

impl State {
    fn start() -> Self {
        Self::Frame {
            bytes: Vec::new(),
            escaped: false,
        }
    }
}

/// Incremental decoder of a received byte stream. Memory use is bounded by
/// [`MAX_PACKET`].
#[derive(Debug)]
pub struct Decoder {
    state: State,
}

impl Decoder {
    /// Creates a decoder that drops the bytes up to the first boundary.
    pub fn new() -> Self {
        Self {
            state: State::Unsynchronized,
        }
    }

    /// Takes the next byte. Returns an outcome at each boundary, except after
    /// an empty frame.
    pub fn push(&mut self, byte: u8) -> Option<Received> {
        if byte == BOUNDARY {
            return match std::mem::replace(&mut self.state, State::start()) {
                State::Unsynchronized => Some(Received::Dropped(Dropped::Unsynchronized)),
                State::Oversized => Some(Received::Dropped(Dropped::Oversized)),
                State::Frame { escaped: true, .. } => Some(Received::Dropped(Dropped::Aborted)),
                State::Frame { bytes, .. } if bytes.is_empty() => None,
                State::Frame { bytes, .. } => Some(check(bytes)),
            };
        }
        if let State::Frame { bytes, escaped } = &mut self.state {
            if *escaped {
                bytes.push(byte ^ ESCAPE_XOR);
                *escaped = false;
            } else if byte == ESCAPE {
                *escaped = true;
            } else {
                bytes.push(byte);
            }
            if bytes.len() > MAX_PACKET + CRC_SIZE {
                self.state = State::Oversized;
            }
        }
        None
    }
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

/// Checks and removes the CRC of an unstuffed frame.
fn check(mut bytes: Vec<u8>) -> Received {
    let Some((packet, crc)) = bytes.split_last_chunk::<CRC_SIZE>() else {
        return Received::Dropped(Dropped::Short);
    };
    if crc16(packet) != u16::from_be_bytes(*crc) {
        return Received::Dropped(Dropped::Checksum);
    }
    bytes.truncate(bytes.len() - CRC_SIZE);
    Received::Packet(bytes)
}
