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

//! Jobs of the window on a simulated board.

use std::fs;
use std::time::Duration;

use nf_device::observer::Reason;
use nf_device::update::{Content, InternalFiles, Left, OtherBoard, OtherChip, Refused, Updated};
use nf_dfu::simulator::{Fault, Presence};
use nfcp::state::LoadStatus;

use super::common::board::BOARD;
use super::*;
use crate::device::update::job::{Cancelled, Unfinished, Unstarted};
use crate::device::update::state::{Outcome, Task};

/// Transfer in the middle of the write.
const MIDDLE: usize = 350;
const NAME: &str = "name \"NUCLEO-F746ZG test bed\"";
const WHOLE: [&str; 8] = [
    "Device",
    "BootLoaderFound",
    "Reading",
    "BackupWritten",
    "Writing",
    "FlashVerified",
    "Answered",
    "Confirmed",
];

#[track_caller]
fn assert_updated(update: &Update) {
    let outcome = &end(update).outcome;
    let running = Updated::Running(LoadStatus::Complete);
    assert!(
        matches!(outcome, Outcome::Updated(updated) if *updated == running),
        "{outcome:?}"
    );
    assert!(end(update).ways().is_empty());
}

/// Expects an update that was started without a check at a port.
#[track_caller]
fn assert_written(update: &Update) {
    let outcome = &end(update).outcome;
    assert!(
        matches!(outcome, Outcome::Updated(Updated::NotChecked(_))),
        "{outcome:?}"
    );
}

#[track_caller]
fn assert_refused(update: &Update, expected: &Refused) {
    assert_eq!(end(update).refused(), Some(expected));
}

fn is_cancelled(update: &Update) -> bool {
    match &end(update).outcome {
        Outcome::Unfinished(Unfinished::Failed(failed)) => {
            matches!(failed.reason, Reason::Stopped(Cancelled))
        }
        Outcome::Unfinished(Unfinished::Unstarted(Unstarted::Cancelled)) => true,
        _ => false,
    }
}

fn other_chip(case: &Case) {
    let nfcp = case.board.nfcp();
    nfcp.configure(|setup| setup.chip_id = vec![9; 12]);
    let dfu = case.board.dfu();
    dfu.configure(|setup| setup.outside[0].1 = vec![9; 12]);
    let serial = Some("09".repeat(12));
    case.board.conditions().serial.replace(serial);
}

#[test]
fn an_update_writes_a_backup_and_a_restore_brings_it_back() {
    let case = Case::new("restore");
    let mut update = case.question();
    let mut events = case.start(&mut update);
    events.retain(|name| !name.starts_with("Kept"));
    assert_eq!(events, WHOLE);
    assert_updated(&update);
    assert!(case.is_new());
    let files = case.files();
    let name = files[0].file_name().unwrap().to_str().unwrap();
    let start = "nodeflight-NUCLEO_F746ZG_test_bed-aaaaaaaaaaaa-";
    assert!(name.starts_with(start) && files.len() == 1, "{name}");

    let mut update = window();
    update.poll(Some(&case.connected()));
    update.set_source(backup_source(&files[0]));
    settle(&mut update);
    case.start(&mut update);
    assert_updated(&update);
    assert!(case.is_old());
    // The one of the present firmware, which was the new one.
    assert_eq!(case.files().len(), 2);
}

#[test]
fn an_update_and_a_restore_without_a_backup() {
    let case = Case::new("no_backup");
    case.start(&mut case.question());
    let file = case.files().remove(0);
    let mut update = window();
    update.poll(Some(&case.connected()));
    update.set_source(backup_source(&file));
    settle(&mut update);
    update.question_mut().unwrap().set_backup(false);
    let events = case.start(&mut update);
    assert!(events.contains(&"BackupLeftOut".to_owned()));
    assert_updated(&update);
    assert!(case.is_old());
    let mut update = case.question();
    update.question_mut().unwrap().set_backup(false);
    case.start(&mut update);
    assert_updated(&update);
    assert!(case.is_new());
    assert_eq!(case.files().len(), 1);
}

