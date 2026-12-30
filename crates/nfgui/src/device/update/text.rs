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

//! Texts of the window. The words are those of `nfdevice update` where they fit.

use nf_core::Shown;
use nf_device::Failure;
use nf_device::observer::{Progress, Reason, Step};
use nf_device::show;
use nf_device::update::{
    Changed, ChipUnknown, DifferenceKind, Event, InternalFiles, Left, LoaderChip, OtherBoard,
    Program, Refused, Unchecked, Updated,
};
use nfcp::state::LoadStatus;

use super::job::{Board, Cancelled, Chip, Exception, Source, Summary, Unfinished, Unstarted};
use super::state::{Outcome, Task, Way};
use crate::bars::counted;

pub const NO_BACKUP: &str = "Present firmware cannot be restored from this computer";
pub const NO_FIRMWARE: &str = "Flash has no whole firmware, and its backup cannot be restored";
pub const KEEP_CABLE: &str = "Keep USB cable in";
pub const NO_OFFER: &str = "Device without chip ID, so it cannot be recognised for an exception. \
                            Use nfdevice update";
pub const NEEDS_REPAIR: &str = "Interrupted update, board needs repair";
pub const FIRST_INSTALLATION: &str =
    "First installation in place of another firmware: nfdevice update --dfu";
const NEW_DEPLOYMENT: &str = "Configuration needs new deployment";
const POWER: &str = "Reset or power cycle starts firmware";
const BUTTON: &str = "After loss of power, first start boot loader with boot button";
const HOLD_BUTTON: &str = "Hold boot button while board gets its power";

/// How a line stands out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Result of a step.
    Plain,
    /// Fact that the user has to know, and that stays visible at the end.
    Note,
    Warning,
    Error,
}

/// Line of the window. Control characters of its text are escaped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub tone: Tone,
    pub text: String,
}

fn line(tone: Tone, text: impl AsRef<str>) -> Line {
    let text = Shown(text.as_ref()).to_string();
    Line { tone, text }
}

/// Returns the name of a board for a title or a button.
pub fn board(board: &Board) -> String {
    Shown(board.name().unwrap_or(board.target())).to_string()
}

/// Returns the name of the button that starts the update.
pub fn start(board: Option<&Board>) -> String {
    match board {
        None => "Update firmware".to_owned(),
        Some(own @ Board::Connected(_)) => format!("Update {}", self::board(own)),
        Some(own @ (Board::Looked(_) | Board::Interrupted(_))) => {
            format!("Write to {}", self::board(own))
        }
    }
}

/// Returns the facts of a board as names and values.
pub fn facts(board: &Board) -> Vec<(&'static str, String)> {
    let name = board.name().unwrap_or("none");
    let mut facts = vec![
        ("Board", name.to_owned()),
        ("Target", board.target().into()),
    ];
    match board {
        Board::Connected(connected) => {
            let chip = match connected.chip() {
                Chip::Id(id) => id.to_string(),
                Chip::WithoutId => "none, not told apart from other devices without one".to_owned(),
            };
            facts.push(("Chip ID", chip));
            facts.push(("Port", connected.port().display().to_string()));
            facts.push(("Build", connected.build().to_owned()));
        }
        Board::Looked(looked) => {
            let chip = match looked.chip() {
                LoaderChip::Id(id) => id.to_string(),
                LoaderChip::Unreadable(cause) => format!("cannot be read: {cause}"),
                LoaderChip::Unknown => {
                    "not told by boot loader, USB port and flash get compared".to_owned()
                }
            };
            let port = looked.usb_port().map(ToString::to_string);
            facts.push(("Chip ID", chip));
            facts.push(("USB port", port.unwrap_or_else(|| "unknown".to_owned())));
            let missing = if looked.has_program() {
                "none, other firmware"
            } else {
                "none"
            };
            let build = looked.build_id().unwrap_or(missing);
            facts.push(("Build", build.to_owned()));
        }
        Board::Interrupted(_) => {}
    }
    let shown = facts.into_iter();
    shown
        .map(|(name, value)| (name, Shown(&value).to_string()))
        .collect()
}

/// Returns what the user has to know about the state of a board before an update.
pub fn condition(board: &Board) -> Vec<Line> {
    match board {
        Board::Connected(_) => Vec::new(),
        Board::Looked(looked) if looked.has_program() => {
            vec![line(Tone::Note, "Board in boot loader")]
        }
        Board::Looked(_) => vec![
            line(Tone::Note, "Board in boot loader"),
            line(Tone::Warning, "No program that starts in flash"),
        ],
        Board::Interrupted(_) => vec![
            line(Tone::Warning, "Update of this board did not finish"),
            line(
                Tone::Note,
                "Board has to be in boot loader, at same USB port",
            ),
            line(Tone::Note, HOLD_BUTTON),
        ],
    }
}

