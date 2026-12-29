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

//! Replacement of the firmware over the boot loader in the ROM of the chip.

mod backup;
mod chip;
mod content;
mod deployment;
mod disk;
mod event;
mod flash;
mod hex;
mod internal;
mod left;
mod meter;
mod refused;

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nf_dfu::{Bus, Client as BootLoader, Error as LoaderError, Layout, UsbError};
use nfcp::state::{ChipId, LoadStatus};
use nfcp::{Client, Clock, Error, Session, Transport};

pub use backup::BackupError;
pub use chip::ExpectedChip;
pub use content::{Content, InternalFiles};
pub use event::{ChipUnknown, Event, Unchecked, Updated};
pub(crate) use internal::Internal;
pub use internal::{Difference, DifferenceKind, Unusable};
pub use left::{Changed, Left, Program, Recovery};
pub use refused::{DeploymentError, Inconsistency, OtherChip, Part, Refused, Source};

use crate::connect::{self, Connector, Port};
use crate::failure::Failure;
use crate::observer::{Observer, Reason, Step};
use crate::port::PortIdentity;
use crate::{local, restart};
use backup::Backup;
use content::Kind;
use flash::{Extent, WriteCause};
use meter::Meter;

/// Start of the target that a device reports.
const TARGET_PREFIX: &str = "nodeflight-";

/// Time for the boot loader to appear on the USB bus. Boards took 0.6 s.
const START_TIME: Duration = Duration::from_secs(10);

/// Time for a device that is there to become usable: the rules of the system
/// for its access apply shortly after it appears.
const OPEN_TIME: Duration = Duration::from_secs(3);

/// Time for the boot loader to come back and to become usable after a USB reset.
const RESET_TIME: Duration = Duration::from_secs(10);

/// Time for the new firmware to answer.
const RETURN_TIME: Duration = Duration::from_secs(20);

const POLL_TIME: Duration = Duration::from_millis(100);

/// Choices of the user for an update.
#[derive(Debug, Clone, Copy)]
pub struct Options<'a> {
    /// Way to the boot loader.
    pub reach: Reach<'a>,
    /// Place of the backup.
    pub backup: BackupPlace<'a>,
}

/// Way to the boot loader.
#[derive(Debug, Clone, Copy)]
pub enum Reach<'a> {
    /// By a request over NFCP.
    Nfcp {
        /// Port that the firmware uses.
        port: &'a Path,
        /// Accepts a port that is not known as the USB port of the device.
        any_port: bool,
        /// Device that the caller means. Another one at the port stays as it is.
        chip: ExpectedChip<'a>,
    },
    /// The boot loader runs already.
    BootLoader {
        /// Port for the comparison at the end; `None` leaves it out.
        port: Option<&'a Path>,
        /// Target of the device, for a flash that does not tell it.
        target: Option<&'a str>,
    },
}

/// Place of the backup of the flash.
#[derive(Debug, Clone, Copy)]
pub enum BackupPlace<'a> {
    /// No file. The update has no way back to the present firmware.
    None,
    /// New file in this directory, whose name has the target and the digest.
    Directory(&'a Path),
    /// File with a name of the user.
    File(NewFile<'a>),
}

/// Path of a file that did not exist at the time of the check.
#[derive(Debug, Clone, Copy)]
pub struct NewFile<'a>(&'a Path);

impl<'a> NewFile<'a> {
    /// Checks the place of a file, so that an update fails before the device
    /// changes its state.
    pub fn new(path: &'a Path) -> Result<Self, Failure> {
        if path.symlink_metadata().is_ok() {
            return Err(Failure::ExistingFile(path.to_owned()));
        }
        let directory = path.parent().filter(|path| !path.as_os_str().is_empty());
        if directory.is_some_and(|directory| !directory.is_dir()) {
            return Err(Failure::MissingDirectory(path.to_owned()));
        }
        Ok(Self(path))
    }
}

/// End of an update after which the device may not run the new content.
#[derive(Debug)]
pub struct Failed<S> {
    /// Why the update ended.
    pub reason: Reason<S>,
    /// What the device has now.
    pub left: Left,
}

/// Source of target and board of the device in the boot loader.
enum Origin<'a> {
    /// The firmware that the boot loader was requested from.
    Firmware(Firmware),
    /// The flash, and the target that the user names.
    Flash { target: Option<&'a str> },
}

