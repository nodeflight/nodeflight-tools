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

//! `nfdevice info`.

use std::fmt::Display;
use std::path::Path;

use nf_core::model::Manifest;
use nf_device::build;
use nf_device::connect::{Connector, Port};
use nf_device::state::{Compared, Comparison, Digests, State};
use nfcp::state::{LoadStatus, Schedule, Spans, Timing};

use crate::cli::InfoArgs;
use crate::connect;
use crate::console::Console;
use crate::failure::Failure;
use crate::{Status, local, show};

pub fn run<C: Connector>(
    arguments: &InfoArgs,
    port: &Port<'_, C>,
    console: &mut Console<'_>,
) -> Result<Status, Failure> {
    let manifest = arguments.build.as_deref().map(read_manifest).transpose()?;
    connect::session(port, |session| {
        let State {
            target,
            load,
            identity,
            health,
            schedules,
        } = State::read(session)?;
        let digests = Digests::of(&identity);
        let parameters = digests.and_then(|digests| digests.parameters);
        let build = identity.build_id.to_string();
        let commit = identity.commit.map(|commit| commit.to_string());
        let or_none = |text: Option<String>| text.unwrap_or_else(|| "-".to_owned());
        let used = format!("{} of {} bytes", health.heap_used, health.heap_size);
        for (name, value) in [
            ("target", target),
            ("build", build),
            ("commit", or_none(commit)),
            ("load", show::load(&load)),
            ("config", or_none(digests.map(|d| d.config.to_string()))),
            ("parameters", or_none(parameters.map(|d| d.to_string()))),
            ("uptime", show::seconds(health.uptime)),
            ("reset", health.reset_cause.to_string()),
            ("heap", used),
        ] {
            console.line(format!("{name}: {value}"))?;
        }
        if !schedules.is_empty() {
            for line in schedule_table(&schedules) {
                console.line(line)?;
            }
        }
        let is_equal = match &manifest {
            Some(manifest) => {
                let comparison = Comparison::new(manifest, &identity);
                print(&comparison, console)?;
                comparison.is_equal()
            }
            None => true,
        };
        let is_loaded = matches!(load, LoadStatus::Complete | LoadStatus::Loading);
        Ok(if is_equal && is_loaded {
            Status::Success
        } else {
            Status::Findings
        })
    })
}

/// Reads a manifest: `path` names the file, the directory of a build, or stdin.
fn read_manifest(path: &Path) -> Result<Manifest, Failure> {
    let manifest = if local::is_standard_stream(path) {
        build::parse_manifest(path, local::read(path)?)
    } else {
        build::read_manifest(path)
    };
    Ok(manifest?)
}

/// Prints what differs from a build.
fn print(comparison: &Comparison, console: &mut Console<'_>) -> Result<(), Failure> {
    let configuration = &comparison.configuration;
    console.line(compared("firmware", &comparison.firmware))?;
    console.line(compared("config", &configuration.config))?;
    console.line(compared("parameters", &configuration.parameters))
}

fn compared<E: Display, F>(name: &str, compared: &Compared<E, F>) -> String {
    match compared {
        Compared::Equal => format!("{name} of build: equal"),
        Compared::Differs { expected, .. } => format!("{name} of build: differs, {expected}"),
    }
}

/// Returns a table with the times in microseconds; `-` for a time that does
/// not exist yet.
fn schedule_table(schedules: &[Schedule]) -> Vec<String> {
    let titles = ["schedule", "runs", "period us", "max", "exec us", "max"];
    let mut rows = vec![titles.map(str::to_owned).to_vec()];
    for schedule in schedules {
        let (runs, period, execution) = match schedule.timing {
            Timing::NotRun => (0, None, None),
            Timing::RunOnce { execution } => (1, None, Some(execution)),
            Timing::Running {
                runs,
                period,
                execution,
            } => (runs, Some(period), Some(execution)),
        };
        let mut row = vec![schedule.name.clone(), runs.to_string()];
        for spans in [period, execution] {
            let text = |time: fn(Spans) -> std::time::Duration| {
                spans.map_or("-".to_owned(), |spans| time(spans).as_micros().to_string())
            };
            row.push(text(|spans| spans.last));
            row.push(text(|spans| spans.max));
        }
        rows.push(row);
    }
    show::table(&rows)
}
