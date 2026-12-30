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

//! Commands of `nfdevice` for a device that has another port after its restart.

mod common;

use std::path::Path;

use common::board::{Board, Build, directories};
use common::host::{Host, Ports, uart, usb};
use common::{Device, Project};
use nfcp::simulator::{Fault, Trigger};

const OLD: &str = "/dev/ttyACM0";
const NEW: &str = "/dev/ttyACM1";
const LINK: &str = "/dev/serial/by-id/board-if00";
const CHIP: [u8; 2] = [0xa1, 0xb2];
const OTHER_CHIP: &str = "[device error]: Expected chip ID B2A1, found D4C3\n";
/// Class and operation of `FILE RENAME`.
const RENAME: (u8, u8) = (2, 6);

fn own(path: &str) -> Ports {
    Ports::new(usb(path, "77", Some(0)))
}

/// Returns the ports with the device at another path, and another device at its old one.
fn moved() -> Ports {
    own(NEW).with(usb(OLD, "78", Some(0)))
}

/// Device that runs a build, and a changed build to deploy.
struct Case {
    device: Device,
    project: Project,
}

impl Case {
    fn new(name: &str) -> Self {
        let project = Project::new(name);
        let device = Device::running(&project);
        device
            .simulator()
            .configure(|setup| setup.chip_id = CHIP.to_vec());
        project.edit("variables.nfvars", "lp_gain 10.0", "lp_gain 20.0");
        project.build();
        Self { device, project }
    }

    fn host(&self, before: Ports, after: Ports) -> Host {
        Host::new(&self.device, before, after)
    }

    /// Lets the device restart by itself in place of a request.
    fn restart_at(&self, trigger: Trigger) {
        self.device
            .simulator()
            .inject(Fault::RestartBefore, trigger);
    }
}

#[test]
fn reset_finds_the_device_at_another_path() {
    let case = Case::new("ports_reset");
    let host = case.host(own(OLD), moved());
    let output = host.run(OLD, &["reset"]).expect(0);
    assert_eq!((&*output.out, &*output.err), ("load: complete\n", ""));
    assert_eq!(host.opened(), [OLD, NEW]);
}

#[test]
fn a_link_stays_the_path_while_it_leads_to_the_device() {
    let case = Case::new("ports_link");
    let host = case.host(own(OLD).link(LINK, OLD), moved().link(LINK, NEW));
    host.run(LINK, &["reset"]).expect(0);
    assert_eq!(host.opened(), [LINK]);

    for after in [moved(), moved().link(LINK, OLD)] {
        let host = case.host(own(OLD).link(LINK, OLD), after);
        host.run(LINK, &["reset"]).expect(0);
        assert_eq!(host.opened(), [LINK, NEW]);
    }
}

#[test]
fn a_port_without_a_serial_number_stays_at_its_path() {
    let case = Case::new("ports_uart");
    let before = || Ports::new(uart(OLD));
    let host = case.host(before(), before().with(usb(NEW, "78", None)));
    host.run(OLD, &["reset"]).expect(0);
    assert_eq!(host.opened(), [OLD]);

    // Nothing tells that the device is the one at the new path.
    let after = Ports::new(uart(NEW)).with(usb(OLD, "78", None));
    let host = case.host(before(), after);
    let output = host.run(OLD, &["reset"]).expect(2);
    assert_eq!(
        output.err,
        "[timeout error]: Device not back after restart\n"
    );
    assert_eq!(host.opened(), [OLD]);
}

/// Without the numbers of the interfaces, the port with the log is tried as well.
#[test]
fn a_port_without_an_answer_gives_way_to_the_next_one() {
    let case = Case::new("ports_siblings");
    let port = |path| usb(path, "77", None);
    let before = Ports::new(port(OLD)).with(port(NEW));
    let after = Ports::new(port(NEW)).with(port(OLD));
    let host = case.host(before, after);
    host.run(OLD, &["reset"]).expect(0);
    assert_eq!(host.opened(), [OLD, NEW]);
}

#[test]
fn reset_refuses_another_chip() {
    let case = Case::new("ports_reset_chip");
    let host = case.host(own(OLD), moved()).with_other_chip(&[0xc3, 0xd4]);
    let output = host.run(OLD, &["reset"]).expect(1);
    assert_eq!((&*output.out, &*output.err), ("", OTHER_CHIP));
}

#[test]
fn deploy_finds_the_device_at_another_path() {
    for (name, port, before, after, opened) in [
        ("path", OLD, own(OLD), moved(), vec![OLD, NEW]),
        (
            "link",
            LINK,
            own(OLD).link(LINK, OLD),
            moved().link(LINK, NEW),
            vec![LINK],
        ),
        (
            "uart",
            OLD,
            Ports::new(uart(OLD)),
            Ports::new(uart(OLD)),
            vec![OLD],
        ),
    ] {
        let case = Case::new(&format!("ports_deploy_{name}"));
        let host = case.host(before, after);
        let output = host.run(port, &["deploy", &case.project.out()]).expect(0);
        assert!(output.out.ends_with("deployed: bench\n"), "{}", output.out);
        assert_eq!(host.opened(), opened);
        assert!(case.device.holds(&case.project.built()));
    }
}

