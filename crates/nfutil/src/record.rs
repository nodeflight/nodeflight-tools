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

//! `nfutil record`.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::Path;

use nf_core::diagnostic::{Detail, Diagnostic, Severity};
use nf_core::{Position, Shown};
use nf_record::csv::{TableError, TableReader, TableWriter, float_text};
use nf_record::{Header, Name, Problem, ReadError, Reader, Type, WriteError, Writer, missing};

use crate::cli::{RecordCommand, RecordFromCsvArgs};
use crate::input;
use crate::replace::replace;
use crate::{Failure, Status};

/// Reason why a command stopped before the end of its input.
enum Stop {
    /// Message about the input.
    Input(String),
    Output(io::Error),
    Failure(Failure),
}

impl From<io::Error> for Stop {
    fn from(error: io::Error) -> Self {
        Self::Output(error)
    }
}

/// Describes or converts a record.
pub fn run(command: &RecordCommand) -> Result<Status, Failure> {
    let result = match command {
        RecordCommand::Info(arguments) => info(&arguments.record),
        RecordCommand::ToCsv(arguments) => to_csv(&arguments.record, arguments.table.as_deref()),
        RecordCommand::FromCsv(arguments) => from_csv(arguments),
    };
    match result {
        Ok(()) => Ok(Status::Success),
        Err(Stop::Input(message)) => {
            writeln!(io::stderr(), "{message}")?;
            Ok(Status::Findings)
        }
        Err(Stop::Output(error)) => Err(Failure::Output(error)),
        Err(Stop::Failure(failure)) => Err(failure),
    }
}

/// Extent of the samples of a record.
#[derive(Default)]
struct Extent {
    count: u64,
    duration_us: u64,
    missing: u64,
    gaps: u64,
}

fn info(path: &Path) -> Result<(), Stop> {
    let mut reader = open(path)?;
    let mut extent = Extent::default();
    let mut last = None;
    for sample in reader.by_ref() {
        let sample = sample.map_err(|error| in_record(path, &error))?;
        let gap = last.and_then(|last| missing(last, sample.number));
        let gap = u64::from(gap.unwrap_or_default());
        extent.count += 1;
        extent.duration_us += u64::from(sample.time_us);
        extent.missing += gap;
        extent.gaps += u64::from(gap > 0);
        last = Some(sample.number);
    }
    let text = describe(reader.header(), &extent);
    Ok(io::stdout().write_all(text.as_bytes())?)
}

/// Returns the lines of `info`, which are those of the tool of the firmware.
fn describe(header: &Header, extent: &Extent) -> String {
    let or_dash = |text: Option<String>| text.unwrap_or_else(|| "-".to_owned());
    let name = |name: &Name| Shown(name.as_str()).to_string();
    let schedule = or_dash(header.schedule.as_ref().map(name));
    let period = header.period.map_or(0.0, |period| period.seconds());
    let build = or_dash(header.build_id.as_ref().map(ToString::to_string));
    let [config, parameters] = [header.config_digest, header.parameter_digest]
        .map(|digest| digest.map_or_else(|| "0".repeat(64), |digest| digest.to_string()));
    let mut text = format!(
        "schedule:   {schedule}
period:     {} s
decimation: {}
build:      {build}
config:     {config}
parameters: {parameters}
",
        float_text(period),
        header.decimation
    );
    for (index, channel) in header.channels.iter().enumerate() {
        let value_type = channel.value_type;
        text += &format!("channel {index}:  {} {value_type}\n", name(&channel.name));
    }
    let Extent {
        count,
        duration_us,
        missing,
        gaps,
    } = extent;
    text +=
        &format!("samples:    {count} over {duration_us} us, {missing} missing in {gaps} gaps\n");
    text
}

fn to_csv(record: &Path, table: Option<&Path>) -> Result<(), Stop> {
    let mut reader = open(record)?;
    let mut convert = |output: &mut dyn Write| {
        let channels = &reader.header().channels;
        let mut writer = TableWriter::new(BufWriter::new(output), channels)?;
        for sample in reader.by_ref() {
            writer.write(&sample.map_err(|error| in_record(record, &error))?)?;
        }
        writer.finish()?;
        Ok(())
    };
    let Some(table) = table else {
        return convert(&mut io::stdout().lock());
    };
    if content(table)? == Content::Record {
        return Err(unexpected(table, "table"));
    }
    write_file(table, convert)
}

