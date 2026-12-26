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

//! Class `FILE`: files on the volumes of the device (section 7.3 of the
//! specification).

use std::fmt;

use crate::error::DecodeError;
use crate::fields::Fields;
use crate::operation::{Operation, ReplyError, after_status, status_only};
use crate::packet::Class;

/// Longest path in bytes.
pub const MAX_PATH: usize = 60;

/// Largest range of one [`Checksum`] request in bytes.
pub const MAX_CHECKSUM_RANGE: u32 = 65536;

/// Bytes of a [`Read`] response besides the data.
pub(crate) const READ_OVERHEAD: u16 = 8;
/// Bytes of a [`Write`] request besides the data.
pub(crate) const WRITE_OVERHEAD: u16 = 11;

/// Reason why text is no path or volume name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathError {
    TooLong {
        length: usize,
        max: usize,
    },
    NotAbsolute,
    /// The root is a directory only for a listing.
    Root,
    /// An empty component, `.`, `..`, or a separator at the end.
    Component,
    /// `\`, 0x00, or `/` in a volume name.
    Character,
    /// The directory leaves no room for the name of a temporary file.
    NoTemporaryName,
}

impl fmt::Display for PathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[path error]: ")?;
        match self {
            Self::TooLong { length, max } => {
                write!(f, "Path too long: {length} bytes, at most {max}")
            }
            Self::NotAbsolute => f.write_str("Expected path with leading /"),
            Self::Root => f.write_str("Root directory not allowed"),
            Self::Component => f.write_str("Empty, . or .. component in path"),
            Self::Character => f.write_str("Invalid character in path"),
            Self::NoTemporaryName => f.write_str("Directory path too long for temporary file"),
        }
    }
}

impl std::error::Error for PathError {}

/// Absolute path of a volume, or of a file or directory on it, such as
/// `/ext/nf/main.nfnet`. At most [`MAX_PATH`] bytes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DevicePath(String);

impl DevicePath {
    /// Checks and creates a path.
    pub fn new(path: impl Into<String>) -> Result<Self, PathError> {
        let path = path.into();
        let relative = path.strip_prefix('/').ok_or(PathError::NotAbsolute)?;
        if relative.is_empty() {
            return Err(PathError::Root);
        }
        if path.len() > MAX_PATH {
            return Err(PathError::TooLong {
                length: path.len(),
                max: MAX_PATH,
            });
        }
        if path.contains(['\\', '\0']) {
            return Err(PathError::Character);
        }
        if relative
            .split('/')
            .any(|name| matches!(name, "" | "." | ".."))
        {
            return Err(PathError::Component);
        }
        Ok(Self(path))
    }