impl Origin<'_> {
    fn firmware(&self) -> Option<&Firmware> {
        match self {
            Self::Firmware(firmware) => Some(firmware),
            Self::Flash { .. } => None,
        }
    }
}

/// What the firmware told about the device before the boot loader started.
struct Firmware {
    /// Port at which it answered.
    port: PortIdentity,
    target: String,
    board: Option<String>,
    chip: Option<ChipId>,
    build_id: String,
}

struct Job<'a, C> {
    connector: &'a C,
    content: &'a Content,
    options: Options<'a>,
}

/// Replaces the content of the flash, and starts it.
///
/// Leaves the boot loader for the old firmware after a refusal, when the update
/// started it.
pub fn update<C: Connector, O: Observer<Event>>(
    connector: &C,
    content: &Content,
    options: Options<'_>,
    observer: &mut O,
) -> Result<Updated, Box<Failed<O::Stop>>> {
    let mut left = match options.reach {
        Reach::Nfcp { .. } => Left::Silent,
        Reach::BootLoader { .. } => Left::Absent,
    };
    let job = Job {
        connector,
        content,
        options,
    };
    let result = job.update(&mut left, observer);
    result.map_err(|reason| {
        if let Reason::Failed(failure) = &reason {
            observer.failed(failure);
        }
        Box::new(Failed { reason, left })
    })
}

/// Passes an event on.
fn tell<O: Observer<Event>>(observer: &mut O, event: Event) -> Result<(), Reason<O::Stop>> {
    observer.event(event).map_err(Reason::Stopped)
}

