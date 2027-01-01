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

//! Simulated device for tests, with volumes in memory, simulated time and
//! injected faults.
//!
//! [`Simulator::transport`] and [`Simulator::clock`] connect a client. Time
//! passes only while the client waits or sleeps, and by
//! [`Simulator::advance`]. The simulator encodes and decodes packets by code of
//! its own, so that a mistake of the client does not cancel itself.

mod device;
mod faults;
mod files;
mod link;
mod monitor;
mod wire;

use std::io;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

pub use faults::{Fault, Trigger};
pub use files::Volume;
pub use monitor::{MonitorSetup, Run, Signal, SignalOutput};

use crate::cap::{Module, Peripheral, Resource};
use crate::clock::Clock;
use crate::identity::{BuildId, Commit, Digest, FirmwareVersion};
use crate::param::{Parameter, Setting, Value};
use crate::state::{LoadStatus, Schedule};
use crate::transport::Transport;
use link::Link;

/// Kind of the port that connects the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Port {
    /// Stays during a restart, while the device receives nothing.
    Uart,
    /// Disappears during a restart. The transport fails until it is opened
    /// again.
    UsbCdc,
}

/// Properties of a simulated device.
#[derive(Debug, Clone)]
pub struct Setup {
    pub port: Port,
    /// Maximum packet size, 128 or more.
    pub max_packet: u16,
    /// Protocol version in the session information.
    pub protocol_version: u8,
    /// Time from a request to its reply.
    pub latency: Duration,
    /// Repeats the last reply to a repeated request (section 5.7 of the
    /// specification). A device without it executes the request again.
    pub stored_reply: bool,
    /// Has a way into the boot loader of the chip.
    pub has_boot_loader: bool,
    /// Time from a restart until the device receives requests.
    pub boot_time: Duration,
    /// Time of the load of the configuration after a restart.
    pub load_time: Duration,
    /// End of the load; not [`LoadStatus::Loading`].
    pub load: LoadStatus,
    /// Stages that started before the end of the load. None has started during it.
    pub stages: u16,
    pub version: FirmwareVersion,
    pub build_id: BuildId,
    pub commit: Option<Commit>,
    pub config_digest: Digest,
    /// Reports the parameter digest in the identity block.
    pub reports_param_digest: bool,
    pub cpu_mhz: u16,
    pub target: String,
    pub resources: Vec<Resource>,
    pub peripherals: Vec<Peripheral>,
    pub modules: Vec<Module>,
    /// Schedules with a fixed timing. To a monitor, a [`Timing::Running`] runs
    /// at the multiples of its last period, and any other never.
    ///
    /// [`Timing::Running`]: crate::state::Timing::Running
    pub schedules: Vec<Schedule>,
    /// Period of every schedule in the reply to the `OPEN` of a monitor. Without it, the
    /// last measured one, as from a schedule without jitter.
    pub nominal_period: Option<Duration>,
    pub chip_id: Vec<u8>,
    pub heap_size: u32,
    pub heap_used: u32,
    /// Reports the cause of the last start. The first firmware versions do not.
    pub reports_reset_cause: bool,
    /// Parameters with their values after a restart.
    pub parameters: Vec<Parameter>,
    pub volumes: Vec<Volume>,
    pub monitors: Vec<MonitorSetup>,
    /// Module outputs that a monitor can stream, besides the parameters.
    pub signals: Vec<Signal>,
}

