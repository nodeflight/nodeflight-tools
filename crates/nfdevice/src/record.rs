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

//! `nfdevice record`.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use nf_device::connect::{Connector, Port};
use nf_record::{Header, Sample, Writer};
use nfcp::Error;

use crate::Status;
use crate::cli::RecordArgs;
use crate::console::Console;
use crate::failure::Failure;
use crate::stream::{self, Batch, Output, Plan};

/// Writes samples to a record. An interruption ends the record, which keeps the
/// samples before it.
pub fn run<C: Connector>(
    arguments: &RecordArgs,
    port: &Port<'_, C>,
    console: &mut Console<'_>,
) -> Result<Status, Failure> {
    let path = &arguments.file;
    let plan = Plan::new(&arguments.schedule, &arguments.sources, &arguments.options)?;
    // A dangling link is a file as well: nothing is written through it.
    if !arguments.force && path.symlink_metadata().is_ok() {
        let headline = format!(
            "Existing file {}, not replaced without --force",
            path.display()
        );
        return Err(Failure::Target(headline));
    }
    let mut record = Record::Planned(arguments);
    let result = stream::run(&plan, port, console, &mut record);
    if let Record::Started { file, count, .. } = record {
        let synced = file.sync_all().map_err(|error| failed(path, error));
        let told = console.line(format!("{count} samples -> {}", path.display()));
        // The first error is the one to report.
        result.and(synced).and(told)?;
    } else {
        result?;
    }
    Ok(Status::Success)
}

/// Record of the command line.
enum Record<'a> {
    /// No stream has started, and the file is as before.
    Planned(&'a RecordArgs),
    Started {
        path: &'a Path,
        file: File,
        writer: Writer<Batch>,
        batch: Batch,
        count: u64,
    },
}

fn failed(path: &Path, error: io::Error) -> Failure {
    Failure::Write(path.to_owned(), error)
}

impl Output for Record<'_> {
    fn start(&mut self, header: &Header, _: &mut Console<'_>) -> Result<(), Failure> {
        // No stream follows an interruption.
        let Self::Planned(arguments) = *self else {
            return Ok(());
        };
        let path = arguments.file.as_path();
        let mut options = OpenOptions::new();
        options.write(true);
        if arguments.force {
            options.create(true).truncate(true);
        } else {
            options.create_new(true);
        }
        let mut file = options.open(path).map_err(|error| failed(path, error))?;
        let batch = Batch::default();
        let writer = Writer::new(batch.clone(), header).map_err(|error| failed(path, error))?;
        file.write_all(&batch.take())
            .map_err(|error| failed(path, error))?;
        *self = Self::Started {
            path,
            file,
            writer,
            batch,
            count: 0,
        };
        Ok(())
    }

    fn write(&mut self, samples: &[Sample], _: &mut Console<'_>) -> Result<(), Failure> {
        let Self::Started {
            path,
            file,
            writer,
            batch,
            count,
        } = self
        else {
            return Ok(());
        };
        for sample in samples {
            let written = writer.write(sample);
            written.map_err(|error| Failure::refused(error.to_string()))?;
        }
        // One write per batch: a killed program leaves whole samples.
        file.write_all(&batch.take())
            .map_err(|error| failed(path, error))?;
        *count += samples.len() as u64;
        Ok(())
    }

    fn interrupted(&mut self, error: Error, _: &mut Console<'_>) -> Result<(), Failure> {
        Err(error.into())
    }
}
