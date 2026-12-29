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

//! `nfdevice update`.

mod backup;
mod deployment;
mod disk;
mod flash;
mod hex;
mod internal;
mod report;

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nf_device::configuration::Unreadable;
use nf_device::connect::{Connector, Port};
use nf_device::restart;
use nf_dfu::{Bus, Client as BootLoader, Error as LoaderError, Layout, UsbError};
use nfcp::state::{ChipId, LoadStatus};
use nfcp::{Client, Clock, Error, Session, Transport};

use crate::cli::UpdateArgs;
use crate::connect;
use crate::console::Console;
use crate::failure::Failure;
use crate::{Status, local, show};
use backup::Backup;
use deployment::Deployment;
use flash::{Extent, WriteCause};
use internal::Internal;
use report::{Changed, Program, Progress, State, quoted};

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

/// What the flash gets.
enum Content {
    Deployment {
        deployment: Box<Deployment>,
        internal: InternalFiles,
        /// Accepts a board with another name, or without one.
        any_board: bool,
    },
    Backup {
        path: PathBuf,
        backup: Box<Backup>,
        any_chip: bool,
    },
}

/// Treatment of the region of `/int`, which is never mixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InternalFiles {
    Keep,
    Replace,
}

/// Way to the boot loader.
enum Reach<'a, C> {
    /// Over NFCP, at a port that a firmware uses.
    Nfcp { port: Port<'a, C>, any_port: bool },
    /// The boot loader runs already.
    BootLoader {
        /// Port for the comparison at the end.
        port: Option<Port<'a, C>>,
        target: Option<&'a str>,
    },
}

/// Place of the backup that every update makes.
enum BackupPlace<'a> {
    /// New file in the current directory.
    Default,
    File(&'a Path),
}

/// What the firmware told about the device before the boot loader started.
struct Origin {
    target: String,
    board: Option<String>,
    chip: Option<ChipId>,
    build_id: String,
}

struct Job<'a, C> {
    connector: &'a C,
    content: Content,
    place: BackupPlace<'a>,
}

fn incompatible(headline: impl std::fmt::Display) -> Failure {
    Failure::refused(format!("[compatibility error]: {headline}"))
}

/// Replaces the content of the flash. After a failure, prints what the device
/// has and the ways back.
pub fn run<C: Connector>(
    arguments: &UpdateArgs,
    port: Option<&Path>,
    connector: &C,
    console: &mut Console<'_>,
) -> Result<Status, Failure> {
    let reach = if arguments.dfu {
        Reach::BootLoader {
            port: port.map(|path| Port::new(path, connector)),
            target: arguments.target.as_deref(),
        }
    } else {
        Reach::Nfcp {
            port: connect::port(port, connector)?,
            any_port: arguments.other_port,
        }
    };
    let place = match &arguments.backup {
        None => BackupPlace::Default,
        Some(path) => BackupPlace::File(check_place(path)?),
    };
    let job = Job {
        connector,
        content: Content::read(arguments)?,
        place,
    };
    let mut state = match reach {
        Reach::Nfcp { .. } => State::Silent,
        Reach::BootLoader { .. } => State::Absent,
    };
    let mut progress = Progress::default();
    let result = job.update(&reach, &mut state, &mut progress, console);
    result.map_err(|failure| {
        console.failure(&failure);
        report::print(state, &progress, &job.content.arguments(), console);
        Failure::Reported(failure.exit_code())
    })
}

/// Checks the place of the backup before the device changes its state.
fn check_place(path: &Path) -> Result<&Path, Failure> {
    let shown = path.display();
    if path.symlink_metadata().is_ok() {
        return Err(Failure::Target(format!("Existing file {shown}")));
    }
    let directory = path.parent().filter(|path| !path.as_os_str().is_empty());
    if directory.is_some_and(|directory| !directory.is_dir()) {
        return Err(Failure::Target(format!("Missing directory of {shown}")));
    }
    Ok(path)
}