    /// Returns the path of the entry `name` of this directory.
    pub fn join(&self, name: &str) -> Result<Self, PathError> {
        Self::new(format!("{self}/{name}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the path for the new content of this file until it is complete:
    /// the suffix is replaced by `.tmp`, or by `.new` for a `.tmp` file. A name
    /// that does not fit is cut before the suffix.
    ///
    /// Files whose names differ in the suffix only have the same path.
    pub fn temporary(&self) -> Result<Self, PathError> {
        let is_temporary = self.0.to_ascii_lowercase().ends_with(".tmp");
        self.with_suffix(if is_temporary { ".new" } else { ".tmp" })
    }

    /// Returns the path with `suffix`, which includes its dot, in place of the
    /// suffix of the name. A name that does not fit is cut before the suffix.
    pub fn with_suffix(&self, suffix: &str) -> Result<Self, PathError> {
        let name_start = self.0.rfind('/').map_or(0, |slash| slash + 1);
        let (directory, name) = self.0.split_at(name_start);
        let stem = name.rfind('.').map_or(name, |dot| &name[..dot]);
        let room = (MAX_PATH - directory.len())
            .checked_sub(suffix.len())
            .ok_or(PathError::NoTemporaryName)?;
        let stem = &stem[..stem.floor_char_boundary(room)];
        Self::new(format!("{directory}{stem}{suffix}"))
    }
}

impl fmt::Display for DevicePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Directory of a [`List`] request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Directory<'a> {
    /// The volumes.
    Root,
    Path(&'a DevicePath),
}

impl<'a> From<&'a DevicePath> for Directory<'a> {
    fn from(path: &'a DevicePath) -> Self {
        Self::Path(path)
    }
}

/// Name of a volume, 1 to 59 bytes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VolumeName(String);

impl VolumeName {
    /// Checks and creates a name.
    pub fn new(name: impl Into<String>) -> Result<Self, PathError> {
        let name = name.into();
        let max = MAX_PATH - 1;
        match name.len() {
            0 => Err(PathError::Component),
            length if length > max => Err(PathError::TooLong { length, max }),
            _ if name.contains(['/', '\0']) => Err(PathError::Character),
            _ => Ok(Self(name)),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// File or directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    File { size: u32 },
    Directory,
}

/// Type and access of a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attributes {
    pub kind: Kind,
    /// The file or its volume cannot be written.
    pub read_only: bool,
}

const READ_ONLY: u8 = 1 << 0;
const NAME_CUT: u8 = 1 << 1;

/// Takes an entry; `None` after the end of a directory. The second value is the
/// flags.
fn decode_entry(fields: &mut Fields<'_>) -> Result<Option<(Attributes, u8)>, DecodeError> {
    let kind = fields.u8()?;
    let flags = fields.u8()?;
    let size = fields.u32()?;
    let kind = match kind {
        0 => return Ok(None),
        1 => Kind::File { size },
        2 => Kind::Directory,
        value => {
            return Err(DecodeError::UnknownValue {
                field: "entry type",
                value: value.into(),
            });
        }
    };
    let read_only = flags & READ_ONLY != 0;
    Ok(Some((Attributes { kind, read_only }, flags)))
}

/// Requests the attributes of a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stat<'a> {
    pub path: &'a DevicePath,
}

impl Operation for Stat<'_> {
    type Reply = Attributes;
    const CLASS: Class = Class::FILE;
    const OP: u8 = 0;
    const NAME: &'static str = "FILE STAT";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.extend(self.path.0.as_bytes());
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<Attributes, ReplyError> {
        let mut fields = after_status(payload)?;
        let entry = decode_entry(&mut fields)?;
        fields.end()?;
        let (attributes, _) = entry.ok_or(DecodeError::UnknownValue {
            field: "entry type",
            value: 0,
        })?;
        Ok(attributes)
    }
}

/// Requests an entry of a directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct List<'a> {
    pub index: u16,
    pub directory: Directory<'a>,
}

/// Name of a directory entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryName {
    Whole(String),
    /// Start of a name that does not fit the packet.
    Cut(String),
}

/// Entry of a directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: EntryName,
    pub attributes: Attributes,
}

impl Operation for List<'_> {
    /// `None` after the last entry.
    type Reply = Option<Entry>;
    const CLASS: Class = Class::FILE;
    const OP: u8 = 1;
    const NAME: &'static str = "FILE LIST";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.extend(self.index.to_be_bytes());
        payload.extend(match self.directory {
            Directory::Root => b"/",
            Directory::Path(path) => path.0.as_bytes(),
        });
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<Option<Entry>, ReplyError> {
        let mut fields = after_status(payload)?;
        let Some((attributes, flags)) = decode_entry(&mut fields)? else {
            fields.end()?;
            return Ok(None);
        };
        let name = fields.name()?;
        Ok(Some(Entry {
            name: if flags & NAME_CUT != 0 {
                EntryName::Cut(name)
            } else {
                EntryName::Whole(name)
            },
            attributes,
        }))
    }
}

/// Access of an [`Open`] request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Read,
    /// Creates the file, or empties an existing one. Allows reads as well.
    Write,
}

/// Opens a file and closes the file that was open. The reply is its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Open<'a> {
    pub mode: Mode,
    pub path: &'a DevicePath,
}

impl Operation for Open<'_> {
    type Reply = u32;
    const CLASS: Class = Class::FILE;
    const OP: u8 = 2;
    const NAME: &'static str = "FILE OPEN";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.push(match self.mode {
            Mode::Read => 0,
            Mode::Write => 1,
        });
        payload.extend(self.path.0.as_bytes());
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<u32, ReplyError> {
        let mut fields = after_status(payload)?;
        let size = fields.u32()?;
        fields.end()?;
        Ok(size)
    }
}

/// Reads a chunk of the open file. The reply holds at most `length` bytes, with
/// a checked CRC-32, and none at the end of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Read {
    pub offset: u32,
    pub length: u16,
}

