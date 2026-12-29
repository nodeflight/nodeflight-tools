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

//! Boards in the boot loader: the comparison of the chip, the look before an
//! update, and the repair after one that failed.

#[path = "../../nfdevice/tests/common/mod.rs"]
mod common;

use std::convert::Infallible;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;

use common::board::{BOARD, Board, Build, F446, F722, FLASH, ORIGIN, SPLIT, TARGET, directories};
use nf_device::Failure;
use nf_device::observer::{Observer, Progress, Reason, Step};
use nf_device::update::{
    BackupPlace, ChipUnknown, Content, Event, ExpectedChip, Failed, InternalFiles, Left,
    LoaderBoard, LoaderChip, Looked, NewFile, Options, OtherBoard, Program, Reach, Refused, Repair,
    Updated, look, update,
};
use nf_dfu::simulator::{Command, Fault, Presence};
use nf_dfu::{Port, Refusal, Status};
use nfcp::state::ChipId;

type Outcome = Result<Updated, Box<Failed<Infallible>>>;

fn nfcp() -> Reach<'static> {
    Reach::Nfcp {
        port: Path::new("usb0"),
        any_port: false,
        chip: ExpectedChip::Any,
    }
}

fn boot_loader(board: LoaderBoard<'_>) -> Reach<'_> {
    Reach::BootLoader { port: None, board }
}

const ANY: LoaderBoard<'static> = LoaderBoard::Any { target: None };

fn own_chip() -> ChipId {
    ChipId::new(&[1, 2, 3, 4, 5, 6, 7, 8, 0xa, 0xb, 0xc, 0xd]).unwrap()
}

fn other_chip() -> ChipId {
    ChipId::new(&[9; 12]).unwrap()
}

/// Change of a board before an update.
type Change = fn(&Board);

/// Gives the chip in the boot loader another ID than over NFCP.
fn change_chip(board: &Board) {
    let id = other_chip().as_bytes().to_vec();
    board.dfu().configure(|setup| setup.outside[0].1 = id);
}

/// Lets the boot loader refuse the read of the chip ID.
fn hide_chip(board: &Board) {
    board.dfu().configure(|setup| setup.outside.clear());
}

fn unreadable() -> Refused {
    let cause = Refusal::Status(Status::TARGET);
    Refused::ChipUnreadable { cause }
}

fn usb_port(number: u8) -> Port {
    Port::new("001", &[number]).unwrap()
}

struct Case {
    old: Build,
    new: Build,
    deployment: PathBuf,
    backups: PathBuf,
}

impl Case {
    /// Returns the builds `a` and `b` for a target whose boot loader tells no chip
    /// ID.
    fn new(name: &str) -> Self {
        Self::with(name, |build| {
            build.retarget(F446);
        })
    }

    /// Returns the builds for a target whose boot loader tells the chip ID.
    fn with_id(name: &str) -> Self {
        Self::with(name, |_| {})
    }

    fn for_f722(name: &str) -> Self {
        Self::with(name, |build| {
            build.retarget(F722);
        })
    }

    fn with(name: &str, change: impl Fn(&mut Build)) -> Self {
        let [old, new] = [(b'a', 70_000), (b'b', 18_000)].map(|(digit, size)| {
            let mut build = Build::new(digit);
            build.shrink();
            build.program_size = size;
            change(&mut build);
            build
        });
        let [deployment, backups] = directories(name, ["deployment", "backups"]);
        new.write(&deployment);
        Self {
            old,
            new,
            deployment,
            backups,
        }
    }

    fn board(&self) -> Board {
        let board = Board::new(&self.old);
        board.know(&self.new);
        board
    }

    /// Returns a board whose boot loader runs.
    fn in_boot_loader(&self) -> Board {
        let board = self.board();
        board.press_button();
        board
    }

    fn content(&self, internal: InternalFiles) -> Content {
        Content::deployment(&self.deployment, internal, false).expect("deployment is valid")
    }

    fn replacing(&self) -> Content {
        self.content(InternalFiles::Replace)
    }

    /// Returns the backup of a whole update.
    fn backup(&self) -> Content {
        let path = self.backups.join("whole");
        let _ = fs::remove_file(&path);
        let place = BackupPlace::File(NewFile::new(&path).unwrap());
        run_with(&self.board(), &self.replacing(), nfcp(), place)
            .1
            .unwrap();
        Content::backup(&fs::read(&path).unwrap(), false).unwrap()
    }
}

fn run_with(
    board: &Board,
    content: &Content,
    reach: Reach<'_>,
    backup: BackupPlace<'_>,
) -> (Vec<Event>, Outcome) {
    let mut events = Vec::new();
    let mut observer = |event| {
        events.push(event);
        Ok::<(), Infallible>(())
    };
    let result = update(board, content, Options { reach, backup }, &mut observer);
    (events, result)
}

fn run(board: &Board, content: &Content, reach: Reach<'_>) -> (Vec<Event>, Outcome) {
    run_with(board, content, reach, BackupPlace::None)
}

fn look_at(board: &Board) -> Result<Looked, Reason<Infallible>> {
    look(board, &mut |_: Event| Ok::<(), Infallible>(()))
}

fn refusal<S: std::fmt::Debug>(reason: Reason<S>) -> Refused {
    match reason {
        Reason::Failed(Failure::Update(refused)) => *refused,
        reason => panic!("{reason:?}"),
    }
}

/// Returns the number of commands that change the flash.
fn changes(board: &Board) -> usize {
    let commands = board.dfu().commands().into_iter();
    let is_change = |c: &Command| {
        !matches!(
            c,
            Command::SetAddress(_) | Command::Read { .. } | Command::Leave(ORIGIN)
        )
    };
    commands.filter(is_change).count()
}

/// Returns the reasons of the comparisons that did not take place.
fn not_compared(events: &[Event]) -> Vec<ChipUnknown> {
    let reasons = events.iter().filter_map(|event| match event {
        Event::ChipNotCompared(reason) => Some(*reason),
        _ => None,
    });
    reasons.collect()
}

/// Expects a refusal of a board in the boot loader, which stays there without a
/// change.
#[track_caller]
fn expect_refusal(board: &Board, content: &Content, known: LoaderBoard<'_>, expected: &Refused) {
    let (flash, before) = (board.flash(), changes(board));
    let (_, result) = run(board, content, boot_loader(known));
    let failed = *result.unwrap_err();
    assert!(failed.repair.is_none());
    assert_eq!(&refusal(failed.reason), expected);
    assert_eq!(changes(board), before);
    assert!(board.flash() == flash);
    assert_eq!(board.dfu().presence(), Presence::Attached);
}

#[test]
fn the_chip_is_compared_over_nfcp() {
    expect_comparison(&Case::with_id("board_nfcp"));
    expect_comparison(&Case::for_f722("board_nfcp_f722"));
}

/// Updates the same chip, another one, and one whose ID cannot be read.
fn expect_comparison(case: &Case) {
    let board = case.board();
    let (events, result) = run(&board, &case.replacing(), nfcp());
    result.unwrap();
    assert_eq!(not_compared(&events), []);
    assert!(board.flash() == case.new.flash());
    assert!(matches!(board.dfu().presence(), Presence::Left(ORIGIN)));

    let other = Refused::OtherBoard(OtherBoard::Chip {
        found: other_chip(),
        expected: own_chip(),
    });
    let changes_of_board: [(Change, Refused); 2] =
        [(change_chip, other), (hide_chip, unreadable())];
    for (change, expected) in changes_of_board {
        let board = case.board();
        change(&board);
        let (events, result) = run(&board, &case.replacing(), nfcp());
        let failed = *result.unwrap_err();
        assert_eq!(refusal(failed.reason), expected);
        assert_eq!(failed.left, Left::Restarted);
        // Before the read of the flash.
        assert!(!events.iter().any(|e| matches!(e, Event::Reading { .. })));
        assert_eq!(changes(&board), 0);
        assert!(board.flash() == case.old.flash());
        assert_eq!(board.dfu().presence(), Presence::Left(ORIGIN));
    }
}

#[test]
fn a_comparison_that_does_not_take_place_is_told() {
    let plain = Case::new("board_told");
    let (events, result) = run(&plain.board(), &plain.replacing(), nfcp());
    result.unwrap();
    assert_eq!(not_compared(&events), [ChipUnknown::BootLoader]);
    let backup = plain.backup();
    for content in [&plain.replacing(), &backup] {
        let (events, result) = run(&plain.in_boot_loader(), content, boot_loader(ANY));
        result.unwrap();
        assert_eq!(not_compared(&events), [ChipUnknown::BootLoader]);
    }

    let case = Case::with_id("board_told_id");
    let (events, result) = run(&case.in_boot_loader(), &case.replacing(), boot_loader(ANY));
    result.unwrap();
    assert_eq!(not_compared(&events), [ChipUnknown::AnyBoard]);
    let (events, result) = run(&case.in_boot_loader(), &case.backup(), boot_loader(ANY));
    result.unwrap();
    assert_eq!(not_compared(&events), []);

    // The firmware tells no ID.
    let board = Board::with(&case.old, |setup| setup.chip_id = Vec::new());
    board.know(&case.new);
    let reach = Reach::Nfcp {
        port: Path::new("usb0"),
        any_port: true,
        chip: ExpectedChip::Any,
    };
    for content in [&case.replacing(), &case.backup()] {
        let (events, result) = run(&board, content, reach);
        result.unwrap();
        assert_eq!(not_compared(&events), [ChipUnknown::Missing]);
    }
}

#[test]
fn a_backup_is_compared_with_any_board() {
    let case = Case::with_id("board_backup");
    let backup = case.backup();
    let board = case.in_boot_loader();
    change_chip(&board);
    let expected = Refused::Chip {
        found: other_chip().to_string(),
        expected: own_chip().to_string(),
    };
    expect_refusal(&board, &backup, ANY, &expected);
    hide_chip(&board);
    expect_refusal(&board, &backup, ANY, &unreadable());

    let board = case.in_boot_loader();
    change_chip(&board);
    let any_chip = Content::backup(&fs::read(case.backups.join("whole")).unwrap(), true);
    let (events, result) = run(&board, &any_chip.unwrap(), boot_loader(ANY));
    result.unwrap();
    assert_eq!(not_compared(&events), []);
}

/// Records names of events and the progress.
#[derive(Default)]
struct Recorder {
    events: Vec<String>,
    progress: Vec<Progress>,
    failures: usize,
}

impl Observer<Event> for Recorder {
    type Stop = Infallible;

    fn event(&mut self, event: Event) -> Result<(), Infallible> {
        let text = format!("{event:?}");
        let name = text.split(|c: char| !c.is_alphanumeric()).next();
        self.events.push(name.unwrap().to_owned());
        Ok(())
    }

    fn failed(&mut self, _: &Failure) {
        self.failures += 1;
    }

    fn progress(&mut self, progress: Progress) {
        self.progress.push(progress);
    }
}

#[test]
fn a_look_changes_nothing() {
    for (case, target, chip) in [
        (Case::new("board_look"), F446, LoaderChip::Unknown),
        (
            Case::for_f722("board_look_f722"),
            F722,
            LoaderChip::Id(own_chip()),
        ),
        (
            Case::with_id("board_look_id"),
            TARGET,
            LoaderChip::Id(own_chip()),
        ),
    ] {
        let board = case.in_boot_loader();
        let mut recorder = Recorder::default();
        let looked = look(&board, &mut recorder).unwrap();
        assert_eq!(looked.usb_port(), Some(&usb_port(1)));
        assert_eq!((looked.target(), looked.board()), (target, BOARD));
        assert_eq!(looked.build_id(), Some(case.old.id().as_str()));
        assert!(looked.has_program());
        assert_eq!(*looked.chip(), chip);
        assert_eq!(recorder.events, ["BootLoaderFound", "Reading"]);
        assert_eq!(recorder.progress.len(), FLASH / 2048);
        let last = recorder.progress.last().unwrap();
        assert_eq!(
            (last.step, last.done, last.total),
            (Step::Read, FLASH, FLASH)
        );
        assert_eq!(changes(&board), 0);
        assert!(board.flash() == case.old.flash());
        assert_eq!(board.dfu().presence(), Presence::Attached);

        // An interrupted update leaves no program.
        board
            .dfu()
            .configure(|setup| setup.flash[..16 << 10].fill(0xff));
        assert!(!look_at(&board).unwrap().has_program());
    }

    // The failed read is a value.
    let board = Case::with_id("board_look_hidden").in_boot_loader();
    hide_chip(&board);
    let cause = Refusal::Status(Status::TARGET);
    let looked = look_at(&board).unwrap();
    assert_eq!(*looked.chip(), LoaderChip::Unreadable(cause));
    assert_eq!(board.dfu().presence(), Presence::Attached);
}

#[test]
fn a_look_without_one_known_board() {
    let case = Case::new("board_look_refused");
    let mut recorder = Recorder::default();
    let reason = look(&case.board(), &mut recorder).unwrap_err();
    assert_eq!(refusal(reason), Refused::MissingBootLoader);
    assert_eq!((recorder.events.len(), recorder.failures), (0, 1));

    let board = case.in_boot_loader();
    board.conditions().others.set(1);
    let reason = look_at(&board).unwrap_err();
    assert_eq!(refusal(reason), Refused::SeveralBootLoaders);

    let board = case.in_boot_loader();
    board
        .dfu()
        .configure(|setup| setup.flash[SPLIT..].fill(0xff));
    let reason = look_at(&board).unwrap_err();
    assert_eq!(refusal(reason), Refused::MissingTarget);
    assert_eq!(board.dfu().presence(), Presence::Attached);
    assert_eq!(changes(&board), 0);
}

#[test]
fn a_looked_at_board_is_updated() {
    for (case, unknown) in [
        (
            Case::new("board_looked"),
            &[ChipUnknown::BootLoader] as &[_],
        ),
        (Case::with_id("board_looked_id"), &[]),
    ] {
        for content in [case.replacing(), case.backup()] {
            let board = case.in_boot_loader();
            let looked = look_at(&board).unwrap();
            let known = LoaderBoard::Looked(&looked);
            let (events, result) = run(&board, &content, boot_loader(known));
            result.unwrap();
            assert_eq!(not_compared(&events), unknown);
        }
    }
}

#[test]
fn another_board_in_place_of_the_looked_at_one() {
    // Without an ID, port and content tell.
    let case = Case::new("board_looked_other");
    let content = case.replacing();
    let board = case.in_boot_loader();
    let looked = look_at(&board).unwrap();
    let known = LoaderBoard::Looked(&looked);
    let other = case.in_boot_loader();
    other.dfu().configure(|setup| setup.flash[1000] ^= 1);
    let expected = Refused::OtherBoard(OtherBoard::ChangedFlash);
    expect_refusal(&other, &content, known, &expected);
    board.dfu().move_to(2);
    let expected = Refused::OtherBoard(OtherBoard::UsbPort {
        found: usb_port(2),
        expected: usb_port(1),
    });
    expect_refusal(&board, &content, known, &expected);

    // With one, only the ID counts.
    let case = Case::with_id("board_looked_other_id");
    let content = case.replacing();
    let board = case.in_boot_loader();
    let looked = look_at(&board).unwrap();
    let known = LoaderBoard::Looked(&looked);
    let other = case.in_boot_loader();
    change_chip(&other);
    let expected = Refused::OtherBoard(OtherBoard::Chip {
        found: other_chip(),
        expected: own_chip(),
    });
    expect_refusal(&other, &content, known, &expected);
    hide_chip(&other);
    expect_refusal(&other, &content, known, &unreadable());
    board.dfu().move_to(2);
    run(&board, &content, boot_loader(known)).1.unwrap();

    // The look could not read the ID, and the update must not do with less.
    let board = case.in_boot_loader();
    let id = board_id(&board);
    hide_chip(&board);
    let looked = look_at(&board).unwrap();
    let known = LoaderBoard::Looked(&looked);
    expect_refusal(&board, &content, known, &unreadable());
    board.dfu().configure(|setup| setup.outside = id);
    expect_refusal(&board, &content, known, &unreadable());
}

fn board_id(board: &Board) -> Vec<(u32, Vec<u8>)> {
    let mut outside = Vec::new();
    board
        .dfu()
        .configure(|setup| outside = setup.outside.clone());
    outside
}

/// Updates a board with a fault some transfers after the request for the boot
/// loader, and returns the value for the repair.
fn interrupt(board: &Board, content: &Content, transfer: usize, fault: Fault) -> Repair {
    board.dfu().inject(transfer, fault);
    let failed = *run(board, content, nfcp()).1.unwrap_err();
    failed.repair.expect("a change was tried")
}

/// Brings a board back into the boot loader after a fault.
fn reconnect(board: &Board) {
    match board.dfu().presence() {
        Presence::Attached => {}
        Presence::Unplugged => board.dfu().plug(),
        Presence::Off | Presence::Left(_) => board.press_button(),
    }
}

/// Transfer in the middle of the write.
const MIDDLE: usize = 350;

#[test]
fn a_repair_needs_the_board() {
    let case = Case::new("board_repair");
    let content = case.replacing();
    let board = case.board();
    let repair = interrupt(&board, &content, MIDDLE, Fault::Unplug);
    board.dfu().plug();
    let known = LoaderBoard::Repair(&repair);
    assert!(board.flash() != case.old.flash() && board.flash() != case.new.flash());

    board.dfu().move_to(2);
    let expected = Refused::OtherBoard(OtherBoard::UsbPort {
        found: usb_port(2),
        expected: usb_port(1),
    });
    expect_refusal(&board, &content, known, &expected);
    let message = "[usb error]: Board in boot loader at USB port 001-2, needs port 001-1 \
                   from before";
    let failure = Failure::from(expected);
    assert_eq!(failure.messages(), [message]);
    board.dfu().move_to(1);

    board.conditions().others.set(1);
    let expected = Refused::SeveralBootLoaders;
    expect_refusal(&board, &content, known, &expected);
    board.conditions().others.set(0);

    let (events, result) = run(&board, &content, boot_loader(known));
    result.unwrap();
    assert_eq!(not_compared(&events), [ChipUnknown::BootLoader]);
    assert!(board.flash() == case.new.flash());
}

#[test]
fn a_repair_compares_the_chip_only_when_it_is_known() {
    let case = Case::with_id("board_repair_id");
    let content = case.replacing();
    let board = case.board();
    let repair = interrupt(&board, &content, MIDDLE, Fault::Unplug);
    board.dfu().plug();
    let known = LoaderBoard::Repair(&repair);

    // The same content at the same port, with another chip.
    let other = case.in_boot_loader();
    let flash = board.flash();
    other.dfu().configure(|setup| setup.flash = flash);
    change_chip(&other);
    let expected = Refused::OtherBoard(OtherBoard::Chip {
        found: other_chip(),
        expected: own_chip(),
    });
    expect_refusal(&other, &content, known, &expected);

    let id = board_id(&board);
    hide_chip(&board);
    expect_refusal(&board, &content, known, &unreadable());
    board.dfu().configure(|setup| setup.outside = id);

    board.dfu().move_to(2);
    let (events, result) = run(&board, &content, boot_loader(known));
    result.unwrap();
    assert_eq!(not_compared(&events), []);
    assert!(board.flash() == case.new.flash());
}

#[test]
fn a_known_chip_with_another_whole_content_gets_a_backup() {
    let case = Case::with_id("board_repair_foreign");
    let content = case.replacing();
    let board = case.board();
    let repair = interrupt(&board, &content, MIDDLE, Fault::PowerLoss);
    board.press_button();
    let mut third = Build::new(b'c');
    third.shrink();
    board.dfu().configure(|setup| setup.flash = third.flash());
    let path = case.backups.join("third");
    let place = BackupPlace::File(NewFile::new(&path).unwrap());
    let reach = boot_loader(LoaderBoard::Repair(&repair));
    run_with(&board, &content, reach, place).1.unwrap();
    let backup = Content::backup(&fs::read(&path).unwrap(), false).unwrap();
    assert_eq!(backup.build_id(), Some(third.id()));
}

#[test]
fn no_repair_without_a_change() {
    let case = Case::new("board_repair_none");
    let board = case.board();
    board.dfu().inject(20, Fault::Unplug);
    let failed = *run(&board, &case.replacing(), nfcp()).1.unwrap_err();
    assert!(failed.repair.is_none());
    assert!(matches!(
        failed.left,
        Left::BootLoader {
            program: Program::Unread,
            ..
        }
    ));

    // An observer stops before the first erase and after the last write.
    for (name, is_changed) in [("Writing", false), ("FlashVerified", true)] {
        let board = case.board();
        let mut observer = |event: Event| match format!("{event:?}").starts_with(name) {
            true => Err(()),
            false => Ok(()),
        };
        let options = Options {
            reach: nfcp(),
            backup: BackupPlace::None,
        };
        let failed = *update(&board, &case.replacing(), options, &mut observer).unwrap_err();
        assert_eq!(failed.repair.is_some(), is_changed, "{name}");
    }
}

/// The first erase reports a failure and has no effect.
#[test]
fn a_first_erase_without_effect() {
    let case = Case::new("board_repair_erase");
    let content = case.replacing();
    let fail_at_write = |board: &Board, reach| {
        let mut observer = |event: Event| {
            if let Event::Writing { .. } = event {
                board.dfu().inject(0, Fault::Status(4));
            }
            Ok::<(), Infallible>(())
        };
        let options = Options {
            reach,
            backup: BackupPlace::None,
        };
        *update(board, &content, options, &mut observer).unwrap_err()
    };
    // The old firmware runs again.
    let board = case.board();
    let failed = fail_at_write(&board, nfcp());
    assert_eq!(failed.left, Left::Restarted);
    assert!(failed.repair.is_none());
    assert!(board.flash() == case.old.flash());

    // The board stays in the boot loader.
    let board = case.in_boot_loader();
    let failed = fail_at_write(&board, boot_loader(ANY));
    let program = Program::Present;
    assert!(matches!(failed.left, Left::BootLoader { program: p, .. } if p == program));
    assert!(board.flash() == case.old.flash());
    let repair = failed.repair.unwrap();
    let known = LoaderBoard::Repair(&repair);
    run(&board, &content, boot_loader(known)).1.unwrap();
    assert!(board.flash() == case.new.flash());
}

const THREADS: usize = 8;

/// Update that is interrupted at every transfer, and its repair.
struct Sweep<'a> {
    case: &'a Case,
    /// Content that the update writes.
    content: &'a Content,
    /// Build on the board before the update.
    build: &'a Build,
    before: Vec<u8>,
    after: Vec<u8>,
    fault: Fault,
}

