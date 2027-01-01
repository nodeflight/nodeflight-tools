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
use nf_device::stored::{self, DifferenceKind, Stored, StoredComparison, StoredRunning};
use nfcp::state::{LoadStatus, Schedule};

use crate::cli::InfoArgs;
use crate::connect;
use crate::console::Console;
use crate::failure::{self, Failure};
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
            stages,
            identity,
            health,
            schedules,
        } = State::read(session)?;
        let digests = Digests::of(&identity);
        let parameters = digests.and_then(|digests| digests.parameters);
        let build = identity.build_id.to_string();
        let commit = identity.commit.map(|commit| commit.to_string());
        let or_none = |text: Option<String>| text.unwrap_or_else(|| "-".to_owned());
        for (name, value) in [
            ("target", target),
            ("version", identity.version.to_string()),
            ("build", build),
            ("commit", or_none(commit)),
            ("load", show::load(&load)),
            ("stages", stages.to_string()),
            ("config", or_none(digests.map(|d| d.config.to_string()))),
            ("parameters", or_none(parameters.map(|d| d.to_string()))),
            ("uptime", show::seconds(health.uptime)),
            ("reset", health.reset_cause.to_string()),
            ("heap", show::heap(&health)),
        ] {
            console.line(format!("{name}: {value}"))?;
        }
        if !schedules.is_empty() {
            for line in schedule_table(&schedules) {
                console.line(line)?;
            }
        }
        let stored = stored::compare(session, &identity)?;
        for line in stored_lines(&stored) {
            console.line(line)?;
        }
        let is_stored = stored.iter().all(|own| {
            own.comparison
                .as_ref()
                .is_ok_and(StoredComparison::is_equal)
        });
        let is_equal = match &manifest {
            Some(manifest) => {
                let comparison = Comparison::new(manifest, &identity);
                print(&comparison, console)?;
                comparison.is_equal()
            }
            None => true,
        };
        let is_loaded = matches!(load, LoadStatus::Complete | LoadStatus::Loading);
        Ok(if is_equal && is_stored && is_loaded {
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

/// Returns what the files of the device and its configuration are, compared with the manifests
/// on the device.
fn stored_lines(stored: &[Stored]) -> Vec<String> {
    if stored.is_empty() {
        return vec!["manifest: none".to_owned()];
    }
    stored.iter().flat_map(lines_of).collect()
}

fn lines_of(stored: &Stored) -> Vec<String> {
    let Stored { path, comparison } = stored;
    let reason = |failure: &nf_device::Failure| failure::messages(failure).join("; ");
    let running = match comparison {
        Err(failure) => return vec![format!("files of {path}: not checked, {}", reason(failure))],
        Ok(StoredComparison::Different(files)) => {
            let line = |file: &stored::StoredDifference| {
                let kind = match &file.kind {
                    DifferenceKind::Content => "differs".to_owned(),
                    DifferenceKind::Missing => "missing".to_owned(),
                    DifferenceKind::NotChecked(error) => format!("not checked, {error}"),
                };
                format!("files of {path}: {} {kind}", file.path)
            };
            return files.iter().map(line).collect();
        }
        Ok(StoredComparison::Equal(running)) => running,
    };
    let state = match running {
        StoredRunning::Manifest | StoredRunning::Incomplete => None,
        StoredRunning::BeforeRestart => Some("not running, loaded at next restart".to_owned()),
        StoredRunning::OtherInternal => Some("not running, other files in /int".to_owned()),
        StoredRunning::NotChecked(failure) => Some(format!(
            "not running, next restart not checked, {}",
            reason(failure)
        )),
    };
    let files = format!("files of {path}: equal");
    let state = state.map(|state| format!("config of {path}: {state}"));
    [files].into_iter().chain(state).collect()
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
    let titles = show::SCHEDULE_TITLES.map(str::to_owned).to_vec();
    let rows = schedules.iter().map(|own| show::schedule(own).to_vec());
    show::table(&[titles].into_iter().chain(rows).collect::<Vec<_>>())
}