impl Operation for Read {
    type Reply = Vec<u8>;
    const CLASS: Class = Class::FILE;
    const OP: u8 = 3;
    const NAME: &'static str = "FILE READ";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.extend(self.offset.to_be_bytes());
        payload.extend(self.length.to_be_bytes());
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<Vec<u8>, ReplyError> {
        let mut fields = after_status(payload)?;
        let crc32 = fields.u32()?;
        let data = fields.data();
        if let Some(extra) = data.len().checked_sub(usize::from(self.length) + 1) {
            return Err(DecodeError::TooLong { extra: extra + 1 }.into());
        }
        if crc32fast::hash(data) != crc32 {
            return Err(DecodeError::ChunkChecksum.into());
        }
        Ok(data.to_vec())
    }
}

/// Writes a chunk of the open file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Write<'a> {
    pub offset: u32,
    pub data: &'a [u8],
}

impl Operation for Write<'_> {
    type Reply = ();
    const CLASS: Class = Class::FILE;
    const OP: u8 = 4;
    const NAME: &'static str = "FILE WRITE";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.extend(self.offset.to_be_bytes());
        payload.extend(crc32fast::hash(self.data).to_be_bytes());
        payload.extend(self.data);
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<(), ReplyError> {
        status_only(payload)
    }
}

/// Closes the open file, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Close;

impl Operation for Close {
    type Reply = ();
    const CLASS: Class = Class::FILE;
    const OP: u8 = 5;
    const NAME: &'static str = "FILE CLOSE";

    fn encode_payload(&self, _payload: &mut Vec<u8>) {}

    fn decode_reply(&self, payload: &[u8]) -> Result<(), ReplyError> {
        status_only(payload)
    }
}

/// Treatment of an existing target of a [`Rename`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Existing {
    Keep,
    /// Removes the target before the rename. The device does not do both in one
    /// step.
    Replace,
}

/// Renames a file or directory within its volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rename<'a> {
    pub from: &'a DevicePath,
    pub to: &'a DevicePath,
    pub existing: Existing,
}

impl Operation for Rename<'_> {
    type Reply = ();
    const CLASS: Class = Class::FILE;
    const OP: u8 = 6;
    const NAME: &'static str = "FILE RENAME";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.push(match self.existing {
            Existing::Keep => 0,
            Existing::Replace => 1,
        });
        payload.extend(self.from.0.as_bytes());
        payload.push(0);
        payload.extend(self.to.0.as_bytes());
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<(), ReplyError> {
        status_only(payload)
    }
}

/// Removes a file or an empty directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Remove<'a> {
    pub path: &'a DevicePath,
}

impl Operation for Remove<'_> {
    type Reply = ();
    const CLASS: Class = Class::FILE;
    const OP: u8 = 7;
    const NAME: &'static str = "FILE REMOVE";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.extend(self.path.0.as_bytes());
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<(), ReplyError> {
        status_only(payload)
    }
}

/// Creates a directory in an existing one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MakeDirectory<'a> {
    pub path: &'a DevicePath,
}

impl Operation for MakeDirectory<'_> {
    type Reply = ();
    const CLASS: Class = Class::FILE;
    const OP: u8 = 8;
    const NAME: &'static str = "FILE MKDIR";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.extend(self.path.0.as_bytes());
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<(), ReplyError> {
        status_only(payload)
    }
}

/// Requests the CRC-32 of a range of a stored file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checksum<'a> {
    pub offset: u32,
    pub length: u32,
    pub path: &'a DevicePath,
}

/// Reply to [`Checksum`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Covered {
    /// Bytes of the range: up to the end of the file, `length` of the request
    /// and [`MAX_CHECKSUM_RANGE`].
    pub length: u32,
    pub crc32: u32,
}

impl Operation for Checksum<'_> {
    type Reply = Covered;
    const CLASS: Class = Class::FILE;
    const OP: u8 = 9;
    const NAME: &'static str = "FILE CHECKSUM";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.extend(self.offset.to_be_bytes());
        payload.extend(self.length.to_be_bytes());
        payload.extend(self.path.0.as_bytes());
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<Covered, ReplyError> {
        let mut fields = after_status(payload)?;
        let covered = Covered {
            length: fields.u32()?,
            crc32: fields.u32()?,
        };
        fields.end()?;
        Ok(covered)
    }
}

/// Hands a volume to the USB host of the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Export<'a> {
    pub volume: &'a VolumeName,
}

impl Operation for Export<'_> {
    type Reply = ();
    const CLASS: Class = Class::FILE;
    const OP: u8 = 10;
    const NAME: &'static str = "FILE EXPORT";

    fn encode_payload(&self, payload: &mut Vec<u8>) {
        payload.extend(self.volume.0.as_bytes());
    }

    fn decode_reply(&self, payload: &[u8]) -> Result<(), ReplyError> {
        status_only(payload)
    }
}
