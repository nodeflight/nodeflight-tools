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

//! Computer whose device can have another port after a restart.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use nf_device::connect::{PortInfo, PortKind, UsbDevice};
use nfcp::simulator::SimulatedClock;
use nfcp::{Clock, Transport};
use nfdevice::{ConnectError, Connector};

use super::{Device, EmptyBus, Output, Wire};

/// Returns a port of a USB device with a serial number.
pub fn usb(path: &str, serial: &str, interface: Option<u8>) -> PortInfo {
    PortInfo {
        path: path.into(),
        kind: PortKind::Usb(UsbDevice {
            vendor_id: 1,
            product_id: 2,
            manufacturer: None,
            product: None,
            serial: Some(serial.to_owned()),
            interface,
        }),
    }
}

/// Returns a port without a serial number.
pub fn uart(path: &str) -> PortInfo {
    PortInfo {
        path: path.into(),
        kind: PortKind::Other,
    }
}

/// Ports of the computer for some time.
#[derive(Clone)]
pub struct Ports {
    /// Port at which the device answers.
    device: PortInfo,
    others: Vec<PortInfo>,
    /// Links with the paths that they lead to.
    links: Vec<(&'static str, &'static str)>,
}

impl Ports {
    pub fn new(device: PortInfo) -> Self {
        Self {
            device,
            others: Vec::new(),
            links: Vec::new(),
        }
    }

    pub fn with(mut self, other: PortInfo) -> Self {
        self.others.push(other);
        self
    }

    pub fn link(mut self, link: &'static str, path: &'static str) -> Self {
        self.links.push((link, path));
        self
    }

    fn resolve<'a>(&'a self, path: &'a Path) -> &'a Path {
        let link = self.links.iter().find(|(link, _)| Path::new(link) == path);
        link.map_or(path, |(_, path)| Path::new(path))
    }
}

/// Computer with a device, whose ports change with the first restart of the device.
pub struct Host {
    device: Device,
    before: Ports,
    after: Ports,
    /// Restarts of the device before the change.
    restarts: u32,
    /// Chip that is at the port after the change, in place of the device.
    other_chip: Option<Vec<u8>>,
    /// Paths that were opened.
    opened: Mutex<Vec<PathBuf>>,
}

impl Host {
    pub fn new(device: &Device, before: Ports, after: Ports) -> Self {
        Self {
            device: device.clone(),
            before,
            after,
            restarts: device.simulator().restarts(),
            other_chip: None,
            opened: Mutex::default(),
        }
    }

    pub fn with_other_chip(mut self, chip: &[u8]) -> Self {
        self.other_chip = Some(chip.to_vec());
        self
    }

    fn is_changed(&self) -> bool {
        self.device.simulator().restarts() > self.restarts
    }

    fn present(&self) -> &Ports {
        if self.is_changed() {
            &self.after
        } else {
            &self.before
        }
    }

    pub fn run(&self, port: &str, arguments: &[&str]) -> Output {
        Device::run_with(self, port, arguments)
    }

    /// Returns the paths that were opened, without repetitions in a row.
    pub fn opened(&self) -> Vec<String> {
        let opened = self.opened.lock().unwrap();
        let paths = opened.iter().map(|path| path.display().to_string());
        let mut paths: Vec<String> = paths.collect();
        paths.dedup();
        paths
    }
}

/// Port of a [`Host`].
pub enum HostWire {
    Device(Wire),
    /// Another port of the device, which gives its log as a text.
    Log(SimulatedClock),
}

impl Transport for HostWire {
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        match self {
            Self::Device(wire) => wire.read(buffer, timeout),
            Self::Log(clock) => {
                clock.sleep(timeout);
                let text = b"tick\n";
                buffer[..text.len()].copy_from_slice(text);
                Ok(text.len())
            }
        }
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        match self {
            Self::Device(wire) => wire.write(bytes),
            Self::Log(_) => Ok(()),
        }
    }

    fn reopen(&mut self) -> io::Result<()> {
        panic!("a port opens over the connector");
    }
}

impl Connector for Host {
    type Transport = HostWire;
    type Clock = SimulatedClock;
    type Bus = EmptyBus;

    fn open(&self, port: &Path) -> Result<HostWire, ConnectError> {
        self.opened.lock().unwrap().push(port.to_owned());
        let present = self.present();
        let path = present.resolve(port);
        if path == present.device.path {
            if let Some(chip) = self.other_chip.as_ref().filter(|_| self.is_changed()) {
                let simulator = self.device.simulator();
                simulator.configure(|setup| setup.chip_id.clone_from(chip));
            }
            return self.device.open(Path::new("sim")).map(HostWire::Device);
        }
        match present.others.iter().find(|other| other.path == path) {
            Some(other) => {
                let is_own = other.is_sibling(&present.device);
                assert!(is_own, "port of another device is never opened");
                Ok(HostWire::Log(self.clock()))
            }
            None => Err(ConnectError::new(format!(
                "Missing port {}",
                port.display()
            ))),
        }
    }

    fn ports(&self) -> Result<Vec<PortInfo>, ConnectError> {
        let Ports { device, others, .. } = self.present();
        Ok([std::slice::from_ref(device), others].concat())
    }

    fn resolve(&self, path: &Path) -> PathBuf {
        self.present().resolve(path).to_owned()
    }

    fn clock(&self) -> SimulatedClock {
        self.device.clock()
    }

    fn bus(&self) -> EmptyBus {
        EmptyBus
    }

    fn usb_serial(&self, _: &Path) -> Option<String> {
        None
    }

    fn ports_of(&self, _: &str) -> Vec<PathBuf> {
        Vec::new()
    }
}