#[test]
fn kept_files_of_int_stay() {
    let case = Case::new("keep");
    let mut update = case.question();
    let files = InternalFiles::Keep;
    update.question_mut().unwrap().set_internal(files);
    let events = case.start(&mut update);
    assert_updated(&update);
    assert!(events.contains(&"KeptModules".to_owned()));
    let split = super::common::board::SPLIT;
    assert!(case.board.flash()[split..] == case.old.flash()[split..]);
    assert!(case.board.flash()[..split] == case.new.flash()[..split]);
}

/// The connection was to a device that is not at the port any more.
#[test]
fn another_chip_at_the_port_gets_no_exception() {
    let case = Case::new("other_chip");
    let mut update = case.question();
    other_chip(&case);
    let events = case.start(&mut update);
    assert!(events.is_empty());
    let refused = end(&update).refused().unwrap().clone();
    let other = OtherChip::OtherId {
        found: nfcp::state::ChipId::new(&[9; 12]).unwrap(),
        expected: nfcp::state::ChipId::new(&[1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13]).unwrap(),
    };
    assert_eq!(refused, Refused::OtherChip(other));
    assert_eq!(end(&update).left(), Some(&Left::Running));
    assert_eq!(end(&update).ways(), [Way::TryAgain]);
    assert!(end(&update).offer().is_none());
    case.go(&mut update, Way::TryAgain);
    assert_eq!(offered(&update), []);
    assert!(case.is_old());
    assert_eq!(case.board.boot_loader_requests(), 0);
}

#[test]
fn another_board_name_needs_the_exception() {
    let case = Case::with("board_name", |old, _| {
        old.edit_internal("board.nfboard", NAME, "name \"Other board\"");
    });
    let mut update = case.question();
    assert_eq!(offered(&update), []);
    case.start(&mut update);
    let expected = Refused::Board {
        found: "Other board".to_owned(),
        expected: BOARD.to_owned(),
    };
    assert_refused(&update, &expected);
    case.go(&mut update, Way::TryAgain);
    assert_eq!(offered(&update), [(Exception::BoardName, false)]);
    // An offer alone changes nothing.
    case.start(&mut update);
    assert_refused(&update, &expected);
    case.go(&mut update, Way::TryAgain);
    let exception = Exception::BoardName;
    update.question_mut().unwrap().accept(exception, true);
    case.start(&mut update);
    assert_updated(&update);
    assert!(case.is_new());
}

/// The port of a debug probe, and a device whose connection has no chip ID.
#[test]
fn an_unknown_port_needs_the_exception() {
    let case = Case::new("port");
    case.board.conditions().serial.replace(None);
    let without_id = Case::new("port_no_id");
    let nfcp = without_id.board.nfcp();
    nfcp.configure(|setup| setup.chip_id = Vec::new());
    for (case, has_id) in [(case, true), (without_id, false)] {
        let mut update = case.question();
        case.start(&mut update);
        assert_refused(&update, &Refused::Port("usb0".into()));
        case.go(&mut update, Way::TryAgain);
        if !has_id {
            // Nothing tells that the device after the update is the one before it.
            assert_eq!(offered(&update), []);
            continue;
        }
        assert_eq!(offered(&update), [(Exception::Port, false)]);
        let exception = Exception::Port;
        update.question_mut().unwrap().accept(exception, true);
        case.start(&mut update);
        assert_updated(&update);
    }
}

#[test]
fn a_backup_of_another_chip_needs_the_exception() {
    let case = Case::new("backup_chip");
    case.start(&mut case.question());
    let file = case.files().remove(0);
    other_chip(&case);
    let mut update = window();
    update.poll(Some(&case.connected()));
    update.set_source(backup_source(&file));
    settle(&mut update);
    case.start(&mut update);
    let refused = end(&update).refused();
    assert!(matches!(refused, Some(Refused::Chip { .. })), "{refused:?}");
    assert!(case.is_new());
    case.go(&mut update, Way::TryAgain);
    assert_eq!(offered(&update), [(Exception::ChipOfBackup, false)]);
    let exception = Exception::ChipOfBackup;
    update.question_mut().unwrap().accept(exception, true);
    case.start(&mut update);
    assert_updated(&update);
    assert!(case.is_old());
}