/// Returns what the flash gets.
pub fn content(source: &Source, summary: &Summary) -> String {
    let build = match &summary.build {
        Some(build) => format!("build {build}"),
        None => "other firmware".to_owned(),
    };
    let what = match source {
        Source::Deployment {
            internal: InternalFiles::Keep,
            ..
        } => format!("Program of {build}. Files of /int on board stay"),
        Source::Deployment {
            internal: InternalFiles::Replace,
            ..
        } => format!("Program and /int of {build}"),
        Source::Backup { .. } => format!("Whole flash of backup with /int, {build}"),
    };
    Shown(&format!("{what}, for target {}", summary.target)).to_string()
}

/// Returns the name of the checkbox for an exception.
pub fn exception(exception: Exception) -> &'static str {
    match exception {
        Exception::BoardName => "Accept other or missing board name",
        Exception::Port => "Accept port that is not known as USB port of device",
        Exception::ChipOfBackup => "Accept backup of another chip",
    }
}

/// Returns the messages of a failure, a line each.
pub fn messages(messages: &[String]) -> Vec<Line> {
    messages.iter().map(|m| line(Tone::Error, m)).collect()
}

pub fn refusal(refused: &Refused) -> Vec<Line> {
    let messages = Failure::from(refused.clone()).messages();
    messages.iter().map(|m| line(Tone::Note, m)).collect()
}

pub fn event(event: &Event) -> Vec<Line> {
    let one = |tone, text: &str| vec![line(tone, text)];
    match event {
        Event::ExpectedChipNotCompared => one(Tone::Note, "Device not compared, missing chip ID"),
        Event::ChipNotCompared(reason) => {
            let reason = match reason {
                ChipUnknown::Missing => "missing in backup or device",
                ChipUnknown::BootLoader => "unknown in boot loader",
                ChipUnknown::AnyBoard => "any board in boot loader",
            };
            one(Tone::Note, &format!("Chip ID not compared, {reason}"))
        }
        Event::KeptFile(difference) => {
            let path = &difference.path;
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
            one(Tone::Note, &text)
        }
        Event::KeptModules => one(
            Tone::Note,
            "Kept /int/modules, descriptions of another firmware",
        ),
        Event::CardErrors(errors) => {
            let headline = "Files on card do not load with new firmware";
            let mut lines = one(Tone::Warning, headline);
            let errors = errors.iter();
            lines.extend(errors.map(|error| line(Tone::Warning, error.to_string())));
            lines.push(line(Tone::Warning, NEW_DEPLOYMENT));
            lines
        }
        Event::CardUnreadable(unreadable) => {
            let (path, error) = (&unreadable.path, &unreadable.error);
            let cause = error.failure();
            let cause = cause.map_or_else(|| error.to_string(), |cause| cause.to_string());
            let text = format!("Cannot read {path}, not checked with new firmware: {cause}");
            one(Tone::Warning, &text)
        }
        Event::Device {
            target,
            board,
            build_id,
        } => {
            let [board, build] = [board, build_id].map(|text| text.as_deref().unwrap_or("none"));
            let text = format!("Board {board}, target {target}, build {build}");
            one(Tone::Plain, &text)
        }
        Event::BootLoaderFound => one(Tone::Plain, "Boot loader found"),
        Event::BootLoaderReset => one(Tone::Plain, "Boot loader without answer, USB reset"),
        Event::Reading { bytes } => {
            one(Tone::Plain, &format!("Read of flash, {} KiB", bytes / 1024))
        }
        Event::BackupWritten { path, is_complete } => {
            let mut lines = one(Tone::Plain, &format!("Backup {}", path.display()));
            if !is_complete {
                let text = "Incomplete program in backup, cannot be restored";
                lines.push(line(Tone::Warning, text));
            }
            lines
        }
        Event::BackupLeftOut { is_complete: true } => {
            // The result still has this line when the new firmware is the present one.
            let text = "No backup. Former firmware cannot be restored from this computer";
            one(Tone::Warning, text)
        }
        Event::BackupLeftOut { is_complete: false } => one(
            Tone::Warning,
            "No backup, former program in flash was incomplete",
        ),
        Event::FlashUnchanged => one(Tone::Plain, "Flash has the content already"),
        Event::Writing { sectors } => {
            let sectors = counted(*sectors, "sector");
            one(Tone::Plain, &format!("Write of flash, {sectors}"))
        }
        Event::FlashVerified => one(Tone::Plain, "Flash verified"),
        Event::StartNotChecked(reason) => one(Tone::Note, unchecked(*reason)),
        Event::Answered { port, load } => {
            let text = format!("Answer at {}, load {}", port.display(), show::load(load));
            one(Tone::Plain, &text)
        }
        Event::Confirmed { build_id } => {
            one(Tone::Plain, &format!("Firmware runs, build {build_id}"))
        }
    }
}

