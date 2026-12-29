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

//! Updates as data: events, outcome and what a failure leaves.

#[path = "../../nfdevice/tests/common/mod.rs"]
mod common;

use std::convert::Infallible;
use std::path::{Path, PathBuf};

use common::board::{BOARD, Board, Build, FLASH, TARGET, directories};
use nf_device::Failure;
use nf_device::observer::{Observer, Reason};
use nf_device::update::{
    BackupError, BackupPlace, Changed, Content, Event, Failed, InternalFiles, Left, NewFile,
    Options, Program, Reach, Recovery, Refused, Unchecked, Updated, update,
};
use nf_dfu::simulator::{Command, Presence};
use nfcp::state::LoadStatus;

const BOOT_LOADER: Reach<'static> = Reach::BootLoader {
    port: None,
    target: None,
};

fn nfcp() -> Reach<'static> {
    let port = Path::new("usb0");
    let any_port = false;
    Reach::Nfcp { port, any_port }
}

struct Case {
    old: Build,
    new: Build,
    board: Board,
    deployment: PathBuf,
    backups: PathBuf,
}

impl Case {
    /// Starts a board with the build `a`, and writes the build `b`.
    fn new(name: &str) -> Self {
        let (mut old, mut new) = (Build::new(b'a'), Build::new(b'b'));
        old.shrink();
        new.shrink();
        let [deployment, backups] = directories(name, ["deployment", "backups"]);
        let board = Board::new(&old);
        board.know(&new);
        new.write(&deployment);
        Self {
            old,
            new,
            board,
            deployment,
            backups,
        }
    }

    fn content(&self) -> Content {
        Content::deployment(&self.deployment, InternalFiles::Replace, false)
            .expect("deployment is valid")
    }

    fn update<O: Observer<Event>>(
        &self,
        reach: Reach<'_>,
        observer: &mut O,
    ) -> Result<Updated, Box<Failed<O::Stop>>> {
        let backup = BackupPlace::Directory(&self.backups);
        let options = Options { reach, backup };
        update(&self.board, &self.content(), options, observer)
    }

    /// Updates and returns the events with the outcome.
    fn events(&self, reach: Reach<'_>) -> (Vec<Event>, Result<Updated, Box<Failed<Infallible>>>) {
        let mut events = Vec::new();
        let result = self.update(reach, &mut |event| {
            events.push(event);
            Ok(())
        });
        (events, result)
    }

    /// Returns the only backup.
    fn backup(&self) -> PathBuf {
        let files = std::fs::read_dir(&self.backups).unwrap();
        let mut files = files.map(|file| file.unwrap().path());
        let file = files.next().expect("a backup exists");
        assert_eq!(files.next(), None);
        file
    }
}

/// Returns the name of an event.
fn name(event: &Event) -> String {
    let text = format!("{event:?}");
    let end = text.find(|c: char| !c.is_alphanumeric());
    text[..end.unwrap_or(text.len())].to_owned()
}

fn names(events: &[Event]) -> Vec<String> {
    events.iter().map(name).collect()
}

#[test]
fn events_come_in_the_order_of_the_work() {
    let case = Case::new("device_update_events");
    let (events, result) = case.events(nfcp());
    assert_eq!(result.unwrap(), Updated::Running(LoadStatus::Complete));
    let expected = [
        "Device",
        "BootLoaderFound",
        "Reading",
        "BackupWritten",
        "Writing",
        "FlashVerified",
        "Answered",
        "Confirmed",
    ];
    assert_eq!(names(&events), expected);
    let Event::Device {
        target,
        board,
        build_id,
    } = &events[0]
    else {
        panic!("{:?}", events[0]);
    };
    assert_eq!((target.as_str(), board.as_deref()), (TARGET, Some(BOARD)));
    assert_eq!(*build_id, Some(case.old.id()));
    assert!(matches!(events[2], Event::Reading { bytes: FLASH }));
    let Event::BackupWritten { path, is_complete } = &events[3] else {
        panic!("{:?}", events[3]);
    };
    assert_eq!((path, *is_complete), (&case.backup(), true));
    assert!(case.board.flash() == case.new.flash());

    let (events, result) = case.events(nfcp());
    assert_eq!(result.unwrap(), Updated::Running(LoadStatus::Complete));
    assert!(matches!(events[4], Event::FlashUnchanged));

    case.board.press_button();
    let (events, result) = case.events(BOOT_LOADER);
    let unchecked = Unchecked::UnknownPort;
    assert_eq!(result.unwrap(), Updated::NotChecked(unchecked));
    let expected = [
        "BootLoaderFound",
        "Reading",
        "Device",
        "BackupWritten",
        "FlashUnchanged",
        "FlashVerified",
        "StartNotChecked",
    ];
    assert_eq!(names(&events), expected);
}

