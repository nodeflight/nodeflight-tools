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

//! `nfdevice update` on a simulated board.

mod common;

use std::fs;
use std::path::PathBuf;

use common::Project;
use common::board::{
    BOARD, Board, Build, CHIP, F446, FLASH, LAYOUT, ORIGIN, SERIAL, SPLIT, TARGET, directories,
};
use nf_dfu::UsbError;
use nf_dfu::simulator::{Command, Presence};
use nfcp::simulator::{Fault, Trigger};

/// Board with the build `a`, and the directory of the build `b`.
struct Case {
    old: Build,
    new: Build,
    board: Board,
    deployment: String,
    backup: PathBuf,
}

impl Case {
    fn new(name: &str) -> Self {
        Self::with(name, |_, _| {})
    }

    fn with(name: &str, change: impl FnOnce(&mut Build, &mut Build)) -> Self {
        let (mut old, mut new) = (Build::new(b'a'), Build::new(b'b'));
        change(&mut old, &mut new);
        let [deployment, backup] = directories(name, ["deployment", "backup"]);
        let board = Board::new(&old);
        board.know(&new);
        Self {
            deployment: new.write(&deployment),
            backup: backup.join("old.nfbackup"),
            old,
            new,
            board,
        }
    }

    /// Runs the update with a place for the backup.
    fn update(&self, options: &[&str]) -> common::Output {
        let backup = self.backup.to_str().unwrap();
        let arguments = [&[&self.deployment, "--backup", backup], options].concat();
        self.board.run(&arguments)
    }