fn unchecked(reason: Unchecked) -> &'static str {
    match reason {
        Unchecked::UnknownPort => "Start of firmware not checked, unknown port",
        Unchecked::OtherFirmware => "Start of firmware not checked, other firmware",
    }
}

/// Returns the name of the work between two events.
pub fn progress(progress: &Progress) -> &'static str {
    match progress.step {
        Step::Read => "Reading flash",
        Step::Write => "Writing flash",
        // The start of the program follows without a progress of its own.
        Step::Compare if progress.done == progress.total => "Completing flash",
        Step::Compare => "Comparing flash",
    }
}

/// Returns the work after the last event, without a progress of its own.
pub fn waiting(task: Task, last: Option<&Event>) -> &'static str {
    match last {
        None => match task {
            Task::Look => "Looking for board in boot loader",
            Task::Update => "Checking content and board",
        },
        Some(event) => match event {
            Event::ExpectedChipNotCompared
            | Event::ChipNotCompared(_)
            | Event::KeptFile(_)
            | Event::KeptModules
            | Event::CardErrors(_)
            | Event::CardUnreadable(_)
            | Event::BackupWritten { .. }
            | Event::BackupLeftOut { .. } => "Checking content and board",
            // Comes from the firmware before the boot loader, and after it from the flash.
            Event::Device { .. } => "Preparing board",
            Event::BootLoaderFound => "Opening boot loader",
            Event::BootLoaderReset => "Waiting for boot loader",
            Event::Reading { .. } => "Reading flash",
            Event::Writing { .. } => "Writing flash",
            Event::FlashUnchanged | Event::FlashVerified => "Starting firmware",
            Event::StartNotChecked(_) | Event::Answered { .. } | Event::Confirmed { .. } => {
                "Checking firmware"
            }
        },
    }
}

/// Returns the title of an end.
pub fn title(outcome: &Outcome) -> &'static str {
    let is_stopped = |reason: &Reason<Cancelled>| match reason {
        Reason::Stopped(Cancelled) => true,
        Reason::Failed(_) => false,
    };
    match outcome {
        Outcome::Updated(_) => "Firmware updated",
        Outcome::Look(reason) if is_stopped(reason) => "Look at board cancelled",
        Outcome::Look(_) => "No usable board in boot loader",
        Outcome::Unfinished(Unfinished::Unstarted(Unstarted::Cancelled)) => "Update cancelled",
        Outcome::Unfinished(Unfinished::Failed(failed)) if is_stopped(&failed.reason) => {
            "Update cancelled"
        }
        Outcome::Unfinished(_) => "Update failed",
        Outcome::Lost(Task::Look) => "Look at board ended early",
        Outcome::Lost(Task::Update) => "Update ended early",
    }
}

/// Returns what has ended a job.
pub fn outcome(outcome: &Outcome) -> Vec<Line> {
    let reason = |reason: &Reason<Cancelled>| match reason {
        Reason::Stopped(Cancelled) => Vec::new(),
        Reason::Failed(failure) => messages(&failure.messages()),
    };
    match outcome {
        Outcome::Updated(Updated::Running(load)) => loaded(load),
        // The event has told the reason.
        Outcome::Updated(Updated::NotChecked(_)) => Vec::new(),
        Outcome::Look(own) => reason(own),
        Outcome::Unfinished(Unfinished::Unstarted(unstarted)) => {
            let mut lines = messages(&unstarted.messages());
            lines.push(line(Tone::Note, "Board not asked, not changed"));
            lines
        }
        Outcome::Unfinished(Unfinished::Failed(failed)) => reason(&failed.reason),
        Outcome::Lost(task) => {
            let mut lines = vec![line(Tone::Error, "[update error]: Missing end of work")];
            if *task == Task::Update {
                lines.push(line(Tone::Warning, "State of board unknown"));
                lines.push(line(Tone::Warning, BUTTON));
            }
            lines
        }
    }
}

fn loaded(load: &LoadStatus) -> Vec<Line> {
    match load {
        LoadStatus::Complete => vec![line(Tone::Plain, "Configuration loaded")],
        LoadStatus::Loading => vec![line(Tone::Warning, "Configuration still loads")],
        LoadStatus::StoppedAtFile { .. }
        | LoadStatus::StoppedAtLine { .. }
        | LoadStatus::StoppedAtLink { .. }
        | LoadStatus::StoppedAtSchedule { .. } => vec![
            line(
                Tone::Warning,
                format!("Load of configuration {}", show::load(load)),
            ),
            line(Tone::Warning, NEW_DEPLOYMENT),
        ],
    }
}

