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

//! Serial ports of the host.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::Duration;

use nfcp::{SystemClock, Transport};
use serialport::{SerialPort, SerialPortInfo, SerialPortType};

use crate::connect::{ConnectError, Connector, PortInfo, PortKind, UsbDevice};

/// Rate of a UART of the device. A USB port ignores it.
const BAUD_RATE: u32 = 230_400;

/// Time for one write. The largest frame of the client takes 0.4 s at
/// [`BAUD_RATE`].
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);

/// Attributes of the terminals on Linux. Other systems have no such directory.
const TERMINALS: &str = "/sys/class/tty";

/// Opens serial ports by their path.
pub struct SerialPorts;

impl Connector for SerialPorts {
    type Transport = Serial;
    type Clock = SystemClock;
    type Bus = nf_dfu::usb::System;

    fn open(&self, port: &Path) -> Result<Serial, ConnectError> {
        let shown = port.display();
        let path = port
            .to_str()
            .ok_or_else(|| ConnectError::new(format!("Invalid UTF-8 in path {shown}")))?;
        let port = open(path)
            .map_err(|error| ConnectError::new(format!("Cannot open {shown}, {error}")))?;
        Ok(Serial {
            path: path.to_owned(),
            state: State::Open(port),
        })
    }

    fn ports(&self) -> Result<Vec<PortInfo>, ConnectError> {
        let ports = serialport::available_ports();
        let ports = ports.map_err(|e| ConnectError::new(format!("Cannot list ports, {e}")))?;
        let ports = ports.into_iter().map(described);
        let ports = ports.filter(|port| !lacks_uart(Path::new(TERMINALS), &port.path));
        let mut ports: Vec<PortInfo> = ports.collect();
        ports.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(ports)
    }

    fn clock(&self) -> SystemClock {
        SystemClock::new()
    }

    fn bus(&self) -> nf_dfu::usb::System {
        nf_dfu::usb::System
    }

    fn usb_serial(&self, port: &Path) -> Option<String> {
        let target = self.resolve(port);
        let same = |path: &Path| self.resolve(path) == target;
        let mut ports = usb_ports().into_iter();
        ports.find(|(path, _)| same(path)).map(|(_, serial)| serial)
    }

    fn ports_of(&self, serial: &str) -> Vec<PathBuf> {
        let ports = usb_ports().into_iter();
        let ports = ports.filter(|(_, found)| found == serial);
        ports.map(|(path, _)| path).collect()
    }
}

fn described(port: SerialPortInfo) -> PortInfo {
    let kind = match port.port_type {
        SerialPortType::UsbPort(usb) => PortKind::Usb(UsbDevice {
            vendor_id: usb.vid,
            product_id: usb.pid,
            manufacturer: usb.manufacturer,
            product: usb.product,
            serial: usb.serial_number,
            interface: usb.interface,
        }),
        SerialPortType::PciPort | SerialPortType::BluetoothPort | SerialPortType::Unknown => {
            PortKind::Other
        }
    };
    PortInfo {
        path: port.port_name.into(),
        kind,
    }
}

/// Reports whether the system knows a port without hardware. Linux creates `/dev/ttyS0` to
/// `/dev/ttyS31` in advance, and gives those without a UART the type 0, `PORT_UNKNOWN`. The
/// drivers of USB ports have no attribute `type`.
fn lacks_uart(terminals: &Path, port: &Path) -> bool {
    let Some(name) = port.file_name() else {
        return false;
    };
    let kind = fs::read_to_string(terminals.join(name).join("type"));
    kind.is_ok_and(|kind| kind.trim() == "0")
}

/// Returns the USB ports with a serial number. A list that cannot be read is
/// empty: the user can confirm the port by an option.
fn usb_ports() -> Vec<(PathBuf, String)> {
    let ports = SerialPorts.ports().unwrap_or_default().into_iter();
    let ports = ports.filter_map(|port| {
        let serial = port.usb_serial()?.to_owned();
        Some((port.path, serial))
    });
    ports.collect()
}

fn open(path: &str) -> serialport::Result<Box<dyn SerialPort>> {
    serialport::new(path, BAUD_RATE)
        .timeout(WRITE_TIMEOUT)
        .open()
}

/// Serial port that can be opened again under its path.
pub struct Serial {
    path: String,
    state: State,
}

enum State {
    Open(Box<dyn SerialPort>),
    /// A reopening failed, for a USB device that has not returned.
    Closed,
}

impl Serial {
    fn port(&mut self) -> io::Result<&mut dyn SerialPort> {
        match &mut self.state {
            State::Open(port) => Ok(port.as_mut()),
            State::Closed => Err(ErrorKind::NotConnected.into()),
        }
    }
}

impl Transport for Serial {
    fn read(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<usize> {
        let port = self.port()?;
        port.set_timeout(timeout)?;
        match port.read(buffer) {
            // A removed port reads as the end of a file.
            Ok(0) => Err(ErrorKind::UnexpectedEof.into()),
            Ok(count) => Ok(count),
            Err(error) if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::Interrupted) => {
                Ok(0)
            }
            Err(error) => Err(error),
        }
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let port = self.port()?;
        port.set_timeout(WRITE_TIMEOUT)?;
        port.write_all(bytes)
    }

