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

//! Programs and disk images for the tests.

// Every test binary compiles the module and uses a part of it.
#![allow(dead_code)]

pub mod disk;

use std::env;
use std::io::{self, Write};

/// Makes a missing program an error, whatever its value.
const REQUIRED: &str = "NF_SIM_REQUIRE_PROGRAMS";

/// Returns whether the search path has a program. Without it, the test `test`
/// is to be skipped.
pub fn has_program(test: &str, program: &str) -> bool {
    let path = env::var_os("PATH").unwrap_or_default();
    let is_found = env::split_paths(&path).any(|directory| directory.join(program).is_file());
    if !is_found {
        skip(test, program);
    }
    is_found
}

/// Reports a skipped test, past the capture of the test harness.
fn skip(test: &str, missing: &str) {
    assert!(env::var_os(REQUIRED).is_none(), "missing {missing}");
    let _ = writeln!(io::stderr(), "skipped {test}: missing {missing}");
}
