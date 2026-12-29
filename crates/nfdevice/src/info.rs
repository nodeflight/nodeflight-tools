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

use std::path::Path;

use nf_core::model::Manifest;
use nf_device::build;
use nf_device::connect::{Connector, Port};
use nfcp::identity::{Configuration, Identity};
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
        let target = session.capabilities()?.target;
        let load = session.load_status()?;
        let identity = session.identity()?;
        let health = session.health()?;
        let schedules = session.schedules()?;

        let (config, parameters) = match identity.configuration {
            Configuration::Loading => (None, None),
            Configuration::Loaded {
                config_digest,
                param_digest,
                ..
            } => (Some(config_digest), param_digest),
        };
        let or_none = |text: Option<String>| text.unwrap_or_else(|| "-".to_owned());
        let used = format!("{} of {} bytes", health.heap_used, health.heap_size);
        for (name, value) in [
            ("target", target),
            ("build", identity.build_id.to_string()),
            ("commit", or_none(identity.commit.map(|c| c.to_string()))),
            ("load", show::load(&load)),
            ("config", or_none(config.map(|d| d.to_string()))),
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
            Some(manifest) => compare(manifest, &identity, console)?,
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

/// Prints what differs from a build. Returns whether nothing does.
fn compare(
    manifest: &Manifest,
    identity: &Identity,
    console: &mut Console<'_>,
) -> Result<bool, Failure> {
    let (config, parameters) = match identity.configuration {
        Configuration::Loading => (None, None),
        Configuration::Loaded {
            config_digest,
            param_digest,
            ..
        } => (Some(config_digest), param_digest),
    };
    let text = |digest: Option<nfcp::identity::Digest>| digest.map(|digest| digest.to_string());
    let mut is_equal = true;
    for (name, expected, found) in [
        (
            "firmware",
            manifest.firmware.build_id.to_string(),
            Some(identity.build_id.to_string()),
        ),
        ("config", manifest.config_digest.to_string(), text(config)),
        (
            "parameters",
            manifest.param_digest.to_string(),
            text(parameters),
        ),
    ] {
        if found.as_ref() == Some(&expected) {
            console.line(format!("{name} of build: equal"))?;
        } else {
            console.line(format!("{name} of build: differs, {expected}"))?;
            is_equal = false;
        }
    }
    Ok(is_equal)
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
