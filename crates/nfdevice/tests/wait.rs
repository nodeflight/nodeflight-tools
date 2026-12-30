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

//! Wait for a port by `--wait`.

mod common;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::board::{Board, Build, directories};
use common::host::usb;
use common::{Device, Output, Project};
use nf_device::connect::PortInfo;
use nfcp::Clock;
use nfcp::simulator::SimulatedClock;
use nfdevice::{ConnectError, Connector};

/// Computer whose port is not there at first, and then refuses access for a moment.
struct Late<'a, C> {
    inner: &'a C,
    appears: Duration,
    opens: Duration,
    /// Times of the attempts.
    attempts: RefCell<Vec<Duration>>,
    /// Number of lists of the ports without this one.
    empty_lists: Cell<u32>,
}

impl<'a, C: Connector<Clock = SimulatedClock>> Late<'a, C> {
    fn new(inner: &'a C, appears: u64, opens: u64) -> Self {
        let now = inner.clock().now();
        Self {
            inner,
            appears: now + Duration::from_millis(appears),
            opens: now + Duration::from_millis(opens),
            attempts: RefCell::default(),
            empty_lists: Cell::default(),
        }
    }

    fn now(&self) -> Duration {
        self.inner.clock().now()
    }

    fn run(&self, port: &str, arguments: &[&str]) -> Output {
        Device::run_with(self, port, arguments)
    }
}

impl<C: Connector<Clock = SimulatedClock>> Connector for Late<'_, C> {
    type Transport = C::Transport;
    type Clock = SimulatedClock;
    type Bus = C::Bus;

    fn open(&self, port: &Path) -> Result<C::Transport, ConnectError> {
        self.attempts.borrow_mut().push(self.now());
        let reason = match self.now() {
            now if now < self.appears => "No such file",
            now if now < self.opens => "Permission denied",
            _ => return self.inner.open(port),
        };
        let port = port.display();
        Err(ConnectError::new(format!("Cannot open {port}, {reason}")))
    }

    fn ports(&self) -> Result<Vec<PortInfo>, ConnectError> {
        if self.now() < self.appears {
            self.empty_lists.set(self.empty_lists.get() + 1);
            return Ok(Vec::new());
        }
        Ok(vec![usb("sim", "77", None)])
    }

    fn clock(&self) -> SimulatedClock {
        self.inner.clock()
    }

    fn bus(&self) -> C::Bus {
        self.inner.bus()
    }

    fn usb_serial(&self, port: &Path) -> Option<String> {
        self.inner.usb_serial(port)
    }

    fn ports_of(&self, serial: &str) -> Vec<PathBuf> {
        self.inner.ports_of(serial)
    }
}

const REFUSED: &str = "[port error]: Cannot open sim, Permission denied\n";

#[test]
fn a_command_waits_for_its_port() {
    let device = Device::running(&Project::new("wait_port"));
    for arguments in [
        &["--wait", "5", "vars", "get", "gen_amp"][..],
        &["vars", "get", "gen_amp", "--wait", "5"],
    ] {
        let late = Late::new(&device, 800, 1050);
        let start = late.now();
        let output = late.run("sim", arguments).expect(0);
        assert_eq!((&*output.out, &*output.err), ("1\n", ""));
        let attempts = late.attempts.borrow();
        let opened = attempts.iter().find(|at| **at >= late.opens).unwrap();
        assert_eq!(*opened - start, Duration::from_millis(1100));
        // The port is known by its serial number from the start.
        assert_eq!(late.empty_lists.get(), 0);
    }
}

#[test]
fn the_error_after_the_time_is_the_present_one() {
    let device = Device::running(&Project::new("wait_over"));
    for (seconds, message) in [
        ("0", "[port error]: Cannot open sim, No such file\n"),
        ("0.25", "[port error]: Cannot open sim, No such file\n"),
        ("1.55", REFUSED),
    ] {
        let late = Late::new(&device, 1000, 2000);
        let start = late.now();
        let output = late.run("sim", &["--wait", seconds, "info"]).expect(2);
        assert_eq!((&*output.out, &*output.err), ("", message));
        let limit = Duration::from_secs_f64(seconds.parse().unwrap());
        assert_eq!(late.now() - start, limit);
        assert_eq!(late.attempts.borrow().last(), Some(&late.now()));
    }
}

#[test]
fn without_the_option_nothing_is_tried_again() {
    let device = Device::running(&Project::new("wait_without"));
    let late = Late::new(&device, 0, 1000);
    let output = late.run("sim", &["info"]).expect(2);
    assert_eq!(output.err, REFUSED);
    assert_eq!(late.attempts.borrow().len(), 1);
}

#[test]
fn an_invalid_time() {
    let device = Device::running(&Project::new("wait_invalid"));
    let output = device.run(&["--wait", "x", "info"]).expect(2);
    let expected = "[usage error]: Invalid value `x` of `--wait <SECONDS>`, expected number of \
                    seconds\n";
    assert!(output.err.starts_with(expected), "{}", output.err);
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
fn update_waits_for_the_port() {
    let (board, deployment) = board("wait_update");
    let arguments = ["update", &deployment, "--no-backup", "--other-port"];
    let late = Late::new(&board, 500, 1000);
    late.run("usb0", &arguments).expect(2);
    let output = late
        .run("usb0", &[&arguments[..], &["--wait", "3"]].concat())
        .expect(0);
    assert!(output.out.contains("flash: verified\n"), "{}", output.out);
}

#[test]
fn update_from_the_boot_loader_does_not_wait_before() {
    let (board, deployment) = board("wait_update_dfu");
    board.press_button();
    let arguments = ["--wait", "3", &deployment, "--no-backup", "--dfu"];
    let output = board.run_without_port(&arguments).expect(2);
    let expected =
        "[usage error]: Unexpected argument `--wait <SECONDS>` without `--port <PORT>`\n";
    assert_eq!(output.err, expected);
    let start = board.nfcp().clock().now();
    let late = Late::new(&board, 0, 0);
    let arguments = [&["update"], &arguments[..]].concat();
    let output = late.run("usb0", &arguments).expect(0);
    assert!(output.out.contains("\nupdated: "), "{}", output.out);
    let first = late.attempts.borrow()[0];
    assert!(first > start, "port opens after the update only");
}