/// What the interruptions of a sweep covered.
#[derive(Default)]
struct Covered {
    /// Flashes that are neither the old nor the new one.
    parts: usize,
    /// Those with a start of a program.
    starts: usize,
}

impl Sweep<'_> {
    fn board(&self) -> Board {
        let board = Board::new(self.build);
        board.know(&self.case.old).know(&self.case.new);
        board
    }

    /// Checks one interruption.
    fn check(&self, transfer: usize, backups: &Path, covered: &mut Covered) {
        let _ = fs::remove_dir_all(backups);
        fs::create_dir_all(backups).unwrap();
        let place = format!("{:?} at {transfer}", self.fault);
        let board = self.board();
        board.dfu().inject(transfer, self.fault);
        let first = backups.join("first");
        let backup = BackupPlace::File(NewFile::new(&first).unwrap());
        let (_, result) = run_with(&board, self.content, nfcp(), backup);
        let Err(failed) = result else {
            assert!(board.flash() == self.after, "{place}");
            return;
        };
        let flash = board.flash();
        let Some(repair) = failed.repair else {
            assert!(flash == self.before, "{place}");
            return;
        };
        assert_eq!(repair.recovery().backup, Some(first.clone()), "{place}");
        reconnect(&board);
        let is_part = flash != self.before && flash != self.after;
        let has_start = flash[..4] != [0xff; 4] && flash[4..8] != [0xff; 4];
        covered.parts += usize::from(is_part);
        covered.starts += usize::from(is_part && has_start);

        // Another board at the port.
        if transfer.is_multiple_of(8) {
            let other = self.board();
            other.press_button();
            let mut third = Build::new(b'c');
            third.shrink();
            other.dfu().configure(|setup| setup.flash = third.flash());
            let known = LoaderBoard::Repair(&repair);
            let expected = if self.content.target() == TARGET {
                change_chip(&other);
                Refused::OtherBoard(OtherBoard::Chip {
                    found: other_chip(),
                    expected: own_chip(),
                })
            } else {
                Refused::OtherBoard(OtherBoard::ForeignFlash)
            };
            expect_refusal(&other, self.content, known, &expected);
        }

        // An interrupted repair has a repair as well, and the same way back.
        let repair = if transfer.is_multiple_of(5) {
            board.dfu().inject(MIDDLE, Fault::PowerLossInCells);
            let reach = boot_loader(LoaderBoard::Repair(&repair));
            match run(&board, self.content, reach).1 {
                Ok(_) => return,
                Err(failed) => {
                    let next = failed.repair.unwrap_or(repair);
                    assert_eq!(next.recovery().backup, Some(first.clone()), "{place}");
                    reconnect(&board);
                    next
                }
            }
        } else {
            repair
        };

        let interrupted = board.flash();
        let restored = Content::backup(&fs::read(&first).unwrap(), false).unwrap();
        let (content, expected) = if transfer.is_multiple_of(2) {
            (self.content, &self.after)
        } else {
            (&restored, &self.before)
        };
        let second = backups.join("second");
        let backup = BackupPlace::File(NewFile::new(&second).unwrap());
        let reach = boot_loader(LoaderBoard::Repair(&repair));
        let (_, result) = run_with(&board, content, reach, backup);
        assert!(result.is_ok(), "{place}: {result:?}");
        assert!(board.flash() == *expected, "{place}");
        let is_whole = interrupted == self.before || interrupted == self.after;
        if !is_whole && let Ok(file) = fs::read(&second) {
            assert!(Content::backup(&file, true).is_err(), "{place}");
        }
    }

    fn run(&self, name: &str) -> Covered {
        let board = self.board();
        run(&board, self.content, nfcp()).1.unwrap();
        assert!(board.flash() == self.after);
        let transfers = board.dfu().transfers();
        let part = |thread: usize| {
            let backups = self.case.backups.join(format!("{name}{thread}"));
            let mut covered = Covered::default();
            for transfer in (thread..transfers).step_by(THREADS) {
                self.check(transfer, &backups, &mut covered);
            }
            covered
        };
        thread::scope(|scope| {
            let threads: Vec<_> = (0..THREADS)
                .map(|thread| scope.spawn(move || part(thread)))
                .collect();
            let mut sum = Covered::default();
            for covered in threads.into_iter().map(|t| t.join().unwrap()) {
                sum.parts += covered.parts;
                sum.starts += covered.starts;
            }
            sum
        })
    }
}

