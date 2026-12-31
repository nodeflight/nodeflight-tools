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

//! Simulated device at a port, whose time passes only when a test lets it.

// Every test binary compiles the module and uses a part of it.
#![allow(dead_code)]

// The module of the device has its own copy of the fixtures of the editor.
#[allow(clippy::duplicate_mod)]
#[path = "../../../nfdevice/tests/common/mod.rs"]
pub mod common;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use nf_device::connect::{ConnectError, Connector, PortInfo, PortKind, UsbDevice};
use nfcp::simulator::{MonitorSetup, Signal, SignalOutput, SimulatedClock};
use nfcp::state::{Spans, Timing};
use nfcp::{Clock, Transport};
use nfgui::Start;

use super::support::{Editor, PROJECT, Place};
pub use common::{Device, Project};

/// Path of the port of the device.
pub const PORT: &str = "sim";
/// Real time after which a condition counts as missed.
const PATIENCE: Duration = Duration::from_secs(20);

struct State {
    device: Device,
    ports: Mutex<Vec<PortInfo>>,
    /// Path at which the device answers. Every other USB port of the list is silent.
    path: Mutex<PathBuf>,
    /// Paths that were opened.
    opened: Mutex<Vec<PathBuf>>,
    /// Time of the simulation that the thread can use; `None` lets it run on.
    limit: Mutex<Option<Duration>>,
    /// The device answers nothing.
    is_silent: Mutex<bool>,
    open_ports: AtomicUsize,
    /// Class and operation of the request after which the thread waits.
    held: Mutex<Option<(u8, u8)>>,
}

/// Computer with a simulated device. Clones refer to the same one.
#[derive(Clone)]
pub struct Bench(Arc<State>);

/// Returns a port of a USB device, whose interface is not known.
pub fn usb(path: &str, product: &str, serial: &str) -> PortInfo {
    usb_port(path, product, serial, None)
}

pub fn usb_port(path: &str, product: &str, serial: &str, interface: Option<u8>) -> PortInfo {
    PortInfo {
        path: path.into(),
        kind: PortKind::Usb(UsbDevice {
            vendor_id: 0x0483,
            product_id: 0x374b,
            manufacturer: Some("Maker".to_owned()),
            product: Some(product.to_owned()),
            serial: Some(serial.to_owned()),
            interface,
        }),
    }
}

/// Returns a port without a description.
pub fn uart(path: &str) -> PortInfo {
    PortInfo {
        path: path.into(),
        kind: PortKind::Other,
    }
}

impl Bench {
    pub fn new(device: Device) -> Self {
        device.simulator().configure(|setup| {
            // A reply needs no time of the simulation.
            setup.latency = Duration::ZERO;
            setup.chip_id = vec![0xa1, 0xb2];
        });
        Self(Arc::new(State {
            limit: Mutex::new(Some(device.simulator().clock().now())),
            device,
            ports: Mutex::new(vec![uart("ttyS0"), usb(PORT, "Probe", "77")]),
            path: Mutex::new(PORT.into()),
            opened: Mutex::default(),
            is_silent: Mutex::default(),
            open_ports: AtomicUsize::default(),
            held: Mutex::default(),
        }))
    }

    /// Returns a bench whose device runs the project of a place as it is on the disk. `name`
    /// is the one of the test.
    pub fn running(name: &str, place: &Place) -> Self {
        Self::new(Device::running(&project(name, place)))
    }

    pub fn device(&self) -> &Device {
        &self.0.device
    }

    /// Restarts the device with a monitor per number of channels and with values of module
    /// outputs. Its schedules run.
    pub fn monitor(&self, channels: &[u8], signals: &[(&str, SignalOutput)]) {
        let monitors = channels.iter().map(|channels| MonitorSetup {
            name: format!("mon{channels}"),
            channels: *channels,
            buffer: 4096,
        });
        let signals = signals.iter().map(|(source, output)| Signal {
            source: (*source).to_owned(),
            output: *output,
        });
        self.device().simulator().configure(|setup| {
            setup.monitors = monitors.collect();
            setup.signals = signals.collect();
        });
        self.device().restart();
        self.run_schedules();
        // The load ends some time after the restart.
        let simulator = self.device().simulator();
        simulator.advance(Duration::from_secs(1));
        self.pass(Duration::ZERO);
    }

    /// Lets the schedules of the configuration run, which a restart ends.
    pub fn run_schedules(&self) {
        let spans = |last| Spans { last, max: last };
        self.device().simulator().configure(|setup| {
            for schedule in &mut setup.schedules {
                schedule.timing = Timing::Running {
                    runs: 2,
                    period: spans(Duration::from_millis(2)),
                    execution: spans(Duration::from_micros(20)),
                };
            }
        });
    }

    pub fn set_ports(&self, ports: Vec<PortInfo>) {
        *self.0.ports.lock().unwrap() = ports;
    }

