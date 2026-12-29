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

//! Byte stream between host and device.

use std::io;
use std::time::Duration;

/// Byte stream to a device, such as a serial port.
///
/// An error of `read` or `write` means that the stream is gone, as after the
/// removal of a USB port. The client reports it and uses the stream again only
/// after a successful [`reopen`](Self::reopen).
pub trait Transport {
    /// Reads at least one byte into the non-empty `buffer` and returns the
    /// number of bytes, or waits for `timeout` and returns 0. Returns the bytes
    /// that are available, without waiting for a full buffer.
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize>;

    /// Writes all of `bytes`.
    fn write(&mut self, bytes: &[u8]) -> io::Result<()>;

    /// Closes the stream and opens it again, in one attempt. A port that does
    /// not exist yet is an error; the client tries again until its own timeout. An
    /// implementation can look for a device that has moved to another port.
    fn reopen(&mut self) -> io::Result<()>;
}

impl<T: Transport + ?Sized> Transport for Box<T> {
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        (**self).read(buffer, timeout)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        (**self).write(bytes)
    }

    fn reopen(&mut self) -> io::Result<()> {
        (**self).reopen()
    }
}
