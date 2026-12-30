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

//! Process of the native firmware in batch mode.
//!
//! [`Batch::start`] gives the program a temporary directory of its own with the
//! image and the inputs, and [`Running::wait`] returns how the run ended. The
//! environment of the process has the variables of the batch mode alone, with
//! paths relative to that directory, so no message has a path of the machine.
//!
//! The process ends with its [`Running`]. When the program that uses this crate
//! is killed itself, nothing drops the [`Running`]: the process then ends only with a
//! `Launcher`, and the temporary directory stays.

mod capture;
#[cfg(target_os = "linux")]
mod launch;

use std::error::Error;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{self, Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use nf_record::WriteError;
use tempfile::TempDir;

use crate::image::Image;
use crate::stimulus::Stimulus;
use crate::stop::Stop;
use crate::value::SimulatedTime;
use capture::Capture;
pub use capture::{Captured, MAX_CAPTURED_BYTES};
#[cfg(target_os = "linux")]
pub use launch::{Launcher, become_firmware};

/// Names in the temporary directory.
const IMAGE: &str = "l1conf.img";
const INPUTS: &str = "in";
const OUTPUTS: &str = "out";
const RECORD_SUFFIX: &str = "nfrec";

/// Longest time between two looks at the process.
const MAX_PAUSE: Duration = Duration::from_millis(20);

/// Run of the native firmware from time 0 to the end of the simulated time.
#[derive(Debug, Clone)]
pub struct Batch<'a> {
    /// The native program. A relative path starts at the current directory, also
    /// one without a separator.
    pub program: &'a Path,
    /// Program that starts the firmware; without one, it runs on when this program is
    /// killed. The thread that starts the run then has to outlast it.
    #[cfg(target_os = "linux")]
    pub launcher: Option<Launcher<'a>>,
    pub image: &'a Image,
    pub duration: SimulatedTime,
    pub inputs: &'a [Stimulus],
    /// Directory that gets the records of a finished run, missing or empty. Its
    /// parent exists. A run that does not finish leaves it as it is.
    pub output: &'a Path,
    /// Wall-clock time after which the run is ended, from the writing of its inputs on.
    pub limit: Duration,
    /// Ends the run before its time.
    pub stop: &'a Stop,
}

/// Process that runs. Dropping it ends the process and removes its files.
#[derive(Debug)]
pub struct Running {
    // Fields drop in this order: the process ends before its directory goes.
    process: Process,
    log: Capture,
    errors: Capture,
    directory: TempDir,
    output: PathBuf,
    start: Instant,
    limit: Duration,
    stop: Stop,
}

/// Ended run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub end: End,
    /// Standard output of the process, the log.
    pub log: Captured,
    /// Standard error of the process.
    pub errors: Captured,
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// The simulation is complete.
    Finished {
        /// Files in the output directory, one per schedule with recorded
        /// values, sorted.
        records: Vec<PathBuf>,
    },
    /// The program reported an error.
    Failed {
        code: i32,
        /// Last line of the standard error that is not blank; empty without
        /// one.
        message: String,
    },
    /// The process was ended after the wall-clock limit.
    LimitReached(Duration),
    /// A signal that this crate did not send ended the process.
    Killed { signal: i32 },
}

/// Reason why a run has no [`End`].
#[derive(Debug)]
pub enum RunError {
    /// The output directory has files.
    OutputNotEmpty(PathBuf),
    /// [`Stop`] ended the run.
    Stopped,
    /// The inputs took longer than the wall-clock limit.
    LimitReached(Duration),
    /// The program did not start.
    Start { program: PathBuf, error: io::Error },
    /// Another operation of the host failed.
    Host {
        /// Verb and object, such as `write l1conf.img`.
        action: String,
        error: io::Error,
    },
}

impl RunError {
    fn host(action: impl Into<String>) -> impl FnOnce(io::Error) -> Self {
        let action = action.into();
        move |error| Self::Host { action, error }
    }
}

