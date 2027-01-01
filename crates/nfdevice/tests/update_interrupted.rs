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

//! `nfdevice update` with a fault at every single transfer.
//!
//! The flash then has the old content, or an erased start that runs no program,
//! or the complete new content. The messages name the state, and the commands
//! that they give lead back.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;

use common::Output;
use common::board::{Board, Build, SPLIT, directories};
use nf_dfu::simulator::Fault;

/// Odd, so that each thread has every way back.
const THREADS: usize = 5;

struct Case {
    old: Build,
    /// Flash before the update.
    before: Vec<u8>,
    /// Flash after the update.
    after: Vec<u8>,
    new: Build,
    options: &'static [&'static str],
    deployment: String,
    backups: PathBuf,
}

impl Case {
    fn new(name: &str, options: &'static [&'static str]) -> Self {
        let (mut old, mut new) = (Build::new(b'a'), Build::new(b'b'));
        old.shrink();
        new.shrink();
        // Both programs have sectors that the other one does not use.
        old.program_size = 70_000;
        new.program_size = 18_000;
        old.edit_internal("boot.nfnet", "test_kp float 0.5", "test_kp float 0.75");
        let [deployment, backups] = directories(name, ["deployment", "backups"]);
        let (before, mut after) = (old.flash(), new.flash());
        if !options.contains(&"--int") {
            after[SPLIT..].copy_from_slice(&before[SPLIT..]);
        }
        Self {
            deployment: new.write(&deployment),
            before,
            after,
            old,
            new,
            options,
            backups,
        }
    }

    fn board(&self) -> Board {
        let board = Board::new(&self.old);
        board.know(&self.new);
        board
    }

    /// Runs the update with an empty directory for the backups.
    fn update(&self, board: &Board, backups: &Path) -> Output {
        let _ = fs::remove_dir_all(backups);
        fs::create_dir_all(backups).unwrap();
        let backup = backups.join("first");
        let paths = [&self.deployment, "--backup", backup.to_str().unwrap()];
        board.run(&[&paths, self.options].concat())
    }

    /// Runs a command of the messages, after the boot button.
    fn follow(board: &Board, output: &Output, label: &str, backups: &Path) -> Output {
        let mut lines = output.err.lines();
        let line = lines.find_map(|line| line.strip_prefix(label));
        let line = line.unwrap_or_else(|| panic!("{label} in {}", output.err));
        let words = line.strip_prefix(": nfdevice update ").unwrap().split(' ');
        let backup = backups.join("second");
        let backup = ["--backup", backup.to_str().unwrap()];
        let arguments: Vec<&str> = words.chain(backup).collect();
        board.press_button();
        board.run(&arguments)
    }

    /// Checks an update with one fault. Returns whether it changed the flash and
    /// did not complete it.
    fn check(&self, transfer: usize, fault: Fault, backups: &Path) -> bool {
        let board = self.board();
        board.dfu().inject(transfer, fault);
        let output = self.update(&board, backups);
        let place = format!("{fault:?} at {transfer}:\n{}", output.err);

        let flash = board.flash();
        let is_old = flash == self.before;
        let is_new = flash == self.after;
        let is_erased = flash[4..8] == [0xff; 4];
        assert!(is_old || is_new || is_erased, "{place}");
        let says = |text: &str| output.err.contains(text);
        if output.code == 0 {
            assert!(is_new, "{place}");
            assert!(!says("device: "), "{place}");
            return false;
        }
        let states = [
            (says("device: flash not changed"), is_old),
            (says("device: program incomplete"), is_erased),
            // The device was gone before it told the end of the change.
            (says("device: program possibly incomplete"), true),
            (says("device: flash complete"), is_new),
            (says("device: firmware written and checked"), is_new),
        ];
        let named: Vec<_> = states.iter().filter(|(is_named, _)| *is_named).collect();
        assert_eq!(named.len(), 1, "{place}");
        assert!(named[0].1, "{place}");

        if !says("device: program ") {
            return false;
        }
        // Each way back is a whole update, and neighbouring transfers leave
        // nearly the same flash.
        let (label, expected) = match transfer % 8 {
            0 => ("device: repeat", &self.after),
            4 => ("device: or restore old firmware", &self.before),
            _ => return true,
        };
        Self::follow(&board, &output, label, backups).expect(0);
        assert!(board.flash() == *expected, "{place}");
        true
    }

    /// Lets the fault happen at every transfer of the update.
    fn check_all(&self, fault: Fault) {
        let board = self.board();
        self.update(&board, &self.backups).expect(0);
        assert!(board.flash() == self.after);
        let transfers = board.dfu().transfers();
        let part = |thread: usize| {
            let backups = self.backups.join(thread.to_string());
            let transfers = (thread..transfers).step_by(THREADS);
            let changes = transfers.filter(|&transfer| self.check(transfer, fault, &backups));
            changes.count()
        };
        let count: usize = thread::scope(|scope| {
            let threads: Vec<_> = (0..THREADS)
                .map(|thread| scope.spawn(move || part(thread)))
                .collect();
            threads.into_iter().map(|t| t.join().unwrap()).sum()
        });
        assert!(
            count > 50,
            "{count} of {transfers} transfers change the flash"
        );
    }
}

#[test]
fn unplugged_with_int_kept() {
    Case::new("unplugged_keep", &[]).check_all(Fault::Unplug);
}

#[test]
fn unplugged_with_int_replaced() {
    Case::new("unplugged_int", &["--int"]).check_all(Fault::Unplug);
}

#[test]
fn power_loss_with_int_kept() {
    Case::new("power_keep", &[]).check_all(Fault::PowerLoss);
}

#[test]
fn power_loss_with_int_replaced() {
    Case::new("power_int", &["--int"]).check_all(Fault::PowerLoss);
}

#[test]
fn failures_of_operations() {
    Case::new("failures_int", &["--int"]).check_all(Fault::Status(4));
}
