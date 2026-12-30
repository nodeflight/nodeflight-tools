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

//! Removal of files by `nfdevice rm`.

mod common;

use common::{Device, Output, Project};
use nfcp::Client;
use nfcp::file::VolumeName;
use nfcp::simulator::{Fault, Trigger, Volume};

const REMOVE: (u8, u8) = (2, 7);
const OPEN: (u8, u8) = (2, 2);
const OLD: &str = "/ext/nf/old.nfnet";

/// Device that runs the bench, with the unused file [`OLD`].
fn device(name: &str) -> Device {
    let device = Device::running(&Project::new(name));
    device.simulator().put(OLD, b"# Old\n");
    device
}

#[track_caller]
fn assert_output(output: Output, code: u8, out: &str, err: &str) {
    let (out, err) = (out.to_owned(), err.to_owned());
    assert_eq!(output, Output { code, out, err });
}

/// Checks that a removal is refused before the request, and changes nothing.
#[track_caller]
fn assert_refused(device: &Device, arguments: &[&str], message: &str) {
    let files = device.simulator().files();
    let start = device.simulator().requests().len();
    let output = device.run(&[&["rm"], arguments].concat());
    assert_output(output, 1, "", message);
    assert_eq!(device.simulator().files(), files);
    assert!(!device.operations(start).contains(&REMOVE));
}

#[test]
fn an_unused_file_is_removed() {
    let device = device("rm_unused");
    let count = device.simulator().files().len();
    let output = device.run(&["rm", "/ext/NF/Old.nfnet"]);
    assert_output(output, 0, "/ext/nf/old.nfnet removed, 6 bytes\n", "");
    assert_eq!(device.simulator().file(OLD), None);
    assert_eq!(device.simulator().files().len(), count - 1);
    // A manifest without a used netlist beside it.
    device.simulator().put("/ext/other/main.nfman", b"");
    device.run(&["rm", "/ext/other/main.nfman"]).expect(0);
}

#[test]
fn what_is_no_file_stays() {
    let device = device("rm_no_file");
    device.simulator().put("/ext/log/a.txt", b"");
    device.run(&["rm", "/ext/log/a.txt"]).expect(0);
    for (path, headline) in [
        ("/ext/gone", "Missing file /ext/gone on device"),
        ("/gone/a", "Missing file /gone/a on device"),
        (
            "/EXT/nf/old.nfnet",
            "Missing file /EXT/nf/old.nfnet on device",
        ),
        ("/ext/nf/*.nfnet", "Missing file /ext/nf/*.nfnet on device"),
        (
            "/ext/nf/OLD~1.NFN",
            "Missing file /ext/nf/OLD~1.NFN on device",
        ),
        (
            "/ext/nf/old.nfnet/a",
            "Missing file /ext/nf/old.nfnet/a on device",
        ),
        ("/ext/nf", "Expected file, found directory /ext/nf"),
        ("/ext/log", "Expected file, found directory /ext/log"),
        ("/ext", "Expected file, found directory /ext"),
    ] {
        let message = format!("[remove error]: {headline}\n");
        assert_refused(&device, &[path], &message);
        assert_refused(&device, &[path, "--used"], &message);
    }
    device.run(&["rm", "/"]).expect(2);
    device.run(&["rm", OLD, "/ext/a"]).expect(2);
    assert!(device.simulator().file(OLD).is_some());
}