/// Interrupts an update from `build` to `content` at every transfer.
fn sweep(case: &Case, content: &Content, build: &Build, after: &[u8]) {
    let faults = [
        Fault::Unplug,
        Fault::PowerLoss,
        Fault::PowerLossInCells,
        Fault::Status(4),
    ];
    for fault in faults {
        let sweep = Sweep {
            case,
            content,
            build,
            before: build.flash(),
            after: after.to_vec(),
            fault,
        };
        let covered = sweep.run("sweep");
        assert!(covered.parts > 20, "{fault:?}: {}", covered.parts);
        if fault == Fault::PowerLossInCells {
            // The first sector keeps a start that is not the one of a program.
            assert!(covered.starts > 0);
        }
    }
}

#[test]
fn every_interruption_with_int_replaced_is_repaired() {
    let case = Case::new("board_sweep_int");
    sweep(&case, &case.replacing(), &case.old, &case.new.flash());
}

#[test]
fn every_interruption_with_int_kept_is_repaired() {
    let case = Case::new("board_sweep_keep");
    let content = case.content(InternalFiles::Keep);
    let after = [&case.new.flash()[..SPLIT], &case.old.flash()[SPLIT..]].concat();
    sweep(&case, &content, &case.old, &after);
}

#[test]
fn every_interruption_of_a_restore_is_repaired() {
    let case = Case::new("board_sweep_restore");
    let content = case.backup();
    sweep(&case, &content, &case.new, &case.old.flash());
}

