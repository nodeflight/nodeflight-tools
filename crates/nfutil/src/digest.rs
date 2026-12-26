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

//! `nfutil digest`.

use std::io::{self, Write};
use std::path::Path;

use nf_core::Shown;
use nf_core::netlist::{self, DeviceDirectory, Directory, Load};

use crate::check::print_text;
use crate::cli::DigestArgs;
use crate::input;
use crate::{Failure, Status};

/// Loads the configuration and prints its digest.
pub fn run(arguments: &DigestArgs) -> Result<Status, Failure> {
    let start = match input::read(&arguments.file) {
        Ok(start) => start,
        Err(diagnostic) => {
            print_text(&[diagnostic])?;
            return Ok(Status::Findings);
        }
    };
    let mut map = input::path_map(&arguments.maps.maps)?;
    let internal = DeviceDirectory::internal();
    if !map.contains(&internal) && !input::is_stdin(&arguments.file) {
        let own = arguments.file.parent().unwrap_or(Path::new(""));
        map.insert(internal, Directory(own.to_owned()));
    }
    let (loaded, outcome) = match netlist::load(start, &map) {
        Load::Complete(loaded) => (loaded, "load: complete".to_owned()),
        Load::Stopped { loaded, path } => {
            let outcome = format!("load: stopped outside a stage at {}, line 0", Shown(&path));
            (loaded, outcome)
        }
        Load::Failed(diagnostics) => {
            print_text(&diagnostics)?;
            return Ok(Status::Findings);
        }
    };
    let mut output = if arguments.stream {
        loaded.canonical_stream()
    } else if arguments.params {
        format!("{}\n", loaded.param_digest())
    } else {
        format!("{}\n", loaded.config_digest())
    };
    if arguments.outcome {
        output.push_str(&outcome);
        output.push('\n');
    }
    io::stdout().write_all(output.as_bytes())?;
    Ok(Status::Success)
}
