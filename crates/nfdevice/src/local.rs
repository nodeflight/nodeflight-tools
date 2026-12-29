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

//! Files of the host.

use std::fs;
use std::io::{self, Read};
use std::path::Path;

pub use nf_device::local::{create, replace};

use crate::failure::Failure;

/// Returns whether `path` stands for stdin or stdout.
pub fn is_standard_stream(path: &Path) -> bool {
    path == Path::new("-")
}

pub fn read(path: &Path) -> Result<Vec<u8>, Failure> {
    let bytes = if is_standard_stream(path) {
        let mut bytes = Vec::new();
        io::stdin().read_to_end(&mut bytes).map(|_| bytes)
    } else {
        fs::read(path)
    };
    bytes.map_err(|error| nf_device::Failure::Read(path.to_owned(), error).into())
}