impl Batch<'_> {
    /// Writes the files of the run and starts the process.
    pub fn start(&self) -> Result<Running, RunError> {
        if self.stop.is_requested() {
            return Err(RunError::Stopped);
        }
        check_output(self.output)?;
        let directory = tempfile::Builder::new().prefix("nf-sim-").tempdir();
        let directory = directory.map_err(RunError::host("create temporary directory"))?;
        let start = Instant::now();
        self.write_files(directory.path(), start)?;

        let program =
            path::absolute(self.program).map_err(RunError::host("read current directory"))?;
        let mut command = self.command(&program);
        command
            // Ctrl+C in a terminal ends this program, which then ends the process.
            .process_group(0)
            .current_dir(directory.path())
            .env_clear()
            .env("NODEFLIGHT_L1CONF", IMAGE)
            .env("NODEFLIGHT_SIM_IN", INPUTS)
            .env("NODEFLIGHT_SIM_OUT", OUTPUTS)
            .env(
                "NODEFLIGHT_SIM_DURATION_US",
                self.duration.microseconds().to_string(),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = command
            .spawn()
            .map_err(|error| RunError::Start { program, error })?;
        // From here on, every return ends the process.
        let mut process = Process(child);
        let capture = RunError::host("start thread");
        let (log, errors) = Capture::start(process.0.stdout.take())
            .and_then(|log| Ok((log, Capture::start(process.0.stderr.take())?)))
            .map_err(capture)?;
        Ok(Running {
            process,
            log,
            errors,
            directory,
            output: self.output.to_owned(),
            start,
            limit: self.limit,
            stop: self.stop.clone(),
        })
    }

    #[cfg(target_os = "linux")]
    fn command(&self, program: &Path) -> Command {
        match &self.launcher {
            Some(launcher) => launcher.command(program),
            None => Command::new(program),
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn command(&self, program: &Path) -> Command {
        Command::new(program)
    }

    /// Returns the reason to end a run that has begun at `start`.
    fn check(&self, start: Instant) -> Result<(), RunError> {
        if self.stop.is_requested() {
            return Err(RunError::Stopped);
        }
        if start.elapsed() > self.limit {
            return Err(RunError::LimitReached(self.limit));
        }
        Ok(())
    }

    fn write_files(&self, directory: &Path, start: Instant) -> Result<(), RunError> {
        fs::write(directory.join(IMAGE), self.image.as_bytes())
            .map_err(RunError::host(format!("write {IMAGE}")))?;
        for name in [INPUTS, OUTPUTS] {
            fs::create_dir(directory.join(name))
                .map_err(RunError::host(format!("create {name}")))?;
        }
        for (index, stimulus) in self.inputs.iter().enumerate() {
            // The name of an input can have characters that no file name has.
            let name = format!("{INPUTS}/{index}.{RECORD_SUFFIX}");
            let write = || {
                let file = Checked {
                    file: File::create(directory.join(&name))?,
                    is_over: || self.check(start).is_err(),
                };
                let file = BufWriter::new(file);
                let written = stimulus.write_record(self.duration, file);
                written.map_err(|error| match error {
                    WriteError::Io(error) => error,
                    other => io::Error::other(other),
                })
            };
            if let Err(error) = write() {
                // The end of the run is the reason, if it is one.
                self.check(start)?;
                return Err(RunError::host(format!("write {name}"))(error));
            }
        }
        Ok(())
    }
}

/// File that takes nothing more once the run is over.
struct Checked<F> {
    file: File,
    is_over: F,
}

impl<F: Fn() -> bool> Write for Checked<F> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if (self.is_over)() {
            return Err(io::Error::other("run is over"));
        }
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

impl Running {
    /// Returns the ID of the process.
    pub fn id(&self) -> u32 {
        self.process.0.id()
    }

    /// Waits until the process has ended or the limit is over, and copies the
    /// records of a finished run to the output directory.
    pub fn wait(mut self) -> Result<Report, RunError> {
        let ended = self.wait_for_end()?;
        let (log, errors) = (self.log.finish(), self.errors.finish());
        let end = match ended {
            Ended::Limit => End::LimitReached(self.limit),
            Ended::Itself(status) => match (status.code(), status.signal()) {
                (Some(0), _) => End::Finished {
                    records: copy_records(&self.directory.path().join(OUTPUTS), &self.output)?,
                },
                (Some(code), _) => End::Failed {
                    code,
                    message: errors.last_line().to_owned(),
                },
                // A process without an exit code has a signal.
                (None, signal) => End::Killed {
                    signal: signal.unwrap_or_default(),
                },
            },
        };
        self.directory
            .close()
            .map_err(RunError::host("remove temporary directory"))?;
        Ok(Report { end, log, errors })
    }

    /// Waits for the process, and ends it after the limit.
    fn wait_for_end(&mut self) -> Result<Ended, RunError> {
        let failed = || RunError::host("wait for process");
        let mut pause = Duration::from_millis(1);
        loop {
            if let Some(status) = self.process.0.try_wait().map_err(failed())? {
                return Ok(Ended::Itself(status));
            }
            if self.stop.is_requested() {
                return Err(RunError::Stopped);
            }
            let Some(rest) = self.limit.checked_sub(self.start.elapsed()) else {
                break;
            };
            thread::sleep(pause.min(rest));
            pause = (pause * 2).min(MAX_PAUSE);
        }
        self.process
            .0
            .kill()
            .map_err(RunError::host("end process"))?;
        let status = self.process.0.wait().map_err(failed())?;
        // The process can end by itself before the signal arrives.
        const SIGKILL: i32 = 9;
        Ok(if status.signal() == Some(SIGKILL) {
            Ended::Limit
        } else {
            Ended::Itself(status)
        })
    }
}

/// End of a process.
enum Ended {
    Itself(ExitStatus),
    Limit,
}

/// Started process, which ends with the value.
///
/// The ID of a process stays taken until `wait` has returned, and [`Child`]
/// sends no signal after that, so no other process gets the signal.
#[derive(Debug)]
struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        // Both fail only for a process that has ended.
        let _: io::Result<()> = self.0.kill();
        let _: io::Result<ExitStatus> = self.0.wait();
    }
}

