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

//! Texts for each end of an update.

use std::io;
use std::num::NonZeroU32;

use nf_core::diagnostic::at_start;
use nf_device::Failure;
use nf_device::observer::Reason;
use nf_device::update::{
    BackupError, Changed, ChipUnknown, Difference, DifferenceKind, Failed, Left, Program, Recovery,
    Refused, Unchecked, Updated,
};
use nfcp::state::LoadStatus;

use super::*;
use crate::device::note::{Line, Tone};
use crate::device::update::job::{Cancelled, Unfinished, Unstarted, Unusable};
use crate::device::update::state::{Outcome, Task};
use crate::device::update::text;

fn texts(lines: &[Line]) -> Vec<&str> {
    lines.iter().map(|line| line.text.as_str()).collect()
}

fn recovery() -> Recovery {
    Recovery {
        target: "t".to_owned(),
        backup: None,
    }
}

#[test]
fn every_state_that_is_left() {
    let target = || "t".to_owned();
    let boot_loader = |program| Left::BootLoader {
        program,
        target: None,
    };
    let unanswered = |program| Left::Unanswered {
        program,
        target: None,
    };
    let changing = |changed| Left::Changing {
        changed,
        recovery: recovery(),
    };
    let cases = [
        (Left::Absent, "Board not found, not changed"),
        (Left::Silent, "Board not changed, no firmware answered"),
        (Left::Running, "Board not changed, firmware runs"),
        (
            Left::Refused { target: target() },
            "Board not changed, firmware runs|Boot button starts boot loader as well",
        ),
        (
            Left::Requested { target: target() },
            "Flash not changed, boot loader requested and not found|Check USB cable, and \
             disconnect receivers from UARTs|Reset or power cycle starts firmware",
        ),
        (
            boot_loader(Program::Unread),
            "Flash not changed, boot loader runs|Reset or power cycle starts firmware",
        ),
        (
            boot_loader(Program::Present),
            "Flash not changed, boot loader runs|Reset or power cycle starts firmware",
        ),
        (
            boot_loader(Program::Missing),
            "Flash not changed, program incomplete before this update|After loss of power, first \
             start boot loader with boot button",
        ),
        (
            unanswered(Program::Present),
            "Flash not changed, boot loader does not answer|Reset or power cycle starts firmware",
        ),
        (
            unanswered(Program::Unread),
            "Flash not changed, boot loader does not answer|Keep power on, program possibly \
             incomplete|After loss of power, first start boot loader with boot button",
        ),
        (
            unanswered(Program::Missing),
            "Flash not changed, boot loader does not answer|Keep power on, program possibly \
             incomplete|After loss of power, first start boot loader with boot button",
        ),
        (Left::Restarted, "Flash not changed, old firmware started"),
        (
            changing(Changed::Unknown),
            "Program possibly incomplete|After loss of power, first start boot loader with boot \
             button",
        ),
        (
            changing(Changed::Incomplete),
            "Program incomplete, only boot loader runs|After loss of power, first start boot \
             loader with boot button",
        ),
        (
            Left::Complete,
            "Flash complete, boot loader runs|Reset or power cycle starts firmware",
        ),
        (
            Left::Mute(recovery()),
            "Firmware written and checked, but no reply after start|Other protocol version \
             possible, try tools of firmware release|Or check USB cable. Reset or power cycle \
             starts firmware again|Another write needs boot loader, started with boot button",
        ),
        (
            Left::Started(recovery()),
            "Flash complete, firmware started|Check USB cable. Reset or power cycle starts \
             firmware again|Another write needs boot loader, started with boot button",
        ),
    ];
    for (left, expected) in cases {
        assert_eq!(texts(&text::left(&left)).join("|"), expected, "{left:?}");
    }
}

