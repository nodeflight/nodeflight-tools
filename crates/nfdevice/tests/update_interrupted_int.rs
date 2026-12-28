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

//! `nfdevice update` with a fault at every single transfer of a replacement of
//! `/int`, and then an update that keeps `/int`.
//!
//! The second update refuses the board, or finds the whole old or the whole new
//! `/int`: it cannot tell a part of a disk from files that the user changed.

mod common;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;

use common::board::{Board, Build, FLASH, SPLIT, directories};
use nf_dfu::simulator::Fault;

const THREADS: usize = 8;

const REFUSAL: &str = "[compatibility error]: Missing disk of NodeFlight in flash, \
                       first installation or interrupted --int needs --int --target stm32f746xg\n";

/// Start of the second sector of a disk in two sectors.
const SECOND: usize = SPLIT + (64 << 10);

struct Case {
    old: Build,
    new: Build,
    before: Vec<u8>,
    after: Vec<u8>,
    /// Arguments of the replacement, without the backup.
    arguments: Vec<String>,
    /// Directory of the deployment for the second update.
    deployment: String,
    backups: PathBuf,
    /// Whether the second update refuses a flash. It starts from the boot loader
    /// and depends on the flash only, which most transfers do not change.
    refusals: Mutex<HashMap<Vec<u8>, bool>>,
}

/// Returns two builds whose `/int` differs in the first sector and behind it.
fn builds() -> (Build, Build) {
    let (mut old, mut new) = (Build::new(b'a'), Build::new(b'b'));
    old.shrink();
    new.shrink();
    old.program_size = 18_000;
    new.program_size = 17_000;
    (old, new)
}

/// Fills the first sector of `/int` with a file that comes before the others.
fn fill_first_sector(build: &mut Build, byte: u8) {
    let name = "int/a.txt".to_owned();
    build.catalog.insert(name, vec![byte; 64 << 10]);
    build.pack();
}

impl Case {
    fn new(name: &str, old: Build, new: Build) -> Self {
        let [deployment, backups] = directories(name, ["deployment", "backups"]);
        let deployment = new.write(&deployment);
        Self {
            before: old.flash(),
            after: new.flash(),
            arguments: vec![deployment.clone(), "--int".to_owned()],
            old,
            new,
            deployment,
            backups,
            refusals: Mutex::default(),
        }
    }

    /// Returns the case with a disk of two sectors, which differ both.
    fn two_sectors(name: &str) -> Self {
        let (mut old, mut new) = builds();
        fill_first_sector(old.split_disk(), b'a');
        fill_first_sector(new.split_disk(), b'b');
        let case = Self::new(name, old, new);
        assert!(case.before[SPLIT..SECOND] != case.after[SPLIT..SECOND]);
        assert!(case.before[SECOND..] != case.after[SECOND..]);
        case
    }

    /// Returns the case with a disk of two sectors, whose second one differs.
    fn second_sector(name: &str) -> Self {
        let (mut old, mut new) = builds();
        fill_first_sector(old.split_disk(), b'a');
        fill_first_sector(new.split_disk(), b'a');
        let case = Self::new(name, old, new);
        assert!(case.before[SPLIT..SECOND] == case.after[SPLIT..SECOND]);
        assert!(case.before[SECOND..] != case.after[SECOND..]);
        case
    }

    /// Replaces the deployment by a backup of a flash.
    fn restore(mut self, flash: Vec<u8>) -> Self {
        let board = self.board();
        board.dfu().configure(|setup| setup.flash = flash.clone());
        board.press_button();
        let backup = self.backups.join("restored");
        let backup = backup.to_str().unwrap();
        let options = ["--int", "--dfu", "--target", "stm32f746xg"];
        let options = [&[&self.deployment, "--backup", backup], &options[..]].concat();
        board.run(&options).expect(0);
        self.arguments = vec!["--restore".to_owned(), backup.to_owned()];
        self.after = flash;
        self
    }

    fn board(&self) -> Board {
        let board = Board::new(&self.old);
        board.know(&self.new);
        board
    }

