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

//! `nfdevice monitor`.

use nf_device::connect::{Connector, Port};
use nf_device::restart::wait_loaded;
use nf_record::csv::TableWriter;
use nf_record::{Header, Sample};
use nfcp::Error;
use nfcp::monitor::MonitorState;

use crate::cli::MonitorArgs;
use crate::console::Console;
use crate::failure::Failure;
use crate::stream::{self, Batch, Output, Plan};
use crate::{Status, connect, show};

/// Prints samples as CSV, or the monitors of the device without a schedule.
pub fn run<C: Connector>(
    arguments: &MonitorArgs,
    port: &Port<'_, C>,
    console: &mut Console<'_>,
) -> Result<Status, Failure> {
    let Some(schedule) = &arguments.schedule else {
        return list(port, console);
    };
    let plan = Plan::new(schedule, &arguments.sources, &arguments.options)?;
    stream::run(&plan, port, console, &mut Table::Empty)?;
    Ok(Status::Success)
}

fn list<C: Connector>(port: &Port<'_, C>, console: &mut Console<'_>) -> Result<Status, Failure> {
    let monitors = connect::session(port, |session| {
        wait_loaded(session)?;
        Ok(session.monitors()?)
    })?;
    let titles = ["name", "channels", "buffer", "state"].map(str::to_owned);
    let rows = monitors.into_iter().map(|monitor| {
        let name = match monitor.name.as_str() {
            "" => "-",
            name => name,
        };
        let state = match monitor.state {
            MonitorState::Free => "free",
            MonitorState::Open => "open",
            MonitorState::Streaming => "streaming",
        };
        vec![
            name.to_owned(),
            monitor.channels.to_string(),
            monitor.buffer.to_string(),
            state.to_owned(),
        ]
    });
    let rows: Vec<_> = [titles.to_vec()].into_iter().chain(rows).collect();
    for line in show::table(&rows) {
        console.line(line)?;
    }
    Ok(Status::Success)
}

/// Table on stdout.
enum Table {
    /// Without the names of the columns.
    Empty,
    Started {
        writer: TableWriter<Batch>,
        batch: Batch,
    },
}

impl Output for Table {
    fn start(&mut self, header: &Header, console: &mut Console<'_>) -> Result<(), Failure> {
        let batch = Batch::default();
        let writer = TableWriter::new(batch.clone(), &header.channels).map_err(Failure::Output)?;
        let names = batch.take();
        // The table goes on after an interruption, with times from 0 again.
        if matches!(self, Self::Empty) {
            console.bytes(&names)?;
        }
        *self = Self::Started { writer, batch };
        Ok(())
    }

    fn write(&mut self, samples: &[Sample], console: &mut Console<'_>) -> Result<(), Failure> {
        let Self::Started { writer, batch } = self else {
            return Ok(());
        };
        for sample in samples {
            writer.write(sample).map_err(Failure::Output)?;
        }
        console.bytes(&batch.take())
    }

    fn interrupted(&mut self, error: Error, console: &mut Console<'_>) -> Result<(), Failure> {
        // The message of the new session tells about a restart.
        if !matches!(error, Error::SessionRestarted) {
            console.message(&error);
        }
        Ok(())
    }
}
