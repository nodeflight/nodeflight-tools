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

//! Backup files: the content of a flash with a header.
//!
//! The header has lines of a keyword and its value, in a fixed order, and ends
//! with an empty line. The bytes of the flash follow. `sha256` covers all bytes
//! before its line and the flash.

use std::fmt;

use nf_core::digest::Digest;
use nf_dfu::Layout;
use nfcp::state::ChipId;

use super::flash;

const FORMAT: &str = "nodeflight-backup 1";

/// Limit of the header. A file that is no backup has no empty line to find.
const MAX_HEADER: usize = 4096;

/// Reason why a file is no backup to restore. `Display` writes the headline of an
/// error, without its code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupError {
    /// The file has no header of a backup.
    OtherFile,
    /// The format has another version.
    UnknownVersion,
    /// The header does not follow the format, or does not fit the flash.
    InvalidHeader,
    /// The content differs from its digest.
    Damaged,
    /// The backup has no program that starts.
    IncompleteProgram,
}

impl fmt::Display for BackupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::OtherFile => "Expected backup of flash",
            Self::UnknownVersion => "Unknown version of backup",
            Self::InvalidHeader => "Invalid header of backup",
            Self::Damaged => "Damaged backup, differs from its digest",
            Self::IncompleteProgram => "Incomplete program in backup",
        })
    }
}

impl std::error::Error for BackupError {}

/// Content of a whole flash and the board that it is from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backup {
    pub target: String,
    pub board: Option<String>,
    pub chip_id: Option<ChipId>,
    pub layout: Layout,
    /// As many bytes as the layout has.
    pub flash: Vec<u8>,
}

impl Backup {
    /// Returns the build ID of the program; `None` for another firmware and for
    /// an incomplete program.
    pub fn build_id(&self) -> Option<String> {
        flash::build_id(&self.flash)
    }

    /// Returns the file.
    pub fn encode(&self) -> Vec<u8> {
        // The header has one line per value.
        let line = |text: &str| text.replace(char::is_control, " ");
        let mut header = format!("{FORMAT}\ntarget {}\n", line(&self.target));
        for (keyword, value) in [
            ("board", &self.board),
            ("build-id", &self.build_id()),
            ("chip-id", &self.chip_id.as_ref().map(chip_digits)),
        ] {
            if let Some(value) = value {
                header.push_str(&format!("{keyword} {}\n", line(value)));
            }
        }
        header.push_str(&format!("layout {}\n", self.layout));
        let digest = digest(header.as_bytes(), &self.flash);
        header.push_str(&format!("sha256 {digest}\n\n"));
        let mut file = header.into_bytes();
        file.extend(&self.flash);
        file
    }

    /// Reads a file.
    pub fn parse(bytes: &[u8]) -> Result<Self, BackupError> {
        let head = &bytes[..bytes.len().min(MAX_HEADER)];
        let end = head.windows(2).position(|pair| pair == b"\n\n");
        let header = end.and_then(|end| std::str::from_utf8(&bytes[..=end]).ok());
        let header = header.filter(|header| header.starts_with("nodeflight-backup "));
        let header = header.ok_or(BackupError::OtherFile)?;
        let flash = &bytes[header.len() + 1..];

        let mut lines = header.lines();
        if lines.next() != Some(FORMAT) {
            return Err(BackupError::UnknownVersion);
        }
        let mut lines = lines.peekable();
        let mut value = |keyword: &str| {
            let value = lines.peek()?.strip_prefix(keyword)?.strip_prefix(' ')?;
            lines.next();
            Some(value.to_owned())
        };
        let invalid = BackupError::InvalidHeader;
        let target = value("target").ok_or(invalid)?;
        let board = value("board");
        let build_id = value("build-id");
        let chip_id = value("chip-id");
        let layout = value("layout").and_then(|text| text.parse::<Layout>().ok());
        let layout = layout.ok_or(invalid)?;
        let expected = value("sha256").and_then(|text| Digest::parse(&text));
        let expected = expected.ok_or(invalid)?;
        if lines.next().is_some() {
            return Err(invalid);
        }
        let covered = header.find("\nsha256 ").ok_or(invalid)? + 1;
        if flash.len() != layout.size() || digest(&header.as_bytes()[..covered], flash) != expected
        {
            return Err(BackupError::Damaged);
        }
        let chip_id = match chip_id {
            Some(digits) => Some(chip_of(&digits).ok_or(invalid)?),
            None => None,
        };
        let backup = Self {
            target,
            board,
            chip_id,
            layout,
            flash: flash.to_vec(),
        };
        if backup.build_id() != build_id {
            return Err(invalid);
        }
        Ok(backup)
    }
}

