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

//! Image of the internal disk of the native firmware: a FAT12 file system that
//! the process serves as `/int`.
//!
//! The image depends on the paths and contents alone. The serial number and the
//! times are the constants of the images that the build of the firmware makes.

mod name;
mod tree;
mod volume;

use std::error::Error;
use std::fmt;

use nf_core::Shown;

use tree::Directory;

/// Disk image with files, of the size that the firmware reserves.
#[derive(Clone, PartialEq, Eq)]
pub struct Image(Vec<u8>);

/// Reason why files do not make an image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageError {
    /// A part of the path is empty, is longer than 255 bytes, ends with a dot
    /// or a space, or has a character other than printable ASCII without
    /// `"*:<>?\|`.
    Path(String),
    /// Two paths differ at most in case, or the path of a file is the directory
    /// of another one.
    Duplicate(String),
    /// The files with their directories need more bytes than the disk has.
    Size { needed: usize, available: usize },
}

impl Image {
    /// Bytes of an image, the size of the disk.
    pub const BYTES: usize = volume::SECTORS * volume::SECTOR_BYTES;

    /// Builds the image of files, given as path below `/int` and content. `/`
    /// separates the directories of a path. The order of the files does not
    /// matter.
    pub fn new<'a>(
        files: impl IntoIterator<Item = (&'a str, &'a [u8])>,
    ) -> Result<Self, ImageError> {
        let mut root = Directory::default();
        for (path, content) in files {
            root.insert(path, content)?;
        }
        volume::write(&root).map(Self)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Image").finish_non_exhaustive()
    }
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(path) => write!(f, "[image error]: Invalid path {}", Shown(path)),
            Self::Duplicate(path) => write!(f, "[image error]: Duplicate path {}", Shown(path)),
            Self::Size { needed, available } => write!(
                f,
                "[image error]: Files too large, {needed} bytes on disk of {available}"
            ),
        }
    }
}

impl Error for ImageError {}
