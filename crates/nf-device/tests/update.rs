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
use std::time::Duration;

use common::board::{BOARD, Board, Build, FLASH, ORIGIN, SERIAL, TARGET, directories};
use nf_device::Failure;
use nf_device::observer::{Observer, Progress, Reason, Step};
use nf_device::update::{
    BackupError, BackupPlace, Changed, Content, Event, ExpectedChip, Failed, InternalFiles, Left,
    LoaderBoard, NewFile, Options, OtherChip, Reach, Recovery, Refused, Unchecked, Updated, update,
};
use nf_dfu::simulator::{Command, Fault, Presence, Reset, Silence, Stuck};
use nfcp::state::{ChipId, LoadStatus};

const BOOT_LOADER: Reach<'static> = Reach::BootLoader {
    port: None,
    board: LoaderBoard::Any { target: None },
};

fn nfcp() -> Reach<'static> {
    nfcp_to(ExpectedChip::Any)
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
        "ChipNotCompared",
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
        let Failed { reason, left, .. } = *failed;
        let Reason::Stopped(event) = reason else {
            panic!("{reason:?}");
        };
        let target = TARGET.to_owned();
        let (expected, flash, presence) = match event.as_str() {
            "Device" => (Left::Running, case.old.flash(), None),
            "BootLoaderFound" | "Reading" | "BackupWritten" | "Writing" => {
                (Left::Restarted, case.old.flash(), None)
            }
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

/// The reset takes place all the same: nothing else frees the boot loader.
#[test]
fn a_stop_before_the_usb_reset_starts_the_old_firmware() {
    let case = Case::new("device_update_stop_reset");
    let stuck = Stuck {
        silence: Silence::Stall,
        reset: Reset::Frees,
    };
    case.board.dfu().inject(0, Fault::Stuck(stuck));
    let mut observer = |event: Event| match event {
        Event::BootLoaderReset => Err(()),
        _ => Ok(()),
    };
    let failed = *case.update(nfcp(), &mut observer).unwrap_err();
    assert!(matches!(failed.reason, Reason::Stopped(())));
    assert_eq!(failed.left, Left::Restarted);
    assert!(failed.repair.is_none());
    assert!(case.board.flash() == case.old.flash());
    assert!(matches!(case.board.dfu().presence(), Presence::Left(_)));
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

/// Returns the way to a device at the port that has the chip ID `chip`.
fn nfcp_to(chip: ExpectedChip<'_>) -> Reach<'_> {
    let port = Path::new("usb0");
    // A device without a chip ID has no known USB port.
    let any_port = chip == ExpectedChip::WithoutId;
    Reach::Nfcp {
        port,
        any_port,
        chip,
    }
}

fn chip_id(digits: [u8; 12]) -> ChipId {
    ChipId::new(&digits).unwrap()
}

/// Returns the ID of the simulated chip.
fn own_chip() -> ChipId {
    let chip = chip_id([1, 2, 3, 4, 5, 6, 7, 8, 0xa, 0xb, 0xc, 0xd]);
    assert_eq!(chip.to_string(), SERIAL);
    chip
}

fn without_chip_id(setup: &mut nfcp::simulator::Setup) {
    setup.chip_id = Vec::new();
}

/// Returns a backup of the board of `case`.
fn backup_of(case: &Case) -> Content {
    case.events(nfcp()).1.unwrap();
    let file = std::fs::read(case.backup()).unwrap();
    Content::backup(&file, true).unwrap()
}

/// Expects a refusal for another chip, before any change and any request to the boot
/// loader.
fn expect_other_chip(
    case: &Case,
    content: &Content,
    chip: ExpectedChip<'_>,
    other: &OtherChip,
    message: &str,
) {
    let board = &case.board;
    let flash = board.flash();
    let transfers = board.dfu().transfers();
    let options = Options {
        reach: nfcp_to(chip),
        backup: BackupPlace::None,
    };
    let mut events = Vec::new();
    let mut observer = |event| {
        events.push(event);
        Ok::<(), Infallible>(())
    };
    let failed = *update(board, content, options, &mut observer).unwrap_err();
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(failed.left, Left::Running);
    let Reason::Failed(failure) = failed.reason;
    assert_eq!(failure.messages(), [message]);
    let Failure::Update(reason) = failure else {
        panic!("{failure:?}");
    };
    assert_eq!(*reason, Refused::OtherChip(other.clone()));
    assert_eq!(board.boot_loader_requests(), 0);
    assert_eq!(board.dfu().transfers(), transfers);
    assert!(board.flash() == flash);
}

#[test]
fn the_expected_chip_is_updated() {
    let case = Case::new("device_update_same_chip");
    let chip = own_chip();
    let (events, result) = case.events(nfcp_to(ExpectedChip::Id(&chip)));
    assert_eq!(result.unwrap(), Updated::Running(LoadStatus::Complete));
    assert_eq!(names(&events)[0], "Device");
    assert!(case.board.flash() == case.new.flash());
}

#[test]
fn another_chip_is_refused() {
    let source = Case::new("device_update_other_chip_source");
    let backup = backup_of(&source);
    let mut case = Case::new("device_update_other_chip");
    let expected = chip_id([9; 12]);
    let other = OtherChip::OtherId {
        found: own_chip(),
        expected: expected.clone(),
    };
    let message = format!("[compatibility error]: Other chip {SERIAL}, expected {expected}");
    for content in [case.content(), backup] {
        let chip = ExpectedChip::Id(&expected);
        // The chip comes before everything else that does not fit.
        case.board = Board::with(&case.old, |setup| {
            setup.target = "nodeflight-other".to_owned();
        });
        expect_other_chip(&case, &content, chip, &other, &message);
        // A load that does not end.
        case.board = Board::with(&case.old, |setup| {
            setup.load_time = Duration::from_secs(3600)
        });
        case.board.nfcp().restart();
        case.board.nfcp().advance(Duration::from_secs(1));
        expect_other_chip(&case, &content, chip, &other, &message);
        case.board = Board::new(&case.old);
        expect_other_chip(&case, &content, chip, &other, &message);
    }
}

#[test]
fn a_chip_id_on_one_side_only_is_refused() {
    let source = Case::new("device_update_one_chip_source");
    let backup = backup_of(&source);
    let mut case = Case::new("device_update_one_chip");
    let own = own_chip();
    for content in [case.content(), backup] {
        case.board = Board::new(&case.old);
        expect_other_chip(
            &case,
            &content,
            ExpectedChip::WithoutId,
            &OtherChip::UnexpectedId { found: own.clone() },
            &format!("[compatibility error]: Other chip {SERIAL}, expected one without ID"),
        );
        case.board = Board::with(&case.old, without_chip_id);
        expect_other_chip(
            &case,
            &content,
            ExpectedChip::Id(&own),
            &OtherChip::MissingId {
                expected: own.clone(),
            },
            &format!("[compatibility error]: Other chip without ID, expected {SERIAL}"),
        );
    }
}

#[test]
fn two_missing_chip_ids_are_reported() {
    let mut case = Case::new("device_update_no_chip");
    case.board = Board::with(&case.old, without_chip_id);
    case.board.know(&case.new);
    let (events, result) = case.events(nfcp_to(ExpectedChip::WithoutId));
    assert_eq!(result.unwrap(), Updated::Running(LoadStatus::Complete));
    assert_eq!(names(&events)[..2], ["ExpectedChipNotCompared", "Device"]);
    assert!(case.board.flash() == case.new.flash());

    // The comparison of a backup with the device has an event of its own.
    let source = Case::new("device_update_no_chip_source");
    let backup = backup_of(&source);
    let options = Options {
        reach: nfcp_to(ExpectedChip::WithoutId),
        backup: BackupPlace::None,
    };
    let mut events = Vec::new();
    let mut observer = |event| {
        events.push(event);
        Ok::<(), Infallible>(())
    };
    update(&case.board, &backup, options, &mut observer).unwrap();
    let expected = ["ExpectedChipNotCompared", "ChipNotCompared", "Device"];
    assert_eq!(names(&events)[..3], expected);
}

/// Call of an observer.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Call {
    Event(String),
    Progress(Progress),
    Failed,
}

/// Records all calls, and pulls the cable some transfers after `Writing`.
struct Recorder<'a> {
    board: &'a Board,
    unplug_after: Option<usize>,
    calls: Vec<Call>,
}

impl<'a> Recorder<'a> {
    fn new(board: &'a Board) -> Self {
        Self {
            board,
            unplug_after: None,
            calls: Vec::new(),
        }
    }

    /// Returns the progress of a step.
    fn step(&self, step: Step) -> Vec<Progress> {
        let progress = self.calls.iter().filter_map(|call| match call {
            Call::Progress(progress) if progress.step == step => Some(*progress),
            _ => None,
        });
        progress.collect()
    }

    /// Returns the calls without a repetition: events by name, steps by theirs.
    fn order(&self) -> Vec<String> {
        let name = |call: &Call| match call {
            Call::Event(name) => name.clone(),
            Call::Progress(progress) => format!("{:?}", progress.step),
            Call::Failed => "Failed".to_owned(),
        };
        let mut order: Vec<String> = self.calls.iter().map(name).collect();
        order.dedup();
        order
    }
}

impl Observer<Event> for Recorder<'_> {
    type Stop = Infallible;

    fn event(&mut self, event: Event) -> Result<(), Infallible> {
        if let (Event::Writing { .. }, Some(transfers)) = (&event, self.unplug_after) {
            self.board.dfu().inject(transfers, Fault::Unplug);
        }
        self.calls.push(Call::Event(name(&event)));
        Ok(())
    }

    fn failed(&mut self, _: &Failure) {
        self.calls.push(Call::Failed);
    }

    fn progress(&mut self, progress: Progress) {
        self.calls.push(Call::Progress(progress));
    }
}

