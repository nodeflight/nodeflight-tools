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

use nf_sim::{Image, SimulatedTime, Stimulus, Stop};

use crate::Failure;
use crate::cli::RunArgs;

/// Runs a simulation. Returns the paths of the records, which are in the empty
/// directory `output`. Without them, the log of the firmware goes to `log`.
#[cfg(target_os = "linux")]
pub fn run(
    arguments: &RunArgs,
    image: &Image,
    duration: SimulatedTime,
    inputs: &[Stimulus],
    output: &Path,
    stop: &Stop,
    log: &mut dyn Write,
) -> Result<Vec<PathBuf>, Failure> {
    use nf_sim::{Batch, End, Launcher, RunError};

    use crate::cli::LAUNCH;

    // This program, also after its file is replaced.
    let launcher = Launcher {
        program: Path::new("/proc/self/exe"),
        arguments: &[LAUNCH],
    };
    let batch = Batch {
        program: &arguments.firmware,
        launcher: Some(launcher),
        image,
        duration,
        inputs,
        output,
        limit: arguments.time_limit,
        stop,
    };
    let running = batch.start();
    let report = running
        .and_then(|running| running.wait())
        .map_err(|error| match error {
            RunError::Stopped => Failure::Stopped,
            error => Failure::Run(error.to_string()),
        })?;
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
    _arguments: &RunArgs,
    _image: &Image,
    _duration: SimulatedTime,
    _inputs: &[Stimulus],
    _output: &Path,
    _stop: &Stop,
    _log: &mut dyn Write,
) -> Result<Vec<PathBuf>, Failure> {
    let error = "[platform error]: Unsupported platform, expected Linux";
    Err(Failure::Run(error.to_owned()))
}
