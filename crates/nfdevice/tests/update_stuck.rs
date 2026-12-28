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

//! `nfdevice update` with a boot loader that answers nothing until a USB reset.

mod common;

use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use common::Output;
use common::board::{Board, Build, SPLIT, directories};
use nf_dfu::UsbError;
use nf_dfu::simulator::{Command, Fault, Reset, Silence, Stuck};

const LINE: &str = "boot loader: no answer, USB reset\n";

/// Requests of `update` before it reads the flash: three strings, the alternate
/// setting, and the state.
const FIRST_REQUESTS: usize = 5;

const FREED: Stuck = Stuck {
    silence: Silence::Stall,
    reset: Reset::Frees,
};

const BUTTON: &str = "device: after loss of power, first start boot loader with boot button\n";

struct Case {
    old: Build,
    new: Build,
    board: Board,
    deployment: String,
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

    /// Starts a board whose boot loader runs already.
    fn in_boot_loader(name: &str) -> Self {
        let case = Self::new(name);
        case.board.press_button();
        case
    }

    fn update(&self, options: &[&str]) -> Output {
        self.update_with("first", options)
    }

    fn update_with(&self, backup: &str, options: &[&str]) -> Output {
        let backup = self.backups.join(backup);
        let arguments = [&self.deployment, "--backup", backup.to_str().unwrap()];
        self.board.run(&[&arguments, options].concat())
    }

    /// Returns the flash after an update that keeps `/int`.
    fn kept(&self) -> Vec<u8> {
        [&self.new.flash()[..SPLIT], &self.old.flash()[SPLIT..]].concat()
    }

    /// Checks an update that the reset saved.
    #[track_caller]
    fn assert_freed(&self, output: &Output, flash: &[u8]) {
        assert_eq!(output.code, 0, "{}", output.err);
        let expected = format!("boot loader: found\n{LINE}flash: reading 256 KiB\n");
        assert!(output.out.contains(&expected), "{}", output.out);
        assert_eq!(self.board.dfu().resets(), 1);
        assert!(self.board.flash() == flash, "flash differs");
    }

    #[track_caller]
    fn assert_unchanged(&self) {
        assert!(self.board.flash() == self.old.flash(), "flash changed");
        let commands = self.board.dfu().commands();
        let is_change = |c: &Command| matches!(c, Command::Erase(_) | Command::Write { .. });
        assert!(!commands.iter().any(is_change));
    }
}

/// Messages about a board that the user brought into the boot loader.
fn keep_power(error: &str) -> String {
    format!(
        "{error}\n\
         device: flash not changed, boot loader does not answer\n\
         device: keep power on, program possibly incomplete\n\
         {BUTTON}"
    )
}

#[test]
fn a_reset_frees_each_of_the_first_requests() {
    for silence in [Silence::Stall, Silence::Timeout] {
        for request in 0..FIRST_REQUESTS {
            for options in [&["--dfu"][..], &[]] {
                let case = Case::new("stuck_first");
                if !options.is_empty() {
                    case.board.press_button();
                }
                let reset = Reset::Frees;
                let fault = Fault::Stuck(Stuck { silence, reset });
                case.board.dfu().inject(request, fault);
                let output = case.update(options);
                case.assert_freed(&output, &case.kept());
            }
        }
    }
}

/// The state of an interrupted write takes further requests to become idle.
#[test]
fn a_reset_frees_the_way_to_the_idle_state() {
    for silence in [Silence::Stall, Silence::Timeout] {
        // The state, the abort, and the state again.
        for request in FIRST_REQUESTS - 1..FIRST_REQUESTS + 2 {
            let case = Case::in_boot_loader("stuck_idle");
            let mut device = case.board.dfu().device().unwrap();
            // The first part of a command to set the address.
            device.send_raw(1, 0, &[0x21, 0, 0, 0, 8]).unwrap();
            let reset = Reset::Frees;
            let fault = Fault::Stuck(Stuck { silence, reset });
            case.board.dfu().inject(request, fault);
            let output = case.update(&["--dfu"]);
            case.assert_freed(&output, &case.kept());
        }
    }
}

#[test]
fn a_later_request_leads_to_no_reset() {
    for (silence, error) in [
        (Silence::Stall, "[usb error]: Request refused by device\n"),
        (Silence::Timeout, "[usb error]: No answer from device\n"),
    ] {
        let case = Case::in_boot_loader("stuck_read");
        let reset = Reset::Frees;
        let fault = Fault::Stuck(Stuck { silence, reset });
        case.board.dfu().inject(FIRST_REQUESTS, fault);
        let output = case.update(&["--dfu"]).expect(2);
        assert_eq!(case.board.dfu().resets(), 0);
        let state = "device: flash not changed, boot loader runs\n";
        assert!(
            output.err.starts_with(&format!("{error}{state}")),
            "{}",
            output.err
        );
        case.assert_unchanged();
    }
}

