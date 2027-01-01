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

//! Framing of the device side, written from the specification apart from
//! [`crate::frame`].

/// Computes the CRC bit by bit.
fn crc(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0xffff;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            let carry = crc & 0x8000 != 0;
            crc <<= 1;
            if carry {
                crc ^= 0x1021;
            }
        }
    }
    crc
}

/// Returns the stuffed packet and CRC with the frame boundary.
pub fn frame(packet: &[u8]) -> Vec<u8> {
    let mut bytes = packet.to_vec();
    bytes.extend(crc(packet).to_be_bytes());
    let mut frame = Vec::new();
    for byte in bytes {
        if [0x7e, 0x7d, 0x17, 0x19].contains(&byte) {
            frame.push(0x7d);
            frame.push(byte ^ 0x20);
        } else {
            frame.push(byte);
        }
    }
    frame.push(0x7e);
    frame
}

/// Returns the packet of a frame without its boundary, or `None` if the
/// receiver drops it.
pub fn unframe(frame: &[u8]) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut input = frame.iter();
    while let Some(&byte) = input.next() {
        // An escape as the last byte is the abort sequence.
        bytes.push(if byte == 0x7d {
            input.next()? ^ 0x20
        } else {
            byte
        });
    }
    let end = bytes.len().checked_sub(2)?;
    let sent = bytes.split_off(end);
    (crc(&bytes).to_be_bytes() == sent[..]).then_some(bytes)
}
