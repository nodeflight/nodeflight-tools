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

//! Services outside the program.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use nf_device::serial::SerialPorts;
use nf_watch::{DiskWatcher, Watch};

use crate::device::DeviceAccess;

/// Limit of a simulation, the default of `nfsim`.
const SIMULATION_LIMIT: Duration = Duration::from_secs(60);

/// Asks for a frame of the window, from any thread.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// File or directory that the user chooses in a dialog; `None` when the user cancels it. The
/// window polls it once per frame.
pub type FileChoice = Pin<Box<dyn Future<Output = Option<PathBuf>>>>;

/// What a directory is for that the user chooses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectoryUse {
    /// Takes the output of a build.
    Output,
    /// Takes a new project.
    Project,
    /// Has the catalog for a new project.
    Catalog,
    /// Has the catalog of a native firmware for a scenario.
    NativeCatalog,
    /// Has a firmware build for a board.
    Firmware,
    /// Has the builds of the firmware, each in a directory with the name of its deployment.
    FirmwareBuilds,
    /// Takes the backups of boards.
    Backups,
}

/// How the editor starts the native firmware for a simulation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirmwareStart {
    /// Program that becomes the firmware when its first argument is [`LAUNCH`](crate::LAUNCH):
    /// the editor itself. Unused where the system cannot run the firmware.
    pub launcher: PathBuf,
    /// Time after which a run is ended.
    pub limit: Duration,
}

/// What the editor takes from its surroundings. Tests have an implementation with
/// temporary directories and prepared answers.
pub trait Host {
    /// Starts a watch without targets. `wake` runs when it has a change.
    fn watcher(&self, wake: Wake) -> Box<dyn Watch>;

    /// Shows a dialog for a project file that starts in `directory`.
    fn choose_project(&self, directory: Option<&Path>) -> FileChoice;

    /// Shows a dialog for a directory that starts in `directory`.
    fn choose_directory(&self, purpose: DirectoryUse, directory: Option<&Path>) -> FileChoice;

    /// Shows a dialog for the backup of a board that starts in `directory`.
    fn choose_backup(&self, directory: Option<&Path>) -> FileChoice;

    /// Shows a dialog for a record of samples.
    fn choose_record(&self) -> FileChoice;

    /// Shows a dialog for the program of the native firmware that starts in `directory`.
    fn choose_firmware(&self, directory: Option<&Path>) -> FileChoice;

    fn firmware_start(&self) -> FirmwareStart;

    /// Shows a dialog for the file of a scenario that starts in `directory`. The dialog asks before
    /// it returns a file that exists.
    fn choose_scenario(&self, directory: &Path) -> FileChoice;

    /// Shows a dialog for the place of a copy of a file with this name. The dialog asks before
    /// it returns a file that exists.
    fn choose_copy(&self, name: &str) -> FileChoice;

    /// Returns the access to the devices at the ports of the computer.
    fn devices(&self) -> Arc<dyn DeviceAccess>;

    /// Returns the directory for the files that the program keeps between runs;
    /// `None` when the user has none.
    fn state_directory(&self) -> Option<PathBuf>;

    /// Returns the directory for the backups of boards until the user chooses another one;
    /// `None` when the user has none.
    fn backup_directory(&self) -> Option<PathBuf>;
}

/// Disk, dialogs and directories of the operating system.
#[derive(Debug, Clone, Copy, Default)]
pub struct System;

impl Host for System {
    fn watcher(&self, wake: Wake) -> Box<dyn Watch> {
        Box::new(DiskWatcher::new(move || wake()))
    }

    fn choose_project(&self, directory: Option<&Path>) -> FileChoice {
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_title("Open project")
            .add_filter("NodeFlight project", &["nfproj"]);
        if let Some(directory) = directory {
            dialog = dialog.set_directory(directory);
        }
        let choice = dialog.pick_file();
        Box::pin(async move { Some(choice.await?.path().to_owned()) })
    }

    fn choose_directory(&self, purpose: DirectoryUse, directory: Option<&Path>) -> FileChoice {
        let (title, can_create) = match purpose {
            DirectoryUse::Output => ("Directory of the output", true),
            DirectoryUse::Project => ("Directory of the project", true),
            // A new directory has no catalog.
            DirectoryUse::Catalog => ("Directory of the catalog", false),
            DirectoryUse::NativeCatalog => {
                ("Directory of the catalog of the native firmware", false)
            }
            DirectoryUse::Firmware => ("Output directory of firmware build", false),
            DirectoryUse::FirmwareBuilds => ("Directory of firmware builds", false),
            DirectoryUse::Backups => ("Directory for backups", true),
        };
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_title(title)
            .set_can_create_directories(can_create);
        if let Some(directory) = directory {
            dialog = dialog.set_directory(directory);
        }
        let choice = dialog.pick_folder();
        Box::pin(async move { Some(choice.await?.path().to_owned()) })
    }

    fn choose_backup(&self, directory: Option<&Path>) -> FileChoice {
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_title("Backup of board")
            .add_filter("NodeFlight backup", &["nfbackup"]);
        if let Some(directory) = directory {
            dialog = dialog.set_directory(directory);
        }
        let choice = dialog.pick_file();
        Box::pin(async move { Some(choice.await?.path().to_owned()) })
    }

    fn choose_record(&self) -> FileChoice {
        let dialog = rfd::AsyncFileDialog::new()
            .set_title("Open record")
            .add_filter("NodeFlight record", &["nfrec"]);
        let choice = dialog.pick_file();
        Box::pin(async move { Some(choice.await?.path().to_owned()) })
    }

    fn choose_firmware(&self, directory: Option<&Path>) -> FileChoice {
        let mut dialog = rfd::AsyncFileDialog::new().set_title("Native firmware");
        if let Some(directory) = directory {
            dialog = dialog.set_directory(directory);
        }
        let choice = dialog.pick_file();
        Box::pin(async move { Some(choice.await?.path().to_owned()) })
    }

    fn firmware_start(&self) -> FirmwareStart {
        FirmwareStart {
            // This program, also after its file is replaced.
            launcher: PathBuf::from("/proc/self/exe"),
            limit: SIMULATION_LIMIT,
        }
    }

    fn choose_scenario(&self, directory: &Path) -> FileChoice {
        let dialog = rfd::AsyncFileDialog::new()
            .set_title("Save scenario")
            .set_directory(directory)
            .set_file_name("new.nfscen")
            .add_filter("NodeFlight scenario", &["nfscen"]);
        let choice = dialog.save_file();
        Box::pin(async move { Some(choice.await?.path().to_owned()) })
    }

    fn choose_copy(&self, name: &str) -> FileChoice {
        let dialog = rfd::AsyncFileDialog::new()
            .set_title("Save copy")
            .set_file_name(name);
        let choice = dialog.save_file();
        Box::pin(async move { Some(choice.await?.path().to_owned()) })
    }

    fn devices(&self) -> Arc<dyn DeviceAccess> {
        Arc::new(SerialPorts)
    }

    fn state_directory(&self) -> Option<PathBuf> {
        let directories = directories::ProjectDirs::from("", "", crate::APP_ID)?;
        let state = directories.state_dir();
        // Windows and macOS have no directory for the state of programs.
        let state = state.unwrap_or(directories.data_local_dir());
        Some(state.to_owned())
    }

    fn backup_directory(&self) -> Option<PathBuf> {
        let directories = directories::ProjectDirs::from("", "", crate::APP_ID)?;
        Some(directories.data_dir().join("backups"))
    }
}