#[test]
fn every_interruption_with_a_chip_id_is_repaired() {
    let case = Case::with_id("board_sweep_id");
    sweep(&case, &case.replacing(), &case.old, &case.new.flash());
}

/// A cut erase can leave the boot sector of a disk that is not whole.
#[test]
fn a_repair_keeps_only_a_whole_disk() {
    let case = Case::new("board_repair_disk");
    let content = case.replacing();
    let board = case.board();
    let repair = interrupt(&board, &content, MIDDLE, Fault::PowerLoss);
    board.press_button();
    let keep = case.content(InternalFiles::Keep);
    let set = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut flash = case.old.flash();
        flash[..16 << 10].fill(0xff);
        change(&mut flash);
        board.dfu().configure(|setup| setup.flash = flash.clone());
    };
    let known = LoaderBoard::Repair(&repair);
    let is_file = |flash: &[u8], at: usize| flash[at] != 0xff && at > SPLIT + 8192;
    set(&|flash| {
        let place = (SPLIT..FLASH).find(|&at| is_file(flash, at)).unwrap();
        flash[place] = 0xff;
    });
    let target = F446.to_owned();
    expect_refusal(&board, &keep, known, &Refused::MissingDisk { target });
    set(&|_| {});
    run(&board, &keep, boot_loader(known)).1.unwrap();
    assert!(board.flash()[SPLIT..] == case.old.flash()[SPLIT..]);
}