/// Checks that the output directory is missing or empty.
fn check_output(output: &Path) -> Result<(), RunError> {
    match fs::read_dir(output) {
        Ok(mut entries) => match entries.next() {
            None => Ok(()),
            Some(_) => Err(RunError::OutputNotEmpty(output.to_owned())),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(RunError::host(format!("read {}", output.display()))(error)),
    }
}

/// Copies the records of the directory `from` to the output directory, which is
/// created if missing. Returns their paths, sorted. Copies all or none.
fn copy_records(from: &Path, output: &Path) -> Result<Vec<PathBuf>, RunError> {
    let failed = |path: &Path| RunError::host(format!("write {}", path.display()));
    let is_created = match fs::create_dir(output) {
        Ok(()) => true,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => false,
        Err(error) => return Err(failed(output)(error)),
    };
    let mut copied = Vec::new();
    let result = record_names(from)
        .map_err(RunError::host("read output of process"))
        .and_then(|sources| {
            for source in sources {
                let target = output.join(source.file_name().unwrap_or_default());
                copy(&source, &target, &mut copied).map_err(failed(&target))?;
            }
            Ok(())
        });
    if let Err(error) = result {
        // The first error is the one to report.
        for path in &copied {
            let _: io::Result<()> = fs::remove_file(path);
        }
        if is_created {
            let _: io::Result<()> = fs::remove_dir(output);
        }
        return Err(error);
    }
    Ok(copied)
}

/// Copies a file to a path that does not exist, and adds the path to `copied`
/// once the file is there.
fn copy(source: &Path, target: &Path, copied: &mut Vec<PathBuf>) -> io::Result<()> {
    let mut input = File::open(source)?;
    let mut output = File::create_new(target)?;
    copied.push(target.to_owned());
    io::copy(&mut input, &mut output).map(drop)
}

/// Returns the paths of the records in a directory, sorted.
fn record_names(directory: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_file() && path.extension().is_some_and(|e| e == RECORD_SUFFIX) {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Finished { records } => write!(f, "Finished, {} records", records.len()),
            // The firmware writes the code of its errors itself.
            Self::Failed { message, .. } if message.starts_with('[') => f.write_str(message),
            Self::Failed { code, message } if message.is_empty() => {
                write!(f, "[run error]: Exit code {code} of firmware")
            }
            Self::Failed { code, message } => {
                write!(f, "[run error]: Exit code {code} of firmware: {message}")
            }
            Self::LimitReached(limit) => write!(
                f,
                "[run error]: Firmware not finished within {} s",
                limit.as_secs_f64()
            ),
            Self::Killed { signal } => {
                write!(f, "[run error]: Firmware killed by signal {signal}")
            }
        }
    }
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutputNotEmpty(path) => write!(
                f,
                "[output error]: Expected empty directory, found files in {}",
                path.display()
            ),
            Self::Stopped => f.write_str("[run error]: Stopped"),
            Self::LimitReached(limit) => write!(
                f,
                "[run error]: Inputs not written within {} s",
                limit.as_secs_f64()
            ),
            Self::Start { program, error } => {
                write!(f, "[io error]: Cannot start {}: {error}", program.display())
            }
            Self::Host { action, error } => write!(f, "[io error]: Cannot {action}: {error}"),
        }
    }
}

impl Error for RunError {}
