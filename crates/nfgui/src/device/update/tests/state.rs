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

//! State of the window without a device, from reports that the test makes.

use nf_device::Failure;
use nf_device::observer::{Progress, Reason, Step};
use nf_device::update::{Failed, Left, Recovery, Refused, Updated};
use nfcp::state::{ChipId, LoadStatus};

use super::common::board::{BOARD, TARGET};
use super::*;
use crate::device::update::Choice;
use crate::device::update::job::{Cancelled, Chip, Ended, Unfinished};
use crate::device::update::state::{Outcome, Task};

pub fn failed(reason: Reason<Cancelled>, left: Left) -> Report {
    let failed = Failed {
        reason,
        left,
        repair: None,
    };
    Report::Ended(Ended::Update(Err(Unfinished::Failed(Box::new(failed)))))
}

fn refused(refused: Refused) -> Report {
    let failure = Failure::from(refused);
    failed(Reason::Failed(failure), Left::Running)
}

fn board_name() -> Refused {
    Refused::Board {
        found: "x".to_owned(),
        expected: "y".to_owned(),
    }
}

/// Starts the update without a thread.
#[track_caller]
fn begin(case: &Case, update: &mut Update) -> Cancel {
    match update.act(Act::Start, &case.backups) {
        Some(Order::Run(Job::Update(_), cancel)) => cancel,
        order => panic!("{order:?}"),
    }
}

#[test]
fn a_question_needs_all_answers() {
    let case = Case::new("state_answers");
    let connected = case.connected();
    let mut update = window();
    let expect = |update: &mut Update, expected: &str| {
        assert_eq!(job(update, &case.backups).unwrap_err(), expected);
        assert!(update.act(Act::Start, &case.backups).is_none());
        assert!(!update.is_working());
    };
    let no_board = "No connected device, and no board in boot loader";
    expect(&mut update, no_board);
    update.poll(Some(&connected));
    expect(&mut update, "No output directory of firmware build");
    update.enter("a/b".into());
    expect(&mut update, "Path of source is not absolute");
    update.enter(case.backups.clone());
    expect(&mut update, "Source is being read");
    settle(&mut update);
    expect(&mut update, "Source cannot be used");
    update.set_source(backup_source(Path::new("")));
    expect(&mut update, "No backup file");
    update.set_source(backup_source(&case.deployment.join("flash.hex")));
    settle(&mut update);
    let Contents::Unusable(messages) = question(&update).contents() else {
        panic!("the file is no backup");
    };
    assert!(messages[0].starts_with("[backup error]: Expected backup of flash, "));

    let mut update = case.question();
    let relative = Path::new("backups");
    assert!(job(&mut update, relative).is_err());
    update.question_mut().unwrap().set_backup(false);
    assert!(job(&mut update, relative).is_ok());
    // The connection ends while the window asks.
    update.poll(None);
    assert_eq!(job(&mut update, relative).unwrap_err(), no_board);
}

#[test]
fn the_question_follows_the_connection() {
    let case = Case::new("state_follow");
    let mut update = case.question();
    let own = case.connected();
    assert_eq!(
        own.chip(),
        &Chip::Id(ChipId::new(&[1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13]).unwrap())
    );
    assert_eq!(question(&update).board().unwrap().target(), TARGET);
    begin(&case, &mut update);
    update.take(refused(board_name()));
    update.act(Act::Go(Way::TryAgain), &case.backups);
    assert_eq!(offered(&update).len(), 1);
    // The same device keeps the offer, and another one does not.
    update.poll(Some(&own));
    assert_eq!(offered(&update).len(), 1);
    case.board
        .nfcp()
        .configure(|setup| setup.chip_id = Vec::new());
    let other = case.connected();
    assert_eq!(other.chip(), &Chip::WithoutId);
    update.poll(Some(&other));
    assert_eq!(offered(&update), []);
}

#[test]
fn an_exception_goes_with_the_source() {
    let case = Case::new("state_exception");
    let connected = case.connected();
    let other = case.backups.with_file_name("other");
    let asked = || {
        let mut update = case.question();
        assert_eq!(offered(&update), []);
        begin(&case, &mut update);
        update.take(refused(board_name()));
        case.go(&mut update, Way::TryAgain);
        let exception = Exception::BoardName;
        update.question_mut().unwrap().accept(exception, true);
        assert_eq!(offered(&update), [(exception, true)]);
        update
    };
    case.new.write(&other);
    let mut update = asked();
    update.enter(other);
    assert_eq!(offered(&update), []);
    let mut update = asked();
    update.set_source(backup_source(Path::new("")));
    assert_eq!(offered(&update), []);

    // Another build in the same directory.
    let mut update = asked();
    begin(&case, &mut update);
    update.take(refused(Refused::Port("usb0".into())));
    let mut third = Build::new(b'c');
    third.shrink();
    third.write(&case.deployment);
    case.go(&mut update, Way::TryAgain);
    update.poll(Some(&connected));
    assert_eq!(offered(&update), []);
    case.new.write(&case.deployment);
}