/// Each exception stays while the next one is refused.
#[test]
fn two_exceptions_add_up() {
    let case = Case::with("two_exceptions", |old, _| {
        old.edit_internal("board.nfboard", NAME, "name \"Other board\"");
    });
    case.board.conditions().serial.replace(None);
    let mut update = case.question();
    for exception in [Exception::BoardName, Exception::Port] {
        case.start(&mut update);
        case.go(&mut update, Way::TryAgain);
        update.question_mut().unwrap().accept(exception, true);
    }
    let expected = [(Exception::BoardName, true), (Exception::Port, true)];
    assert_eq!(offered(&update), expected);
    case.start(&mut update);
    assert_updated(&update);
}

/// The user presses `Cancel` while the window shows an event, so the next one stops.
#[test]
fn a_cancel_at_every_event() {
    for (number, name) in WHOLE.iter().enumerate() {
        let case = Case::new("cancel");
        let mut update = case.question();
        let events = case.work(&mut update, Act::Start, |event, cancel| {
            if event_name(event) == *name {
                cancel.request();
            }
        });
        assert!(events.contains(&(*name).to_owned()));
        let is_in_time = number < 4;
        assert_eq!(is_cancelled(&update), is_in_time, "{name}");
        if is_in_time {
            assert!(case.is_old(), "{name}");
            assert!(!events.contains(&"Writing".to_owned()), "{name}");
            let left = end(&update).left().unwrap();
            assert_eq!(*left, Left::Restarted, "{name}");
            assert_eq!(end(&update).ways(), [Way::TryAgain], "{name}");
            // The old firmware starts.
            Connector::ports(&case.board).unwrap();
            case.board.nfcp().advance(Duration::from_secs(1));
            case.go(&mut update, Way::TryAgain);
            case.start(&mut update);
        }
        assert_updated(&update);
        assert!(case.is_new());
    }
}

/// The firmware has not got the request for the boot loader yet.
#[test]
fn a_cancel_during_the_check_leaves_the_firmware_running() {
    let case = Case::new("cancel_check");
    let mut update = case.question();
    let files = InternalFiles::Keep;
    update.question_mut().unwrap().set_internal(files);
    let events = case.work(&mut update, Act::Start, |_, cancel| {
        cancel.request();
    });
    assert_eq!(events, ["KeptModules", "Device"]);
    assert!(is_cancelled(&update));
    assert_eq!(end(&update).left(), Some(&Left::Running));
    assert_eq!(case.board.boot_loader_requests(), 0);
}

#[test]
fn a_cancel_before_the_first_event_asks_the_board_nothing() {
    let case = Case::new("cancel_early");
    let mut update = case.question();
    let Some(Order::Run(job, cancel)) = update.act(Act::Start, &case.backups) else {
        panic!("a job begins");
    };
    update.act(Act::Cancel, &case.backups);
    assert!(cancel.is_requested());
    let requests = case.board.nfcp().requests().len();
    run_job(&case.board, &job, &cancel, &mut |report| {
        update.take(report)
    });
    assert!(is_cancelled(&update));
    assert_eq!(case.board.nfcp().requests().len(), requests);
    assert!(case.files().is_empty());
}

#[test]
fn a_loss_of_power_during_the_write_and_its_repair() {
    for restores in [false, true] {
        repair(&Case::new("repair_id"), restores);
        repair(&Case::without_loader_id("repair_port"), restores);
    }
}

