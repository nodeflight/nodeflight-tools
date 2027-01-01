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

//! What a device has after an update that did not end well.

use std::path::PathBuf;

/// Last known state of the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Left {
    /// No device was found in the boot loader, and none was asked to start it.
    Absent,
    /// No firmware has answered over NFCP.
    Silent,
    /// The firmware runs.
    Running,
    /// The firmware runs, and refused to start the boot loader.
    Refused {
        /// Target of the device.
        target: String,
    },
    /// The boot loader was requested and is not found.
    Requested {
        /// Target of the device.
        target: String,
    },
    /// In the boot loader, with a flash that the update did not change.
    BootLoader {
        /// What is known about the flash.
        program: Program,
        /// Target of the device, once it is known and fits the content.
        target: Option<String>,
    },
    /// In a boot loader that does not answer, with a flash that the update did
    /// not change.
    Unanswered {
        /// What is known about the flash.
        program: Program,
        /// Target of the device, once it is known and fits the content.
        target: Option<String>,
    },
    /// Left the boot loader for the old firmware.
    Restarted,
    /// In the boot loader, after a change of the program that failed.
    Changing {
        /// Program that is left.
        changed: Changed,
        /// Facts for the way back.
        recovery: Recovery,
    },
    /// In the boot loader, with the new content.
    Complete,
    /// Left the boot loader for the new content, which did not answer over NFCP.
    /// The flash was compared before the start.
    Mute(Recovery),
    /// Left the boot loader for the new content.
    Started(Recovery),
}

/// Program in a flash that the update did not change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Program {
    /// The flash was not read.
    Unread,
    /// The program is whole, by its start or because it ran before.
    Present,
    /// The start is erased, as after an interrupted update.
    Missing,
}

/// Program after a change that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Changed {
    /// The device did not tell whether the change happened.
    Unknown,
    /// The start is erased.
    Incomplete,
}

/// Facts for the way back after a change of the flash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovery {
    /// Target of the device.
    pub target: String,
    /// Backup of the update that restores the old firmware; `None` without one,
    /// also when the old program was incomplete.
    pub backup: Option<PathBuf>,
}
