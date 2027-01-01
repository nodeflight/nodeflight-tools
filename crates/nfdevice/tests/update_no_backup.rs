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

//! `nfdevice update --no-backup`.

mod common;

use std::cell::RefCell;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;

use common::Output;
use common::board::{Board, Build, SPLIT, TARGET, directories};
use nf_dfu::simulator::{Command, Presence};

const WARNING: &str = "[update warning]: No backup, present firmware cannot be restored from \
                       this computer\n";
const KEPT: &str = "[update info]: Kept /int/modules, descriptions of another firmware, \
                    --int replaces them\n";

struct Case {
    old: Build,
    new: Build,
    board: Board,
    deployment: String,
    /// Directory that an update without the option gets for its backup.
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
        Self {
            deployment: new.write(&deployment),
            old,
            new,
            board,
            backups,
        }
    }

    /// Runs the update without a backup, and checks that no file appears.
    fn update(&self, arguments: &[&str]) -> Output {
        let output = self.board.run(&[arguments, &["--no-backup"]].concat());
        assert!(!output.out.contains("backup: "), "{}", output.out);
        // The default place is the current directory.
        for directory in [PathBuf::from("."), self.backups.clone()] {
            for file in fs::read_dir(directory).unwrap() {
                let name = file.unwrap().file_name().into_string().unwrap();
                assert!(!name.ends_with(".nfbackup"), "{name}");
            }
        }
        output
    }

    /// Returns the flash after an update that keeps `/int`.
    fn kept(&self) -> Vec<u8> {
        [&self.new.flash()[..SPLIT], &self.old.flash()[SPLIT..]].concat()
    }

    #[track_caller]
    fn assert_unchanged(&self) {
        assert!(self.board.flash() == self.old.flash(), "flash changed");
        let commands = self.board.dfu().commands();
        let is_change = |c: &Command| matches!(c, Command::Erase(_) | Command::Write { .. });
        assert!(!commands.iter().any(is_change));
    }
}

/// Returns the output of an update with a backup, without the line of it.
fn without_line(output: &Output) -> String {
    let lines = output.out.split_inclusive('\n');
    lines.filter(|l| !l.starts_with("backup: ")).collect()
}

#[test]
fn only_the_file_and_its_line_are_left_out() {
    for options in [&[][..], &["--int"], &["--dfu"]] {
        let run = |place: Option<&str>| {
            let case = Case::new("no_backup");
            if options.contains(&"--dfu") {
                case.board.press_button();
            }
            let arguments = [&[case.deployment.as_str()], options].concat();
            let output = match place {
                Some(name) => {
                    let path = case.backups.join(name);
                    let place = ["--backup", path.to_str().unwrap()];
                    case.board.run(&[&arguments[..], &place].concat())
                }
                None => case.update(&arguments),
            };
            (output.expect(0), case)
        };
        let (with, first) = run(Some("first"));
        let (without, second) = run(None);
        assert_eq!(without.out, without_line(&with));
        assert_eq!(without.err, format!("{}{WARNING}", with.err));
        let kept = if options.is_empty() { KEPT } else { "" };
        assert!(with.err.starts_with(kept), "{}", with.err);
        // The flash is read, compared and written as with the file.
        assert_eq!(second.board.dfu().commands(), first.board.dfu().commands());
        let expected = if options.contains(&"--int") {
            second.new.flash()
        } else {
            second.kept()
        };
        assert!(second.board.flash() == expected);
    }
}

/// Output of both kinds in one text, which stops to take lines of results.
struct Shared<'a> {
    text: &'a RefCell<String>,
    /// Text of the result after which the output fails.
    last: Option<&'static str>,
}

impl Write for Shared<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut text = self.text.borrow_mut();
        if self.last.is_some_and(|last| text.contains(last)) {
            return Err(io::Error::other("closed"));
        }
        text.push_str(std::str::from_utf8(bytes).unwrap());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn the_warning_comes_before_the_write() {
    // The output fails at the line that follows the warning, which announces the
    // write.
    for last in [None, Some(WARNING)] {
        let case = Case::new("no_backup_order");
        let text = RefCell::default();
        let mut out = Shared { text: &text, last };
        let mut err = Shared {
            text: &text,
            last: None,
        };
        let words = ["nfdevice", "--port", "usb0", "update", "--no-backup"];
        let words = words.into_iter().chain([case.deployment.as_str()]);
        let words = words.map(OsString::from);
        let code = nfdevice::run(words, &case.board, &mut out, &mut err);
        let text = text.borrow();
        match last {
            None => {
                assert_eq!(code, 0);
                let lines = format!(
                    "flash: reading 256 KiB\n{WARNING}\
                     flash: writing 2 sectors, keep USB cable in\n"
                );
                assert!(text.contains(&lines), "{text}");
            }
            Some(_) => {
                assert_eq!(code, 2);
                let state = "device: flash not changed, old firmware started\n";
                assert!(text.ends_with(state), "{text}");
                case.assert_unchanged();
            }
        }
    }
}