fn repair(case: &Case, restores: bool) {
    let mut update = case.question();
    case.board.dfu().inject(MIDDLE, Fault::PowerLoss);
    case.start(&mut update);
    assert!(!case.is_old() && !case.is_new());
    assert!(matches!(end(&update).left(), Some(Left::Changing { .. })));
    assert_eq!(end(&update).ways(), [Way::TryAgain, Way::RestoreBackup]);
    assert!(update.has_repair());
    // The window can be closed in between.
    update.act(Act::Close, &case.backups);
    assert!(update.has_repair());

    // The board is not in the boot loader yet, and the value for the repair stays.
    case.go(&mut update, Way::TryAgain);
    case.start(&mut update);
    assert_refused(&update, &Refused::MissingBootLoader);
    assert!(update.has_repair());
    assert_eq!(end(&update).ways(), [Way::TryAgain]);
    case.go(&mut update, Way::TryAgain);
    case.board.press_button();

    // A second loss of power.
    case.board.dfu().inject(200, Fault::PowerLoss);
    case.start(&mut update);
    assert!(update.has_repair());
    case.board.press_button();
    let way = if restores {
        Way::RestoreBackup
    } else {
        Way::TryAgain
    };
    case.go(&mut update, way);
    case.start(&mut update);
    // The port is the one of the connection before.
    assert_updated(&update);
    assert!(if restores {
        case.is_old()
    } else {
        case.is_new()
    });
    assert!(!update.has_repair());
    update.act(Act::Close, &case.backups);
    let question = update
        .question_mut()
        .expect("the next update has a question");
    assert!(question.board().is_none());
}

#[test]
fn a_repair_at_another_usb_port_keeps_its_value() {
    let case = Case::without_loader_id("repair_moved");
    let mut update = case.question();
    case.board.dfu().inject(MIDDLE, Fault::Unplug);
    case.start(&mut update);
    case.board.dfu().plug();
    case.board.dfu().move_to(2);
    case.go(&mut update, Way::TryAgain);
    case.start(&mut update);
    let refused = end(&update).refused();
    let is_other = matches!(
        refused,
        Some(Refused::OtherBoard(OtherBoard::UsbPort { .. }))
    );
    assert!(is_other, "{refused:?}");
    assert!(end(&update).offer().is_none());
    case.board.dfu().move_to(1);
    case.go(&mut update, Way::TryAgain);
    case.start(&mut update);
    assert_updated(&update);
    assert!(case.is_new());
}

/// The repair writes the same content to the same board.
#[test]
fn a_repair_goes_on_with_the_exception_of_its_update() {
    for restores in [false, true] {
        repair_with_exception(restores);
    }
}

fn repair_with_exception(restores: bool) {
    let case = Case::with("repair_exception", |old, _| {
        old.edit_internal("board.nfboard", NAME, "name \"Other board\"");
    });
    let mut update = case.question();
    case.start(&mut update);
    case.go(&mut update, Way::TryAgain);
    let exception = Exception::BoardName;
    update.question_mut().unwrap().accept(exception, true);
    case.board.dfu().inject(MIDDLE, Fault::Unplug);
    case.start(&mut update);
    case.board.dfu().plug();
    let ways = end(&update).ways();
    assert_eq!(ways, [Way::TryAgain, Way::RestoreBackup]);
    if restores {
        case.go(&mut update, Way::RestoreBackup);
        // The exception was for the other content.
        assert_eq!(offered(&update), []);
        case.start(&mut update);
        assert!(case.is_old());
    } else {
        case.go(&mut update, Way::TryAgain);
        assert_eq!(offered(&update), [(exception, true)]);
        case.start(&mut update);
        assert!(case.is_new());
    }
    assert_updated(&update);
}

#[test]
fn a_look_and_then_a_write() {
    for case in [Case::new("look_id"), Case::without_loader_id("look")] {
        for has_program in [true, false] {
            let flash = case.old.flash();
            let board = case.board.clone();
            board.press_button();
            board.dfu().configure(|setup| {
                setup.flash = flash;
                if !has_program {
                    setup.flash[..16 << 10].fill(0xff);
                }
            });
            let mut update = case.unconnected();
            assert!(job(&mut update, &case.backups).is_err());
            assert_eq!(case.look(&mut update), ["BootLoaderFound", "Reading"]);
            settle(&mut update);
            let Some(Board::Looked(looked)) = question(&update).board() else {
                panic!("a board is found");
            };
            assert_eq!(looked.board(), BOARD);
            assert_eq!(looked.has_program(), has_program);
            assert_eq!(board.dfu().presence(), Presence::Attached);
            case.start(&mut update);
            assert_written(&update);
            assert!(case.is_new());
        }
    }
}