impl Content {
    fn read(arguments: &UpdateArgs) -> Result<Self, Failure> {
        if let Some(path) = &arguments.restore {
            let invalid = |headline: String| {
                Failure::refused(format!("[backup error]: {headline}, {}", path.display()))
            };
            let backup = Backup::parse(&local::read(path)?).map_err(invalid)?;
            if !flash::has_start(&backup.flash) {
                return Err(invalid("Incomplete program in backup".to_owned()));
            }
            return Ok(Self::Backup {
                path: path.clone(),
                backup: Box::new(backup),
                any_chip: arguments.other_chip,
            });
        }
        let path = arguments.deployment.as_ref();
        let path = path.expect("one of the content arguments is required");
        Ok(Self::Deployment {
            deployment: Box::new(Deployment::read(path)?),
            internal: if arguments.int {
                InternalFiles::Replace
            } else {
                InternalFiles::Keep
            },
            any_board: arguments.other_board,
        })
    }

    fn target(&self) -> &str {
        match self {
            Self::Deployment { deployment, .. } => deployment.target(),
            Self::Backup { backup, .. } => &backup.target,
        }
    }

    fn layout(&self) -> &Layout {
        match self {
            Self::Deployment { deployment, .. } => &deployment.layout,
            Self::Backup { backup, .. } => &backup.layout,
        }
    }

    /// Returns the build ID of the program; `None` for another firmware.
    fn build_id(&self) -> Option<String> {
        match self {
            Self::Deployment { deployment, .. } => Some(deployment.build_id().to_owned()),
            Self::Backup { backup, .. } => backup.build_id(),
        }
    }

    /// Returns the arguments of the command line that name the content.
    fn arguments(&self) -> String {
        match self {
            Self::Deployment {
                deployment,
                internal,
                any_board,
            } => {
                let mut text = quoted(&deployment.path);
                if *internal == InternalFiles::Replace {
                    text.push_str(" --int");
                }
                if *any_board {
                    text.push_str(" --other-board");
                }
                text
            }
            Self::Backup { path, .. } => format!("--restore {}", quoted(path)),
        }
    }

    /// Returns the content of the flash that has `current` now.
    fn wanted(&self, current: &[u8]) -> Vec<u8> {
        match self {
            Self::Deployment {
                deployment,
                internal: InternalFiles::Keep,
                ..
            } => deployment.with_internal_of(current),
            Self::Deployment { deployment, .. } => deployment.whole(),
            Self::Backup { backup, .. } => backup.flash.clone(),
        }
    }

    fn check_target(&self, found: &str) -> Result<(), Failure> {
        let expected = self.target();
        if found == expected {
            return Ok(());
        }
        let source = match self {
            Self::Deployment { .. } => "deployment",
            Self::Backup { .. } => "backup",
        };
        Err(incompatible(format!(
            "Target {found} of device, {source} for {expected}"
        )))
    }

    fn check_board(&self, found: Option<&str>) -> Result<(), Failure> {
        let Self::Deployment {
            deployment,
            any_board: false,
            ..
        } = self
        else {
            return Ok(());
        };
        let headline = match (found, deployment.board()) {
            (Some(found), Some(expected)) if found == expected => return Ok(()),
            (Some(found), Some(expected)) => {
                format!("Board `{found}` of device, deployment for `{expected}`")
            }
            (None, _) => "Missing board name on device".to_owned(),
            (Some(_), None) => "Missing board name in deployment".to_owned(),
        };
        Err(incompatible(format!(
            "{headline}, --other-board accepts it"
        )))
    }

    /// Checks files of `/int` that stay against the new firmware, and prints
    /// what differs from the deployment.
    fn check_kept(&self, kept: &Internal, console: &mut Console<'_>) -> Result<(), Failure> {
        let Self::Deployment {
            deployment,
            internal: InternalFiles::Keep,
            ..
        } = self
        else {
            return Ok(());
        };
        kept.check(deployment.catalog()).map_err(|mut messages| {
            messages.push(
                "[compatibility error]: Unusable /int of device with new firmware, \
                 --int replaces it"
                    .to_owned(),
            );
            Failure::Refused(messages)
        })?;
        for message in kept.differences(&deployment.internal) {
            console.message(message);
        }
        if kept.build_id().as_deref() != Some(deployment.build_id()) {
            console.message(
                "[update info]: Kept /int/modules, descriptions of another firmware, \
                 --int replaces them",
            );
        }
        Ok(())
    }
}

