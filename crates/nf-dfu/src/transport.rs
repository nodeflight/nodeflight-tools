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

//! Access to the USB devices in the boot loader.

use std::fmt;

use crate::request::{In, Out};

/// USB devices of a computer that are in the boot loader.
pub trait Bus {
    /// Device that is present and not open.
    type Found;
    type Device: Device;

    /// Returns the devices with the IDs of the boot loader, 0483:df11. Nothing
    /// tells one board from another: the serial number of the boot loader is
    /// not unique.
    fn devices(&self) -> Result<Vec<Self::Found>, UsbError>;

    /// Opens a device and claims its DFU interface.
    fn open(&self, found: &Self::Found) -> Result<Self::Device, UsbError>;

    /// Returns the port of a device; `None` when the system does not tell it.
    fn port(&self, found: &Self::Found) -> Option<Port>;

    /// Reports whether the system offers [`reset`](Self::reset).
    fn can_reset(&self) -> bool;

    /// Resets a device that is not open. It can come back with another address,
    /// so `found` is of no use afterwards: the device at the same
    /// [`port`](Self::port) is the one to open.
    fn reset(&self, found: &Self::Found) -> Result<(), UsbError>;
}

/// USB port, which stays the same when its device gets another address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    bus: String,
    /// Port numbers from the root hub to the device.
    chain: Vec<u8>,
}

impl Port {
    /// Returns `None` without port numbers, which would make all devices of a
    /// bus equal.
    pub fn new(bus: &str, chain: &[u8]) -> Option<Self> {
        (!chain.is_empty()).then(|| Self {
            bus: bus.to_owned(),
            chain: chain.to_vec(),
        })
    }
}

/// Writes the bus and the port numbers: `001-1.4`.
impl fmt::Display for Port {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let chain: Vec<String> = self.chain.iter().map(ToString::to_string).collect();
        write!(f, "{}-{}", self.bus, chain.join("."))
    }
}

/// Open DFU interface.
pub trait Device {
    /// Returns the alternate settings of the interface, one per memory.
    fn memories(&self) -> &[Memory];

    /// Returns the largest data stage, `wTransferSize` of the DFU functional
    /// descriptor.
    fn transfer_size(&self) -> u16;

    /// Selects an alternate setting.
    fn select(&mut self, alternate: u8) -> Result<(), UsbError>;

    /// Sends a class request without data to the host.
    fn send(&mut self, request: &Out) -> Result<(), UsbError>;

    /// Sends a class request and returns its data.
    fn receive(&mut self, request: &In) -> Result<Vec<u8>, UsbError>;
}

/// Alternate setting of the DFU interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Memory {
    pub alternate: u8,
    /// Name with the sectors: `@Internal Flash  /0x08000000/04*016Kg`.
    pub description: String,
}

impl Memory {
    /// Takes the string descriptor of an alternate setting. Some chips, such as the
    /// STM32F722, count zero characters at the end into the descriptor; the
    /// description has none of them.
    pub fn new(alternate: u8, string: &str) -> Self {
        Self {
            alternate,
            description: string.trim_end_matches('\0').to_owned(),
        }
    }
}

/// Failure of the USB transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsbError {
    /// The device is gone.
    Disconnected,
    /// The device refused the request.
    Stall,
    /// The device did not answer in time.
    Timeout,
    /// The user has no right to open the device.
    Access,
    /// The device has no driver that gives access to it, on Windows.
    Driver,
    /// Another program uses the device.
    Busy,
    /// The device has no DFU interface.
    MissingInterface,
    /// Message of the operating system.
    Other(String),
}

impl fmt::Display for UsbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[usb error]: ")?;
        match self {
            Self::Disconnected => f.write_str("Device disconnected"),
            Self::Stall => f.write_str("Request refused by device"),
            Self::Timeout => f.write_str("No answer from device"),
            Self::Access => f.write_str("Missing right to open 0483:df11, udev rule on Linux"),
            Self::Driver => f.write_str("Missing WinUSB driver for 0483:df11"),
            Self::Busy => f.write_str("Device 0483:df11 in use by another program"),
            Self::MissingInterface => f.write_str("Missing DFU interface"),
            Self::Other(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for UsbError {}