#[test]
fn a_restore_uses_the_reset_too() {
    for options in [&["--dfu"][..], &[]] {
        let case = Case::new("stuck_restore");
        case.update(&["--int"]).expect(0);
        assert!(case.board.flash() == case.new.flash());
        if !options.is_empty() {
            case.board.press_button();
        }
        case.board.dfu().inject(0, Fault::Stuck(FREED));
        let paths = ["first", "second"].map(|name| case.backups.join(name));
        let [first, second] = paths.each_ref().map(|path| path.to_str().unwrap());
        let arguments = ["--restore", first, "--backup", second];
        let output = case.board.run(&[&arguments[..], options].concat());
        case.assert_freed(&output, &case.old.flash());
    }
}

#[test]
fn a_reset_without_effect_is_not_repeated() {
    for (silence, error) in [
        (Silence::Stall, "[usb error]: Request refused by device"),
        (Silence::Timeout, "[usb error]: No answer from device"),
    ] {
        let reset = Reset::Fails;
        let case = Case::in_boot_loader("stuck_forever");
        case.board.dfu().stick(Stuck { silence, reset });
        let output = case.update(&["--dfu"]).expect(2);
        assert_eq!(output.out, format!("boot loader: found\n{LINE}"));
        assert_eq!(output.err, keep_power(error));
        assert_eq!(case.board.dfu().resets(), 1);
        case.assert_unchanged();

        // The firmware ran before the command, so it is whole.
        let case = Case::new("stuck_forever_nfcp");
        let fault = Fault::Stuck(Stuck { silence, reset });
        case.board.dfu().inject(0, fault);
        let output = case.update(&[]).expect(2);
        let expected = format!(
            "{error}\n\
             device: flash not changed, boot loader does not answer\n\
             device: reset or power cycle starts firmware\n\
             device: repeat: nfdevice update {} --dfu --target stm32f746xg\n",
            case.deployment
        );
        assert!(output.err.ends_with(&expected), "{}", output.err);
        assert_eq!(case.board.dfu().resets(), 1);
        case.assert_unchanged();
    }
}

/// Another device that appears meanwhile is not taken for the board. The bus of
/// the board panics when that one is opened or reset.
#[test]
fn a_device_that_does_not_return_to_its_port() {
    let error = "[usb error]: Missing device at same USB port after USB reset, 0483:df11";
    for reset in [Reset::Disconnects, Reset::Moves(2)] {
        for successors in [0, 1] {
            let case = Case::in_boot_loader("stuck_gone");
            let silence = Silence::Stall;
            case.board.dfu().stick(Stuck { silence, reset });
            case.board.conditions().successors.set(successors);
            let output = case.update(&["--dfu"]).expect(1);
            assert_eq!(output.err, keep_power(error));
            assert_eq!(case.board.dfu().resets(), 1);
            // Only the first string was asked for: a board at another port can be
            // another one.
            assert_eq!(case.board.dfu().transfers(), 1);
            case.assert_unchanged();
        }
    }
}

#[test]
fn another_device_at_another_port_does_not_matter_after_the_reset() {
    let case = Case::in_boot_loader("stuck_others");
    case.board.dfu().stick(FREED);
    case.board.conditions().successors.set(2);
    let output = case.update(&["--dfu"]);
    case.assert_freed(&output, &case.kept());
}

/// The system configures the device and applies its rules after the device
/// appears.
#[test]
fn the_device_becomes_usable_some_time_after_the_reset() {
    let case = Case::in_boot_loader("stuck_early");
    let mut errors = vec![UsbError::Access; 10];
    errors.extend([UsbError::MissingInterface, UsbError::Disconnected]);
    errors.push(UsbError::Stall);
    *case.board.conditions().open_errors.borrow_mut() = errors;
    let output = case.update(&["--dfu"]);
    case.assert_freed(&output, &case.kept());
}

#[test]
fn a_device_that_stays_unusable_after_the_reset() {
    let case = Case::in_boot_loader("stuck_access");
    let mut errors = vec![UsbError::Access; 1000];
    errors.push(UsbError::Timeout);
    *case.board.conditions().open_errors.borrow_mut() = errors;
    let output = case.update(&["--dfu"]).expect(2);
    let error = "[usb error]: Missing right to open 0483:df11, udev rule on Linux";
    assert_eq!(output.err, keep_power(error));
    assert_eq!(case.board.dfu().resets(), 1);
}