#[test]
fn a_failed_deploy_asks_the_device_at_its_other_path() {
    let case = Case::new("ports_deploy_failed");
    let host = case.host(own(OLD), moved());
    case.restart_at(Trigger::on(RENAME.0, RENAME.1).times(1));
    let output = host.run(OLD, &["deploy", &case.project.out()]);
    assert_ne!(output.code, 0);
    let known = "device: restarted since start of deployment\n";
    assert!(output.err.contains(known), "{}", output.err);
    assert_eq!(host.opened(), [OLD, NEW]);
}

#[test]
fn a_failed_deploy_changes_no_other_chip() {
    let case = Case::new("ports_deploy_chip");
    let host = case.host(own(OLD), moved()).with_other_chip(&[0xc3, 0xd4]);
    case.restart_at(Trigger::on(RENAME.0, RENAME.1).times(1));
    let output = host.run(OLD, &["deploy", &case.project.out()]);
    assert_ne!(output.code, 0);
    let expected = format!("{OTHER_CHIP}device: out of reach");
    assert!(output.err.contains(&expected), "{}", output.err);
    // The temporary files would have been removed.
    let card = case.device.card();
    assert!(card.iter().any(|(path, _)| path.ends_with(".tmp")));
}

#[test]
fn log_goes_on_at_another_path() {
    for (name, port, before, after, opened) in [
        ("path", OLD, own(OLD), moved(), vec![OLD, NEW]),
        (
            "link",
            LINK,
            own(OLD).link(LINK, OLD),
            moved().link(LINK, NEW),
            vec![LINK],
        ),
        (
            "uart",
            OLD,
            Ports::new(uart(OLD)),
            Ports::new(uart(OLD)),
            vec![OLD],
        ),
    ] {
        let case = Case::new(&format!("ports_log_{name}"));
        let host = case.host(before, after);
        case.restart_at(Trigger::any().after(8));
        let output = host.run(port, &["log", "--for", "10"]).expect(0);
        let missed = "[session warning]: Session opened anew, log lines missed\n";
        assert!(output.err.ends_with(missed), "{}", output.err);
        assert_eq!(host.opened(), opened);
    }
}

#[test]
fn log_shows_no_other_chip() {
    let case = Case::new("ports_log_chip");
    let host = case.host(own(OLD), moved()).with_other_chip(&[0xc3, 0xd4]);
    case.restart_at(Trigger::any().after(8));
    let output = host.run(OLD, &["log", "--for", "10"]).expect(1);
    assert!(output.err.ends_with(OTHER_CHIP), "{}", output.err);
}

/// Returns a board with the build `a`, and the directory of the build `b`.
fn board(name: &str) -> (Board, String) {
    let (old, new) = (Build::new(b'a'), Build::new(b'b'));
    let [deployment] = directories(name, ["deployment"]);
    let board = Board::new(&old);
    board.know(&new);
    (board, new.write(Path::new(&deployment)))
}

#[test]
fn update_opens_no_port_of_another_device() {
    let (board, deployment) = board("ports_update");
    let conditions = board.conditions();
    conditions.next_port.replace(Some("usb1".to_owned()));
    conditions.strangers.replace(vec![usb("usb0", "78", None)]);
    let output = board.run(&[&deployment, "--no-backup"]).expect(0);
    let end = "port: usb1\nload: complete\n";
    assert!(output.out.contains(end), "{}", output.out);
}

#[test]
fn update_keeps_a_link() {
    let (board, deployment) = board("ports_update_link");
    let conditions = board.conditions();
    conditions.link.replace(Some(LINK.to_owned()));
    conditions.next_port.replace(Some("usb1".to_owned()));
    let output = board.run_at(LINK, &[&deployment, "--no-backup"]).expect(0);
    let end = "flash: verified\nload: complete\n";
    assert!(output.out.contains(end), "{}", output.out);
}

#[test]
fn update_without_a_serial_number_stays_at_the_path() {
    let (board, deployment) = board("ports_update_uart");
    board.conditions().serial.take();
    let arguments = [&*deployment, "--no-backup", "--other-port"];
    board.run(&arguments).expect(0);
}

#[test]
fn update_asks_the_firmware_that_ignored_the_request_at_its_other_path() {
    let (board, deployment) = board("ports_update_ignored");
    let conditions = board.conditions();
    conditions.absent.set(true);
    conditions.port_at_request.replace(Some("usb1".to_owned()));
    conditions.strangers.replace(vec![usb("usb0", "78", None)]);
    let request = Trigger::on(0, 5);
    board.nfcp().inject(Fault::RestartBefore, request);
    let output = board.run(&[&deployment, "--no-backup"]).expect(1);
    let expected = "[boot loader error]: Request without effect, firmware still runs\n";
    assert!(output.err.contains(expected), "{}", output.err);
}