#[test]
fn every_outcome() {
    let unstarted = |own| Outcome::Unfinished(Unfinished::Unstarted(own));
    let failed = |reason| {
        Outcome::Unfinished(Unfinished::Failed(Box::new(Failed {
            reason,
            left: Left::Running,
            repair: None,
        })))
    };
    let error = || io::Error::other("full");
    let file = || PathBuf::from("/a");
    let running = |load| Outcome::Updated(Updated::Running(load));
    let not_checked = |own| Outcome::Updated(Updated::NotChecked(own));
    let reason = || "no block".to_owned();
    let path = || "/ext/a".to_owned();
    let stopped = |place: &str| {
        format!(
            "Firmware updated|Load of configuration stopped at {place}: no block|Configuration \
             needs new deployment"
        )
    };
    let unasked = "Board not asked, not changed";
    let refused = Reason::Failed(Failure::from(Refused::UnknownRequest));
    let cases = [
        (
            running(LoadStatus::Complete),
            "Firmware updated|Configuration loaded".to_owned(),
        ),
        (
            running(LoadStatus::Loading),
            "Firmware updated|Configuration still loads".to_owned(),
        ),
        (
            running(LoadStatus::StoppedAtFile {
                path: path(),
                reason: reason(),
            }),
            stopped("/ext/a"),
        ),
        (
            running(LoadStatus::StoppedAtLine {
                path: path(),
                line: NonZeroU32::MIN,
                reason: reason(),
            }),
            stopped("/ext/a:1"),
        ),
        (
            running(LoadStatus::StoppedAtLink { reason: reason() }),
            stopped("links"),
        ),
        (
            running(LoadStatus::StoppedAtSchedule { reason: reason() }),
            stopped("schedules"),
        ),
        (
            not_checked(Unchecked::UnknownPort),
            "Firmware updated".to_owned(),
        ),
        (
            not_checked(Unchecked::OtherFirmware),
            "Firmware updated".to_owned(),
        ),
        (
            Outcome::Look(Reason::Stopped(Cancelled)),
            "Look at board cancelled".to_owned(),
        ),
        (
            Outcome::Look(Reason::Failed(Failure::from(Refused::MissingBootLoader))),
            "No usable board in boot loader|[usb error]: Missing device in boot loader, 0483:df11"
                .to_owned(),
        ),
        (
            failed(Reason::Stopped(Cancelled)),
            "Update cancelled".to_owned(),
        ),
        (
            failed(refused),
            "Update failed|[boot loader error]: Unknown request, firmware of device too old"
                .to_owned(),
        ),
        (
            unstarted(Unstarted::Cancelled),
            format!("Update cancelled|{unasked}"),
        ),
        (
            unstarted(Unstarted::Unusable(Unusable::Backup {
                error: BackupError::IncompleteProgram,
                file: file(),
            })),
            format!("Update failed|[backup error]: Incomplete program in backup, /a|{unasked}"),
        ),
        (
            unstarted(Unstarted::Unusable(Unusable::Failure(Failure::Read(
                file(),
                error(),
            )))),
            format!("Update failed|[io error]: Cannot read /a: full|{unasked}"),
        ),
        (
            unstarted(Unstarted::Changed(file())),
            format!("Update failed|[update error]: Changed content since question, /a|{unasked}"),
        ),
        (
            unstarted(Unstarted::Directory(file(), error())),
            format!("Update failed|[io error]: Cannot create /a: full|{unasked}"),
        ),
        (
            unstarted(Unstarted::Backup(Failure::ExistingFile(file()))),
            format!("Update failed|[output error]: Existing file /a|{unasked}"),
        ),
        (
            Outcome::Lost(Task::Look),
            "Look at board ended early|[update error]: Missing end of work".to_owned(),
        ),
        (
            Outcome::Lost(Task::Update),
            "Update ended early|[update error]: Missing end of work|State of board unknown|After \
             loss of power, first start boot loader with boot button"
                .to_owned(),
        ),
    ];
    for (outcome, expected) in cases {
        let lines = text::outcome(&outcome);
        let mut found = vec![text::title(&outcome)];
        found.extend(texts(&lines));
        assert_eq!(found.join("|"), expected, "{outcome:?}");
    }
}

/// What was not compared and what stays old is no plain result.
#[test]
fn facts_for_the_user_stand_out() {
    let kept = |kind| {
        Event::KeptFile(Difference {
            path: "a.nfnet".to_owned(),
            kind,
        })
    };
    let diagnostic = at_start("/ext/a".to_owned(), "config error", "Bad x".to_owned());
    let path = PathBuf::from("/a");
    for (event, expected) in [
        (
            Event::ExpectedChipNotCompared,
            "Device not compared, missing chip ID",
        ),
        (
            Event::ChipNotCompared(ChipUnknown::Missing),
            "Chip ID not compared, missing in backup or device",
        ),
        (
            Event::ChipNotCompared(ChipUnknown::BootLoader),
            "Chip ID not compared, unknown in boot loader",
        ),
        (
            Event::ChipNotCompared(ChipUnknown::AnyBoard),
            "Chip ID not compared, any board in boot loader",
        ),
        (
            kept(DifferenceKind::OtherContent),
            "Kept /int/a.nfnet, other content in deployment",
        ),
        (
            kept(DifferenceKind::MissingInDeployment),
            "Kept /int/a.nfnet, missing in deployment",
        ),
        (
            kept(DifferenceKind::MissingOnDevice),
            "Missing /int/a.nfnet on device, new in deployment",
        ),
        (
            Event::KeptModules,
            "Kept /int/modules, descriptions of another firmware",
        ),
        (
            Event::CardErrors(vec![diagnostic]),
            "Files on card do not load with new firmware|/ext/a:1:1: error: [config error]: Bad \
             x|Configuration needs new deployment",
        ),
        (
            Event::BackupWritten {
                path,
                is_complete: false,
            },
            "Backup /a|Incomplete program in backup, cannot be restored",
        ),
        (
            Event::BackupLeftOut { is_complete: true },
            "No backup. Former firmware cannot be restored from this computer",
        ),
        (
            Event::BackupLeftOut { is_complete: false },
            "No backup, former program in flash was incomplete",
        ),
        (
            Event::StartNotChecked(Unchecked::UnknownPort),
            "Start of firmware not checked, unknown port",
        ),
        (
            Event::StartNotChecked(Unchecked::OtherFirmware),
            "Start of firmware not checked, other firmware",
        ),
    ] {
        let lines = text::event(&event);
        assert_eq!(texts(&lines).join("|"), expected);
        let last = lines.last().unwrap();
        assert_ne!(last.tone, Tone::Plain, "{event:?}");
    }
}

#[test]
fn control_characters_of_a_board_are_escaped() {
    let event = Event::Device {
        target: "t".to_owned(),
        board: Some("a\nb\u{1b}".to_owned()),
        build_id: None,
    };
    let lines = text::event(&event);
    assert_eq!(texts(&lines), ["Board a\\nb\\u{1b}, target t, build none"]);
    let refused = Refused::Board {
        found: "a\nb".to_owned(),
        expected: "c".to_owned(),
    };
    assert!(texts(&text::refusal(&refused))[0].contains("`a\\nb`"));
}