    fn reopen(&mut self) -> io::Result<()> {
        // The port is exclusive, so the old one closes first.
        self.state = State::Closed;
        self.state = State::Open(open(&self.path)?);
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::io::{Read, Write};
    use std::path::Path;
    use std::time::{Duration, Instant};

    use nfcp::Transport;
    use serialport::{SerialPort, SerialPortInfo, SerialPortType, TTYPort, UsbPortInfo};

    use super::{Serial, SerialPorts, described, lacks_uart};
    use crate::connect::{Connector, PortKind};

    const TIMEOUT: Duration = Duration::from_secs(5);

    /// Opens a pseudo terminal, and its other side as a port.
    fn pair() -> (TTYPort, Serial) {
        let (mut device, side) = TTYPort::pair().expect("pseudo terminal opens");
        device.set_timeout(TIMEOUT).expect("timeout is valid");
        let path = side.name().expect("pseudo terminal has a path");
        // The port is exclusive.
        drop(side);
        let port = SerialPorts.open(Path::new(&path)).expect("port opens");
        (device, port)
    }

    #[test]
    fn bytes_pass_unchanged() {
        let (mut device, mut port) = pair();
        let all: Vec<u8> = (0..=255).collect();

        port.write(&all).expect("port writes");
        let mut received = [0; 256];
        device.read_exact(&mut received).expect("device reads");
        assert_eq!(received[..], all);

        device.write_all(&all).expect("device writes");
        let mut received: Vec<u8> = Vec::new();
        while received.len() < all.len() {
            let mut buffer = [0; 100];
            let count = port.read(&mut buffer, TIMEOUT).expect("port reads");
            assert_ne!(count, 0, "{} bytes", received.len());
            received.extend(&buffer[..count]);
        }
        assert_eq!(received, all);
    }

    #[test]
    fn a_silent_port_gives_no_bytes() {
        let (_device, mut port) = pair();
        let start = Instant::now();
        let timeout = Duration::from_millis(50);
        assert_eq!(port.read(&mut [0; 8], timeout).expect("port reads"), 0);
        assert!(start.elapsed() >= timeout);
    }

    #[test]
    fn a_port_opens_again() {
        let (mut device, mut port) = pair();
        port.reopen().expect("port opens again");
        device.write_all(b"a").expect("device writes");
        assert_eq!(port.read(&mut [0; 8], TIMEOUT).expect("port reads"), 1);
    }

    #[test]
    fn a_removed_port_is_an_error() {
        let (device, mut port) = pair();
        drop(device);
        assert!(port.read(&mut [0; 8], TIMEOUT).is_err());
        assert!(port.reopen().is_err());
        assert!(port.read(&mut [0; 8], TIMEOUT).is_err());
        assert!(port.write(b"a").is_err());
    }

    #[test]
    fn a_missing_port_has_an_error_text() {
        let error = SerialPorts.open(Path::new("/nonexistent/port")).err();
        let text = error.expect("port is missing").to_string();
        let expected = "[port error]: Cannot open /nonexistent/port, ";
        assert!(text.starts_with(expected), "{text}");
    }

    #[test]
    fn a_usb_port_has_the_names_of_its_device() {
        let port = |manufacturer: Option<&str>, product: Option<&str>, serial: Option<&str>| {
            let port = described(SerialPortInfo {
                port_name: "/dev/ttyACM0".to_owned(),
                port_type: SerialPortType::UsbPort(UsbPortInfo {
                    vid: 0x483,
                    pid: 0x374b,
                    serial_number: serial.map(str::to_owned),
                    manufacturer: manufacturer.map(str::to_owned),
                    product: product.map(str::to_owned),
                    interface: Some(2),
                }),
            });
            assert_eq!(port.path, Path::new("/dev/ttyACM0"));
            assert_eq!(port.usb_serial(), serial);
            match port.kind {
                PortKind::Usb(device) => {
                    assert_eq!(device.interface, Some(2));
                    device.to_string()
                }
                PortKind::Other => panic!("port has a USB device"),
            }
        };
        let all = port(Some("Maker"), Some("Probe"), Some("0D0C"));
        assert_eq!(all, "Maker Probe, serial 0D0C");
        assert_eq!(port(None, Some("Probe"), None), "Probe");
        assert_eq!(port(None, None, Some("1")), "USB 0483:374b, serial 1");
    }

    #[test]
    fn only_a_port_of_the_type_unknown_lacks_a_uart() {
        let terminals = std::env::temp_dir().join(format!("nf-device-tty-{}", std::process::id()));
        for (name, kind) in [
            ("ttyS0", Some("4\n")),
            ("ttyS1", Some("0\n")),
            ("ttyS2", Some("")),
            ("ttyS10", Some("10\n")),
            ("ttyACM0", None),
        ] {
            let directory = terminals.join(name);
            fs::create_dir_all(&directory).expect("directory is writable");
            if let Some(kind) = kind {
                fs::write(directory.join("type"), kind).expect("directory is writable");
            }
        }
        // A directory in place of the file cannot be read.
        fs::create_dir_all(terminals.join("ttyS3/type")).expect("directory is writable");
        let names = [
            "ttyS0", "ttyS1", "ttyS2", "ttyS3", "ttyS10", "ttyACM0", "ttyUSB0",
        ];
        let left_out = names.map(|name| lacks_uart(&terminals, &Path::new("/dev").join(name)));
        fs::remove_dir_all(&terminals).expect("directory is writable");
        assert_eq!(left_out, names.map(|name| name == "ttyS1"));
        assert!(!lacks_uart(&terminals, Path::new("/dev/ttyS1")));
    }

    #[test]
    fn another_port_has_no_serial_number() {
        for port_type in [SerialPortType::PciPort, SerialPortType::Unknown] {
            let port = described(SerialPortInfo {
                port_name: "/dev/ttyS0".to_owned(),
                port_type,
            });
            assert_eq!(port.usb_serial(), None);
            assert_eq!(port.kind, PortKind::Other);
        }
    }
}
