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

//! Sectors of a flash.

use std::fmt;
use std::ops::Range;
use std::str::FromStr;

/// Limit of the number of sectors. A description with a wrong count would
/// otherwise fill the memory.
const MAX_SECTORS: usize = 4096;

/// Sectors of a flash in address order, without gaps. Has one or more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    origin: u32,
    /// Size of each sector, not zero.
    sizes: Vec<u32>,
}

/// Sector of a flash, the smallest part that can be erased.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sector {
    index: usize,
    start: u32,
    size: u32,
}

impl Sector {
    /// Returns the place in the [`Layout`].
    pub fn index(&self) -> usize {
        self.index
    }

    /// Returns the address.
    pub fn start(&self) -> u32 {
        self.start
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    /// Returns the place in the content of the flash.
    pub fn offsets(&self, layout: &Layout) -> Range<usize> {
        let start = (self.start - layout.origin) as usize;
        start..start + self.size as usize
    }
}

/// Text that is no layout of a flash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidLayout;

impl fmt::Display for InvalidLayout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Invalid flash layout")
    }
}

impl std::error::Error for InvalidLayout {}

impl Layout {
    /// Creates a layout from runs of `(size, count)` equal sectors.
    pub fn new(
        origin: u32,
        runs: impl IntoIterator<Item = (u64, u64)>,
    ) -> Result<Self, InvalidLayout> {
        let mut sizes = Vec::new();
        let mut end = u64::from(origin);
        for (size, count) in runs {
            let size = u32::try_from(size).map_err(|_| InvalidLayout)?;
            let count = usize::try_from(count).map_err(|_| InvalidLayout)?;
            if size == 0 || count == 0 || count > MAX_SECTORS - sizes.len() {
                return Err(InvalidLayout);
            }
            end += u64::from(size) * count as u64;
            sizes.extend(std::iter::repeat_n(size, count));
        }
        if sizes.is_empty() || end > u64::from(u32::MAX) {
            return Err(InvalidLayout);
        }
        Ok(Self { origin, sizes })
    }

    /// Reads the sectors from the string of an alternate setting:
    /// `@Internal Flash  /0x08000000/04*032Kg,01*128Kg,03*256Kg`.
    ///
    /// The application note does not define it. The letter after the unit has
    /// the rights to read, erase and write; only `g`, all of them, is accepted.
    pub fn from_description(description: &str) -> Result<Self, InvalidLayout> {
        let mut parts = description.split('/').skip(1);
        let (Some(origin), Some(sectors), None) = (parts.next(), parts.next(), parts.next()) else {
            return Err(InvalidLayout);
        };
        let run = |text: &str| {
            let (count, size) = text.trim().split_once('*')?;
            let size = size.strip_suffix('g')?;
            let (number, unit) = match size.as_bytes().last()? {
                b'K' => (&size[..size.len() - 1], 1 << 10),
                b'M' => (&size[..size.len() - 1], 1 << 20),
                b'B' | b' ' => (&size[..size.len() - 1], 1),
                _ => (size, 1),
            };
            Some((decimal(number)?.checked_mul(unit)?, decimal(count)?))
        };
        let runs: Option<Vec<_>> = sectors.split(',').map(run).collect();
        Self::new(
            hexadecimal(origin.trim()).ok_or(InvalidLayout)?,
            runs.ok_or(InvalidLayout)?,
        )
    }

    /// Returns the first address.
    pub fn origin(&self) -> u32 {
        self.origin
    }

    /// Returns the number of bytes.
    pub fn size(&self) -> usize {
        self.sizes.iter().map(|&size| size as usize).sum()
    }

    /// Returns the sectors in address order.
    pub fn sectors(&self) -> impl Iterator<Item = Sector> {
        let mut start = self.origin;
        self.sizes.iter().enumerate().map(move |(index, &size)| {
            let sector = Sector { index, start, size };
            start += size;
            sector
        })
    }

    /// Returns the address of a place in the content of the flash.
    ///
    /// # Panics
    ///
    /// Panics if the place is beyond the flash.
    pub fn address(&self, offset: usize) -> u32 {
        assert!(offset <= self.size(), "offset is in the flash");
        self.origin + offset as u32
    }
}

fn decimal(text: &str) -> Option<u64> {
    let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    digits.then(|| text.parse().ok())?
}

fn hexadecimal(text: &str) -> Option<u32> {
    let digits = text.strip_prefix("0x")?;
    let valid = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_hexdigit());
    valid.then(|| u32::from_str_radix(digits, 16).ok())?
}

/// Writes the address and the runs of equal sectors: `0x08000000 32K*4 128K`.
impl fmt::Display for Layout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{:08x}", self.origin)?;
        for run in self.sizes.chunk_by(|a, b| a == b) {
            let size = run[0];
            if size % 1024 == 0 {
                write!(f, " {}K", size / 1024)?;
            } else {
                write!(f, " {size}")?;
            }
            if run.len() > 1 {
                write!(f, "*{}", run.len())?;
            }
        }
        Ok(())
    }
}

/// Reads the text that [`Display`](fmt::Display) writes.
impl FromStr for Layout {
    type Err = InvalidLayout;

    fn from_str(text: &str) -> Result<Self, InvalidLayout> {
        let mut words = text.split(' ');
        let origin = words.next().and_then(hexadecimal).ok_or(InvalidLayout)?;
        let run = |word: &str| {
            let (size, count) = word.split_once('*').unwrap_or((word, "1"));
            let (size, unit) = match size.strip_suffix('K') {
                Some(size) => (size, 1024),
                None => (size, 1),
            };
            Some((decimal(size)?.checked_mul(unit)?, decimal(count)?))
        };
        let runs: Option<Vec<_>> = words.map(run).collect();
        Self::new(origin, runs.ok_or(InvalidLayout)?)
    }
}
