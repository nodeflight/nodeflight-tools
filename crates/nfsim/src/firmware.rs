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

//! Run of the native firmware, on Linux.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nf_sim::{Image, SimulatedTime, Stimulus};

use crate::Failure;

/// Runs a simulation. Returns the paths of the records, which are in the empty
/// directory `output`. Without them, the log of the firmware goes to `log`.
#[cfg(target_os = "linux")]
pub fn run(
    program: &Path,
    image: &Image,
    duration: SimulatedTime,
    inputs: &[Stimulus],
    output: &Path,
    limit: Duration,
    log: &mut dyn Write,
) -> Result<Vec<PathBuf>, Failure> {
    use nf_sim::{Batch, End};

    let batch = Batch {
        program,
        image,
        duration,
        inputs,
        output,
        limit,
    };
    let running = batch.start();
    let report = running
        .and_then(|running| running.wait())
        .map_err(|error| Failure::Run(error.to_string()))?;
    if let End::Finished { records } = report.end {
        return Ok(records);
    }
    // The log tells how far the firmware came. Without a working stderr, the exit
    // code is all that is left.
    let _ = log.write_all(report.log.text.as_bytes());
    Err(Failure::Run(report.end.to_string()))
}

/// Reports that the platform cannot run the firmware.
#[cfg(not(target_os = "linux"))]
pub fn run(
    _program: &Path,
    _image: &Image,
    _duration: SimulatedTime,
    _inputs: &[Stimulus],
    _output: &Path,
    _limit: Duration,
    _log: &mut dyn Write,
) -> Result<Vec<PathBuf>, Failure> {
    let error = "[platform error]: Unsupported platform, expected Linux";
    Err(Failure::Run(error.to_owned()))
}
