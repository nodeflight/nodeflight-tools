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

//! Intel HEX files.

/// Data of a file at its addresses, in the order of the records.
pub type Records = Vec<(u32, Vec<u8>)>;

/// Reads a file. The error is a headline with the number of the line.
pub fn parse(text: &[u8]) -> Result<Records, String> {
    let mut records = Vec::new();
    let mut base = 0;
    let mut lines = text.split(|&byte| byte == b'\n').enumerate();
    for (index, line) in &mut lines {
        let number = index + 1;
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        let bytes = decode(line).ok_or_else(|| format!("Invalid record in line {number}"))?;
        let sum = bytes.iter().fold(0u8, |sum, &byte| sum.wrapping_add(byte));
        if sum != 0 {
            return Err(format!("Invalid checksum in line {number}"));
        }
        let unknown = || format!("Unknown record in line {number}");
        let &[length, high, low, kind, ref data @ .., _] = bytes.as_slice() else {
            return Err(unknown());
        };
        if data.len() != length.into() {
            return Err(format!("Invalid length in line {number}"));
        }
        match (kind, data) {
            (0, data) => {
                let offset = u32::from(u16::from_be_bytes([high, low]));
                let start = u32::checked_add(base, offset).ok_or_else(unknown)?;
                records.push((start, data.to_vec()));
            }
            (1, []) => {
                if lines.any(|(_, line)| !line.trim_ascii().is_empty()) {
                    return Err(format!("Unexpected data after line {number}"));
                }
                return Ok(records);
            }
            (2, &[a, b]) => base = u32::from(u16::from_be_bytes([a, b])) << 4,
            (4, &[a, b]) => base = u32::from(u16::from_be_bytes([a, b])) << 16,
            // Start addresses. The chip takes them from its vector table.
            (3 | 5, [_, _, _, _]) => {}
            _ => return Err(unknown()),
        }
    }
    Err("Missing end record".to_owned())
}

/// Decodes the digits after the colon.
fn decode(line: &[u8]) -> Option<Vec<u8>> {
    let (pairs, []) = line.strip_prefix(b":")?.as_chunks::<2>() else {
        return None;
    };
    let mut bytes = Vec::with_capacity(pairs.len());
    for &[high, low] in pairs {
        bytes.push(digit(high)? << 4 | digit(low)?);
    }
    Some(bytes)
}

fn digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn records_have_their_addresses() {
        let text = b":020000040800F2\r\n:04000000DEADBEEFC4\n:020000021000EC\n:0100100055 9A\n";
        assert_eq!(parse(text), Err("Invalid record in line 4".to_owned()));
        let text = b":020000040800F2\r\n:04000000DEADBEEFC4\n:020000021000EC\n\
            :01001000559A\n:0400000508000101ED\n:00000001FF\n\n";
        let expected = vec![
            (0x0800_0000, vec![0xde, 0xad, 0xbe, 0xef]),
            (0x0001_0010, vec![0x55]),
        ];
        assert_eq!(parse(text), Ok(expected));
    }

    #[test]
    fn damaged_files() {
        for (text, error) in [
            (&b""[..], "Missing end record"),
            (b":04000000DEADBEEFC4\n", "Missing end record"),
            (b":04000000DEADBEEFC5\n", "Invalid checksum in line 1"),
            (b":03000000DEADBEEFC5\n", "Invalid length in line 1"),
            (b":0000\n", "Unknown record in line 1"),
            (b":00000006FA\n", "Unknown record in line 1"),
            (b":0000\xff\xff", "Invalid record in line 1"),
            (
                b":00000001FF\n:00000001FF\n",
                "Unexpected data after line 1",
            ),
        ] {
            assert_eq!(parse(text), Err(error.to_owned()));
        }
    }
}
