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

//! USB devices of the computer.

use std::time::Duration;

use nusb::descriptors::InterfaceDescriptor;
use nusb::transfer::{ControlIn, ControlOut, ControlType, Recipient, TransferError};
use nusb::{DeviceInfo, ErrorKind, GetDescriptorError, Interface, MaybeFuture};

use crate::request::{In, Out};
use crate::transport::{Bus, Device, Memory, Port, UsbError};

/// IDs of the USB boot loader of STM32 chips.
const VENDOR: u16 = 0x0483;
const PRODUCT: u16 = 0xdf11;

/// Class, subclass and protocol of an interface in DFU mode (DFU 1.1,
/// section 4.2.3).
const DFU_MODE: (u8, u8, u8) = (0xfe, 0x01, 0x02);

/// Type of the DFU functional descriptor (DFU 1.1, section 4.1.3).
const FUNCTIONAL_DESCRIPTOR: u8 = 0x21;

/// The device can hold back an answer while it erases a sector.
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(10);

const STRING_TIMEOUT: Duration = Duration::from_secs(2);

/// US English, the language of the boot loader.
const LANGUAGE: u16 = 0x0409;

/// Codes of the system for a control request that the device refuses, and for
/// one without an answer: `EPIPE` and `ETIMEDOUT`.
#[cfg(target_os = "linux")]
const REQUEST_CODES: (u32, u32) = (32, 110);
/// `kIOUSBPipeStalled` and `kIOUSBTransactionTimeout`.
#[cfg(target_os = "macos")]
const REQUEST_CODES: (u32, u32) = (0xe000_404f, 0xe000_4051);
/// `ERROR_GEN_FAILURE` and `ERROR_SEM_TIMEOUT`.
#[cfg(windows)]
const REQUEST_CODES: (u32, u32) = (31, 121);

/// Boot loaders at the USB ports of the computer.
#[derive(Debug, Clone, Copy)]
pub struct System;

impl Bus for System {
    type Found = DeviceInfo;
    type Device = UsbDevice;

    fn devices(&self) -> Result<Vec<DeviceInfo>, UsbError> {
        let devices = nusb::list_devices().wait().map_err(error)?;
        Ok(devices
            .filter(|device| device.vendor_id() == VENDOR && device.product_id() == PRODUCT)
            .collect())
    }

    fn open(&self, found: &DeviceInfo) -> Result<UsbDevice, UsbError> {
        let device = found.open().wait().map_err(error)?;
        let configuration = device
            .active_configuration()
            .map_err(|_| UsbError::MissingInterface)?;
        let number = configuration
            .interface_alt_settings()
            .find(is_dfu)
            .map(|setting| setting.interface_number())
            .ok_or(UsbError::MissingInterface)?;
        let interface = device.claim_interface(number).wait().map_err(error)?;
        let mut memories = Vec::new();
        let mut transfer_size = None;
        for setting in interface.descriptors().filter(is_dfu) {
            let string = match setting.string_index() {
                Some(index) => device
                    .get_string_descriptor(index, LANGUAGE, STRING_TIMEOUT)
                    .wait()
                    .map_err(string_error)?,
                None => String::new(),
            };
            memories.push(Memory::new(setting.alternate_setting(), &string));
            // The descriptor follows the last alternate setting only.
            transfer_size = transfer_size.or(functional_transfer_size(&setting));
        }
        Ok(UsbDevice {
            interface,
            memories,
            transfer_size: transfer_size.ok_or(UsbError::MissingInterface)?,
        })
    }

    fn port(&self, found: &DeviceInfo) -> Option<Port> {
        Port::new(found.bus_id(), found.port_chain())
    }

    fn can_reset(&self) -> bool {
        // WinUSB has no reset.
        cfg!(not(windows))
    }

    fn reset(&self, found: &DeviceInfo) -> Result<(), UsbError> {
        // No interface is claimed on this handle: macOS refuses the reset
        // otherwise. Opening needs no answer of the device.
        let device = found.open().wait().map_err(error)?;
        match device.reset().wait() {
            Ok(()) => Ok(()),
            // Linux: the device enumerates again.
            Err(cause) if cause.kind() == ErrorKind::Disconnected => Ok(()),
            Err(cause) => Err(error(cause)),
        }
    }
}