fn expect_rise(progress: &[Progress]) {
    let total = progress[0].total;
    assert!(progress.iter().all(|progress| progress.total == total));
    assert!(progress[0].done > 0);
    assert!(progress.is_sorted_by(|a, b| a.done < b.done));
}

/// Updates and checks the progress of the read, the write and the comparison.
fn expect_progress(board: &Board, content: &Content) {
    let options = Options {
        reach: nfcp(),
        backup: BackupPlace::None,
    };
    let before = board.dfu().commands().len();
    let mut recorder = Recorder::new(board);
    update(board, content, options, &mut recorder).unwrap();
    let order = recorder.order();
    let place = |name: &str| order.iter().position(|call| call == name).unwrap();
    let work = &order[place("Reading")..=place("FlashVerified")];
    let expected = [
        "Reading",
        "Read",
        "BackupLeftOut",
        "Writing",
        "Write",
        "Compare",
        "FlashVerified",
    ];
    assert_eq!(work, expected);
    for step in [Step::Read, Step::Write, Step::Compare] {
        let progress = recorder.step(step);
        expect_rise(&progress);
        let last = progress.last().unwrap();
        assert_eq!(last.done, last.total, "{step:?}");
    }
    for step in [Step::Read, Step::Compare] {
        let progress = recorder.step(step);
        assert_eq!((progress.len(), progress[0].total), (FLASH / 2048, FLASH));
    }
    // One call per erase and per write. The last writes follow the comparison.
    let commands = board.dfu().commands().split_off(before);
    let whole = |command: &Command| {
        let first = Command::Read {
            address: ORIGIN,
            length: 2048,
        };
        *command == first
    };
    let compared = commands.iter().rposition(whole).unwrap();
    let is_change = |c: &&Command| matches!(c, Command::Erase(_) | Command::Write { .. });
    let changes = commands[..compared].iter().filter(is_change).count();
    assert_eq!(recorder.step(Step::Write).len(), changes);
}