#[test]
fn other_errors_lead_to_no_reset() {
    for error in [
        UsbError::Disconnected,
        UsbError::Access,
        UsbError::Driver,
        UsbError::Busy,
        UsbError::MissingInterface,
        UsbError::Other("Cannot read name: invalid descriptor".to_owned()),
    ] {
        let case = Case::in_boot_loader("stuck_other_error");
        *case.board.conditions().open_errors.borrow_mut() = vec![error.clone(); 1000];
        let output = case.update(&["--dfu"]).expect(2);
        let state = "device: flash not changed, boot loader runs\n";
        let expected = format!("{error}\n{state}");
        assert!(output.err.starts_with(&expected), "{}", output.err);
        assert_eq!(output.out, "boot loader: found\n");
        assert_eq!(case.board.dfu().resets(), 0);
    }

    let case = Case::in_boot_loader("stuck_description");
    let description = "@Internal Flash  /0x08000000/x";
    let dfu = case.board.dfu();
    dfu.configure(|setup| setup.description = description.to_owned());
    let output = case.update(&["--dfu"]).expect(1);
    let expected = format!("[boot loader error]: Unknown flash description `{description}`\n");
    assert!(output.err.starts_with(&expected), "{}", output.err);
    assert_eq!(dfu.resets(), 0);
}

#[test]
fn a_read_protected_chip_keeps_its_error() {
    let error = "[boot loader error]: Read protection active\n";
    for resets in [0, 1] {
        let case = Case::in_boot_loader("stuck_protected");
        let dfu = case.board.dfu();
        dfu.configure(|setup| setup.read_protected = true);
        if resets == 1 {
            dfu.stick(FREED);
        }
        let output = case.update(&["--dfu"]).expect(1);
        assert!(output.err.starts_with(error), "{}", output.err);
        assert_eq!(dfu.resets(), resets);
        case.assert_unchanged();
    }
}

#[test]
fn a_system_without_the_reset() {
    let case = Case::in_boot_loader("stuck_system");
    case.board.conditions().can_reset.set(false);
    case.board.dfu().stick(FREED);
    let output = case.update(&["--dfu"]).expect(2);
    assert_eq!(output.out, "boot loader: found\n");
    let error = "[usb error]: Request refused by device";
    assert_eq!(output.err, keep_power(error));
    assert_eq!(case.board.dfu().transfers(), 1);
    assert_eq!(case.board.dfu().resets(), 0);
}

/// Returns the transfers of an update from the first change of the flash on.
fn changing_transfers(name: &str, options: &[&str]) -> Range<usize> {
    let case = Case::new(name);
    case.update(options).expect(0);
    let end = case.board.dfu().transfers();
    let changes = |transfer: usize| {
        let case = Case::new(name);
        case.board.dfu().inject(transfer, Fault::Stuck(FREED));
        case.update(options);
        case.board.flash() != case.old.flash()
    };
    let transfers: Vec<usize> = (0..end).collect();
    transfers.partition_point(|&transfer| !changes(transfer))..end
}

#[test]
fn an_update_after_a_killed_one() {
    for options in [&[][..], &["--int"]] {
        let transfers = changing_transfers("stuck_killed", options);
        for transfer in transfers.clone().step_by(transfers.len() / 8) {
            let case = Case::new("stuck_killed");
            case.board.dfu().inject(transfer, Fault::Kill);
            let killed = catch_unwind(AssertUnwindSafe(|| case.update(options)));
            assert!(killed.is_err(), "transfer {transfer}");
            // The chip ends an operation that runs at the time of the kill.
            case.board.dfu().stick(FREED);
            assert!(case.board.flash() != case.old.flash());

            let target = ["--dfu", "--target", "stm32f746xg"];
            let output = case.update_with("second", &[&target, options].concat());
            let expected = match options {
                [] => case.kept(),
                _ => case.new.flash(),
            };
            case.assert_freed(&output, &expected);
        }
    }
}

/// A stall in the middle of a write is the error of that command. The next
/// command starts with the reset.
#[test]
fn an_update_that_gets_stuck_itself() {
    let transfers = changing_transfers("stuck_write", &[]);
    let case = Case::new("stuck_write");
    let transfer = transfers.start + transfers.len() / 2;
    case.board.dfu().inject(transfer, Fault::Stuck(FREED));
    let output = case.update(&[]).expect(2);
    let error = "[usb error]: Request refused by device\n\
                 device: program incomplete, only boot loader runs\n";
    assert!(output.err.contains(error), "{}", output.err);
    assert!(!output.out.contains(LINE));
    assert_eq!(case.board.dfu().resets(), 0);

    let output = case.update_with("second", &["--dfu"]);
    case.assert_freed(&output, &case.kept());
}
