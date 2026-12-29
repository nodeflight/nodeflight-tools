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

//! Client of the USB boot loader in the ROM of STM32 chips.
//!
//! The boot loader speaks DFU 1.1 with the commands of the application note
//! AN3156, revision 19. Section numbers in this crate refer to it.
//!
//! [`Client`] reads the internal flash, erases single sectors, writes, and
//! starts the program. The other commands of the boot loader change the chip
//! beyond the flash or cannot be taken back: the mass erase, the read unprotect
//! with its erasure of the whole flash, and the option bytes. No value of
//! [`request::Out`] exists for them.
//!
//! [`Bus`] and [`Device`] are the transport. [`usb::System`] implements them for
//! the USB devices of the computer, the module `simulator` for tests.

mod client;
mod error;
mod layout;
pub mod request;
#[cfg(feature = "simulator")]
pub mod simulator;
mod transport;
pub mod usb;

pub use client::Client;
pub use error::{Error, Refusal, Status};
pub use layout::{InvalidLayout, Layout, Sector};
pub use transport::{Bus, Device, Memory, Port, UsbError};