#[test]
fn progress_rises_to_the_total() {
    let case = Case::new("device_update_progress");
    let internal = InternalFiles::Keep;
    let keep = Content::deployment(&case.deployment, internal, false).unwrap();
    expect_progress(&case.board, &keep);

    let case = Case::new("device_update_progress_int");
    expect_progress(&case.board, &case.content());

    let case = Case::new("device_update_progress_restore");
    let backup = backup_of(&case);
    expect_progress(&case.board, &backup);
    assert!(case.board.flash() == case.old.flash());
}

#[test]
fn progress_counts_an_erase_without_a_write() {
    let mut case = Case::new("device_update_progress_erase");
    // The new program leaves the sectors 1 to 4 of the old one erased.
    case.old.program_size = 100_000;
    case.new.program_size = 10_000;
    case.new.write(&case.deployment);
    case.board = Board::new(&case.old);
    case.board.know(&case.new);
    let mut recorder = Recorder::new(&case.board);
    case.update(nfcp(), &mut recorder).unwrap();
    let write = recorder.step(Step::Write);
    let steps = write.windows(2).map(|pair| pair[1].done - pair[0].done);
    let erases = [16 << 10, 16 << 10, 16 << 10, 64 << 10].map(|size: usize| size / 8);
    let steps: Vec<usize> = steps.collect();
    assert!(steps.windows(4).any(|steps| steps == erases), "{steps:?}");
}

#[test]
fn an_unchanged_flash_has_the_progress_of_the_read_only() {
    let case = Case::new("device_update_progress_unchanged");
    case.events(nfcp()).1.unwrap();
    let mut recorder = Recorder::new(&case.board);
    case.update(nfcp(), &mut recorder).unwrap();
    let read = recorder.step(Step::Read);
    expect_rise(&read);
    assert_eq!(read.last().unwrap().done, FLASH);
    assert!(recorder.step(Step::Write).is_empty());
    assert!(recorder.step(Step::Compare).is_empty());
}

#[test]
fn an_interrupted_write_ends_the_progress() {
    let case = Case::new("device_update_progress_unplugged");
    let mut recorder = Recorder::new(&case.board);
    recorder.unplug_after = Some(100);
    let failed = *case.update(nfcp(), &mut recorder).unwrap_err();
    assert!(matches!(failed.left, Left::Changing { .. }));
    assert_eq!(case.board.dfu().presence(), Presence::Unplugged);
    let write = recorder.step(Step::Write);
    expect_rise(&write);
    let last = write.last().unwrap();
    assert!(last.done < last.total);
    let end = [Call::Progress(*last), Call::Failed];
    assert!(recorder.calls.ends_with(&end));
    assert!(recorder.step(Step::Compare).is_empty());
}

#[test]
fn a_digest_tells_contents_apart() {
    let case = Case::new("device_update_digest");
    let digest = |internal| {
        let content = Content::deployment(&case.deployment, internal, false).unwrap();
        content.digest()
    };
    let first = digest(InternalFiles::Keep);
    assert_eq!(digest(InternalFiles::Replace), first);
    let mut other = Build::new(b'b');
    other.program_size += 1;
    other.write(&case.deployment);
    assert_ne!(digest(InternalFiles::Keep), first);
}
