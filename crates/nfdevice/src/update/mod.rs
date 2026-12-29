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

//! `nfdevice update`.

mod report;

use std::env;
use std::path::Path;

use nf_device::connect::Connector;
use nf_device::observer::{Observer, Reason};
use nf_device::update::{
    BackupPlace, ChipUnknown, Content, DifferenceKind, Event, ExpectedChip, InternalFiles,
    LoaderBoard, NewFile, Options, Reach, Unchecked, Updated, update,
};
use nfcp::state::LoadStatus;

use crate::cli::UpdateArgs;
use crate::connect;
use crate::console::Console;
use crate::failure::{self, Failure};
use crate::{Status, local, show};
use report::quoted;

/// Replaces the content of the flash. After a failure, prints what the device
/// has and the ways back.
pub fn run<C: Connector>(
    arguments: &UpdateArgs,
    port: Option<&Path>,
    connector: &C,
    console: &mut Console<'_>,
) -> Result<Status, Failure> {
    let reach = if arguments.dfu {
        Reach::BootLoader {
            port,
            board: LoaderBoard::Any {
                target: arguments.target.as_deref(),
            },
        }
    } else {
        Reach::Nfcp {
            port: connect::port(port, connector)?.path(),
            any_port: arguments.other_port,
            chip: ExpectedChip::Any,
        }
    };
    let directory = env::current_dir().unwrap_or_default();
    let backup = match &arguments.backup {
        Some(path) => BackupPlace::File(NewFile::new(path)?),
        None if arguments.no_backup => BackupPlace::None,
        None => BackupPlace::Directory(&directory),
    };
    let content = content(arguments)?;
    let options = Options { reach, backup };
    let mut printer = Printer { port, console };
    match update(connector, &content, options, &mut printer) {
        Ok(Updated::Running(LoadStatus::Complete) | Updated::NotChecked(_)) => Ok(Status::Success),
        Ok(Updated::Running(_)) => Ok(Status::Findings),
        Err(failed) => {
            report::print(&failed.left, &repeated(arguments), console);
            let failure = match failed.reason {
                Reason::Failed(failure) => failure.into(),
                Reason::Stopped(failure) => failure,
            };
            Err(Failure::Reported(failure.exit_code()))
        }
    }
}

fn content(arguments: &UpdateArgs) -> Result<Content, Failure> {
    if let Some(path) = &arguments.restore {
        let backup = Content::backup(&local::read(path)?, arguments.other_chip);
        return backup.map_err(|error| {
            Failure::refused(format!("[backup error]: {error}, {}", path.display()))
        });
    }
    let internal = if arguments.int {
        InternalFiles::Replace
    } else {
        InternalFiles::Keep
    };
    let content = Content::deployment(deployment(arguments), internal, arguments.other_board)?;
    Ok(content)
}

fn deployment(arguments: &UpdateArgs) -> &Path {
    let path = arguments.deployment.as_deref();
    path.expect("one of the content arguments is required")
}

/// Returns the arguments that an update with the same content has.
fn repeated(arguments: &UpdateArgs) -> String {
    let mut text = match &arguments.restore {
        Some(path) => format!("--restore {}", quoted(path)),
        None => quoted(deployment(arguments)),
    };
    if arguments.int {
        text.push_str(" --int");
    }
    if arguments.other_board {
        text.push_str(" --other-board");
    }
    if arguments.no_backup {
        text.push_str(" --no-backup");
    }
    text
}

/// Prints the events of an update. A failure of the output stops it.
struct Printer<'a, 'c> {
    /// Port of the command line.
    port: Option<&'a Path>,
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
            Event::ExpectedChipNotCompared => {
                console.message("[update info]: Device not compared, missing chip ID");
            }
            Event::ChipNotCompared(reason) => {
                let reason = match reason {
                    ChipUnknown::Missing => "missing in backup or device",
                    ChipUnknown::BootLoader => "unknown in boot loader",
                    ChipUnknown::AnyBoard => "any board with --dfu",
                };
                console.message(format!("[update info]: Chip ID not compared, {reason}"));
            }
            Event::KeptFile(difference) => {
                let path = difference.path;
                let text = match difference.kind {
                    DifferenceKind::OtherContent => {
                        format!("Kept /int/{path}, other content in deployment")
                    }
                    DifferenceKind::MissingInDeployment => {
                        format!("Kept /int/{path}, missing in deployment")
                    }
                    DifferenceKind::MissingOnDevice => {
                        format!("Missing /int/{path} on device, new in deployment")
                    }
                };
                console.message(format!("[update info]: {text}"));
            }
            Event::KeptModules => console.message(
                "[update info]: Kept /int/modules, descriptions of another firmware, \
                 --int replaces them",
            ),
            Event::CardErrors(errors) => {
                console.message("[update warning]: Files on card do not load with new firmware");
                for error in errors {
                    console.message(error);
                }
            }
            Event::CardUnreadable(unreadable) => {
                let (path, error) = (unreadable.path, unreadable.error);
                let cause = error.failure();
                let cause = cause.map_or_else(|| error.to_string(), |cause| cause.to_string());
                console.message(format!(
                    "[update warning]: Cannot read {path}, not checked with new firmware: {cause}"
                ));
            }
            Event::Device {
                target,
                board,
                build_id,
            } => {
                console.line(format!("target: {target}"))?;
                console.line(format!("board: {}", board.as_deref().unwrap_or("-")))?;
                console.line(format!("build: {}", build_id.as_deref().unwrap_or("-")))?;
            }
            Event::BootLoaderFound => console.line("boot loader: found")?,
            Event::BootLoaderReset => console.line("boot loader: no answer, USB reset")?,
            Event::Reading { bytes } => {
                console.line(format!("flash: reading {} KiB", bytes / 1024))?;
            }
            Event::BackupWritten { path, is_complete } => {
                console.line(format!("backup: {}", path.display()))?;
                if !is_complete {
                    console
                        .message("[update info]: Incomplete program in backup, not for --restore");
                }
            }
            Event::BackupLeftOut { is_complete } => console.message(if is_complete {
                "[update warning]: No backup, present firmware cannot be restored from this \
                 computer"
            } else {
                "[update info]: No backup, incomplete program in flash"
            }),
            Event::FlashUnchanged => console.line("flash: unchanged")?,
            Event::Writing { sectors } => console.line(format!(
                "flash: writing {sectors} sectors, keep USB cable in"
            ))?,
            Event::FlashVerified => console.line("flash: verified")?,
            Event::StartNotChecked(reason) => {
                let reason = match reason {
                    Unchecked::UnknownPort => "needs --port",
                    Unchecked::OtherFirmware => "other firmware",
                };
                console.message(format!(
                    "[update info]: Start not checked over NFCP, {reason}"
                ));
            }
            Event::Answered { port, load } => {
                if Some(port.as_path()) != self.port {
                    console.line(format!("port: {}", port.display()))?;
                }
                console.line(format!("load: {}", show::load(&load)))?;
            }
            Event::Confirmed { build_id } => console.line(format!("updated: {build_id}"))?,
        }
        Ok(())
    }
}