/// Observer that stops at an event, by its number.
struct StopAt {
    left: usize,
    failures: usize,
}

impl Observer<Event> for StopAt {
    type Stop = String;

    fn event(&mut self, event: Event) -> Result<(), String> {
        match self.left.checked_sub(1) {
            Some(left) => {
                self.left = left;
                Ok(())
            }
            None => Err(name(&event)),
        }
    }

    fn failed(&mut self, _: &Failure) {
        self.failures += 1;
    }
}

#[test]
fn a_stop_leaves_the_old_or_the_new_flash() {
    let mut stops = Vec::new();
    for left in 0.. {
        let case = Case::new("device_update_stop");
        let mut observer = StopAt { left, failures: 0 };
        let Err(failed) = case.update(nfcp(), &mut observer) else {
            break;
        };
        assert_eq!(observer.failures, 0);
        let Failed { reason, left } = *failed;
        let Reason::Stopped(event) = reason else {
            panic!("{reason:?}");
        };
        let target = TARGET.to_owned();
        let (expected, flash, presence) = match event.as_str() {
            "Device" => (Left::Running, case.old.flash(), None),
            "BootLoaderFound" => {
                let program = Program::Unread;
                let target = Some(target);
                let left = Left::BootLoader { program, target };
                (left, case.old.flash(), Some(Presence::Attached))
            }
            "Reading" | "BackupWritten" | "Writing" => (Left::Restarted, case.old.flash(), None),
            "FlashVerified" => {
                let presence = Some(Presence::Attached);
                (Left::Complete, case.new.flash(), presence)
            }
            "Answered" | "Confirmed" => {
                let backup = Some(case.backup());
                let left = Left::Started(Recovery { target, backup });
                (left, case.new.flash(), None)
            }
            event => panic!("unknown event {event}"),
        };
        assert_eq!(left, expected, "{event}");
        assert!(case.board.flash() == flash, "{event}");
        if let Some(presence) = presence {
            assert_eq!(case.board.dfu().presence(), presence, "{event}");
        }
        assert!(case.board.boot_loader_requests() <= 1);
        stops.push(event);
    }
    assert_eq!(stops.len(), 8, "{stops:?}");
}

#[test]
fn a_failed_write_tells_the_program_and_the_way_back() {
    let case = Case::new("device_update_write");
    let dfu = case.board.dfu();
    dfu.configure(|setup| setup.write_protected = vec![1]);
    let left = usize::MAX;
    let mut observer = StopAt { left, failures: 0 };
    let failed = *case.update(nfcp(), &mut observer).unwrap_err();
    assert_eq!(observer.failures, 1);
    let Reason::Failed(Failure::Update(reason)) = &failed.reason else {
        panic!("{:?}", failed.reason);
    };
    let address = 0x0800_4000;
    assert_eq!(**reason, Refused::FlashDiffers { address });
    let recovery = Recovery {
        target: TARGET.to_owned(),
        backup: Some(case.backup()),
    };
    let changed = Changed::Incomplete;
    assert_eq!(failed.left, Left::Changing { changed, recovery });
}

