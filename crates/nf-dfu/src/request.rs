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

//! DFU requests of the client.
//!
//! The fields are private and the constructors belong to this crate, so an
//! implementation of [`Device`](crate::Device) can send requests and not make
//! any.

/// `bRequest` of the DFU requests (table 1).
const DNLOAD: u8 = 1;
const UPLOAD: u8 = 2;
const GETSTATUS: u8 = 3;
const CLRSTATUS: u8 = 4;
const GETSTATE: u8 = 5;
const ABORT: u8 = 6;

/// First byte of the commands in a `DFU_DNLOAD` with block 0 (section 5).
const SET_ADDRESS: u8 = 0x21;
const ERASE: u8 = 0x41;

/// Block of a data transfer at the address pointer itself: the address is
/// `(block - 2) * size + pointer` (sections 4.1 and 5.1).
const FIRST_BLOCK: u16 = 2;

/// Class request to the interface with data from the host, or without data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Out {
    request: u8,
    value: u16,
    data: Vec<u8>,
}

impl Out {
    fn new(request: u8, value: u16, data: Vec<u8>) -> Self {
        Self {
            request,
            value,
            data,
        }
    }

    pub(crate) fn set_address(address: u32) -> Self {
        Self::command(SET_ADDRESS, address)
    }

    /// Erases the sector that contains `address`. The address is a part of the
    /// command: one without it erases the whole flash (section 5.3).
    pub(crate) fn erase_sector(address: u32) -> Self {
        Self::command(ERASE, address)
    }

    fn command(command: u8, address: u32) -> Self {
        let mut data = vec![command];
        data.extend(address.to_le_bytes());
        Self::new(DNLOAD, 0, data)
    }

    /// Writes data at the address pointer.
    ///
    /// # Panics
    ///
    /// Panics without data: such a request leaves the boot loader.
    pub(crate) fn write(data: &[u8]) -> Self {
        assert!(!data.is_empty(), "write has data");
        Self::new(DNLOAD, FIRST_BLOCK, data.to_vec())
    }

    /// Leaves the boot loader for the program at the address pointer
    /// (section 5.5).
    pub(crate) fn leave() -> Self {
        Self::new(DNLOAD, 0, Vec::new())
    }

    pub(crate) fn clear_status() -> Self {
        Self::new(CLRSTATUS, 0, Vec::new())
    }

    pub(crate) fn abort() -> Self {
        Self::new(ABORT, 0, Vec::new())
    }

    /// Returns `bRequest`.
    pub fn request(&self) -> u8 {
        self.request
    }

    /// Returns `wValue`.
    pub fn value(&self) -> u16 {
        self.value
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }
}

/// Class request to the interface with data from the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct In {
    request: u8,
    value: u16,
    length: u16,
}

impl In {
    pub(crate) const STATUS: Self = Self {
        request: GETSTATUS,
        value: 0,
        length: 6,
    };

    pub(crate) const STATE: Self = Self {
        request: GETSTATE,
        value: 0,
        length: 1,
    };

    /// Reads the block `index`, counted from the address pointer in steps of
    /// `length`.
    pub(crate) fn read(index: u16, length: u16) -> Self {
        Self {
            request: UPLOAD,
            value: FIRST_BLOCK + index,
            length,
        }
    }

    /// Returns `bRequest`.
    pub fn request(&self) -> u8 {
        self.request
    }

    /// Returns `wValue`.
    pub fn value(&self) -> u16 {
        self.value
    }

    /// Returns `wLength`.
    pub fn length(&self) -> u16 {
        self.length
    }
}
