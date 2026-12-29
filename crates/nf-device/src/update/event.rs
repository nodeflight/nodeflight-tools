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

//! Progress and end of an update.

use std::path::PathBuf;

use nf_core::diagnostic::Diagnostic;
use nfcp::state::LoadStatus;

use super::internal::Difference;
use crate::configuration::Unreadable;

/// Progress of an update.
///
/// An observer can stop the update at every event. The device then has its old
/// content up to `Writing` and `FlashUnchanged`, and the whole new content from
/// `FlashVerified` on. No event comes in between, only calls of
/// [`Observer::progress`](crate::observer::Observer::progress).
#[derive(Debug)]
pub enum Event {
    /// The device has no chip ID, as the caller expects. It can be another device
    /// without one.
    ExpectedChipNotCompared,
    /// A chip ID is not compared: the one of the backup to write with the device,
    /// or the one of the board in the boot loader with the board that is meant.
    ChipNotCompared(ChipUnknown),
    /// A file of `/int` stays and differs from the one of the deployment.
    KeptFile(Difference),
    /// The module descriptions of `/int` stay, and are those of another firmware.
    KeptModules,
    /// Files outside `/int` have these errors with the new firmware.
    CardErrors(Vec<Diagnostic>),
    /// The device cannot read a file outside `/int`, so none is checked with the
    /// new firmware.
    CardUnreadable(Unreadable),
    /// The device fits the content. Comes before `BootLoaderFound` from a
    /// firmware, and after `Reading` from a boot loader that ran already.
    Device {
        /// Target of the device.
        target: String,
        /// Name of the board; `None` without a valid file.
        board: Option<String>,
        /// Build ID of the present program; `None` for another firmware.
        build_id: Option<String>,
    },
    /// The boot loader is on the USB bus.
    BootLoaderFound,
    /// The boot loader does not answer, and gets a USB reset next.
    BootLoaderReset,
    /// The read of the whole flash starts.
    Reading { bytes: usize },
    /// The content of the flash is in a file.
    BackupWritten {
        path: PathBuf,
        /// Whether the program in it is whole. A backup without one cannot be
        /// restored.
        is_complete: bool,
    },
    /// No file gets the content of the flash.
    BackupLeftOut {
        /// Whether the program in the flash is whole. Without one, there is no
        /// firmware to restore.
        is_complete: bool,
    },
    /// The flash has the new content already.
    FlashUnchanged,
    /// The change of the flash starts next.
    Writing { sectors: usize },
    /// The flash has the new content.
    FlashVerified,
    /// The update ends without a question to the new firmware.
    StartNotChecked(Unchecked),
    /// The device answers over NFCP after its start.
    Answered {
        /// Port of the answer. Another firmware can give it another name.
        port: PathBuf,
        /// End of the load of the configuration.
        load: LoadStatus,
    },
    /// The device runs the new firmware.
    Confirmed { build_id: String },
}

/// Reason why no chip ID is compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipUnknown {
    /// The backup or the firmware of the device has none.
    Missing,
    /// The boot loader does not tell the one of the device: the address is not
    /// confirmed for the target.
    BootLoader,
    /// The caller accepts any board in the boot loader, and a deployment names no
    /// chip.
    AnyBoard,
}

/// Reason why the start of the new content is not checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unchecked {
    /// The port of the new firmware is not given.
    UnknownPort,
    /// The content is a firmware without a build ID.
    OtherFirmware,
}

/// End of an update after which the device has the new content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Updated {
    /// The new firmware runs, with this end of the load of its configuration.
    Running(LoadStatus),
    /// The new content was started, and not asked for its build ID.
    NotChecked(Unchecked),
}