    /// Puts the device at a path. A connection that is open keeps the wire of the old one.
    pub fn move_to(&self, path: &str) {
        *self.0.path.lock().unwrap() = path.into();
    }

    /// Returns the number of connections that are open.
    pub fn open_ports(&self) -> usize {
        self.0.open_ports.load(Ordering::Relaxed)
    }

    /// Returns the paths of the ports that were opened, in this order.
    pub fn opened(&self) -> Vec<PathBuf> {
        self.0.opened.lock().unwrap().clone()
    }

    pub fn silence(&self, is_silent: bool) {
        *self.0.is_silent.lock().unwrap() = is_silent;
    }

    /// Holds the thread with the port after the next request of a class and an operation, whose
    /// answer it has not read.
    pub fn hold(&self, class: u8, operation: u8) {
        *self.0.held.lock().unwrap() = Some((class, operation));
    }

    pub fn release(&self) {
        *self.0.held.lock().unwrap() = None;
    }

    fn wait_after(&self, start: usize) {
        let sent = self.device().operations(start);
        let is_held = || {
            let held = *self.0.held.lock().unwrap();
            held.is_some_and(|held| sent.contains(&held))
        };
        while is_held() {
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// Lets some time of the simulation pass.
    pub fn pass(&self, duration: Duration) {
        let now = self.0.device.simulator().clock().now();
        *self.0.limit.lock().unwrap() = Some(now + duration);
    }

    /// Lets the time of the simulation pass as fast as the thread waits.
    pub fn run_on(&self) {
        *self.0.limit.lock().unwrap() = None;
    }

    /// Returns the part of a wait that can pass now.
    fn granted(&self, wanted: Duration) -> Duration {
        match *self.0.limit.lock().unwrap() {
            None => wanted,
            Some(limit) => {
                let now = self.0.device.simulator().clock().now();
                limit.saturating_sub(now).min(wanted)
            }
        }
    }

    pub fn open(&self, place: &Place) -> Editor {
        self.start(place, Some(Start::of(place.path(PROJECT))))
    }

    pub fn start(&self, place: &Place, start: Option<Start>) -> Editor {
        Place::start_with(place.state.path(), start, Arc::new(self.clone()))
    }

    /// Opens the editor with the project of a place, and connects the device.
    pub fn connected(&self, place: &Place) -> Editor {
        let mut editor = self.open(place);
        self.connect(&mut editor);
        editor
    }

    pub fn connect(&self, editor: &mut Editor) {
        ask(editor);
        let port = editor.harness.query_all_by_role(Role::RadioButton);
        let port = port.filter_map(|node| node.accesskit_node().label());
        let port = { port }.find(|port| port.starts_with(PORT));
        editor.press_radio(&port.expect("port is in the list"));
        editor.steps(2);
        editor.press("Connect");
        editor.until(|editor| editor.has("Target"));
        editor.settle();
    }

    /// Lets the time of a reading pass, until the window shows what is asked for.
    #[track_caller]
    pub fn pass_until(&self, editor: &mut Editor, is_shown: impl Fn(&Editor) -> bool) {
        let is_in_time = self.try_pass(editor, is_shown);
        assert!(is_in_time, "not in the window:\n{}", self.report(editor));
    }

    /// Clicks a button of the panel Device, and waits for a text or a button.
    ///
    /// The comparison with the project has lines above the buttons of the params. A click just
    /// before a change of their number misses its button, see [`Bench::pass_comparison`].
    #[track_caller]
    pub fn act(&self, editor: &mut Editor, button: &str, next: &str) {
        editor.reveal(button);
        editor.press(button);
        let is_in_time = self.try_pass(editor, |editor| editor.has(next) || editor.has_part(next));
        assert!(
            is_in_time,
            "after a click on {button}, {next} is not in the window:\n{}",
            self.report(editor)
        );
    }

    /// Lets the window read what the comparison with the project needs.
    #[track_caller]
    pub fn pass_comparison(&self, editor: &mut Editor) {
        self.pass_until(editor, |editor| {
            editor.has("Device has the values of the project")
        });
    }

    /// Lets the time of a reading pass. Returns whether the condition holds in time.
    fn try_pass(&self, editor: &mut Editor, is_shown: impl Fn(&Editor) -> bool) -> bool {
        let end = Instant::now() + PATIENCE;
        while !is_shown(editor) {
            if Instant::now() >= end {
                return false;
            }
            self.pass(Duration::from_millis(200));
            thread::sleep(Duration::from_millis(1));
            editor.steps(1);
        }
        true
    }

    /// Returns what the window shows, and what the thread with the port has done last.
    fn report(&self, editor: &Editor) -> String {
        let operations = self.device().operations(0);
        let last = &operations[operations.len().saturating_sub(8)..];
        format!(
            "{}\nopen ports: {}, requests to the device: {}, the last ones by class and \
             operation: {last:?}",
            editor.report(),
            self.open_ports(),
            operations.len()
        )
    }
}

/// Builds the project of a place in a directory of its own.
pub fn project(name: &str, place: &Place) -> Project {
    let files = super::support::common::projects::project("bench-lib");
    let files = files
        .into_keys()
        .map(|path| {
            let bytes = std::fs::read(place.path(&path)).expect("file is readable");
            (path, bytes)
        })
        .collect();
    Project::of(name, PROJECT, &files)
}

/// Opens the dialog for the port, and waits for the list.
pub fn ask(editor: &mut Editor) {
    editor.open_device_menu();
    editor.press("Connect device");
    editor.until(|editor| editor.has("List again") && !editor.has("Listing the ports"));
}

impl Editor {
    /// Returns the texts of the window, one per line.
    pub fn texts(&self) -> String {
        let labels = self.harness.query_all_by_role(Role::Label);
        let texts = labels.filter_map(|node| {
            let node = node.accesskit_node();
            node.value().or_else(|| node.label())
        });
        texts.collect::<Vec<_>>().join("\n")
    }

    /// Returns the texts of the window and the names of its buttons, one per line.
    pub fn report(&self) -> String {
        let buttons = self.harness.query_all_by_role(Role::Button);
        let names = buttons.filter_map(|node| node.accesskit_node().label());
        let names: Vec<_> = names.collect();
        format!("{}\nbuttons:\n{}", self.texts(), names.join("\n"))
    }

    /// Waits for another thread until the window shows something.
    #[track_caller]
    pub fn until(&mut self, is_shown: impl Fn(&Self) -> bool) {
        let end = Instant::now() + PATIENCE;
        loop {
            self.steps(2);
            if is_shown(self) {
                return;
            }
            assert!(
                Instant::now() < end,
                "not in the window:\n{}",
                self.report()
            );
            thread::sleep(Duration::from_millis(1));
        }
    }
}

/// Port of a [`Bench`].
pub struct Wire {
    inner: common::Wire,
    bench: Bench,
    /// The port has something else than the device behind it.
    is_silent: bool,
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.bench.0.open_ports.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Transport for Wire {
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let granted = self.bench.granted(timeout);
        let count = self.inner.read(buffer, granted)?;
        if count == 0 && granted.is_zero() {
            thread::sleep(Duration::from_millis(1));
        }
        Ok(count)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.is_silent || *self.bench.0.is_silent.lock().unwrap() {
            return Ok(());
        }
        // The list of the requests is copied, which is too slow for each part of a large file.
        if self.bench.0.held.lock().unwrap().is_none() {
            return self.inner.write(bytes);
        }
        let start = self.bench.device().simulator().requests().len();
        self.inner.write(bytes)?;
        self.bench.wait_after(start);
        Ok(())
    }

    fn reopen(&mut self) -> io::Result<()> {
        self.inner.reopen()
    }
}

pub struct BenchClock {
    inner: SimulatedClock,
    bench: Bench,
}

impl Clock for BenchClock {
    fn now(&self) -> Duration {
        self.inner.now()
    }

    fn sleep(&self, duration: Duration) {
        let granted = self.bench.granted(duration);
        if granted.is_zero() {
            thread::sleep(Duration::from_millis(1));
        } else {
            self.inner.sleep(granted);
        }
    }
}

impl Connector for Bench {
    type Transport = Wire;
    type Clock = BenchClock;
    type Bus = common::EmptyBus;

    fn open(&self, port: &Path) -> Result<Wire, ConnectError> {
        self.0.opened.lock().unwrap().push(port.to_owned());
        let is_device = *self.0.path.lock().unwrap() == port;
        if !is_device && self.usb_serial(port).is_none() {
            let error = format!("Missing port {}", port.display());
            return Err(ConnectError::new(error));
        }
        let inner = self.0.device.open(Path::new(PORT))?;
        self.0.open_ports.fetch_add(1, Ordering::Relaxed);
        Ok(Wire {
            inner,
            bench: self.clone(),
            is_silent: !is_device,
        })
    }

    fn ports(&self) -> Result<Vec<PortInfo>, ConnectError> {
        Ok(self.0.ports.lock().unwrap().clone())
    }

    fn clock(&self) -> BenchClock {
        BenchClock {
            inner: self.0.device.clock(),
            bench: self.clone(),
        }
    }

    fn bus(&self) -> common::EmptyBus {
        common::EmptyBus
    }

    fn usb_serial(&self, port: &Path) -> Option<String> {
        let ports = self.0.ports.lock().unwrap();
        let port = ports.iter().find(|own| own.path == port)?;
        port.usb_serial().map(str::to_owned)
    }

    fn ports_of(&self, serial: &str) -> Vec<PathBuf> {
        let ports = self.0.ports.lock().unwrap();
        let ports = ports.iter().filter(|own| own.usb_serial() == Some(serial));
        ports.map(|own| own.path.clone()).collect()
    }
}