#[test]
fn a_look_without_a_board() {
    let case = Case::new("look_none");
    let mut update = case.unconnected();
    case.look(&mut update);
    assert_refused(&update, &Refused::MissingBootLoader);
    assert!(matches!(end(&update).outcome, Outcome::Look(_)));
    assert_eq!(end(&update).ways(), [Way::TryAgain, Way::Look]);
    case.board.press_button();
    case.work(&mut update, Act::Go(Way::Look), |_, _| {});
    assert!(question(&update).board().is_some());

    // Another firmware has no target.
    let split = super::common::board::SPLIT;
    let dfu = case.board.dfu();
    dfu.configure(|setup| setup.flash[split..].fill(0xff));
    let mut update = case.unconnected();
    case.look(&mut update);
    assert_refused(&update, &Refused::MissingTarget);
}

#[test]
fn a_cancelled_look() {
    let case = Case::new("look_cancel");
    case.board.press_button();
    let mut update = case.unconnected();
    let events = case.work(&mut update, Act::Look, |_, cancel| {
        cancel.request();
    });
    assert_eq!(events, ["BootLoaderFound", "Reading"]);
    let outcome = &end(&update).outcome;
    assert!(matches!(outcome, Outcome::Look(Reason::Stopped(Cancelled))));
    let left = case.board.dfu().presence();
    assert_eq!(left, Presence::Attached);
}

#[test]
fn another_board_in_place_of_the_looked_at_one() {
    let case = Case::without_loader_id("look_other");
    case.board.press_button();
    let mut update = case.unconnected();
    case.look(&mut update);
    settle(&mut update);
    case.board.dfu().configure(|setup| setup.flash[1000] ^= 1);
    let flash = case.board.flash();
    case.start(&mut update);
    let other = OtherBoard::ChangedFlash;
    assert_refused(&update, &Refused::OtherBoard(other));
    assert!(end(&update).offer().is_none());
    assert!(case.board.flash() == flash);
    assert_eq!(end(&update).ways(), [Way::TryAgain, Way::Look]);

    let case = Case::new("look_other_id");
    case.board.press_button();
    let mut update = case.unconnected();
    case.look(&mut update);
    settle(&mut update);
    let dfu = case.board.dfu();
    dfu.configure(|setup| setup.outside[0].1 = vec![9; 12]);
    case.start(&mut update);
    let refused = end(&update).refused();
    let is_other = matches!(refused, Some(Refused::OtherBoard(OtherBoard::Chip { .. })));
    assert!(is_other, "{refused:?}");
    assert!(end(&update).offer().is_none());
    assert!(case.is_old());
}

#[test]
fn a_content_that_changed_since_the_question_is_not_written() {
    let case = Case::new("changed");
    let mut update = case.question();
    let mut third = Build::new(b'c');
    third.shrink();
    third.write(&case.deployment);
    let requests = case.board.nfcp().requests().len();
    case.start(&mut update);
    let outcome = &end(&update).outcome;
    let changed = Unfinished::Unstarted(Unstarted::Changed(case.deployment.clone()));
    assert_eq!(format!("{outcome:?}"), format!("Unfinished({changed:?})"));
    assert_eq!(case.board.nfcp().requests().len(), requests);
    // The question then names the new one.
    case.go(&mut update, Way::TryAgain);
    let Contents::Read(summary) = question(&update).contents() else {
        panic!("source is read");
    };
    assert_eq!(summary.build, Some(third.id()));
}

#[test]
fn a_directory_that_cannot_be_created() {
    let case = Case::new("directory");
    fs::write(case.backups.parent().unwrap(), "").unwrap();
    let mut update = case.question();
    case.start(&mut update);
    let outcome = &end(&update).outcome;
    let is_directory = matches!(
        outcome,
        Outcome::Unfinished(Unfinished::Unstarted(Unstarted::Directory(..)))
    );
    assert!(is_directory, "{outcome:?}");
    assert_eq!(end(&update).ways(), [Way::TryAgain]);
    assert_eq!(case.board.boot_loader_requests(), 0);
}