/// Returns the state of the board after an update that did not end well.
pub fn left(left: &Left) -> Vec<Line> {
    let note = |text| line(Tone::Note, text);
    let warning = |text| line(Tone::Warning, text);
    match left {
        Left::Absent => vec![note("Board not found, not changed")],
        Left::Silent => vec![note("Board not changed, no firmware answered")],
        Left::Running => vec![note("Board not changed, firmware runs")],
        Left::Refused { .. } => vec![
            note("Board not changed, firmware runs"),
            note("Boot button starts boot loader as well"),
        ],
        Left::Requested { .. } => vec![
            note("Flash not changed, boot loader requested and not found"),
            note("Check USB cable, and disconnect receivers from UARTs"),
            note(POWER),
        ],
        Left::BootLoader {
            program: Program::Missing,
            ..
        } => vec![
            warning("Flash not changed, program incomplete before this update"),
            warning(BUTTON),
        ],
        Left::BootLoader {
            program: Program::Unread | Program::Present,
            ..
        } => vec![note("Flash not changed, boot loader runs"), note(POWER)],
        Left::Unanswered {
            program: Program::Present,
            ..
        } => vec![
            note("Flash not changed, boot loader does not answer"),
            note(POWER),
        ],
        Left::Unanswered {
            program: Program::Unread | Program::Missing,
            ..
        } => vec![
            warning("Flash not changed, boot loader does not answer"),
            warning("Keep power on, program possibly incomplete"),
            warning(BUTTON),
        ],
        Left::Restarted => vec![note("Flash not changed, old firmware started")],
        Left::Changing { changed, .. } => vec![
            warning(match changed {
                Changed::Unknown => "Program possibly incomplete",
                Changed::Incomplete => "Program incomplete, only boot loader runs",
            }),
            warning(BUTTON),
        ],
        Left::Complete => vec![note("Flash complete, boot loader runs"), note(POWER)],
        Left::Started(_) => vec![
            note("Flash complete, firmware started"),
            note("Check USB cable. Reset or power cycle starts firmware again"),
            note("Another write needs boot loader, started with boot button"),
        ],
    }
}

/// Returns what helps after a refusal; `None` when the message or the state tells it.
pub fn advice(refused: &Refused) -> Option<&'static str> {
    match refused {
        Refused::OtherChip(_) => Some("Connect the board of the question, or the one at the port"),
        Refused::KeptInternal(_) | Refused::DamagedInternal | Refused::MissingDisk { .. } => {
            Some("Replacement of /int does not need the files of the board")
        }
        Refused::MissingTarget => Some(FIRST_INSTALLATION),
        Refused::OtherBoard(OtherBoard::UsbPort { .. }) => {
            Some("Connect the board to its USB port from before, or use nfdevice update --dfu")
        }
        Refused::OtherBoard(OtherBoard::ChangedFlash) => Some("Look at the board again"),
        Refused::OtherBoard(OtherBoard::Chip { .. } | OtherBoard::ForeignFlash)
        | Refused::OtherDevice { .. } => Some("Connect only the board that is meant"),
        Refused::UnknownUsbPort => Some("Board needs nfdevice update --dfu"),
        Refused::UnknownRequest | Refused::MissingBootLoader => Some(HOLD_BUTTON),
        Refused::BootLoaderBefore | Refused::SeveralBootLoaders => {
            Some("Disconnect the other boards in boot loader")
        }
        Refused::Target { .. }
        | Refused::Board { .. }
        | Refused::MissingBoard
        | Refused::MissingBoardInDeployment
        | Refused::Chip { .. }
        | Refused::Port(_)
        | Refused::OtherTarget { .. }
        | Refused::Layout { .. }
        | Refused::ChipUnreadable { .. }
        | Refused::RequestWithoutEffect
        | Refused::LostInReset
        | Refused::FlashDiffers { .. }
        | Refused::OtherBuild { .. }
        | Refused::NoAnswer { .. } => None,
    }
}

/// Returns the name of the button for a way, and its tooltip.
pub fn way(way: Way) -> (&'static str, &'static str) {
    match way {
        Way::TryAgain => ("Try again", "Go back to the question. Nothing starts yet"),
        Way::RestoreBackup => (
            "Restore backup",
            "Go to the question with the backup. Nothing starts yet",
        ),
        Way::Look => (
            "Board in boot loader",
            "Read the flash of the board in the boot loader. Changes nothing",
        ),
    }
}