/// Returns the chip ID as the file has it: lowercase digits with the bytes in the order of
/// their addresses, which is not the form that `ChipId` prints.
fn chip_digits(chip: &ChipId) -> String {
    let bytes = chip.as_bytes().iter();
    bytes.map(|byte| format!("{byte:02x}")).collect()
}

/// Reads [`chip_digits`].
fn chip_of(digits: &str) -> Option<ChipId> {
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    };
    let (pairs, rest) = digits.as_bytes().as_chunks::<2>();
    let bytes = pairs
        .iter()
        .map(|&[high, low]| Some(digit(high)? << 4 | digit(low)?));
    let bytes: Vec<u8> = bytes.collect::<Option<_>>()?;
    ChipId::new(&bytes).filter(|_| rest.is_empty())
}

fn digest(header: &[u8], flash: &[u8]) -> Digest {
    Digest::of([header, flash].concat())
}

/// Returns the default name of a file. The digest makes it unique.
pub fn file_name(target: &str, file: &[u8]) -> String {
    let digest = Digest::of(file).to_string();
    let target: String = target
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    format!("nodeflight-{target}-{}.nfbackup", &digest[..12])
}

#[cfg(test)]
mod tests {
    use nf_core::digest::Digest;
    use nfcp::state::ChipId;

    use super::{Backup, BackupError};

    fn backup() -> Backup {
        Backup {
            target: "stm32f746xg".to_owned(),
            board: Some("Test board".to_owned()),
            chip_id: None,
            layout: "0x08000000 1K 2K".parse().unwrap(),
            flash: (0..3072u32).map(|n| (n % 253) as u8).collect(),
        }
    }

    #[test]
    fn a_file_reads_back() {
        let backup = backup();
        let file = backup.encode();
        let header = b"nodeflight-backup 1\ntarget stm32f746xg\nboard Test board\n\
            layout 0x08000000 1K 2K\nsha256 ";
        assert!(file.starts_with(header));
        assert_eq!(Backup::parse(&file), Ok(backup));
    }

    /// Returns a file with the line `chip-id <digits>`, built without the encoder.
    fn file_of_chip(digits: &str) -> Vec<u8> {
        let flash = backup().flash;
        let header = format!(
            "nodeflight-backup 1\ntarget stm32f746xg\nboard Test board\nchip-id {digits}\n\
             layout 0x08000000 1K 2K\n"
        );
        let digest = Digest::of([header.as_bytes(), &flash].concat());
        [format!("{header}sha256 {digest}\n\n").as_bytes(), &flash].concat()
    }

    #[test]
    fn a_file_has_the_chip_id_in_the_order_of_the_addresses() {
        let file = file_of_chip("01020304050607080a0b0c0d");
        let chip = ChipId::new(&[1, 2, 3, 4, 5, 6, 7, 8, 0xa, 0xb, 0xc, 0xd]).unwrap();
        assert_eq!(chip.to_string(), "0D0C0B0A0807060504030201");
        let read = Backup::parse(&file).unwrap();
        assert_eq!(read.chip_id, Some(chip));
        assert_eq!(read.encode(), file);
    }

    #[test]
    fn a_chip_id_of_another_form_is_no_header() {
        for digits in ["0D0C0B0A0807060504030201", "010", "+1", "xy", ""] {
            let read = Backup::parse(&file_of_chip(digits));
            assert_eq!(read, Err(BackupError::InvalidHeader), "{digits}");
        }
    }

    #[test]
    fn every_damaged_byte_is_found() {
        let mut backup = backup();
        backup.chip_id = ChipId::new(&[1, 0xab]);
        let file = backup.encode();
        for place in 0..file.len() {
            let mut file = file.clone();
            file[place] ^= 1;
            assert!(Backup::parse(&file).is_err(), "byte {place}");
        }
        for length in [0, 10, 100, file.len() - 1] {
            assert!(Backup::parse(&file[..length]).is_err(), "{length} bytes");
        }
    }

    #[test]
    fn a_line_break_in_a_name_makes_no_line() {
        let mut backup = backup();
        backup.board = Some("a\nchip-id b".to_owned());
        let read = Backup::parse(&backup.encode()).unwrap();
        assert_eq!(read.board.as_deref(), Some("a chip-id b"));
        assert_eq!(read.chip_id, None);
    }
}