impl<C: Connector> Job<'_, C> {
    fn update(
        &self,
        reach: &Reach<'_, C>,
        state: &mut State,
        progress: &mut Progress,
        console: &mut Console<'_>,
    ) -> Result<Status, Failure> {
        let (found, origin) = match reach {
            Reach::Nfcp { port, any_port } => {
                let origin = self.request(port, *any_port, state, progress, console)?;
                (self.wait(port, *any_port, state)?, Some(origin))
            }
            Reach::BootLoader { .. } => (
                single(self.connector.bus().devices()?)?.ok_or_else(missing)?,
                None,
            ),
        };
        *state = State::BootLoader(Program::Unread);
        console.line("boot loader: found")?;
        // An interrupted update leaves no firmware that runs.
        let program = match &origin {
            Some(_) => Program::Present,
            None => Program::Unread,
        };
        let mut client = self.open(&found, program, state, console)?;
        let source = match (&origin, reach) {
            (Some(origin), _) => Source::Firmware(origin),
            (None, Reach::BootLoader { target, .. }) => Source::Flash { target: *target },
            (None, Reach::Nfcp { .. }) => unreachable!("NFCP gives an origin"),
        };
        if let Err(failure) = self.replace(&mut client, source, state, progress, console) {
            // The boot loader that the command started ends with it. One that
            // the user started stays, for the command with other options.
            let is_unchanged =
                matches!(state, State::BootLoader(Program::Present | Program::Unread));
            if origin.is_some() && is_unchanged && client.leave().is_ok() {
                *state = State::Restarted;
            }
            return Err(failure);
        }
        *state = State::Complete;
        client.leave()?;
        *state = State::Started;
        self.verify(reach, origin.as_ref(), console)
    }

    /// Checks the device over NFCP and restarts it in the boot loader.
    fn request(
        &self,
        port: &Port<'_, C>,
        any_port: bool,
        state: &mut State,
        progress: &mut Progress,
        console: &mut Console<'_>,
    ) -> Result<Origin, Failure> {
        let mut client = port.client()?;
        let mut session = client.open()?;
        *state = State::Running;
        let result = self.check_device(&mut session, port, any_port, console);
        let result = result.and_then(|origin| {
            progress.target = Some(origin.target.clone());
            *state = State::Requested;
            // Sent once. The reply does not matter: the boot loader shows itself.
            session.start_boot_loader().map_err(|error| {
                *state = State::Refused;
                match error {
                    Error::Rejected { .. } => Failure::refused(
                        "[boot loader error]: Unknown request, firmware of device too old",
                    ),
                    error => error.into(),
                }
            })?;
            Ok(origin)
        });
        // The boot loader takes the first port with data, so nothing is sent to
        // a UART after the request.
        if result.is_err() {
            connect::close(session, &result);
        }
        result
    }

    /// Makes every check that is possible while the firmware runs. Changes
    /// nothing.
    fn check_device<T: Transport, K: Clock>(
        &self,
        session: &mut Session<'_, T, K>,
        port: &Port<'_, C>,
        any_port: bool,
        console: &mut Console<'_>,
    ) -> Result<Origin, Failure> {
        // The device refuses the restart during a load.
        if restart::wait_loaded(session)? == LoadStatus::Loading {
            return Err(Error::LoadTimeout.into());
        }
        let target = session.capabilities()?.target;
        let target = target.strip_prefix(TARGET_PREFIX).unwrap_or(&target);
        self.content.check_target(target)?;
        let internal = Internal::from_device(session)?;
        let origin = Origin {
            target: target.to_owned(),
            board: internal.board().map(|board| board.name),
            chip: session.chip_id()?,
            build_id: session.identity()?.build_id.to_string(),
        };
        self.content.check_board(origin.board.as_deref())?;
        if let Content::Backup {
            backup, any_chip, ..
        } = &self.content
        {
            check_chip(backup, origin.chip.as_ref(), *any_chip, console)?;
        }
        if !any_port {
            self.check_port(port.path(), origin.chip.as_ref())?;
        }
        self.content.check_kept(&internal, console)?;
        if let Content::Deployment {
            deployment,
            internal: files,
            ..
        } = &self.content
        {
            let internal = match files {
                InternalFiles::Keep => &internal,
                InternalFiles::Replace => &deployment.internal,
            };
            // A bad or missing card must not block the firmware that may be the
            // remedy. The boot button would be the only other way.
            match internal.check_disks(session, deployment.catalog())? {
                Ok(errors) => {
                    if !errors.is_empty() {
                        console.message(
                            "[update warning]: Files on card do not load with new firmware",
                        );
                    }
                    for error in errors {
                        console.message(error);
                    }
                }
                Err(Unreadable { path, error }) => {
                    let cause = error.failure();
                    let cause = cause.map_or_else(|| error.to_string(), |cause| cause.to_string());
                    console.message(format!(
                        "[update warning]: Cannot read {path}, not checked with new firmware: {cause}"
                    ));
                }
            }
        }
        if !self.connector.bus().devices()?.is_empty() {
            return Err(Failure::refused(
                "[usb error]: Unexpected device in boot loader, 0483:df11, before the update",
            ));
        }
        console.line(format!("target: {}", origin.target))?;
        console.line(format!("board: {}", origin.board.as_deref().unwrap_or("-")))?;
        console.line(format!("build: {}", origin.build_id))?;
        Ok(origin)
    }

    /// Checks that a port belongs to the USB port of the device, where the boot
    /// loader appears.
    fn check_port(&self, port: &Path, chip: Option<&ChipId>) -> Result<(), Failure> {
        let found = self.connector.usb_serial(port);
        if found.is_some() && found == chip.and_then(usb_serial) {
            return Ok(());
        }
        Err(Failure::refused(format!(
            "[port error]: Port {} not known as USB port of device, boot loader needs that one, \
             --other-port accepts it",
            port.display()
        )))
    }

    /// Waits for the boot loader after the request.
    fn wait(
        &self,
        port: &Port<'_, C>,
        any_port: bool,
        state: &mut State,
    ) -> Result<<C::Bus as Bus>::Found, Failure> {
        let clock = self.connector.clock();
        let deadline = clock.now() + START_TIME;
        while clock.now() < deadline {
            let devices = self.connector.bus().devices()?;
            if !devices.is_empty() {
                *state = State::BootLoader(Program::Unread);
            }
            if let Some(found) = single(devices)? {
                return Ok(found);
            }
            clock.sleep(POLL_TIME);
        }
        // The request can have been lost. A UART is not asked: the boot loader
        // would take it for the port to use.
        if !any_port
            && let Ok(mut client) = port.client()
            && let Ok(session) = client.open()
        {
            *state = State::Running;
            let _ = session.close();
            return Err(Failure::refused(
                "[boot loader error]: Request without effect, firmware still runs",
            ));
        }
        Err(missing())
    }

    /// Opens the boot loader that was found and brings it into its idle state.
    ///
    /// Resets the device once when these first requests stall or time out: after
    /// an interrupted write, a boot loader can answer nothing until a USB reset.
    /// `program` is what is known about the flash.
    fn open(
        &self,
        found: &<C::Bus as Bus>::Found,
        program: Program,
        state: &mut State,
        console: &mut Console<'_>,
    ) -> Result<LoaderOf<C>, Failure> {
        let bus = self.connector.bus();
        let start = |found: &<C::Bus as Bus>::Found| {
            BootLoader::new(bus.open(found)?, self.connector.clock())
        };
        let error = match self.retry(OPEN_TIME, is_early, || start(found)) {
            Err(error @ LoaderError::Usb(UsbError::Stall | UsbError::Timeout)) => error,
            result => return Ok(result?),
        };
        *state = State::Unanswered(program);
        let Some(port) = bus.port(found).filter(|_| bus.can_reset()) else {
            return Err(error.into());
        };
        console.line("boot loader: no answer, USB reset")?;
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
            LoaderError::Usb(UsbError::Disconnected) => Failure::refused(
                "[usb error]: Missing device at same USB port after USB reset, 0483:df11",
            ),
            error => error.into(),
        })?;
        *state = State::BootLoader(Program::Unread);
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

    /// Checks the device, writes the backup, and replaces the content of the
    /// flash.
    fn replace(
        &self,
        client: &mut LoaderOf<C>,
        source: Source<'_>,
        state: &mut State,
        progress: &mut Progress,
        console: &mut Console<'_>,
    ) -> Result<(), Failure> {
        let layout = client.layout().clone();
        if layout != *self.content.layout() {
            return Err(incompatible(format!(
                "Expected flash {}, found {layout} in boot loader",
                self.content.layout()
            )));
        }
        let size = layout.size() / 1024;
        console.line(format!("flash: reading {size} KiB"))?;
        let current = client.read(0..layout.size())?;
        let program = if flash::has_start(&current) {
            Program::Present
        } else {
            Program::Missing
        };
        *state = State::BootLoader(program);
        let (target, board, chip_id) = match source {
            Source::Firmware(origin) => {
                if flash::build_id(&current).as_ref() != Some(&origin.build_id) {
                    return Err(incompatible(format!(
                        "Expected build ID {} in flash, boot loader of another device",
                        origin.build_id
                    )));
                }
                let chip = origin.chip.as_ref().map(ToString::to_string);
                (origin.target.clone(), origin.board.clone(), chip)
            }
            Source::Flash { target } => {
                let (target, board) = self.identify(&current, &layout, target, console)?;
                (target, board, None)
            }
        };
        progress.target = Some(target.clone());
        let backup = Backup {
            target,
            board,
            chip_id,
            layout,
            flash: current,
        };
        let path = self.save(&backup)?;
        console.line(format!("backup: {}", path.display()))?;
        let current = &backup.flash;
        if program == Program::Present {
            progress.backup = Some(path);
        } else {
            console.message("[update info]: Incomplete program in backup, not for --restore");
        }

        let wanted = self.content.wanted(current);
        match flash::changed_sectors(client.layout(), current, &wanted) {
            0 => console.line("flash: unchanged")?,
            count => console.line(format!("flash: writing {count} sectors, keep USB cable in"))?,
        }
        flash::replace(client, current, &wanted).map_err(|error| {
            *state = match error.extent {
                Extent::Unchanged => State::BootLoader(program),
                Extent::Unknown => State::Changing(Changed::Unknown),
                Extent::Incomplete => State::Changing(Changed::Incomplete),
            };
            match error.cause {
                WriteCause::BootLoader(error) => error.into(),
                WriteCause::Differs(address) => Failure::refused(format!(
                    "[flash error]: Other content than written at 0x{address:08x}, \
                     write protection possible"
                )),
            }
        })?;
        // The device counts as changed from here on, also without the output.
        *state = State::Complete;
        console.line("flash: verified")
    }

    /// Returns target and board from the disk in the flash and the option, and
    /// makes the checks that NFCP allows in the other case.
    fn identify(
        &self,
        current: &[u8],
        layout: &Layout,
        option: Option<&str>,
        console: &mut Console<'_>,
    ) -> Result<(String, Option<String>), Failure> {
        let is_kept = |internal: &InternalFiles| *internal == InternalFiles::Keep;
        let kept = match &self.content {
            Content::Deployment {
                deployment,
                internal,
                ..
            } if is_kept(internal) => Some(deployment),
            _ => None,
        };
        let disk = match kept {
            Some(deployment) => {
                let region = deployment.internal_region(current);
                let disk = Internal::from_flash(region)?;
                Some(disk.ok_or_else(|| {
                    incompatible(format!(
                        "Missing disk of NodeFlight in flash, \
                         first installation or interrupted --int needs --int --target {}",
                        deployment.target()
                    ))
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
                return Err(incompatible(format!(
                    "Target {} in /int of device, other than --target {option}",
                    board.target
                )));
            }
            (Some(board), _) => board.target.clone(),
            (None, Some(option)) => option.to_owned(),
            (None, None) => {
                return Err(incompatible(
                    "Missing target in /int of device, needs --target",
                ));
            }
        };
        self.content.check_target(&target)?;
        let name = found.map(|board| board.name);
        // A first installation and an interrupted replacement of `/int` have no
        // name to compare: `--target` stands for it.
        if name.is_some() || option.is_none() || kept.is_some() {
            self.content.check_board(name.as_deref())?;
        }
        if let Some(disk) = &disk {
            self.content.check_kept(disk, console)?;
        }
        if let Content::Backup { backup, .. } = &self.content
            && backup.chip_id.is_some()
        {
            console.message("[update info]: Chip ID not compared, unknown in boot loader");
        }
        console.line(format!("target: {target}"))?;
        console.line(format!("board: {}", name.as_deref().unwrap_or("-")))?;
        console.line(format!(
            "build: {}",
            flash::build_id(current).as_deref().unwrap_or("-")
        ))?;
        Ok((target, name))
    }

    /// Writes the backup and returns its path. Never replaces a file.
    fn save(&self, backup: &Backup) -> Result<PathBuf, Failure> {
        let file = backup.encode();
        let path = match self.place {
            BackupPlace::File(path) => path.to_owned(),
            BackupPlace::Default => {
                let name = backup::file_name(&backup.target, &file);
                std::env::current_dir().unwrap_or_default().join(name)
            }
        };
        match local::create(&path, &file) {
            Ok(()) => Ok(path),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                // The default name has a digest of the content.
                let is_same = std::fs::read(&path).is_ok_and(|found| found == file);
                if is_same {
                    return Ok(path);
                }
                let shown = path.display();
                Err(Failure::Target(format!("Existing file {shown}")))
            }
            Err(error) => Err(Failure::Write(path, error)),
        }
    }

    /// Compares the build ID after the start of the new content.
    fn verify(
        &self,
        reach: &Reach<'_, C>,
        origin: Option<&Origin>,
        console: &mut Console<'_>,
    ) -> Result<Status, Failure> {
        let (Reach::Nfcp { port, .. }
        | Reach::BootLoader {
            port: Some(port), ..
        }) = reach
        else {
            console.message("[update info]: Start not checked over NFCP, needs --port");
            return Ok(Status::Success);
        };
        let Some(expected) = self.content.build_id() else {
            console.message("[update info]: Start not checked over NFCP, other firmware");
            return Ok(Status::Success);
        };
        let chip = origin.and_then(|origin| origin.chip.as_ref());
        let clock = self.connector.clock();
        let deadline = clock.now() + RETURN_TIME;
        while clock.now() < deadline {
            // Another firmware can give its port another name.
            let mut paths = vec![port.path().to_owned()];
            if let Some(serial) = chip.and_then(usb_serial) {
                paths.extend(self.connector.ports_of(&serial));
            }
            for path in paths {
                if let Some(returned) = self.ask(&path, chip) {
                    if path != port.path() {
                        console.line(format!("port: {}", path.display()))?;
                    }
                    console.line(format!("load: {}", show::load(&returned.load)))?;
                    if returned.build_id != expected {
                        return Err(Failure::refused(format!(
                            "[update error]: Expected build ID {expected}, found {} after start",
                            returned.build_id
                        )));
                    }
                    console.line(format!("updated: {expected}"))?;
                    return Ok(match returned.load {
                        LoadStatus::Complete => Status::Success,
                        _ => Status::Findings,
                    });
                }
            }
            clock.sleep(POLL_TIME);
        }
        Err(Failure::refused(format!(
            "[update error]: No answer over NFCP within {} s after start",
            RETURN_TIME.as_secs()
        )))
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

/// Answer of the device after its start.
struct Returned {
    load: LoadStatus,
    build_id: String,
}

/// Source of target and board of the device in the boot loader.
enum Source<'a> {
    Firmware(&'a Origin),
    Flash { target: Option<&'a str> },
}

/// Client of the devices of a connector.
type LoaderOf<C> = BootLoader<<<C as Connector>::Bus as Bus>::Device, <C as Connector>::Clock>;

/// Returns the only device; `None` without one. Nothing tells several apart.
fn single<T>(mut devices: Vec<T>) -> Result<Option<T>, Failure> {
    if devices.len() > 1 {
        return Err(Failure::refused(
            "[usb error]: Several devices in boot loader, 0483:df11, expected one",
        ));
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

fn missing() -> Failure {
    Failure::refused("[usb error]: Missing device in boot loader, 0483:df11")
}

/// Checks that a backup is of the chip.
fn check_chip(
    backup: &Backup,
    found: Option<&ChipId>,
    any_chip: bool,
    console: &mut Console<'_>,
) -> Result<(), Failure> {
    let (Some(expected), Some(found)) = (&backup.chip_id, found) else {
        console.message("[update info]: Chip ID not compared, missing in backup or device");
        return Ok(());
    };
    let found = found.to_string();
    if any_chip || found == *expected {
        return Ok(());
    }
    Err(incompatible(format!(
        "Chip ID {found} of device, backup of {expected}, --other-chip accepts it"
    )))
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
