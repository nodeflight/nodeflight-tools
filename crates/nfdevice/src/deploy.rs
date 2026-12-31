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

//! `nfdevice deploy`.

use nf_core::model::Manifest;
use nf_device::Build;
use nf_device::compatibility::Firmware;
use nf_device::connect::{Connector, Port};
use nf_device::deploy::{
    Change, Content, Event, Known, Left, Options, Running, Step, Unreachable, deploy,
};
use nf_device::observer::{Observer, Reason};
use nfcp::file::EntryName;
use nfcp::identity::LoadEnd;
use nfcp::state::LoadStatus;

use crate::cli::DeployArgs;
use crate::console::Console;
use crate::failure::{self, Failure};
use crate::{Status, show};

/// Writes a build to the device and restarts it. After a failure, prints what
/// the device has.
pub fn run<C: Connector>(
    arguments: &DeployArgs,
    port: &Port<'_, C>,
    console: &mut Console<'_>,
) -> Result<Status, Failure> {
    let build = Build::read(&arguments.build)?;
    let mut client = port.client()?;
    let options = Options {
        catalog: arguments.catalog.as_deref(),
        ..Options::default()
    };
    let mut printer = Printer {
        manifest: &build.manifest,
        console,
    };
    match deploy(&mut client, &build, options, &mut printer) {
        Ok(_) => Ok(Status::Success),
        Err(failed) => {
            report(&failed.left, console);
            let failure = match failed.reason {
                Reason::Failed(failure) => failure.into(),
                Reason::Stopped(failure) => failure,
            };
            Err(Failure::Reported(failure.exit_code()))
        }
    }
}

/// Prints the events of a deployment. A failure of the output stops it.
///
/// Prints a failure at once: the deployment then asks the device for its state,
/// which can take minutes.
struct Printer<'a, 'c> {
    manifest: &'a Manifest,
    console: &'a mut Console<'c>,
}

impl Observer<Event> for Printer<'_, '_> {
    type Stop = Failure;

    fn event(&mut self, event: Event) -> Result<(), Failure> {
        let result = self.print(event);
        if let Err(failure) = &result {
            self.console.failure(failure);
        }
        result
    }

    fn failed(&mut self, failure: &nf_device::Failure) {
        for message in failure::messages(failure) {
            self.console.message(message);
        }
    }
}

impl Printer<'_, '_> {
    fn print(&mut self, event: Event) -> Result<(), Failure> {
        let console = &mut *self.console;
        match event {
            Event::DeviceLoad(LoadStatus::Complete)
            | Event::Compared { .. }
            | Event::Uploading { .. }
            | Event::Renaming { .. }
            | Event::Restarting
            | Event::RestartLog(_) => {}
            Event::DeviceLoad(load) => {
                let load = show::load(&load);
                console.message(format!("[deploy info]: Load of device {load}"));
            }
            Event::Firmware(Firmware::Same) => console.line("firmware: as build")?,
            Event::Firmware(Firmware::Other { build_id, modules }) => console.line(format!(
                "firmware: {build_id}, other than build, {modules} modules compatible"
            ))?,
            Event::UnusedFile { directory, name } => {
                let (EntryName::Whole(name) | EntryName::Cut(name)) = name;
                console.message(format!("[deploy info]: Unused file {directory}/{name}"));
            }
            Event::TemporaryRemoved(path) => {
                console.message(format!("[deploy info]: Removed temporary file {path}"));
            }
            Event::AlreadyRunning => {
                console.line("files: unchanged")?;
                console.line("deployed: already running, not restarted")?;
            }
            Event::RenameUnconfirmed(path) => console.message(format!(
                "[deploy warning]: Unconfirmed rename to {path}, content as build"
            )),
            Event::RestartedMeanwhile => {
                console.message("[deploy warning]: Device restarted during deployment");
            }
            Event::Stored(files) => {
                for file in files {
                    let change = match file.change {
                        Change::Unchanged => "unchanged",
                        Change::Written => "written",
                    };
                    console.line(format!("{}: {change}", file.path))?;
                }
            }
            Event::WritesDropped { writes } => console.message(format!(
                "[deploy info]: Restart drops {writes} writes of parameters"
            )),
            Event::Verified => {
                let manifest = self.manifest;
                console.line("load: complete")?;
                console.line(format!("config: {}", manifest.config_digest))?;
                console.line(format!("parameters: {}", manifest.param_digest))?;
                console.line(format!("deployed: {}", manifest.project))?;
            }
        }
        Ok(())
    }
}

/// Prints what the device has as messages.
fn report(left: &Left, console: &mut Console<'_>) {
    match left {
        Left::Unchanged => {
            console.message("device: no file written");
            return;
        }
        Left::Known(known) => report_known(known, console),
        Left::Unreachable(last) => report_unreachable(last, console),
    }
    console.message("device: deploy can be repeated");
}

fn report_known(known: &Known, console: &mut Console<'_>) {
    for file in &known.files {
        let content = match file.content {
            Content::Kept => "unchanged",
            Content::New => "new",
            Content::Old => "old",
            Content::Missing => "missing",
        };
        console.message(format!("device: {}: {content}", file.path));
    }
    for path in known
        .files
        .iter()
        .filter_map(|file| file.temporary.as_ref())
    {
        console.message(format!("device: {path}: temporary file left"));
    }
    if known.is_mixture() {
        console.message("device: mixture of old and new files, loaded at every restart");
    }
    console.message(if known.restarted {
        "device: restarted since start of deployment"
    } else {
        "device: not restarted"
    });
    console.message(match known.configuration {
        Running::Loading => "device: configuration still loading".to_owned(),
        Running::Build => "device: runs configuration of build".to_owned(),
        Running::Other { config_digest, end } => {
            let end = match end {
                LoadEnd::Complete => "complete",
                _ => "stopped",
            };
            format!("device: runs other configuration {config_digest}, load {end}")
        }
    });
}

fn report_unreachable(last: &Unreachable, console: &mut Console<'_>) {
    console.message(&last.error);
    console.message("device: out of reach, state before the failure:");
    for file in &last.files {
        let content = match file.step {
            Step::Current => "unchanged",
            Step::Renamed => "new",
            Step::Old { exists: true } | Step::Staged { exists: true } => "old",
            Step::Old { exists: false } | Step::Staged { exists: false } => "missing",
            Step::Renaming => "unknown",
        };
        console.message(format!("device: {}: {content}", file.path));
        if let Some(path) = file.possible_temporary() {
            console.message(format!("device: {path}: temporary file possibly left"));
        }
    }
    if last.is_mixture_possible() {
        console.message("device: mixture of old and new files possible");
    }
    console.message(if last.restart_possibly_requested {
        "device: restart possibly requested, end unknown"
    } else {
        "device: restart unknown"
    });
}