fn is_dfu(setting: &InterfaceDescriptor<'_>) -> bool {
    (setting.class(), setting.subclass(), setting.protocol()) == DFU_MODE
}

/// Returns `wTransferSize` of the DFU functional descriptor.
fn functional_transfer_size(setting: &InterfaceDescriptor<'_>) -> Option<u16> {
    let mut descriptors = setting.descriptors();
    let functional = descriptors.find(|found| found.descriptor_type() == FUNCTIONAL_DESCRIPTOR)?;
    let size = functional.as_bytes().get(5..7)?;
    Some(u16::from_le_bytes([size[0], size[1]]))
}

/// Open boot loader. The interface is released with the value.
pub struct UsbDevice {
    interface: Interface,
    memories: Vec<Memory>,
    transfer_size: u16,
}

impl Device for UsbDevice {
    fn memories(&self) -> &[Memory] {
        &self.memories
    }

    fn transfer_size(&self) -> u16 {
        self.transfer_size
    }

    fn select(&mut self, alternate: u8) -> Result<(), UsbError> {
        let selection = self.interface.set_alt_setting(alternate);
        selection.wait().map_err(selection_error)
    }

    fn send(&mut self, request: &Out) -> Result<(), UsbError> {
        let transfer = ControlOut {
            control_type: ControlType::Class,
            recipient: Recipient::Interface,
            request: request.request(),
            value: request.value(),
            index: self.interface.interface_number().into(),
            data: request.data(),
        };
        let transfer = self.interface.control_out(transfer, TRANSFER_TIMEOUT);
        transfer.wait().map_err(transfer_error)
    }

    fn receive(&mut self, request: &In) -> Result<Vec<u8>, UsbError> {
        let transfer = ControlIn {
            control_type: ControlType::Class,
            recipient: Recipient::Interface,
            request: request.request(),
            value: request.value(),
            index: self.interface.interface_number().into(),
            length: request.length(),
        };
        let transfer = self.interface.control_in(transfer, TRANSFER_TIMEOUT);
        transfer.wait().map_err(transfer_error)
    }
}

fn error(error: nusb::Error) -> UsbError {
    match error.kind() {
        ErrorKind::Disconnected => UsbError::Disconnected,
        ErrorKind::Busy => UsbError::Busy,
        ErrorKind::PermissionDenied => UsbError::Access,
        // Windows: the interface has another driver than WinUSB, or none.
        ErrorKind::Unsupported => UsbError::Driver,
        ErrorKind::NotFound => UsbError::MissingInterface,
        _ => UsbError::Other(error.to_string()),
    }
}

/// Selecting an alternate setting is a request to the device. `nusb` gives only
/// the code of the system for its failure.
fn selection_error(cause: nusb::Error) -> UsbError {
    let (stall, timeout) = REQUEST_CODES;
    match cause.os_error() {
        Some(code) if code == stall => UsbError::Stall,
        Some(code) if code == timeout => UsbError::Timeout,
        _ => error(cause),
    }
}

fn string_error(error: GetDescriptorError) -> UsbError {
    let failure = match error {
        GetDescriptorError::Transfer(cause) => transfer_error(cause),
        GetDescriptorError::InvalidDescriptor => UsbError::Other(error.to_string()),
    };
    match failure {
        UsbError::Other(cause) => UsbError::Other(format!("Cannot read name: {cause}")),
        failure => failure,
    }
}

fn transfer_error(error: TransferError) -> UsbError {
    match error {
        // The transfer was cancelled at the end of its time.
        TransferError::Cancelled => UsbError::Timeout,
        TransferError::Stall => UsbError::Stall,
        TransferError::Disconnected => UsbError::Disconnected,
        error => UsbError::Other(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_to_read_a_string() {
        let transfer = |cause| string_error(GetDescriptorError::Transfer(cause));
        assert_eq!(transfer(TransferError::Stall), UsbError::Stall);
        assert_eq!(transfer(TransferError::Cancelled), UsbError::Timeout);
        assert_eq!(
            transfer(TransferError::Disconnected),
            UsbError::Disconnected
        );
        let other = |cause: &str| UsbError::Other(format!("Cannot read name: {cause}"));
        assert_eq!(
            transfer(TransferError::Fault),
            other("hardware fault or protocol violation")
        );
        assert_eq!(
            string_error(GetDescriptorError::InvalidDescriptor),
            other("invalid descriptor")
        );
    }
}