#[test]
fn a_firmware_that_does_not_answer() {
    let case = Case::new("no_answer");
    case.board.conditions().hangs.set(true);
    let mut update = case.question();
    case.start(&mut update);
    let within = Duration::from_secs(20);
    assert_refused(&update, &Refused::NoAnswer { within });
    assert!(matches!(end(&update).left(), Some(Left::Started(_))));
    assert_eq!(end(&update).ways(), [Way::TryAgain, Way::RestoreBackup]);
    case.board.conditions().hangs.set(false);
    case.board.press_button();
    case.go(&mut update, Way::RestoreBackup);
    case.start(&mut update);
    assert_updated(&update);
    assert!(case.is_old());
    let backup = Content::backup(&fs::read(&case.files()[0]).unwrap(), false);
    assert_eq!(backup.unwrap().build_id(), Some(case.old.id()));
}

#[test]
fn a_content_that_the_board_has_already() {
    let case = Case::new("unchanged");
    case.start(&mut case.question());
    let mut update = case.question();
    let events = case.start(&mut update);
    assert!(events.contains(&"FlashUnchanged".to_owned()));
    assert_updated(&update);
}

/// The thread of a connection owns its job.
#[test]
fn jobs_and_reports_can_go_to_a_thread() {
    fn assert_send<T: Send + 'static>() {}
    assert_send::<(Job, Cancel, Report)>();
    let cancel = Cancel::default();
    let work = std::thread::spawn({
        let cancel = cancel.clone();
        move || {
            while !cancel.is_requested() {
                std::thread::yield_now();
            }
            Task::Look
        }
    });
    cancel.request();
    assert_eq!(work.join().unwrap(), Task::Look);
}

/// Nothing is written, so a request after the comparison has nothing to stop: the board has the
/// content, and has to start it.
#[test]
fn a_cancel_at_every_event_with_the_content_on_the_board() {
    let case = Case::new("cancel_unchanged");
    case.start(&mut case.question());
    let events = case.start(&mut case.question());
    let last = events.iter().position(|name| name == "FlashUnchanged");
    let last = last.expect("board has the content");
    for (number, name) in events.iter().enumerate() {
        Connector::ports(&case.board).unwrap();
        case.board.nfcp().advance(Duration::from_secs(1));
        let mut update = case.question();
        let told = case.work(&mut update, Act::Start, |event, cancel| {
            if event_name(event) == *name {
                cancel.request();
            }
        });
        if number < last {
            assert!(is_cancelled(&update), "{name}");
            // The job stops at the next event.
            assert_eq!(told, events[..number + 2], "{name}");
            let left = end(&update).left();
            assert!(
                matches!(left, Some(Left::Restarted | Left::Running)),
                "{name}: {left:?}"
            );
        } else {
            assert_updated(&update);
        }
        assert!(case.is_new());
    }
}

/// A build that ends while the job reads its output. The pipe has the confirmed file for the
/// first read, and another one for the next.
#[cfg(unix)]
#[test]
fn a_content_that_changes_during_the_read_is_not_written() {
    let case = Case::new("changed_in_read");
    let mut update = case.question();
    let path = case.deployment.join("flash.hex");
    let confirmed = std::fs::read(&path).unwrap();
    let mut other = Build::new(b'b');
    other.shrink();
    other.program_size = 20_000;
    other.write(&case.deployment);
    let next = std::fs::read(&path).unwrap();
    assert_ne!(confirmed, next);
    std::fs::remove_file(&path).unwrap();
    let made = std::process::Command::new("mkfifo").arg(&path).status();
    assert!(made.unwrap().success());
    let pipe = path.clone();
    // Waits for a second read until the end of the program.
    std::thread::spawn(move || {
        let _ = std::fs::write(&pipe, confirmed);
        // The first reader finds the end of the pipe before the next writer comes.
        std::thread::sleep(Duration::from_millis(500));
        let _ = std::fs::write(&pipe, next);
    });
    case.start(&mut update);
    assert!(case.board.flash() != other.flash());
    assert_updated(&update);
    assert!(case.is_new());
}