    /// Checks a replacement with one fault. Returns whether the second update
    /// refused the board.
    fn check(&self, transfer: usize, fault: Fault, backups: &Path) -> bool {
        let board = self.board();
        board.dfu().inject(transfer, fault);
        self.replace(&board, backups);
        // The fault is still there when the replacement ended before it.
        board.dfu().inject(usize::MAX / 2, fault);
        let interrupted = board.flash();
        if let Some(&is_refused) = self.refusals.lock().unwrap().get(&interrupted) {
            return is_refused;
        }
        let place = format!("{fault:?} at {transfer}");
        let is_refused = self.check_second(&board, &interrupted, &place, backups);
        let mut refusals = self.refusals.lock().unwrap();
        refusals.insert(interrupted, is_refused);
        is_refused
    }

    /// Checks the update that keeps `/int`. Returns whether it refused the board.
    fn check_second(&self, board: &Board, interrupted: &[u8], place: &str, backups: &Path) -> bool {
        board.press_button();
        let backup = backups.join("second");
        let backup = backup.to_str().unwrap();
        let output = board.run(&[&self.deployment, "--dfu", "--backup", backup]);
        let place = format!("{place}:\n{}", output.err);
        let flash = board.flash();
        if output.code == 0 {
            let disk = &flash[SPLIT..];
            let is_whole = disk == &self.before[SPLIT..] || disk == &self.after[SPLIT..];
            assert!(is_whole, "part of /int kept, {place}");
            return false;
        }
        assert!(output.err.starts_with(REFUSAL), "{place}");
        assert!(flash == interrupted, "{place}");
        true
    }

    fn replace(&self, board: &Board, backups: &Path) -> common::Output {
        let _ = fs::remove_dir_all(backups);
        fs::create_dir_all(backups).unwrap();
        let backup = backups.join("first");
        let mut arguments: Vec<&str> = self.arguments.iter().map(String::as_str).collect();
        arguments.extend(["--backup", backup.to_str().unwrap()]);
        board.run(&arguments)
    }

    /// Pulls the cable, takes the power, and lets an operation fail.
    fn check_faults(&self) {
        for fault in [Fault::Unplug, Fault::PowerLoss, Fault::Status(4)] {
            self.check_all(fault);
        }
    }

    /// Lets the fault happen at every transfer of the replacement.
    fn check_all(&self, fault: Fault) {
        let board = self.board();
        self.replace(&board, &self.backups.join("whole")).expect(0);
        assert!(board.flash() == self.after);
        let transfers = board.dfu().transfers();
        let part = |thread: usize| {
            let backups = self.backups.join(thread.to_string());
            let transfers = (thread..transfers).step_by(THREADS);
            let refused = transfers.filter(|&transfer| self.check(transfer, fault, &backups));
            refused.count()
        };
        let refused: usize = thread::scope(|scope| {
            let threads: Vec<_> = (0..THREADS)
                .map(|thread| scope.spawn(move || part(thread)))
                .collect();
            threads.into_iter().map(|t| t.join().unwrap()).sum()
        });
        assert!(refused > 50, "{refused} of {transfers} transfers");
        assert!(refused < transfers, "{refused} of {transfers} transfers");
    }
}

#[test]
fn one_sector() {
    let (old, new) = builds();
    let case = Case::new("int_one", old, new);
    case.check_faults();
}

#[test]
fn two_sectors() {
    let case = Case::two_sectors("int_two");
    case.check_faults();
}

#[test]
fn second_of_two_sectors() {
    let case = Case::second_sector("int_second");
    case.check_faults();
}

/// A backup has no catalog that names the place of `/int`.
#[test]
fn restore_of_the_second_sector() {
    let case = Case::second_sector("int_restore");
    let flash = case.after.clone();
    case.restore(flash).check_all(Fault::PowerLoss);
}

/// The old disk is in the flash only, and none in the backup.
#[test]
fn restore_of_another_firmware() {
    let case = Case::two_sectors("int_restore_other");
    let mut random = fastrand::Rng::with_seed(9);
    let flash = (0..FLASH).map(|_| random.u8(..)).collect();
    case.restore(flash).check_all(Fault::PowerLoss);
}