/// A device with a UART, 128-byte packets, a loaded configuration without
/// parameters and monitors, an empty volume `ext`, and `/int/boot.nfnet`.
impl Default for Setup {
    fn default() -> Self {
        let boot =
            b"per ser_usb usb_vcp\nvar nfcp_lock bool false\nmod - nfcp ser_usb @nfcp_lock\n";
        Self {
            port: Port::Uart,
            max_packet: 128,
            protocol_version: 1,
            latency: Duration::from_millis(1),
            stored_reply: true,
            has_boot_loader: true,
            boot_time: Duration::from_millis(300),
            load_time: Duration::from_millis(500),
            load: LoadStatus::Complete,
            stages: 1,
            version: FirmwareVersion { major: 0, minor: 1 },
            build_id: BuildId::default(),
            commit: None,
            config_digest: Digest([0xcd; 32]),
            reports_param_digest: true,
            cpu_mhz: 216,
            target: "nodeflight-simulator".to_owned(),
            resources: Vec::new(),
            peripherals: Vec::new(),
            modules: Vec::new(),
            schedules: Vec::new(),
            nominal_period: None,
            chip_id: Vec::new(),
            heap_size: 65536,
            heap_used: 1024,
            reports_reset_cause: true,
            parameters: Vec::new(),
            volumes: vec![
                Volume::read_only("int").with_file("boot.nfnet", boot),
                Volume::writable("ext"),
            ],
            monitors: Vec::new(),
            signals: Vec::new(),
        }
    }
}

/// Request that the device received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub at: Duration,
    /// Header and payload.
    pub packet: Vec<u8>,
    /// False for a request that got the stored reply or an injected failure.
    pub executed: bool,
}

/// Simulated device. Clones refer to the same device.
#[derive(Debug, Clone)]
pub struct Simulator {
    link: Arc<Mutex<Link>>,
}