impl<C: Connector> Job<'_, C> {
    fn update<O: Observer<Event>>(
        &self,
        left: &mut Left,
        observer: &mut O,
    ) -> Result<Updated, Reason<O::Stop>> {
        let (found, source) = match self.options.reach {
            Reach::Nfcp {
                port,
                any_port,
                chip,
            } => {
                let port = Port::new(port, self.connector);
                let origin = self.request(&port, any_port, chip, left, observer)?;
                let found = self.wait(any_port, &origin, left)?;
                (found, Origin::Firmware(origin))
            }
            Reach::BootLoader { target, .. } => {
                let found = single(self.connector.bus().devices()?)?;
                let found = found.ok_or(Refused::MissingBootLoader)?;
                (found, Origin::Flash { target })
            }
        };
        let firmware = source.firmware();
        let target = firmware.map(|firmware| firmware.target.clone());
        *left = Left::BootLoader {
            program: Program::Unread,
            target,
        };
        tell(observer, Event::BootLoaderFound)?;
        let mut client = self.open(&found, firmware, left, observer)?;
        let recovery = match self.replace(&mut client, &source, left, observer) {
            Ok(recovery) => recovery,
            Err(reason) => {
                // The boot loader that the update started ends with it. One that
                // the user started stays, for an update with other options.
                let is_unchanged = matches!(
                    left,
                    Left::BootLoader {
                        program: Program::Present | Program::Unread,
                        ..
                    }
                );
                if firmware.is_some() && is_unchanged && client.leave().is_ok() {
                    *left = Left::Restarted;
                }
                return Err(reason);
            }
        };
        client.leave()?;
        *left = Left::Started(recovery);
        self.verify(firmware, observer)
    }

    /// Checks the device over NFCP and restarts it in the boot loader.
    fn request<O: Observer<Event>>(
        &self,
        port: &Port<'_, C>,
        any_port: bool,
        chip: ExpectedChip<'_>,
        left: &mut Left,
        observer: &mut O,
    ) -> Result<Firmware, Reason<O::Stop>> {
        let mut client = port.client()?;
        let mut session = client.open()?;
        *left = Left::Running;
        let result = self.check_device(&mut session, port, any_port, chip, observer);
        let result = result.and_then(|firmware| {
            let target = firmware.target.clone();
            *left = Left::Requested { target };
            // Sent once. The reply does not matter: the boot loader shows itself.
            session.start_boot_loader().map_err(|error| {
                let target = firmware.target.clone();
                *left = Left::Refused { target };
                match error {
                    Error::Rejected { .. } => Refused::UnknownRequest.into(),
                    error => Failure::from(error),
                }
            })?;
            Ok(firmware)
        });
        // The boot loader takes the first port with data, so nothing is sent to
        // a UART after the request.
        if let Err(reason) = &result {
            connect::close(session, reason.device_error());
        }
        result
    }

    /// Makes every check that is possible while the firmware runs. Changes
    /// nothing.
    fn check_device<T: Transport, K: Clock, O: Observer<Event>>(
        &self,
        session: &mut Session<'_, T, K>,
        port: &Port<'_, C>,
        any_port: bool,
        expected: ExpectedChip<'_>,
        observer: &mut O,
    ) -> Result<Firmware, Reason<O::Stop>> {
        // First, so that another device is reported as such and not by a
        // property that differs as well.
        let chip = session.chip_id()?;
        expected.check(chip.as_ref(), observer)?;
        // The device refuses the restart during a load.
        if restart::wait_loaded(session)? == LoadStatus::Loading {
            return Err(Error::LoadTimeout.into());
        }
        let target = session.capabilities()?.target;
        let target = target.strip_prefix(TARGET_PREFIX).unwrap_or(&target);
        self.content.check_target(target)?;
        let internal = Internal::from_device(session)?;
        let firmware = Firmware {
            port: port.identity(),
            target: target.to_owned(),
            board: internal.board().map(|board| board.name),
            chip,
            build_id: session.identity()?.build_id.to_string(),
        };
        self.content.check_board(firmware.board.as_deref())?;
        self.content.check_chip(firmware.chip.as_ref(), observer)?;
        if !any_port {
            self.check_port(port.path(), firmware.chip.as_ref())?;
        }
        self.content.check_kept(&internal, observer)?;
        if let Kind::Deployment {
            deployment,
            internal: files,
            ..
        } = &self.content.0
        {
            let internal = match files {
                InternalFiles::Keep => &internal,
                InternalFiles::Replace => &deployment.internal,
            };
            // A bad or missing card must not block the firmware that may be the
            // remedy. The boot button would be the only other way.
            match internal.check_disks(session, deployment.catalog())? {
                Ok(errors) if errors.is_empty() => {}
                Ok(errors) => tell(observer, Event::CardErrors(errors))?,
                Err(unreadable) => tell(observer, Event::CardUnreadable(unreadable))?,
            }
        }
        if !self.connector.bus().devices()?.is_empty() {
            return Err(Refused::BootLoaderBefore.into());
        }
        let event = Event::Device {
            target: firmware.target.clone(),
            board: firmware.board.clone(),
            build_id: Some(firmware.build_id.clone()),
        };
        tell(observer, event)?;
        Ok(firmware)
    }

    /// Checks that a port belongs to the USB port of the device, where the boot
    /// loader appears.
    fn check_port(&self, port: &Path, chip: Option<&ChipId>) -> Result<(), Refused> {
        let found = self.connector.usb_serial(port);
        if found.is_some() && found == chip.and_then(usb_serial) {
            return Ok(());
        }
        Err(Refused::Port(port.to_owned()))
    }

    /// Waits for the boot loader after the request.
    fn wait(
        &self,
        any_port: bool,
        firmware: &Firmware,
        left: &mut Left,
    ) -> Result<<C::Bus as Bus>::Found, Failure> {
        let clock = self.connector.clock();
        let deadline = clock.now() + START_TIME;
        while clock.now() < deadline {
            let devices = self.connector.bus().devices()?;
            if !devices.is_empty() {
                *left = Left::BootLoader {
                    program: Program::Unread,
                    target: Some(firmware.target.clone()),
                };
            }
            if let Some(found) = single(devices)? {
                return Ok(found);
            }
            clock.sleep(POLL_TIME);
        }
        // The request can have been lost. A UART is not asked: the boot loader
        // would take it for the port to use.
        if !any_port && self.is_running(firmware) {
            *left = Left::Running;
            return Err(Refused::RequestWithoutEffect.into());
        }
        Err(Refused::MissingBootLoader.into())
    }

    /// Reports whether the firmware answers at a port that its device can be at.
    fn is_running(&self, firmware: &Firmware) -> bool {
        let paths = firmware.port.paths(self.connector).unwrap_or_default();
        paths.iter().any(|path| {
            let Ok(mut client) = Port::new(path, self.connector).client() else {
                return false;
            };
            let Ok(mut session) = client.open() else {
                return false;
            };
            let is_own = session.check_chip(firmware.chip.as_ref()).is_ok();
            let _ = session.close();
            is_own
        })
    }

    /// Opens the boot loader that was found and brings it into its idle state.
    ///
    /// Resets the device once when these first requests stall or time out: after
    /// an interrupted write, a boot loader can answer nothing until a USB reset.
    /// `firmware` is the one that the boot loader was requested from.
    fn open<O: Observer<Event>>(
        &self,
        found: &<C::Bus as Bus>::Found,
        firmware: Option<&Firmware>,
        left: &mut Left,
        observer: &mut O,
    ) -> Result<LoaderOf<C>, Reason<O::Stop>> {
        let bus = self.connector.bus();
        let start = |found: &<C::Bus as Bus>::Found| {
            BootLoader::new(bus.open(found)?, self.connector.clock())
        };
        let error = match self.retry(OPEN_TIME, is_early, || start(found)) {
            Err(error @ LoaderError::Usb(UsbError::Stall | UsbError::Timeout)) => error,
            result => return Ok(result?),
        };
        let target = firmware.map(|firmware| firmware.target.clone());
        *left = Left::Unanswered {
            // An interrupted update leaves no firmware that runs.
            program: match firmware {
                Some(_) => Program::Present,
                None => Program::Unread,
            },
            target: target.clone(),
        };
        let Some(port) = bus.port(found).filter(|_| bus.can_reset()) else {
            return Err(error.into());
        };
        tell(observer, Event::BootLoaderReset)?;
        bus.reset(found)?;
        // The interface is missing until the system has configured the device.
        let is_early = |error: &UsbError| is_early(error) || *error == UsbError::MissingInterface;
        let client = self.retry(RESET_TIME, is_early, || {
            let devices = bus.devices()?;
            let mut devices = devices.iter();
            match devices.find(|device| bus.port(device).as_ref() == Some(&port)) {
                Some(found) => start(found),
                None => Err(UsbError::Disconnected.into()),
            }
        });
        let client = client.map_err(|error| match error {
            LoaderError::Usb(UsbError::Disconnected) => Refused::LostInReset.into(),
            error => Failure::from(error),
        })?;
        *left = Left::BootLoader {
            program: Program::Unread,
            target,
        };
        Ok(client)
    }

    /// Repeats `start` for a time while the device is not usable yet.
    fn retry(
        &self,
        time: Duration,
        is_early: impl Fn(&UsbError) -> bool,
        start: impl Fn() -> Result<LoaderOf<C>, LoaderError>,
    ) -> Result<LoaderOf<C>, LoaderError> {
        let clock = self.connector.clock();
        let deadline = clock.now() + time;
        loop {
            match start() {
                Err(LoaderError::Usb(error)) if is_early(&error) && clock.now() < deadline => {
                    clock.sleep(POLL_TIME);
                }
                result => return result,
            }
        }
    }

    /// Checks the device, writes the backup if it has a place, and replaces the
    /// content of the flash.
    fn replace<O: Observer<Event>>(
        &self,
        client: &mut LoaderOf<C>,
        origin: &Origin<'_>,
        left: &mut Left,
        observer: &mut O,
    ) -> Result<Recovery, Reason<O::Stop>> {
        let layout = client.layout().clone();
        if layout != *self.content.layout() {
            let expected = self.content.layout().clone();
            let found = layout;
            return Err(Refused::Layout { expected, found }.into());
        }
        let bytes = layout.size();
        tell(observer, Event::Reading { bytes })?;
        let mut report = |progress| observer.progress(progress);
        let mut reading = Meter::new(Step::Read, bytes, &mut report);
        let current = client.read_with(0..bytes, |length| reading.advance(length))?;
        let program = if flash::has_start(&current) {
            Program::Present
        } else {
            Program::Missing
        };
        *left = Left::BootLoader {
            program,
            target: origin.firmware().map(|firmware| firmware.target.clone()),
        };
        let (target, board, chip_id) = match origin {
            Origin::Firmware(firmware) => {
                if flash::build_id(&current).as_ref() != Some(&firmware.build_id) {
                    let expected = firmware.build_id.clone();
                    return Err(Refused::OtherDevice { expected }.into());
                }
                let chip = firmware.chip.as_ref().map(ToString::to_string);
                (firmware.target.clone(), firmware.board.clone(), chip)
            }
            Origin::Flash { target } => {
                let (target, board) = self.identify(&current, &layout, *target, observer)?;
                (target, board, None)
            }
        };
        *left = Left::BootLoader {
            program,
            target: Some(target.clone()),
        };
        let present = Backup {
            target: target.clone(),
            board,
            chip_id,
            layout,
            flash: current,
        };
        let path = self.save(&present)?;
        let is_complete = program == Program::Present;
        let event = match &path {
            Some(path) => Event::BackupWritten {
                path: path.clone(),
                is_complete,
            },
            None => Event::BackupLeftOut { is_complete },
        };
        tell(observer, event)?;
        let recovery = Recovery {
            target,
            backup: path.filter(|_| is_complete),
        };

        let current = &present.flash;
        let wanted = self.content.wanted(current);
        let event = match flash::changed_sectors(client.layout(), current, &wanted) {
            0 => Event::FlashUnchanged,
            sectors => Event::Writing { sectors },
        };
        tell(observer, event)?;
        let mut report = |progress| observer.progress(progress);
        flash::replace(client, current, &wanted, &mut report).map_err(|error| {
            let changing = |changed| Left::Changing {
                changed,
                recovery: recovery.clone(),
            };
            match error.extent {
                // As before the write.
                Extent::Unchanged => {}
                Extent::Unknown => *left = changing(Changed::Unknown),
                Extent::Incomplete => *left = changing(Changed::Incomplete),
            }
            match error.cause {
                WriteCause::BootLoader(error) => Failure::from(error),
                WriteCause::Differs(address) => Refused::FlashDiffers { address }.into(),
            }
        })?;
        // The device counts as changed from here on, also when the observer stops.
        *left = Left::Complete;
        tell(observer, Event::FlashVerified)?;
        Ok(recovery)
    }

    /// Returns target and board from the disk in the flash and the option, and
    /// makes the checks that NFCP allows in the other case.
    fn identify<O: Observer<Event>>(
        &self,
        current: &[u8],
        layout: &Layout,
        option: Option<&str>,
        observer: &mut O,
    ) -> Result<(String, Option<String>), Reason<O::Stop>> {
        let kept = match &self.content.0 {
            Kind::Deployment {
                deployment,
                internal: InternalFiles::Keep,
                ..
            } => Some(deployment),
            _ => None,
        };
        let disk = match kept {
            Some(deployment) => {
                let region = deployment.internal_region(current);
                let disk = Internal::from_flash(region)?;
                Some(disk.ok_or_else(|| Refused::MissingDisk {
                    target: deployment.target().to_owned(),
                })?)
            }
            // The region is not used, so its damage does not matter.
            None => layout.sectors().find_map(|sector| {
                let region = &current[sector.offsets(layout).start..];
                Internal::from_flash(region).ok().flatten()
            }),
        };
        let found = disk.as_ref().and_then(Internal::board);
        let target = match (&found, option) {
            (Some(board), Some(option)) if board.target != option => {
                return Err(Refused::OtherTarget {
                    found: board.target.clone(),
                    given: option.to_owned(),
                }
                .into());
            }
            (Some(board), _) => board.target.clone(),
            (None, Some(option)) => option.to_owned(),
            (None, None) => return Err(Refused::MissingTarget.into()),
        };
        self.content.check_target(&target)?;
        let name = found.map(|board| board.name);
        // A first installation and an interrupted replacement of `/int` have no
        // name to compare: the target of the user stands for it.
        if name.is_some() || option.is_none() || kept.is_some() {
            self.content.check_board(name.as_deref())?;
        }
        if let Some(disk) = &disk {
            self.content.check_kept(disk, observer)?;
        }
        if let Kind::Backup { backup, .. } = &self.content.0
            && backup.chip_id.is_some()
        {
            tell(observer, Event::ChipNotCompared(ChipUnknown::BootLoader))?;
        }
        let event = Event::Device {
            target: target.clone(),
            board: name.clone(),
            build_id: flash::build_id(current),
        };
        tell(observer, event)?;
        Ok((target, name))
    }

    /// Writes the backup and returns its path; `None` without a place. Never
    /// replaces a file.
    fn save(&self, backup: &Backup) -> Result<Option<PathBuf>, Failure> {
        let (path, file) = match self.options.backup {
            BackupPlace::None => return Ok(None),
            BackupPlace::File(NewFile(path)) => (path.to_owned(), backup.encode()),
            BackupPlace::Directory(directory) => {
                let file = backup.encode();
                let name = backup::file_name(&backup.target, &file);
                (directory.join(name), file)
            }
        };
        match local::create(&path, &file) {
            Ok(()) => Ok(Some(path)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                // The default name has a digest of the content.
                let is_same = std::fs::read(&path).is_ok_and(|found| found == file);
                if is_same {
                    return Ok(Some(path));
                }
                Err(Failure::ExistingFile(path))
            }
            Err(error) => Err(Failure::Write(path, error)),
        }
    }

    /// Compares the build ID after the start of the new content.
    fn verify<O: Observer<Event>>(
        &self,
        firmware: Option<&Firmware>,
        observer: &mut O,
    ) -> Result<Updated, Reason<O::Stop>> {
        let (Reach::Nfcp { port, .. }
        | Reach::BootLoader {
            port: Some(port), ..
        }) = self.options.reach
        else {
            return not_checked(observer, Unchecked::UnknownPort);
        };
        let Some(expected) = self.content.build_id() else {
            return not_checked(observer, Unchecked::OtherFirmware);
        };
        let chip = firmware.and_then(|firmware| firmware.chip.as_ref());
        let clock = self.connector.clock();
        let deadline = clock.now() + RETURN_TIME;
        while clock.now() < deadline {
            let mut paths = match firmware {
                Some(firmware) => firmware.port.paths(self.connector).unwrap_or_default(),
                // Nothing but the path is known of a device that was in the boot loader.
                None => vec![port.to_owned()],
            };
            // Another firmware can use another interface.
            if let Some(serial) = chip.and_then(usb_serial) {
                let resolve = |path: &PathBuf| self.connector.resolve(path);
                let known: Vec<PathBuf> = paths.iter().map(resolve).collect();
                let ports = self.connector.ports_of(&serial).into_iter();
                paths.extend(ports.filter(|port| !known.contains(&resolve(port))));
            }
            for port in paths {
                if let Some(Returned { load, build_id }) = self.ask(&port, chip) {
                    let event = Event::Answered {
                        port,
                        load: load.clone(),
                    };
                    tell(observer, event)?;
                    if build_id != expected {
                        let found = build_id;
                        return Err(Refused::OtherBuild { expected, found }.into());
                    }
                    tell(observer, Event::Confirmed { build_id })?;
                    return Ok(Updated::Running(load));
                }
            }
            clock.sleep(POLL_TIME);
        }
        let within = RETURN_TIME;
        Err(Refused::NoAnswer { within }.into())
    }

    /// Asks the device at a port. `None` without an answer, or for another chip.
    fn ask(&self, path: &Path, chip: Option<&ChipId>) -> Option<Returned> {
        let transport = self.connector.open(path).ok()?;
        let mut client = Client::new(transport, self.connector.clock());
        let mut session = client.open().ok()?;
        let mut ask = || -> Result<Option<Returned>, Error> {
            if chip.is_some() && session.chip_id()?.as_ref() != chip {
                return Ok(None);
            }
            let load = restart::wait_loaded(&mut session)?;
            let build_id = session.identity()?.build_id.to_string();
            Ok(Some(Returned { load, build_id }))
        };
        let returned = ask().ok().flatten();
        let _ = session.close();
        returned
    }
}