fn from_csv(arguments: &RecordFromCsvArgs) -> Result<(), Stop> {
    let path = &arguments.table;
    let input = input::open(path).map_err(|error| Stop::Input(error.to_string()))?;
    let type_of = |name: &str| {
        // The last option of a channel counts.
        let mut types = arguments.types.iter().rev();
        let found = types.find(|(channel, _)| channel == name);
        found.map_or(Type::Float, |(_, value_type)| *value_type)
    };
    let mut reader = TableReader::new(input, type_of).map_err(|error| in_table(path, &error))?;
    let is_channel = |name: &str| {
        let mut channels = reader.channels().iter();
        channels.any(|channel| channel.name.as_str() == name)
    };
    if let Some((name, _)) = arguments.types.iter().find(|(name, _)| !is_channel(name)) {
        let headline = format!("Unknown channel {} of `--type`", Shown(name));
        return Err(Stop::Failure(Failure::Usage(headline)));
    }
    let header = Header {
        period: arguments.period,
        decimation: arguments.decimation,
        schedule: arguments.schedule.clone(),
        ..Header::new(reader.channels().clone())
    };
    if content(&arguments.record)? == Content::Other {
        return Err(unexpected(&arguments.record, "record"));
    }
    write_file(&arguments.record, |output| {
        let mut writer = Writer::new(BufWriter::new(output), &header)?;
        for sample in reader.by_ref() {
            let sample = sample.map_err(|error| in_table(path, &error))?;
            writer.write(&sample).map_err(|error| match error {
                WriteError::Io(error) => Stop::Output(error),
                error => Stop::Input(error.to_string()),
            })?;
        }
        writer.finish()?;
        Ok(())
    })
}

fn open(path: &Path) -> Result<Reader<Box<dyn BufRead>>, Stop> {
    let input = input::open(path).map_err(|error| Stop::Input(error.to_string()))?;
    Reader::new(input).map_err(|error| in_record(path, &error))
}

fn in_record(path: &Path, error: &ReadError) -> Stop {
    let name = path.display().to_string();
    Stop::Input(match error {
        ReadError::Io(_) => input::unreadable(name).to_string(),
        // The file has no lines, which the form of a diagnostic needs.
        ReadError::Format { offset, problem } => {
            let name = Shown(&name);
            format!("[format error]: {problem} in {name}, byte {offset}")
        }
    })
}

fn in_table(path: &Path, error: &TableError) -> Stop {
    let path = path.display().to_string();
    let diagnostic = match error {
        TableError::Io(_) => input::unreadable(path),
        TableError::Format { position, problem } => Diagnostic {
            path,
            position: Position {
                line: position.line,
                column: position.column,
            },
            severity: Severity::Error,
            code: "format error",
            headline: problem.to_string(),
            detail: Detail::None,
        },
    };
    Stop::Input(diagnostic.to_string())
}

/// What a file to write has before.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Content {
    /// No file, an empty one, or a device.
    None,
    Record,
    Other,
}

fn content(path: &Path) -> Result<Content, Stop> {
    let is_filled = fs::metadata(path).is_ok_and(|data| data.is_file() && data.len() > 0);
    if !is_filled {
        return Ok(Content::None);
    }
    let failure = |error| Stop::Failure(Failure::Write(path.to_owned(), error));
    let file = File::open(path).map_err(failure)?;
    match Reader::new(BufReader::new(file)) {
        Err(ReadError::Io(error)) => Err(failure(error)),
        Err(ReadError::Format {
            problem: Problem::Magic,
            ..
        }) => Ok(Content::Other),
        Ok(_) | Err(ReadError::Format { .. }) => Ok(Content::Record),
    }
}

/// Returns the error for a file whose content is not replaced: swapped
/// arguments would lose it.
fn unexpected(path: &Path, expected: &str) -> Stop {
    let path = path.display().to_string();
    let headline = format!("Expected {expected} or no file at {}", Shown(&path));
    Stop::Failure(Failure::Target(headline))
}

fn write_file(
    path: &Path,
    write: impl FnOnce(&mut dyn Write) -> Result<(), Stop>,
) -> Result<(), Stop> {
    replace(path, |file| write(file)).map_err(|stop| match stop {
        Stop::Output(error) => Stop::Failure(Failure::Write(path.to_owned(), error)),
        stop => stop,
    })
}