impl Simulator {
    /// Starts a device whose configuration is loaded.
    pub fn new(setup: Setup) -> Self {
        Self {
            link: Arc::new(Mutex::new(Link::new(setup))),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Link> {
        // A panic of a test thread does not invalidate the state.
        self.link
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Returns an open transport to the device.
    pub fn transport(&self) -> SimulatedTransport {
        SimulatedTransport {
            port: self.lock().port(),
            device: self.clone(),
        }
    }

    /// Returns the clock of the simulation.
    pub fn clock(&self) -> SimulatedClock {
        SimulatedClock {
            device: self.clone(),
        }
    }

    /// Lets time pass.
    pub fn advance(&self, duration: Duration) {
        let mut link = self.lock();
        let end = link.now() + duration;
        link.advance_to(end);
    }

    /// Adds a fault. Several faults can wait at once.
    pub fn inject(&self, fault: Fault, trigger: Trigger) {
        self.lock().faults.add(fault, trigger);
    }

    /// Sends bytes to the host, outside of any frame.
    pub fn send_raw(&self, bytes: &[u8]) {
        self.lock().send_raw(bytes);
    }

    /// Restarts the device at once, as by a loss of power. Data of an open file
    /// is lost.
    pub fn restart(&self) {
        self.lock().restart();
    }

    /// Returns the time at which the device started its boot loader; `None`
    /// while the firmware runs. [`restart`](Self::restart) starts the firmware
    /// again.
    pub fn boot_loader_since(&self) -> Option<Duration> {
        self.lock().device.boot_loader_since()
    }

    /// Replaces the volume of the same name, as another content of the flash
    /// does.
    ///
    /// # Panics
    ///
    /// Panics if the volume does not exist.
    pub fn replace_volume(&self, volume: Volume) {
        self.lock().device.files.replace_volume(volume);
    }

    /// Returns the number of restarts.
    pub fn restarts(&self) -> u32 {
        self.lock().restarts()
    }

    /// Writes a line to the log. The device sends it within a session only.
    pub fn log(&self, task: &str, text: &str) {
        self.lock().log(task, text);
    }

    /// Writes the line `tick <n>` of the task `timer` to the log at each
    /// `interval`, with `n` from 0.
    pub fn log_every(&self, interval: Duration) {
        self.lock().log_every(interval);
    }

    /// Returns the number of log lines that the device sent.
    pub fn logs_sent(&self) -> usize {
        self.lock().logs_sent()
    }

    /// Changes the setup. The end of the load, the parameters and the
    /// monitors apply from the next restart on, the volumes never.
    pub fn configure(&self, change: impl FnOnce(&mut Setup)) {
        change(&mut self.lock().device.setup);
    }

    /// Holds the monitor frames back for `duration`, while the device samples
    /// into its buffers. A sample that finds its buffer full is dropped.
    pub fn stall_frames(&self, duration: Duration) {
        let mut link = self.lock();
        let end = link.now() + duration;
        link.device.monitors.stall_until(end);
    }

    /// Sets the prohibit-write input.
    pub fn set_prohibit_write(&self, prohibit: bool) {
        self.lock().device.prohibit_write = prohibit;
    }

    /// Returns the present value of a parameter.
    pub fn parameter(&self, name: &str) -> Option<Value> {
        let device = &self.lock().device;
        let own = device
            .parameters
            .iter()
            .find(|own| own.name.as_str() == name);
        own.map(|own| own.setting.value())
    }

    /// Writes a parameter without a request, as a second link of the device does. The range is
    /// not checked.
    ///
    /// # Panics
    ///
    /// Panics if the parameter does not exist or has another type.
    pub fn set_parameter(&self, name: &str, value: Value) {
        let device = &mut self.lock().device;
        let own = device
            .parameters
            .iter_mut()
            .find(|own| own.name.as_str() == name);
        match (&mut own.expect("parameter exists").setting, value) {
            (Setting::Float { value, .. }, Value::Float(new)) => *value = new,
            (Setting::Bool { value }, Value::Bool(new)) => *value = new,
            (Setting::Int { value, .. }, Value::Int(new)) => *value = new,
            (setting, new) => panic!("type of {setting:?} is not the one of {new:?}"),
        }
        device.changes += 1;
    }

    /// Returns the content of a stored file.
    pub fn file(&self, path: &str) -> Option<Vec<u8>> {
        self.lock().device.files.content(path)
    }

    /// Returns the paths of all stored files.
    pub fn files(&self) -> Vec<String> {
        self.lock().device.files.paths()
    }

    /// Stores a file, with its directories.
    ///
    /// # Panics
    ///
    /// Panics if the volume does not exist.
    pub fn put(&self, path: &str, content: &[u8]) {
        self.lock().device.files.put(path, content);
    }

    /// Returns an exported volume to the device, as the eject of the USB host.
    pub fn eject(&self, volume: &str) {
        self.lock().device.files.eject(volume);
    }

    /// Returns the requests that arrived undamaged, the oldest first.
    pub fn requests(&self) -> Vec<Request> {
        self.lock().requests.clone()
    }
}

/// Host side of the port of a [`Simulator`].
#[derive(Debug)]
pub struct SimulatedTransport {
    /// Port that the transport opened; `None` while there was none.
    port: Option<u32>,
    device: Simulator,
}

impl SimulatedTransport {
    fn check(&self, link: &Link) -> io::Result<()> {
        if self.port.is_some() && self.port == link.port() {
            Ok(())
        } else {
            Err(io::Error::new(io::ErrorKind::BrokenPipe, "Port removed"))
        }
    }
}

impl Transport for SimulatedTransport {
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let mut link = self.device.lock();
        self.check(&link)?;
        let count = link.read(buffer, timeout);
        if count == 0 {
            // The port may have disappeared during the wait.
            self.check(&link)?;
        }
        Ok(count)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut link = self.device.lock();
        self.check(&link)?;
        link.write(bytes);
        Ok(())
    }

    fn reopen(&mut self) -> io::Result<()> {
        self.port = self.device.lock().port();
        match self.port {
            Some(_) => Ok(()),
            None => Err(io::Error::new(io::ErrorKind::NotFound, "Missing port")),
        }
    }
}

/// Clock of a [`Simulator`]. A sleep advances the simulation.
#[derive(Debug, Clone)]
pub struct SimulatedClock {
    device: Simulator,
}

impl Clock for SimulatedClock {
    fn now(&self) -> Duration {
        self.device.lock().now()
    }

    fn sleep(&self, duration: Duration) {
        self.device.advance(duration);
    }
}