#[test]
fn an_update_without_a_backup_writes_no_file_and_has_no_way_back() {
    let case = Case::new("device_update_no_backup");
    let dfu = case.board.dfu();
    dfu.configure(|setup| setup.write_protected = vec![1]);
    let options = Options {
        reach: nfcp(),
        backup: BackupPlace::None,
    };
    let mut events = Vec::new();
    let mut observer = |event| {
        events.push(event);
        Ok::<(), Infallible>(())
    };
    let result = update(&case.board, &case.content(), options, &mut observer);
    let failed = *result.unwrap_err();
    let expected = [
        "Device",
        "BootLoaderFound",
        "Reading",
        "BackupLeftOut",
        "Writing",
    ];
    assert_eq!(names(&events), expected);
    assert!(matches!(
        events[3],
        Event::BackupLeftOut { is_complete: true }
    ));
    let recovery = Recovery {
        target: TARGET.to_owned(),
        backup: None,
    };
    let changed = Changed::Incomplete;
    assert_eq!(failed.left, Left::Changing { changed, recovery });
    // A file without a place of its own goes to the current directory.
    for file in std::fs::read_dir(".").unwrap() {
        let path = file.unwrap().path();
        assert!(path.extension().is_none_or(|e| e != "nfbackup"), "{path:?}");
    }
}

/// The texts of the library name no option of a command line.
#[test]
fn a_refusal_is_data() {
    let mut case = Case::new("device_update_refused");
    let name = "name \"NUCLEO-F746ZG test bed\"";
    case.old
        .edit_internal("board.nfboard", name, "name \"Other board\"");
    case.board = Board::new(&case.old);
    let (events, result) = case.events(nfcp());
    assert!(events.is_empty(), "{events:?}");
    let failed = *result.unwrap_err();
    assert_eq!(failed.left, Left::Running);
    let Reason::Failed(failure) = failed.reason;
    let message = "[compatibility error]: Board `Other board` of device, \
                   deployment for `NUCLEO-F746ZG test bed`";
    assert_eq!(failure.messages(), [message]);
    let Failure::Update(reason) = failure else {
        panic!("{failure:?}");
    };
    let expected = Refused::Board {
        found: "Other board".to_owned(),
        expected: BOARD.to_owned(),
    };
    assert_eq!(*reason, expected);
    let commands = case.board.dfu().commands();
    let is_change = |c: &Command| matches!(c, Command::Erase(_) | Command::Write { .. });
    assert!(!commands.iter().any(is_change));
}

#[test]
fn a_backup_restores_and_needs_a_whole_program() {
    let case = Case::new("device_update_restore");
    case.events(nfcp()).1.unwrap();
    let first = std::fs::read(case.backup()).unwrap();
    let content = Content::backup(&first, false).unwrap();
    assert_eq!(content.target(), TARGET);
    assert_eq!(content.build_id(), Some(case.old.id()));
    let second = case.backups.join("second");
    let options = Options {
        reach: nfcp(),
        backup: BackupPlace::File(NewFile::new(&second).unwrap()),
    };
    let mut observer = |_: Event| Ok::<(), Infallible>(());
    update(&case.board, &content, options, &mut observer).unwrap();
    assert!(case.board.flash() == case.old.flash());
    let exists = NewFile::new(&second).unwrap_err();
    assert!(matches!(exists, Failure::ExistingFile(path) if path == second));

    // The backup of an interrupted update.
    let mut flash = case.old.flash();
    flash[..8].fill(0xff);
    let dfu = case.board.dfu();
    dfu.configure(|setup| setup.flash = flash);
    case.board.press_button();
    let third = case.backups.join("third");
    let options = Options {
        reach: BOOT_LOADER,
        backup: BackupPlace::File(NewFile::new(&third).unwrap()),
    };
    let mut events = Vec::new();
    let mut observer = |event| {
        events.push(event);
        Ok::<(), Infallible>(())
    };
    update(&case.board, &case.content(), options, &mut observer).unwrap();
    let is_incomplete = |event: &Event| {
        matches!(
            event,
            Event::BackupWritten {
                is_complete: false,
                ..
            }
        )
    };
    assert!(events.iter().any(is_incomplete), "{events:?}");
    let third = std::fs::read(&third).unwrap();
    let error = Content::backup(&third, false).err();
    assert_eq!(error, Some(BackupError::IncompleteProgram));
}