    /// Runs the update of a board that is in the boot loader already.
    fn update_dfu(&self, options: &[&str]) -> common::Output {
        self.update(&[&["--dfu"], options].concat())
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

    /// Checks that the firmware runs and refused the update with a message.
    #[track_caller]
    fn assert_refused_before(&self, output: common::Output, message: &str) {
        assert!(output.err.contains(message), "{}", output.err);
        assert!(output.err.ends_with("device: not changed, firmware runs\n"));
        assert_eq!(output.code, 1);
        assert_eq!(self.board.boot_loader_requests(), 0);
        assert!(!self.backup.exists());
        self.assert_unchanged();
    }
}

/// Line of the board metadata with the name.
const NAME: &str = "name \"NUCLEO-F746ZG test bed\"";

/// Class and operation of `FILE OPEN`, and the status code of a storage error.
const FILE: u8 = 2;
const OPEN: u8 = 2;
const IO_ERROR: u8 = 11;

const RESTARTED: &str = "device: flash not changed, old firmware started\n";

/// Message for a deployment to any board in the boot loader.
const ANY_BOARD: &str = "[update info]: Chip ID not compared, any board with --dfu\n";

#[test]
fn the_program_is_replaced_and_int_stays() {
    let case = Case::new("update_keep");
    let output = case.update(&[]).expect(0);
    let backup = case.backup.to_str().unwrap();
    let expected = format!(
        "target: stm32f746xg\n\
         board: NUCLEO-F746ZG test bed\n\
         build: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n\
         boot loader: found\n\
         flash: reading 256 KiB\n\
         backup: {backup}\n\
         flash: writing 2 sectors, keep USB cable in\n\
         flash: verified\n\
         load: complete\n\
         updated: bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\n"
    );
    assert_eq!(output.out, expected);
    let expected = "[update info]: Kept /int/modules, descriptions of another firmware, \
                    --int replaces them\n";
    assert_eq!(output.err, expected);
    assert!(case.board.flash() == case.kept());
    assert_eq!(case.board.boot_loader_requests(), 1);

    let file = fs::read(&case.backup).unwrap();
    let header = format!(
        "nodeflight-backup 1\ntarget stm32f746xg\nboard {BOARD}\nbuild-id {}\nchip-id {CHIP}\n\
         layout {LAYOUT}\nsha256 ",
        case.old.id()
    );
    assert!(file.starts_with(header.as_bytes()));
    assert!(file.ends_with(&case.old.flash()));
}

#[test]
fn the_first_sector_is_erased_first_and_the_start_written_last() {
    let case = Case::new("update_order");
    case.update(&[]).expect(0);
    let commands = case.board.dfu().commands();
    let is_change = |c: &&Command| matches!(c, Command::Erase(_) | Command::Write { .. });
    let changes: Vec<_> = commands.iter().filter(is_change).collect();
    assert_eq!(*changes[0], Command::Erase(ORIGIN));
    let last = Command::Write {
        address: ORIGIN,
        length: 8,
    };
    assert_eq!(**changes.last().unwrap(), last);
    // The whole flash is read again before the start is written.
    let place = commands
        .iter()
        .position(|command| *command == last)
        .unwrap();
    let reads = commands[..place].iter().rev();
    let reads = reads.take_while(|c| matches!(c, Command::Read { .. } | Command::SetAddress(_)));
    let bytes: usize = reads
        .map(|command| match command {
            Command::Read { length, .. } => *length,
            _ => 0,
        })
        .sum();
    assert_eq!(bytes, FLASH);
}

/// The boot sector makes a disk of `/int`, so it is missing while the rest is
/// incomplete.
#[test]
fn the_boot_sector_of_int_is_erased_first_and_written_late() {
    // The files of `/int` differ in the second sector only.
    let case = Case::with("update_order_int", |old, new| {
        for build in [old, new] {
            let file = ("int/a.txt".to_owned(), vec![b'a'; 64 << 10]);
            build.shrink().split_disk().catalog.extend([file]);
            build.pack();
        }
    });
    let second = SPLIT + (64 << 10);
    assert!(case.old.flash()[SPLIT..second] == case.new.flash()[SPLIT..second]);
    let output = case.update(&["--int"]).expect(0);
    assert!(output.out.contains("flash: writing 4 sectors, "));
    assert!(case.board.flash() == case.new.flash());

    let commands = case.board.dfu().commands();
    let erased = commands.iter().filter_map(|command| match command {
        Command::Erase(address) => Some((address - ORIGIN) as usize),
        _ => None,
    });
    let erased: Vec<usize> = erased.collect();
    assert_eq!(erased, [0, SPLIT, 16 << 10, second]);
    let writes = commands.iter().filter_map(|command| match command {
        Command::Write { address, length } => Some(((address - ORIGIN) as usize, *length)),
        _ => None,
    });
    let writes: Vec<_> = writes.collect();
    let (last, others) = writes.split_last_chunk::<2>().map(|(o, l)| (l, o)).unwrap();
    assert_eq!(*last, [(SPLIT, 512), (0, 8)]);
    assert!(others.iter().all(|(start, _)| ![0, SPLIT].contains(start)));
}

/// Returns a project that is built for the firmware of a build.
fn project_for(name: &str, build: &Build) -> Project {
    let project = Project::new(name);
    let id = "1b477265ed75637bcef5fc917911a7baf21b9d98";
    project.edit("catalog/catalog.nfcat", id, &build.id());
    project.build();
    project
}

#[test]
fn a_deployment_after_an_update_does_not_trust_a_kept_int() {
    let case = Case::new("update_deploy");
    let old = project_for("update_deploy_old", &case.old);
    let new = project_for("update_deploy_new", &case.new);
    case.update(&[]).expect(0);

    // The descriptions in `/int` are those of this build.
    let output = case.board.deploy(&old.out()).expect(1);
    let expected = "[compatibility error]: Other firmware aaaaaaaa in /int/modules/build.id of \
                    device, needs nfdevice update --int or build of running firmware\n\
                    device: no file written\n";
    assert_eq!((output.out.as_str(), output.err.as_str()), ("", expected));

    // The simulated board loads no netlist, so the end of the command fails.
    let output = case.board.deploy(&new.out());
    let expected = "firmware: as build\n/ext/nf/main.nfman: written\n";
    assert!(output.out.starts_with(expected), "{}", output.out);

    let case = Case::new("update_deploy_int");
    case.update(&["--int"]).expect(0);
    let output = case.board.deploy(&old.out());
    let id = case.new.id();
    let expected = format!("firmware: {id}, other than build, 10 modules compatible\n");
    assert!(output.out.starts_with(&expected), "{}", output.out);
}

/// The files of a kept `/int/modules` are those of the older firmware.
#[test]
fn differences_in_modules_are_not_listed() {
    let case = Case::with("update_modules", |old, new| {
        let name = "modules/arithmetic.nfmod";
        old.edit_internal(name, "Subtrahend.", "Number to subtract.");
        old.internal
            .insert("modules/old.nfmod".to_owned(), b"?".to_vec());
        new.internal.remove("modules/logic.nfmod");
    });
    let expected = "[update info]: Kept /int/modules, descriptions of another firmware, \
                    --int replaces them\n";
    assert_eq!(case.update(&[]).expect(0).err, expected);

    // The boot loader gives the files of the flash, with the modules.
    let case = Case::with("update_modules_dfu", |old, _| {
        let name = "modules/arithmetic.nfmod";
        old.edit_internal(name, "Subtrahend.", "Number to subtract.");
    });
    case.board.press_button();
    let output = case.update_dfu(&[]).expect(0);
    assert!(output.err.starts_with(expected), "{}", output.err);
}

#[test]
fn a_kept_int_is_not_touched() {
    let case = Case::new("update_int_untouched");
    case.update(&[]).expect(0);
    let commands = case.board.dfu().commands();
    let place = ORIGIN + SPLIT as u32;
    let is_in_int = |command: &Command| match command {
        Command::Erase(address) | Command::Write { address, .. } => *address >= place,
        _ => false,
    };
    assert!(!commands.iter().any(is_in_int));
}

#[test]
fn int_is_replaced_whole() {
    let case = Case::with("update_int", |_, new| {
        new.internal.insert("extra.txt".to_owned(), b"new".to_vec());
    });
    let output = case.update(&["--int"]).expect(0);
    assert_eq!(output.err, "");
    assert!(case.board.flash() == case.new.flash());
}

#[test]
fn old_data_behind_a_shorter_program_is_erased() {
    let case = Case::with("update_shorter", |old, new| {
        old.program_size = 100_000;
        new.program_size = 3_000;
    });
    case.update(&[]).expect(0);
    assert!(case.board.flash() == case.kept());
}

#[test]
fn the_same_build_changes_nothing() {
    let case = Case::with("update_same", |old, new| *new = old.clone());
    let output = case.update(&[]).expect(0);
    assert!(output.out.contains("flash: unchanged\n"));
    assert_eq!(output.err, "");
    case.assert_unchanged();
}

#[test]
fn differences_of_int_are_named() {
    let case = Case::with("update_differences", |old, new| {
        old.edit_internal("boot.nfnet", "test_kp float 0.5", "test_kp float 0.75");
        old.internal
            .insert("own.nfnet".to_owned(), b"# own\n".to_vec());
        new.internal.insert("new.txt".to_owned(), b"new".to_vec());
    });
    let output = case.update(&[]).expect(0);
    let expected = "[update info]: Kept /int/boot.nfnet, other content in deployment\n\
                    [update info]: Missing /int/new.txt on device, new in deployment\n\
                    [update info]: Kept /int/own.nfnet, missing in deployment\n";
    assert!(output.err.starts_with(expected), "{}", output.err);
    assert!(case.board.flash() == case.kept());
}

#[test]
fn other_targets_and_boards_are_refused() {
    let case = Case::new("update_target");
    case.board
        .nfcp()
        .configure(|setup| setup.target = "nodeflight-stm32f722xe".to_owned());
    let message = "[compatibility error]: Target stm32f722xe of device, \
                   deployment for stm32f746xg\n";
    case.assert_refused_before(case.update(&["--other-board"]), message);

    let case = Case::with("update_board", |old, _| {
        old.edit_internal("board.nfboard", NAME, "name \"Other board\"");
    });
    let message = "[compatibility error]: Board `Other board` of device, deployment for \
                   `NUCLEO-F746ZG test bed`, --other-board accepts it\n";
    case.assert_refused_before(case.update(&[]), message);
    case.update(&["--other-board"]).expect(0);

    let case = Case::with("update_no_board", |old, _| {
        old.internal.remove("board.nfboard");
    });
    let message = "[compatibility error]: Missing board name on device, --other-board accepts it\n";
    case.assert_refused_before(case.update(&[]), message);

    let case = Case::with("update_no_board_in_deployment", |_, new| {
        new.catalog.remove("board.nfboard");
        new.internal.remove("board.nfboard");
    });
    let message = "[compatibility error]: Missing board name in deployment, \
                   --other-board accepts it\n";
    case.assert_refused_before(case.update(&[]), message);
}

/// Text after the errors of a kept `/int`.
const UNUSABLE: &str = "[compatibility error]: Unusable /int of device with new firmware, \
                        --int replaces it\n";

#[test]
fn a_kept_int_must_load_with_the_new_firmware() {
    let case = Case::with("update_incompatible", |old, _| {
        old.edit_internal("boot.nfnet", "mod ext sdcard", "mod ext old_sdcard");
    });
    let output = case.update(&[]);
    let lines: Vec<&str> = output.err.lines().collect();
    assert!(lines[0].starts_with("/int/boot.nfnet:"), "{}", output.err);
    assert!(lines[0].contains("old_sdcard"), "{}", output.err);
    case.assert_refused_before(output, UNUSABLE);
    // The files of the deployment replace the unusable ones.
    case.update(&["--int"]).expect(0);
    assert!(case.board.flash() == case.new.flash());

    // The error is in a file that the boot file includes.
    let case = Case::with("update_included", |old, _| {
        let boot = old.internal.get_mut("boot.nfnet").unwrap();
        boot.extend(b"inc /int/more.nfnet\n");
        let more = b"begin more 0.1\nmod - nothing\nend more\n".to_vec();
        old.internal.insert("more.nfnet".to_owned(), more);
    });
    let output = case.update(&[]);
    assert!(
        output.err.starts_with("/int/more.nfnet:2:"),
        "{}",
        output.err
    );
    case.assert_refused_before(output, UNUSABLE);

    let case = Case::with("update_missing_include", |old, _| {
        let boot = old.internal.get_mut("boot.nfnet").unwrap();
        boot.extend(b"inc /int/none.nfnet\n");
    });
    case.assert_refused_before(case.update(&[]), UNUSABLE);
}

#[test]
fn a_kept_int_needs_nfcp_on_the_usb_port() {
    // On a UART, on no port, and on a port that a later line replaces.
    for (index, (from, to)) in [
        (
            "per ser_usb usb_vcp\n",
            "per ser_usb uart2 pin_d05 pin_d06 dma_none dma_none\n",
        ),
        ("mod - nfcp ser_usb @nfcp_lock\n", ""),
    ]
    .into_iter()
    .enumerate()
    {
        let case = Case::with(&format!("update_nfcp_{index}"), |old, _| {
            old.edit_internal("boot.nfnet", from, to);
        });
        let output = case.update(&[]);
        let expected = "[compatibility error]: Missing module nfcp on USB port in /int\n";
        assert!(output.err.starts_with(expected), "{}", output.err);
        case.assert_refused_before(output, UNUSABLE);
    }
    // The second port and another tag are as good.
    let case = Case::with("update_nfcp_second", |old, _| {
        old.edit_internal("boot.nfnet", "per ser_usb usb_vcp\n", "per host usb_vcp2\n")
            .edit_internal("boot.nfnet", "nfcp ser_usb", "nfcp host")
            .edit_internal(
                "boot.nfnet",
                "per usb_log usb_vcp2\n",
                "per usb_log usb_vcp\n",
            );
    });
    case.update(&[]).expect(0);
}

#[test]
fn files_on_the_card_that_no_longer_load_are_a_warning() {
    let case = Case::new("update_card");
    let main = b"begin main 0.1\nmod - gone_module\nend main\n";
    case.board.nfcp().put("/ext/nf/main.nfnet", main);
    let output = case.update(&[]).expect(0);
    let warning = "[update warning]: Files on card do not load with new firmware\n\
                   /ext/nf/main.nfnet:2:";
    assert!(output.err.contains(warning), "{}", output.err);
}

/// `FILE OPEN` of the first file outside `/int`: the update opens the files of
/// `/int` before, of the module descriptions `build.id` alone.
fn first_open_on_card(build: &Build) -> Trigger {
    let files = build.internal.keys();
    let own = files.filter(|path| !path.starts_with("modules/")).count();
    Trigger::on(FILE, OPEN).after(own as u32 + 1)
}

#[test]
fn a_card_that_cannot_be_read_is_a_warning() {
    let warning = "[update warning]: Cannot read /ext/nf/main.nfnet, \
                   not checked with new firmware: Storage error\n";
    for (index, options) in [&[][..], &["--int"]].into_iter().enumerate() {
        let case = Case::new(&format!("update_no_card_{index}"));
        let trigger = first_open_on_card(&case.old);
        case.board.nfcp().inject(Fault::Fail(IO_ERROR), trigger);
        let output = case.update(options).expect(0);
        assert!(output.err.contains(warning), "{}", output.err);
        assert!(!output.err.contains("do not load"), "{}", output.err);
        let flash = case.board.flash();
        assert!(flash[..SPLIT] == case.new.flash()[..SPLIT], "old program");
    }
}

#[test]
fn a_file_of_int_that_cannot_be_read_is_an_error() {
    let case = Case::new("update_unreadable_int");
    let open = Trigger::on(FILE, OPEN);
    case.board.nfcp().inject(Fault::Fail(IO_ERROR), open);
    let message = "[device error]: FILE OPEN: Storage error\n";
    case.assert_refused_before(case.update(&[]), message);
}

/// A firmware of another version can answer `STATE GET_HEALTH` in another form, and has
/// to stay replaceable.
#[test]
fn an_update_does_not_ask_for_the_health() {
    let case = Case::new("update_health");
    let trigger = Trigger::on(4, 2).times(u32::MAX);
    case.board.nfcp().inject(Fault::RejectOperation, trigger);
    case.update(&[]).expect(0);
    assert!(case.board.flash() == case.kept());
    assert_eq!(case.board.run(&["info"]).code, 1);
}

/// A device without an answer cannot be asked for the boot loader either.
#[test]
fn a_device_that_stops_answering_at_the_card_is_an_error() {
    let case = Case::new("update_silent_card");
    let trigger = first_open_on_card(&case.old).times(u32::MAX);
    case.board.nfcp().inject(Fault::LoseRequest, trigger);
    let output = case.update(&[]).expect(2);
    assert!(!output.err.contains("[update warning]"), "{}", output.err);
    assert_eq!(case.board.boot_loader_requests(), 0);
    case.assert_unchanged();
}

#[test]
fn the_port_must_be_the_usb_port_of_the_device() {
    for serial in [None, Some("066CFF")] {
        let case = Case::new("update_port");
        let own = case.board.conditions().serial.take();
        let serial = serial.map(str::to_owned);
        case.board.conditions().serial.replace(serial);
        let message = "[port error]: Port usb0 not known as USB port of device, \
                       boot loader needs that one, --other-port accepts it\n";
        case.assert_refused_before(case.update(&[]), message);
        case.board.conditions().serial.replace(own);
    }
    let case = Case::new("update_other_port");
    case.board.conditions().serial.take();
    case.update(&["--other-port"]).expect(0);
}

#[test]
fn a_device_in_the_boot_loader_blocks_the_request() {
    let case = Case::new("update_present");
    case.board.conditions().others.set(1);
    let message = "[usb error]: Unexpected device in boot loader, 0483:df11, before the update\n";
    case.assert_refused_before(case.update(&[]), message);
}

#[test]
fn the_place_of_the_backup_is_checked_first() {
    let case = Case::new("update_place");
    fs::write(&case.backup, "other").unwrap();
    let output = case.update(&[]).expect(2);
    let path = case.backup.display();
    assert_eq!(
        output.err,
        format!("[output error]: Existing file {path}\n")
    );
    assert_eq!(fs::read(&case.backup).unwrap(), b"other");
    let missing = case.backup.with_file_name("none").join("file");
    let output = case
        .board
        .run(&[&case.deployment, "--backup", missing.to_str().unwrap()])
        .expect(2);
    let expected = format!(
        "[output error]: Missing directory of {}\n",
        missing.display()
    );
    assert_eq!(output.err, expected);
    assert!(case.board.nfcp().requests().is_empty());
}

#[test]
fn an_unwritable_backup_changes_nothing() {
    let case = Case::new("update_unwritable");
    // A name that no file system takes passes the check of the place.
    let name = "x".repeat(300);
    let path = case.backup.with_file_name(name);
    let output = case
        .board
        .run(&[&case.deployment, "--backup", path.to_str().unwrap()])
        .expect(2);
    assert!(
        output.err.contains("[io error]: Cannot write "),
        "{}",
        output.err
    );
    assert!(output.err.ends_with(RESTARTED), "{}", output.err);
    case.assert_unchanged();
    assert_eq!(case.board.dfu().presence(), Presence::Left(ORIGIN));
}

#[test]
fn refusals_of_the_boot_loader() {
    let refused = |case: &Case, text: &str| {
        let output = case.update(&[]);
        let expected = format!(
            "{text}\n\
             device: not changed, firmware runs\n\
             device: or start boot loader with boot button, then: nfdevice update {} --dfu \
             --target stm32f746xg\n",
            case.deployment
        );
        assert!(output.err.ends_with(&expected), "{}", output.err);
        assert_eq!(output.code, 1);
        case.assert_unchanged();
    };
    let case = Case::new("update_blocked");
    case.board.nfcp().set_prohibit_write(true);
    refused(
        &case,
        "[boot loader error]: Blocked by prohibit-write input",
    );
    assert_eq!(case.board.boot_loader_requests(), 1);

    let case = Case::new("update_unsupported");
    case.board
        .nfcp()
        .configure(|setup| setup.has_boot_loader = false);
    refused(&case, "[boot loader error]: Not supported by device");
}

#[test]
fn a_lost_reply_does_not_matter() {
    let case = Case::new("update_lost_reply");
    case.board
        .nfcp()
        .inject(Fault::LoseReply, Trigger::on(0, 5));
    case.update(&[]).expect(0);
    assert_eq!(case.board.boot_loader_requests(), 1);
}

#[test]
fn a_silent_port_tells_nothing_about_the_firmware() {
    let case = Case::new("update_silent_port");
    // The board does not serve NFCP in its boot loader.
    case.board.press_button();
    let output = case.update(&[]);
    assert_ne!(output.code, 0);
    assert!(
        output.err.ends_with("\ndevice: not changed\n"),
        "{}",
        output.err
    );
    case.assert_unchanged();
}

#[test]
fn a_lost_request_is_not_repeated() {
    let case = Case::new("update_lost_request");
    case.board
        .nfcp()
        .inject(Fault::LoseRequest, Trigger::on(0, 5));
    let output = case.update(&[]).expect(1);
    let expected = "[boot loader error]: Request without effect, firmware still runs\n\
                    device: not changed, firmware runs\n";
    assert!(output.err.ends_with(expected), "{}", output.err);
    case.assert_unchanged();
}

#[test]
fn a_boot_loader_that_does_not_appear() {
    let case = Case::new("update_absent");
    case.board.conditions().absent.set(true);
    let output = case.update(&[]).expect(1);
    let expected = format!(
        "[usb error]: Missing device in boot loader, 0483:df11\n\
         device: flash not changed, boot loader requested and not found\n\
         device: check USB cable, and disconnect receivers from UARTs\n\
         device: reset or power cycle starts firmware\n\
         device: once boot loader is found: nfdevice update {} --dfu --target stm32f746xg\n",
        case.deployment
    );
    assert!(output.err.ends_with(&expected), "{}", output.err);
    assert_eq!(case.board.boot_loader_requests(), 1);
}

#[test]
fn several_devices_in_the_boot_loader() {
    let several = "[usb error]: Several devices in boot loader, 0483:df11, expected one\n";
    let case = Case::new("update_several");
    case.board.press_button();
    case.board.conditions().others.set(1);
    let output = case.update_dfu(&[]).expect(1);
    assert_eq!(output.err, several);
    case.assert_unchanged();

    let case = Case::new("update_several_later");
    case.board.conditions().followers.set(1);
    let output = case.update(&[]).expect(1);
    let state = "device: flash not changed, boot loader runs\n";
    assert!(
        output.err.contains(&format!("{several}{state}")),
        "{}",
        output.err
    );
    case.assert_unchanged();
}

#[test]
fn errors_of_the_usb_device() {
    for (error, text) in [
        (
            UsbError::Access,
            "[usb error]: Missing right to open 0483:df11, udev rule on Linux",
        ),
        (
            UsbError::Driver,
            "[usb error]: Missing WinUSB driver for 0483:df11",
        ),
        (
            UsbError::Busy,
            "[usb error]: Device 0483:df11 in use by another program",
        ),
    ] {
        let case = Case::new("update_usb");
        *case.board.conditions().open_errors.borrow_mut() = vec![error; 100];
        let output = case.update(&[]).expect(2);
        let expected = format!(
            "{text}\n\
             device: flash not changed, boot loader runs\n\
             device: reset or power cycle starts firmware\n\
             device: repeat: nfdevice update {} --dfu --target stm32f746xg\n",
            case.deployment
        );
        assert!(output.err.ends_with(&expected), "{}", output.err);
        case.assert_unchanged();
    }
    // The rules of the system apply shortly after the device appears.
    let case = Case::new("update_usb_later");
    *case.board.conditions().open_errors.borrow_mut() = vec![UsbError::Access; 10];
    case.update(&[]).expect(0);
}

#[test]
fn a_flash_description_with_a_zero_character_at_the_end() {
    let case = Case::new("update_zero");
    let dfu = case.board.dfu();
    dfu.configure(|setup| setup.description.push('\0'));
    case.update(&[]).expect(0);
}

#[test]
fn another_chip_in_the_boot_loader() {
    let case = Case::new("update_layout");
    let layout = "0x08000000 32K*4 128K 256K*3";
    case.board.dfu().configure(|setup| {
        let other = nf_dfu::simulator::Setup::new(layout.parse().unwrap());
        setup.description = other.description;
    });
    let output = case.update(&[]).expect(1);
    let expected = format!(
        "[compatibility error]: Expected flash {LAYOUT}, found {layout} in boot loader\n{RESTARTED}"
    );
    assert!(output.err.ends_with(&expected), "{}", output.err);
    case.assert_unchanged();

    let case = Case::new("update_other_device");
    let other = Build::new(b'c').flash();
    case.board
        .dfu()
        .configure(|setup| setup.flash = other.clone());
    let output = case.update(&[]).expect(1);
    let expected = format!(
        "[compatibility error]: Expected build ID {} in flash, boot loader of another device\n",
        case.old.id()
    );
    assert!(output.err.contains(&expected), "{}", output.err);
    assert!(case.board.flash() == other);
}

#[test]
fn a_read_protected_chip() {
    let case = Case::new("update_protected");
    case.board
        .dfu()
        .configure(|setup| setup.read_protected = true);
    let output = case.update(&[]).expect(1);
    let expected =
        format!("[boot loader error]: Cannot read chip ID: Read protection active\n{RESTARTED}");
    assert!(output.err.ends_with(&expected), "{}", output.err);
    case.assert_unchanged();
}

#[test]
fn write_protected_sectors_are_found() {
    let case = Case::new("update_write_protected_first");
    case.board
        .dfu()
        .configure(|setup| setup.write_protected = vec![0]);
    let output = case.update(&[]).expect(1);
    let expected = format!(
        "[flash error]: Other content than written at 0x08000000, write protection possible\n\
         {RESTARTED}"
    );
    assert!(output.err.ends_with(&expected), "{}", output.err);
    assert!(case.board.flash() == case.old.flash());

    let case = Case::new("update_write_protected_second");
    case.board
        .dfu()
        .configure(|setup| setup.write_protected = vec![1]);
    let output = case.update(&[]).expect(1);
    let expected = format!(
        "[flash error]: Other content than written at 0x08004000, write protection possible\n\
         device: program incomplete, only boot loader runs\n\
         device: repeat: nfdevice update {} --dfu --target stm32f746xg\n\
         device: or restore old firmware: nfdevice update --restore {} --dfu --target \
         stm32f746xg\n\
         device: after loss of power, first start boot loader with boot button\n",
        case.deployment,
        case.backup.display()
    );
    assert!(output.err.ends_with(&expected), "{}", output.err);
    assert_eq!(case.board.flash()[..8], [0xff; 8]);

    // The first sector of `/int`: the old files stay whole.
    let case = Case::new("update_write_protected_int");
    case.board
        .dfu()
        .configure(|setup| setup.write_protected = vec![5]);
    let output = case.update(&["--int"]).expect(1);
    let expected = "[flash error]: Other content than written at 0x08020000, \
                    write protection possible\n\
                    device: program incomplete, only boot loader runs\n";
    assert!(output.err.contains(expected), "{}", output.err);
    let flash = case.board.flash();
    assert!(flash[SPLIT..] == case.old.flash()[SPLIT..]);
    assert_eq!(flash[..8], [0xff; 8]);
}

#[test]
fn a_firmware_that_does_not_return() {
    let case = Case::new("update_hangs");
    case.board.conditions().hangs.set(true);
    let output = case.update(&[]).expect(1);
    let expected = format!(
        "[update error]: No answer over NFCP within 20 s after start\n\
         device: firmware written and checked, but no reply after start\n\
         device: other protocol version possible, try nfdevice of firmware release\n\
         device: or check USB cable, reset or power cycle starts firmware again\n\
         device: or start boot loader with boot button, and restore old firmware: nfdevice update \
         --restore {} --dfu --target stm32f746xg\n",
        case.backup.display()
    );
    assert!(output.err.ends_with(&expected), "{}", output.err);
    assert!(case.board.flash() == case.kept());
}

#[test]
fn the_port_can_get_another_name() {
    let case = Case::new("update_renamed");
    let name = Some("usb1".to_owned());
    case.board.conditions().next_port.replace(name);
    let output = case.update(&[]).expect(0);
    assert!(output.out.contains("port: usb1\nload: complete\n"));
}

#[test]
fn the_boot_button_serves_a_board_with_the_firmware() {
    let case = Case::new("dfu_keep");
    case.board.press_button();
    let output = case.update_dfu(&[]).expect(0);
    let lines = "boot loader: found\nflash: reading 256 KiB\ntarget: stm32f746xg\n\
                 board: NUCLEO-F746ZG test bed\nbuild: aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n";
    assert!(output.out.starts_with(lines), "{}", output.out);
    assert!(
        output
            .out
            .ends_with("load: complete\nupdated: bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\n")
    );
    assert!(case.board.flash() == case.kept());

    let case = Case::new("dfu_no_port");
    case.board.press_button();
    let backup = case.backup.to_str().unwrap();
    let arguments = [&case.deployment, "--dfu", "--backup", backup];
    let output = case.board.run_without_port(&arguments).expect(0);
    let info = "[update info]: Start not checked over NFCP, needs --port\n";
    assert!(output.err.ends_with(info), "{}", output.err);
    assert!(case.board.flash() == case.kept());
}

#[test]
fn the_boot_button_has_the_same_checks() {
    let state = "device: flash not changed, boot loader runs\n\
                 device: reset or power cycle starts firmware\n";
    let refused = |case: &Case, options: &[&str], message: &str| {
        case.board.press_button();
        let output = case.update_dfu(options).expect(1);
        assert!(
            output.err.ends_with(&format!("{message}\n{state}")),
            "{}",
            output.err
        );
        // The boot loader stays for the command with other options.
        assert_eq!(case.board.dfu().presence(), Presence::Attached);
        case.assert_unchanged();
    };
    let case = Case::with("dfu_incompatible", |old, _| {
        old.edit_internal("boot.nfnet", "mod ext sdcard", "mod ext old_sdcard");
    });
    refused(&case, &[], UNUSABLE.trim_end());

    let case = Case::with("dfu_board", |old, _| {
        old.edit_internal("board.nfboard", NAME, "name \"Other board\"");
    });
    let message = "[compatibility error]: Board `Other board` of device, deployment for \
                   `NUCLEO-F746ZG test bed`, --other-board accepts it";
    refused(&case, &[], message);
    refused(&case, &["--int"], message);
    case.update_dfu(&["--int", "--other-board"]).expect(0);

    let case = Case::with("dfu_target", |old, _| {
        old.edit_internal("board.nfboard", "stm32f746xg", "stm32f745xg");
    });
    let message = "[compatibility error]: Target stm32f745xg of device, deployment for stm32f746xg";
    refused(&case, &["--int"], message);
    let message = "[compatibility error]: Target stm32f745xg in /int of device, \
                   other than --target stm32f746xg";
    refused(&case, &["--int", "--target", TARGET], message);
}

#[test]
fn the_first_installation_needs_int_and_target() {
    let mut case = Case::new("dfu_first");
    // The flash of another firmware, without a disk.
    let mut random = fastrand::Rng::with_seed(9);
    let other: Vec<u8> = (0..FLASH).map(|_| random.u8(..)).collect();
    case.board
        .dfu()
        .configure(|setup| setup.flash = other.clone());
    case.board.press_button();
    let output = case.update_dfu(&[]).expect(1);
    let message = "[compatibility error]: Missing disk of NodeFlight in flash, \
                   first installation or interrupted --int needs --int --target stm32f746xg\n";
    assert!(output.err.starts_with(message), "{}", output.err);
    let output = case.update_dfu(&["--int"]).expect(1);
    let message = "[compatibility error]: Missing target in /int of device, needs --target\n";
    assert!(output.err.starts_with(message), "{}", output.err);
    let output = case
        .update_dfu(&["--int", "--target", "stm32f722xe"])
        .expect(1);
    let message = "[compatibility error]: Target stm32f722xe of device";
    assert!(output.err.starts_with(message), "{}", output.err);
    assert!(case.board.flash() == other);
    assert!(!case.backup.exists());

    let output = case.update_dfu(&["--int", "--target", TARGET]).expect(0);
    assert_eq!(output.err, ANY_BOARD);
    assert!(case.board.flash() == case.new.flash());

    // The backup brings the other firmware back.
    let backup = std::mem::replace(&mut case.backup, PathBuf::new().join("unused"));
    let second = backup.with_file_name("second");
    case.board.press_button();
    let arguments = ["--restore", backup.to_str().unwrap(), "--dfu", "--backup"];
    let arguments = [&arguments[..], &[second.to_str().unwrap()]].concat();
    let output = case.board.run(&arguments).expect(0);
    let info = "[update info]: Start not checked over NFCP, other firmware\n";
    assert!(output.err.ends_with(info), "{}", output.err);
    assert!(case.board.flash() == other);
}

/// The documentation gives this command to test the access to the USB device.
#[test]
fn an_unknown_target_is_always_refused() {
    let mut other = Build::new(b'c').flash();
    other[SPLIT..].fill(0);
    for flash in [None, Some(other)] {
        for options in [&["--target", "none"][..], &["--target", "none", "--int"]] {
            let case = Case::new("dfu_access");
            if let Some(flash) = &flash {
                case.board
                    .dfu()
                    .configure(|setup| setup.flash = flash.clone());
            }
            let before = case.board.flash();
            case.board.press_button();
            let output = case.update_dfu(options).expect(1);
            assert!(output.err.starts_with("[compatibility error]: "));
            assert!(
                output
                    .err
                    .contains("device: flash not changed, boot loader runs\n")
            );
            assert!(case.board.flash() == before);
            assert!(!case.backup.exists());
        }
    }
}

#[test]
fn no_device_in_the_boot_loader() {
    let case = Case::new("dfu_absent");
    let output = case.update_dfu(&[]).expect(1);
    assert_eq!(
        output.err,
        "[usb error]: Missing device in boot loader, 0483:df11\n"
    );
}

/// Board that got the build `b`, and the backup of the build `a`.
fn updated(name: &str) -> Case {
    let case = Case::new(name);
    case.update(&["--int"]).expect(0);
    case
}

impl Case {
    fn restore(&self, options: &[&str]) -> common::Output {
        let second = self.backup.with_file_name("second");
        let _ = fs::remove_file(&second);
        let paths = [&self.backup, &second].map(|path| path.to_str().unwrap());
        let arguments = ["--restore", paths[0], "--backup", paths[1]];
        self.board.run(&[&arguments[..], options].concat())
    }
}

#[test]
fn a_backup_restores_the_whole_flash() {
    let case = updated("restore");
    assert!(case.board.flash() == case.new.flash());
    let output = case.restore(&[]).expect(0);
    assert!(
        output
            .out
            .ends_with(&format!("updated: {}\n", case.old.id()))
    );
    assert_eq!(output.err, "");
    assert!(case.board.flash() == case.old.flash());
}

#[test]
fn a_backup_of_another_chip_or_target() {
    let case = updated("restore_chip");
    let own = case.board.nfcp();
    own.configure(|setup| setup.chip_id[0] = 0xff);
    let dfu = case.board.dfu();
    dfu.configure(|setup| setup.outside[0].1[0] = 0xff);
    let output = case.restore(&["--other-port"]).expect(1);
    let message = format!(
        "[compatibility error]: Chip ID 0D0C0B0A08070605040302FF of device, backup of {SERIAL}, \
         --other-chip accepts it\n"
    );
    assert!(output.err.starts_with(&message), "{}", output.err);
    assert!(case.board.flash() == case.new.flash());
    case.restore(&["--other-port", "--other-chip"]).expect(0);
    assert!(case.board.flash() == case.old.flash());

    let case = updated("restore_target");
    let own = case.board.nfcp();
    own.configure(|setup| setup.target = "nodeflight-stm32f722xe".to_owned());
    let output = case.restore(&["--other-chip"]).expect(1);
    let message = "[compatibility error]: Target stm32f722xe of device, backup for stm32f746xg\n";
    assert!(output.err.starts_with(message), "{}", output.err);
}

#[test]
fn an_unusable_backup() {
    let case = updated("restore_damaged");
    let mut file = fs::read(&case.backup).unwrap();
    *file.last_mut().unwrap() ^= 1;
    fs::write(&case.backup, &file).unwrap();
    let path = case.backup.display().to_string();
    let output = case.restore(&[]).expect(1);
    let expected = format!("[backup error]: Damaged backup, differs from its digest, {path}\n");
    assert_eq!(output.err, expected);
    fs::write(&case.backup, "text").unwrap();
    let output = case.restore(&[]).expect(1);
    let expected = format!("[backup error]: Expected backup of flash, {path}\n");
    assert_eq!(output.err, expected);
}

#[test]
fn an_inconsistent_deployment() {
    let refused = |name: &str, build: &Build, flash: &[u8], messages: &[String]| {
        let case = Case::new(name);
        let [directory] = directories(&format!("{name}_changed"), ["deployment"]);
        let path = build.write_flash(&directory, flash);
        let output = case.board.run(&[&path]).expect(1);
        for message in messages {
            let message = message.replace("HEX", &format!("{path}/flash.hex"));
            assert!(output.err.contains(&message), "{}", output.err);
        }
        assert!(case.board.nfcp().requests().is_empty());
    };
    let build = Build::new(b'b');
    let other = Build::new(b'c');
    let mixed = [&other.flash()[..SPLIT], &build.flash()[SPLIT..]].concat();
    let message = format!(
        "[deployment error]: Expected build ID {} of catalog, found {} in program\n",
        build.id(),
        other.id()
    );
    refused("bad_program", &build, &mixed, &[message]);

    let mixed = [&build.flash()[..SPLIT], &other.flash()[SPLIT..]].concat();
    let message = format!("found {} in /int/modules/build.id\n", other.id());
    refused("bad_int", &build, &mixed, &[message]);

    let mut no_note = build.flash();
    no_note[0x200] = 0;
    let message = "[deployment error]: Missing build ID in program\n".to_owned();
    refused("no_note", &build, &no_note, &[message]);

    let mut no_start = build.flash();
    no_start[..8].fill(0xff);
    let message = "[deployment error]: Missing start of program in HEX\n".to_owned();
    refused("no_start", &build, &no_start, &[message]);

    let mut no_int = build.flash();
    no_int[SPLIT..].fill(0xff);
    let message = "[deployment error]: Missing /int in HEX\n".to_owned();
    refused("no_int", &build, &no_int, &[message]);

    let mut large = build.flash();
    large.push(0);
    let message = "[deployment error]: Data at 0x08040000 outside of flash in HEX\n".to_owned();
    refused("large", &build, &large, &[message]);

    let mut changed = build.clone();
    changed.edit_internal("boot.nfnet", "test_kp float 0.5", "test_kp float 0.75");
    changed.edit_internal("board.nfboard", NAME, "name \"Other\"");
    changed.internal.remove("modules/build.id");
    let messages = [
        "[deployment error]: Missing build ID in /int/modules/build.id\n",
        "[deployment error]: Expected /int/boot.nfnet as in catalog\n",
        "[deployment error]: Expected /int/board.nfboard as in catalog\n",
    ];
    let messages = messages.map(str::to_owned);
    refused("changed", &build, &changed.flash(), &messages);

    let mut unusable = build.clone();
    unusable.edit_catalog("int/boot.nfnet", "mod - nfcp ser_usb @nfcp_lock\n", "");
    unusable.pack();
    let messages = [
        "[compatibility error]: Missing module nfcp on USB port in /int\n",
        "[deployment error]: Unusable /int in deployment\n",
    ];
    let messages = messages.map(str::to_owned);
    refused("unusable", &unusable, &unusable.flash(), &messages);
}

#[test]
fn arguments() {
    let case = Case::new("update_arguments");
    let usage = |arguments: &[&str], headline: &str| {
        let output = case.board.run_without_port(arguments).expect(2);
        let expected = format!("[usage error]: {headline}\n");
        assert!(output.err.starts_with(&expected), "{}", output.err);
    };
    usage(&["d"], "Missing argument `--port <PORT>`");
    usage(
        &[],
        "Missing argument `<DEPLOYMENT_DIR|--restore <BACKUP>>`",
    );
    usage(
        &["d", "--restore", "b"],
        "Unexpected argument `[DEPLOYMENT_DIR]` with `--restore <BACKUP>`",
    );
    usage(
        &["--restore", "b", "--int"],
        "Unexpected argument `--restore <BACKUP>` with `--int`",
    );
    usage(
        &["d", "--dfu", "--other-port"],
        "Unexpected argument `--dfu` with `--other-port`",
    );
    usage(&["d", "--target", "t"], "Missing argument `--dfu`");
    usage(
        &["d", "--other-chip"],
        "Unexpected argument `[DEPLOYMENT_DIR]` with `--other-chip`",
    );
    usage(&["d", "--dfu", "--dfu"], "Duplicate argument `--dfu`");
}

#[test]
fn a_target_without_a_confirmed_address_is_told() {
    let new = |name: &str| {
        Case::with(name, |old, new| {
            old.retarget(F446);
            new.retarget(F446);
        })
    };
    let info = "[update info]: Chip ID not compared, unknown in boot loader\n";
    let case = new("chip_unknown");
    assert_eq!(case.update(&["--int"]).expect(0).err, info);
    // A backup over NFCP has the ID, and the message comes once.
    assert_eq!(case.restore(&[]).expect(0).err, info);
    case.board.press_button();
    assert_eq!(case.restore(&["--dfu"]).expect(0).err, info);

    let case = new("chip_unknown_dfu");
    case.board.press_button();
    assert_eq!(case.update_dfu(&["--int"]).expect(0).err, info);
    let backup = fs::read(&case.backup).unwrap();
    let header = String::from_utf8_lossy(&backup[..400]).into_owned();
    assert!(!header.contains("\nchip-id "), "{header}");
}

#[test]
fn the_chip_id_of_the_boot_loader_is_compared() {
    let case = Case::new("chip_same");
    let output = case.update(&["--int"]).expect(0);
    assert_eq!(output.err, "");

    let case = Case::new("chip_other");
    let dfu = case.board.dfu();
    dfu.configure(|setup| setup.outside[0].1[0] = 0xff);
    let output = case.update(&["--int"]).expect(1);
    let message = format!(
        "[compatibility error]: Chip ID 0D0C0B0A08070605040302FF in boot loader, \
         expected {SERIAL}\n{RESTARTED}"
    );
    assert_eq!(output.err, message);
    assert!(!case.backup.exists());
    case.assert_unchanged();

    let case = Case::new("chip_unreadable");
    let dfu = case.board.dfu();
    dfu.configure(|setup| setup.outside.clear());
    let output = case.update(&["--int"]).expect(1);
    let message = "[boot loader error]: Cannot read chip ID: Address not supported\n";
    assert_eq!(output.err, format!("{message}{RESTARTED}"));
    case.assert_unchanged();
}

#[test]
fn a_backup_from_the_boot_loader_has_the_chip_id() {
    let case = Case::new("chip_backup");
    case.board.press_button();
    let output = case.update_dfu(&["--int"]).expect(0);
    assert_eq!(output.err, ANY_BOARD);
    let backup = fs::read(&case.backup).unwrap();
    let header = String::from_utf8_lossy(&backup[..400]).into_owned();
    assert!(header.contains(&format!("\nchip-id {CHIP}\n")), "{header}");

    // The restore compares it.
    case.board.press_button();
    let dfu = case.board.dfu();
    dfu.configure(|setup| setup.outside[0].1[0] = 0xff);
    let output = case.restore(&["--dfu"]).expect(1);
    let message = format!(
        "[compatibility error]: Chip ID 0D0C0B0A08070605040302FF of device, backup of {SERIAL}, \
         --other-chip accepts it\n"
    );
    assert!(output.err.starts_with(&message), "{}", output.err);
    assert!(case.board.flash() == case.new.flash());
    let output = case.restore(&["--dfu", "--other-chip"]).expect(0);
    assert_eq!(output.err, "");
    assert!(case.board.flash() == case.old.flash());
}