#[test]
fn only_three_refusals_have_an_exception() {
    let case = Case::new("state_refusals");
    for (reason, expected) in [
        (board_name(), Some(Exception::BoardName)),
        (Refused::MissingBoard, Some(Exception::BoardName)),
        (
            Refused::MissingBoardInDeployment,
            Some(Exception::BoardName),
        ),
        (Refused::Port("usb0".into()), Some(Exception::Port)),
        (
            Refused::Chip {
                found: ChipId::new(&[1]).unwrap(),
                expected: ChipId::new(&[2]).unwrap(),
            },
            Some(Exception::ChipOfBackup),
        ),
        (Refused::DamagedInternal, None),
        (Refused::MissingTarget, None),
        (Refused::BootLoaderBefore, None),
        (Refused::UnknownRequest, None),
    ] {
        let mut update = case.question();
        begin(&case, &mut update);
        update.take(refused(reason));
        let offer = end(&update).offer();
        assert_eq!(offer.map(|offer| offer.exception()), expected);
    }
}

#[test]
fn reports_lead_from_the_question_to_the_end() {
    let case = Case::new("state_reports");
    let mut update = case.question();
    // Without a job, a report has no meaning.
    update.take(Report::Event(Event::BootLoaderFound));
    question(&update);
    let cancel = begin(&case, &mut update);
    assert!(update.is_working() && !update.is_writing());
    let progress = |step, done| {
        Report::Progress(Progress {
            step,
            done,
            total: 8,
        })
    };
    let working = |update: &Update| match update.phase() {
        Phase::Working(working) => (working.progress().copied(), working.is_writing()),
        _ => panic!("window works"),
    };
    update.take(Report::Event(Event::Reading { bytes: 8 }));
    update.take(progress(Step::Read, 4));
    assert_eq!(working(&update).0.unwrap().done, 4);
    update.take(Report::Event(Event::BackupLeftOut { is_complete: true }));
    assert_eq!(working(&update), (None, false));
    update.take(Report::Event(Event::Writing { sectors: 1 }));
    update.take(progress(Step::Compare, 8));
    assert!(working(&update).1 && update.is_writing());
    // The window can neither ask nor look now.
    for act in [
        Act::Start,
        Act::Look,
        Act::Go(Way::TryAgain),
        Act::LeaveBoard,
    ] {
        assert!(update.act(act, &case.backups).is_none());
        assert!(update.is_writing());
    }
    update.poll(None);
    update.take(Report::Event(Event::FlashVerified));
    assert!(update.is_writing());
    let updated = Updated::Running(LoadStatus::Complete);
    update.take(Report::Ended(Ended::Update(Ok(updated))));
    assert!(!update.is_working() && !cancel.is_due());
    assert_eq!(end(&update).events().len(), 4);
    update.act(Act::Close, &case.backups);
    assert!(question(&update).board().is_none());
}

#[test]
fn a_closed_window_asks_for_a_stop() {
    let case = Case::new("state_close");
    let mut update = case.question();
    let cancel = begin(&case, &mut update);
    assert!(matches!(
        update.act(Act::Close, &case.backups),
        Some(Order::Close)
    ));
    assert!(cancel.is_due() && update.is_working());
    update.take(failed(Reason::Stopped(Cancelled), Left::Restarted));
    assert_eq!(end(&update).ways(), [Way::TryAgain]);
}

/// Only an end that needs nothing of the user gives way to the next question.
#[test]
fn a_new_question_replaces_a_good_end() {
    let case = Case::new("state_renew");
    let updated = |load| Report::Ended(Ended::Update(Ok(Updated::Running(load))));
    let reason = "Bad".to_owned();
    for (report, is_replaced) in [
        (updated(LoadStatus::Complete), true),
        (updated(LoadStatus::Loading), false),
        (updated(LoadStatus::StoppedAtLink { reason }), false),
        (failed(Reason::Stopped(Cancelled), Left::Restarted), false),
        (refused(board_name()), false),
    ] {
        let mut update = case.question();
        begin(&case, &mut update);
        update.renew();
        assert!(update.is_working());
        update.take(report);
        update.renew();
        let is_question = matches!(update.phase(), Phase::Question(_));
        assert_eq!(is_question, is_replaced);
    }
}