/// Ends an update whose start is not checked.
fn not_checked<O: Observer<Event>>(
    observer: &mut O,
    reason: Unchecked,
) -> Result<Updated, Reason<O::Stop>> {
    tell(observer, Event::StartNotChecked(reason))?;
    Ok(Updated::NotChecked(reason))
}

/// Answer of the device after its start.
struct Returned {
    load: LoadStatus,
    build_id: String,
}

/// Client of the devices of a connector.
type LoaderOf<C> = BootLoader<<<C as Connector>::Bus as Bus>::Device, <C as Connector>::Clock>;

/// Returns the only device; `None` without one. Nothing tells several apart.
fn single<T>(mut devices: Vec<T>) -> Result<Option<T>, Refused> {
    if devices.len() > 1 {
        return Err(Refused::SeveralBootLoaders);
    }
    Ok(devices.pop())
}

/// Reports whether an error is one of a device that is not usable yet.
fn is_early(error: &UsbError) -> bool {
    matches!(
        error,
        UsbError::Access | UsbError::Busy | UsbError::Disconnected
    )
}

/// Returns the USB serial number that the firmware gives a chip: the three words
/// of its ID, the last one first. `None` for an ID of another form.
fn usb_serial(chip: &ChipId) -> Option<String> {
    let (words, rest) = chip.as_bytes().as_chunks::<4>();
    let &[a, b, c] = words else {
        return None;
    };
    let [a, b, c] = [a, b, c].map(u32::from_le_bytes);
    rest.is_empty().then(|| format!("{c:08X}{b:08X}{a:08X}"))
}