#[test]
fn a_restore_without_a_backup() {
    for options in [&[][..], &["--dfu"]] {
        let case = Case::new("no_backup_restore");
        let backup = case.backups.join("first");
        let backup = backup.to_str().unwrap();
        let first = [&case.deployment, "--int", "--backup", backup];
        case.board.run(&first).expect(0);
        assert!(case.board.flash() == case.new.flash());
        if !options.is_empty() {
            case.board.press_button();
        }
        let output = case.update(&[&["--restore", backup], options].concat());
        let output = output.expect(0);
        assert!(output.err.ends_with(WARNING), "{}", output.err);
        assert!(case.board.flash() == case.old.flash());
    }
}

/// An erased start is no firmware to bring back.
#[test]
fn an_incomplete_program_has_no_warning() {
    let case = Case::new("no_backup_incomplete");
    let mut flash = case.old.flash();
    flash[..8].fill(0xff);
    let dfu = case.board.dfu();
    dfu.configure(|setup| setup.flash = flash);
    case.board.press_button();
    let output = case.update(&[&case.deployment, "--dfu"]).expect(0);
    let info = "[update info]: No backup, incomplete program in flash\n";
    let chip = "[update info]: Chip ID not compared, any board with --dfu\n";
    assert_eq!(output.err, format!("{KEPT}{chip}{info}"));
    assert!(case.board.flash() == case.kept());
}

#[test]
fn a_failed_write_offers_a_repeat_only() {
    let button = "device: after loss of power, first start boot loader with boot button\n";
    let state = "device: program incomplete, only boot loader runs\n";
    let case = Case::new("no_backup_write");
    let dfu = case.board.dfu();
    dfu.configure(|setup| setup.write_protected = vec![1]);
    let output = case.update(&[&case.deployment]).expect(1);
    let repeat = format!("{} --no-backup --dfu --target {TARGET}", case.deployment);
    let expected = format!("{state}device: repeat: nfdevice update {repeat}\n{button}");
    assert!(output.err.ends_with(&expected), "{}", output.err);
    assert!(!output.err.contains("--restore"), "{}", output.err);

    // The printed command works.
    dfu.configure(|setup| setup.write_protected = Vec::new());
    case.board.press_button();
    let words: Vec<&str> = repeat.split(' ').collect();
    case.board.run(&words).expect(0);
    assert!(case.board.flash() == case.kept());
}

#[test]
fn a_firmware_that_does_not_return_offers_no_restore() {
    let case = Case::new("no_backup_hangs");
    case.board.conditions().hangs.set(true);
    let output = case.update(&[&case.deployment]).expect(1);
    let expected = "device: firmware written and checked, but no reply after start\n\
                    device: other protocol version possible, try nfdevice of firmware release\n\
                    device: or check USB cable, reset or power cycle starts firmware again\n";
    assert!(output.err.ends_with(expected), "{}", output.err);
    assert!(!output.err.contains("--restore"), "{}", output.err);
}

#[test]
fn the_other_ways_back_keep_the_option() {
    let case = Case::new("no_backup_absent");
    case.board.conditions().absent.set(true);
    let output = case.update(&[&case.deployment, "--int"]).expect(1);
    let expected = format!(
        "device: once boot loader is found: nfdevice update {} --int --no-backup --dfu \
         --target {TARGET}\n",
        case.deployment
    );
    assert!(output.err.ends_with(&expected), "{}", output.err);
}

#[test]
fn the_checks_stay() {
    let mut case = Case::new("no_backup_checks");
    let name = "name \"NUCLEO-F746ZG test bed\"";
    case.old
        .edit_internal("board.nfboard", name, "name \"Other board\"");
    case.board = Board::new(&case.old);
    let message = "[compatibility error]: Board `Other board` of device, deployment for \
                   `NUCLEO-F746ZG test bed`, --other-board accepts it\n";
    let output = case.update(&[&case.deployment]).expect(1);
    let state = "device: not changed, firmware runs\n";
    assert_eq!(output.err, format!("{message}{state}"));
    assert_eq!(case.board.boot_loader_requests(), 0);
    case.assert_unchanged();

    case.board.press_button();
    let output = case.update(&[&case.deployment, "--dfu"]).expect(1);
    assert!(output.err.starts_with(message), "{}", output.err);
    assert_eq!(case.board.dfu().presence(), Presence::Attached);
    case.assert_unchanged();

    // The content of the flash is compared as with a backup.
    let case = Case::new("no_backup_other_device");
    let other = Build::new(b'c').flash();
    let dfu = case.board.dfu();
    dfu.configure(|setup| setup.flash = other.clone());
    let output = case.update(&[&case.deployment]).expect(1);
    let message = "in flash, boot loader of another device\n";
    assert!(output.err.contains(message), "{}", output.err);
    assert!(case.board.flash() == other);
}

#[test]
fn a_place_and_no_backup_exclude_each_other() {
    let case = Case::new("no_backup_arguments");
    let arguments = [&case.deployment, "--no-backup", "--backup", "file"];
    let output = case.board.run(&arguments).expect(2);
    let expected = "[usage error]: Unexpected argument `--no-backup` with `--backup <FILE>`\n";
    assert!(output.err.starts_with(expected), "{}", output.err);
    assert!(case.board.nfcp().requests().is_empty());
}