#[test]
fn a_thread_that_ends_early() {
    let case = Case::new("state_lost");
    let mut update = case.question();
    update.lose();
    question(&update);
    begin(&case, &mut update);
    update.lose();
    assert!(matches!(end(&update).outcome, Outcome::Lost(Task::Update)));
    assert_eq!(end(&update).ways(), [Way::TryAgain, Way::Look]);
}

/// Without a value for the repair, nothing identifies a changed board.
#[test]
fn ways_can_work() {
    let case = Case::new("state_ways");
    let target = || TARGET.to_owned();
    let recovery = || Recovery {
        target: target(),
        backup: Some("/a".into()),
    };
    let changed = nf_device::update::Changed::Incomplete;
    let changing = Left::Changing {
        changed,
        recovery: recovery(),
    };
    let both: &[Way] = &[Way::TryAgain, Way::Look];
    for (left, expected) in [
        (Left::Silent, both),
        (Left::Running, &[Way::TryAgain]),
        (Left::Refused { target: target() }, both),
        (Left::Requested { target: target() }, both),
        (Left::Restarted, &[Way::TryAgain]),
        (changing, &[Way::Look]),
        (Left::Complete, both),
        (Left::Mute(recovery()), both),
        (Left::Started(recovery()), both),
    ] {
        let mut update = case.question();
        begin(&case, &mut update);
        let failure = Failure::from(Refused::LostInReset);
        update.take(failed(Reason::Failed(failure), left.clone()));
        assert_eq!(end(&update).ways(), expected, "{left:?}");
    }
}

#[test]
fn a_dialog_of_the_system_fills_its_field() {
    let case = Case::new("state_dialog");
    let mut update = case.question();
    let act = Act::Choose(Choice::Deployment);
    let Some(Order::Choose(Choice::Deployment, Some(start))) = update.act(act, &case.backups)
    else {
        panic!("a dialog opens");
    };
    assert_eq!(start, case.deployment);
    // The directory for the backups does not exist yet.
    let act = Act::Choose(Choice::Backups);
    let Some(Order::Choose(Choice::Backups, Some(start))) = update.act(act, &case.backups) else {
        panic!("a dialog opens");
    };
    assert!(case.backups.starts_with(&start) && start.is_dir());
    let path = |update: &Update| question(update).source().path().to_owned();
    update.chosen(Choice::Deployment, None);
    assert_eq!(path(&update), case.deployment);
    update.chosen(Choice::Backup, Some("/other".into()));
    assert_eq!(path(&update), case.deployment);
    update.chosen(Choice::Deployment, Some("/other".into()));
    assert_eq!(path(&update), Path::new("/other"));
}

/// The connection comes back some time after the end of an update.
#[test]
fn an_exception_waits_for_its_device() {
    let case = Case::new("state_gap");
    let own = case.connected();
    let asked = |refusal: Refused| {
        let mut update = case.question();
        begin(&case, &mut update);
        update.take(refused(refusal));
        case.go(&mut update, Way::TryAgain);
        let exception = offered(&update)[0].0;
        update.question_mut().unwrap().accept(exception, true);
        update.poll(None);
        // No board has it meanwhile.
        assert_eq!(offered(&update), []);
        assert!(job(&mut update, &case.backups).is_err());
        update
    };
    let mut update = asked(board_name());
    update.poll(None);
    update.poll(Some(&own));
    assert_eq!(offered(&update), [(Exception::BoardName, true)]);
    assert!(job(&mut update, &case.backups).is_ok());

    let nfcp = case.board.nfcp();
    let mut gone = asked(board_name());
    let mut at_port = asked(Refused::Port("usb0".into()));
    let mut at_name = asked(board_name());
    // The same chip at another port, which nobody has accepted.
    let (state, chip) = read_device(&case.board);
    let moved = Connected::new(&state, Some(BOARD.to_owned()), chip, "usb1".into());
    at_port.poll(Some(&moved));
    assert_eq!(offered(&at_port), []);
    at_name.poll(Some(&moved));
    assert_eq!(offered(&at_name), [(Exception::BoardName, true)]);

    nfcp.configure(|setup| setup.chip_id = vec![9; 12]);
    let other = case.connected();
    gone.poll(Some(&other));
    assert_eq!(offered(&gone), []);
    // It was the exception of a device that is gone for good.
    gone.poll(Some(&own));
    assert_eq!(offered(&gone), []);

    // Nothing recognises a device without an ID.
    nfcp.configure(|setup| setup.chip_id = Vec::new());
    let without = case.connected();
    let mut update = case.asking(Some(&without));
    begin(&case, &mut update);
    update.take(refused(board_name()));
    case.go(&mut update, Way::TryAgain);
    update.poll(None);
    update.poll(Some(&without));
    assert_eq!(offered(&update), []);
}