#[test]
fn a_file_of_the_configuration_needs_the_option() {
    let device = device("rm_used");
    for (path, listed) in [
        ("/ext/nf/main.nfnet", "/ext/nf/main.nfnet"),
        ("/ext/nf/BENCH.NFNET", "/ext/nf/bench.nfnet"),
        ("/ext/nf/main.nfman", "/ext/nf/main.nfman"),
        ("/int/boot.nfnet", "/int/boot.nfnet"),
    ] {
        let message = format!(
            "[remove error]: Configuration of device uses {listed}, not removed without --used\n"
        );
        assert_refused(&device, &[path], &message);
    }
    let size = device
        .simulator()
        .file("/ext/nf/bench.nfnet")
        .unwrap()
        .len();
    let output = device.run(&["rm", "/ext/nf/bench.nfnet", "--used"]);
    let line = format!("/ext/nf/bench.nfnet removed, {size} bytes\n");
    assert_output(output, 0, &line, "");
    assert_eq!(device.simulator().file("/ext/nf/bench.nfnet"), None);

    // The configuration has a file missing now.
    let message = "[compatibility error]: Missing /ext/nf/bench.nfnet, included by \
                   configuration of device\n\
                   [remove error]: Unknown use of /ext/nf/old.nfnet, not removed without --used\n";
    assert_refused(&device, &[OLD], message);
    device.run(&["rm", OLD, "--used"]).expect(0);
}

#[test]
fn an_unknown_use_needs_the_option() {
    let device = device("rm_unknown");
    let unknown = "[remove error]: Unknown use of /ext/nf/old.nfnet, not removed without --used\n";
    let storage_error = Trigger::on(OPEN.0, OPEN.1).after(1);
    device.simulator().inject(Fault::Fail(11), storage_error);
    let message = format!("[device error]: FILE OPEN: Storage error\n{unknown}");
    assert_refused(&device, &[OLD], &message);

    device
        .simulator()
        .put("/ext/nf/vars.nfnet", b"wrong line\n");
    let output = device.run(&["rm", OLD]).expect(1);
    assert!(
        output.err.starts_with("/ext/nf/vars.nfnet:1:"),
        "{}",
        output.err
    );
    assert!(output.err.ends_with(unknown), "{}", output.err);
    device.run(&["rm", OLD, "--used"]).expect(0);
}

#[test]
fn the_device_refuses() {
    let device = device("rm_refused");
    let output = device.run(&["rm", "/int/modules/build.id"]);
    let read_only = "[device error]: FILE REMOVE: Read-only volume or file\n";
    assert_output(output, 1, "", read_only);

    // As for a file that a recorder writes.
    let in_use = Trigger::on(REMOVE.0, REMOVE.1);
    device.simulator().inject(Fault::Fail(6), in_use);
    let output = device.run(&["rm", OLD]);
    assert_output(output, 1, "", "[device error]: FILE REMOVE: In use\n");

    let simulator = device.simulator();
    let volume = Volume::writable("ext").with_usb_disk();
    simulator.replace_volume(volume.with_file("nf/old.nfnet", b""));
    let mut client = Client::new(simulator.transport(), simulator.clock());
    let mut session = client.open().unwrap();
    session.export(&VolumeName::new("ext").unwrap()).unwrap();
    session.close().unwrap();
    let output = device.run(&["rm", OLD]);
    assert_output(output, 1, "", "[device error]: FILE LIST: In use\n");
    simulator.eject("ext");
    assert!(simulator.file(OLD).is_some());
}

#[test]
fn a_lost_reply_is_no_missing_file() {
    let project = Project::new("rm_lost_reply");
    let catalog = project.root.join("catalog");
    // The device executes the repeated request.
    let device = Device::with_port(&catalog, nfcp::simulator::Port::UsbCdc, false);
    device.hold(&project.built());
    device.simulator().put(OLD, b"");
    let lost = Trigger::on(REMOVE.0, REMOVE.1);
    device.simulator().inject(Fault::LoseReply, lost);
    let output = device.run(&["rm", OLD]);
    assert_output(output, 0, "/ext/nf/old.nfnet removed, 0 bytes\n", "");
    assert_eq!(device.simulator().file(OLD), None);
}

#[test]
fn a_silent_device_is_no_unknown_use() {
    let device = device("rm_silent");
    let silent = Trigger::on(OPEN.0, OPEN.1).times(100);
    device.simulator().inject(Fault::LoseRequest, silent);
    let output = device.run(&["rm", OLD]);
    assert_output(output, 2, "", "[timeout error]: No reply to FILE OPEN\n");
    assert!(device.simulator().file(OLD).is_some());
}
