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

//! Work of an update, as a value that the window gives to the thread with the port, and what
//! that thread reports back.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::SystemTime;

use nf_core::digest::Digest;
use nf_device::Failure;
use nf_device::connect::Connector;
use nf_device::observer::{Observer, Progress, Reason, Step};
use nf_device::state::State;
use nf_device::update::{
    BackupError, BackupPlace, Content, Event, ExpectedChip, Failed, InternalFiles, LoaderBoard,
    Looked, NewFile, Options, Reach, Refused, Repair, Updated, look, update,
};
use nfcp::state::ChipId;

use super::place::{directory_error, free_path};

/// Start of the target that a device reports.
const TARGET_PREFIX: &str = "nodeflight-";
/// Largest file that is read as a backup. The largest flash of a chip has 2 MiB.
const LARGEST: u64 = 64 << 20;

/// What tells the connected device from others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chip {
    Id(ChipId),
    WithoutId,
}

impl From<Option<ChipId>> for Chip {
    fn from(chip: Option<ChipId>) -> Self {
        chip.map_or(Self::WithoutId, Self::Id)
    }
}

/// Device of the connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connected {
    target: String,
    name: Option<String>,
    chip: Chip,
    build: String,
    port: PathBuf,
}

impl Connected {
    /// Takes the last state of a device. `name` is the one of its board, `None` without a valid
    /// `/int/board.nfboard`.
    pub fn new(state: &State, name: Option<String>, chip: Option<ChipId>, port: PathBuf) -> Self {
        let target = state.target.as_str();
        Self {
            target: target
                .strip_prefix(TARGET_PREFIX)
                .unwrap_or(target)
                .to_owned(),
            name,
            chip: chip.into(),
            build: state.identity.build_id.to_string(),
            port,
        }
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub fn chip(&self) -> &Chip {
        &self.chip
    }

    pub fn build(&self) -> &str {
        &self.build
    }

    pub fn port(&self) -> &Path {
        &self.port
    }
}

/// Board whose update began to change the flash and did not finish.
#[derive(Debug, Clone)]
pub struct Interrupted {
    /// Name of the board; `None` when no update has found one.
    pub name: Option<String>,
    /// Port of the firmware before the update; `None` for a board that was in the boot loader.
    pub port: Option<PathBuf>,
    /// Shared with the thread. It has the old and the new content of the flash.
    pub repair: Arc<Repair>,
}

/// Board that the user means.
#[derive(Debug, Clone)]
pub enum Board {
    Connected(Connected),
    /// In the boot loader, as a look has found it.
    Looked(Looked),
    Interrupted(Interrupted),
}

impl Board {
    pub fn target(&self) -> &str {
        match self {
            Self::Connected(connected) => &connected.target,
            Self::Looked(looked) => looked.target(),
            Self::Interrupted(interrupted) => &interrupted.repair.recovery().target,
        }
    }

    /// Returns the name of the board; `None` when it has none.
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Connected(connected) => connected.name(),
            Self::Looked(looked) => Some(looked.board()),
            Self::Interrupted(interrupted) => interrupted.name.as_deref(),
        }
    }

    /// Returns whether the board has a firmware that a backup can bring back, as far as it is
    /// known.
    pub fn has_firmware(&self) -> bool {
        match self {
            Self::Connected(_) => true,
            Self::Looked(looked) => looked.has_program(),
            Self::Interrupted(_) => false,
        }
    }

    /// Returns the port of the firmware; `None` when it is not known.
    pub fn port(&self) -> Option<&Path> {
        match self {
            Self::Connected(connected) => Some(&connected.port),
            Self::Looked(_) => None,
            Self::Interrupted(interrupted) => interrupted.port.as_deref(),
        }
    }

    /// Returns the word for the present firmware in the name of a backup.
    fn build(&self) -> &str {
        match self {
            Self::Connected(connected) => &connected.build,
            Self::Looked(looked) => looked.build_id().unwrap_or("unknown"),
            Self::Interrupted(_) => "interrupted",
        }
    }

    fn reach(&self, any_port: bool) -> Reach<'_> {
        match self {
            Self::Connected(connected) => Reach::Nfcp {
                port: &connected.port,
                any_port,
                chip: match &connected.chip {
                    Chip::Id(id) => ExpectedChip::Id(id),
                    Chip::WithoutId => ExpectedChip::WithoutId,
                },
            },
            Self::Looked(looked) => Reach::BootLoader {
                port: self.port(),
                board: LoaderBoard::Looked(looked),
            },
            Self::Interrupted(interrupted) => Reach::BootLoader {
                port: self.port(),
                board: LoaderBoard::Repair(&interrupted.repair),
            },
        }
    }
}

/// What the flash gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Output directory of a firmware build.
    Deployment {
        directory: PathBuf,
        internal: InternalFiles,
    },
    /// Backup file, with its `/int`.
    Backup { file: PathBuf },
}

impl Source {
    pub fn path(&self) -> &Path {
        match self {
            Self::Deployment { directory, .. } => directory,
            Self::Backup { file } => file,
        }
    }
}

/// Difference that the user can accept after the check has refused it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exception {
    /// Another name of the board than the one of the deployment, or none.
    BoardName,
    /// A port that is not known as the USB port of the device.
    Port,
    /// A backup of another chip.
    ChipOfBackup,
}

impl Exception {
    /// Returns the exception for a refusal; `None` when there is none.
    pub fn of(refused: &Refused) -> Option<Self> {
        match refused {
            Refused::Board { .. } | Refused::MissingBoard | Refused::MissingBoardInDeployment => {
                Some(Self::BoardName)
            }
            Refused::Port(_) => Some(Self::Port),
            Refused::Chip { .. } => Some(Self::ChipOfBackup),
            Refused::OtherChip(_)
            | Refused::Target { .. }
            | Refused::KeptInternal(_)
            | Refused::DamagedInternal
            | Refused::MissingDisk { .. }
            | Refused::OtherTarget { .. }
            | Refused::MissingTarget
            | Refused::Layout { .. }
            | Refused::OtherDevice { .. }
            | Refused::OtherBoard(_)
            | Refused::ChipUnreadable { .. }
            | Refused::UnknownUsbPort
            | Refused::UnknownRequest
            | Refused::RequestWithoutEffect
            | Refused::BootLoaderBefore
            | Refused::SeveralBootLoaders
            | Refused::MissingBootLoader
            | Refused::LostInReset
            | Refused::FlashDiffers { .. }
            | Refused::OtherBuild { .. }
            | Refused::NoAnswer { .. } => None,
        }
    }
}

/// Facts of a content that was read. Equal ones are of the same content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// Digest of the flash in the source.
    pub digest: Digest,
    pub target: String,
    /// `None` for another firmware than NodeFlight.
    pub build: Option<String>,
}

/// Reason why a source has no content to write.
#[derive(Debug)]
pub enum Unusable {
    Backup { error: BackupError, file: PathBuf },
    Failure(Failure),
}

impl Unusable {
    pub fn messages(&self) -> Vec<String> {
        match self {
            Self::Backup { error, file } => {
                vec![format!("[backup error]: {error}, {}", file.display())]
            }
            Self::Failure(failure) => failure.messages(),
        }
    }
}

/// Reads and checks what a source has. Takes too long for a frame of the window.
pub fn read(source: &Source, accepted: &[Exception]) -> Result<(Content, Summary), Unusable> {
    let content = match source {
        Source::Deployment {
            directory,
            internal,
        } => {
            let any_board = accepted.contains(&Exception::BoardName);
            Content::deployment(directory, *internal, any_board).map_err(Unusable::Failure)?
        }
        Source::Backup { file } => {
            let unusable = |error| Unusable::Backup {
                error,
                file: file.clone(),
            };
            let unreadable = |e| Unusable::Failure(Failure::Read(file.clone(), e));
            let found = fs::metadata(file).map_err(unreadable)?;
            // A device file has no end.
            if !found.is_file() || found.len() > LARGEST {
                return Err(unusable(BackupError::OtherFile));
            }
            let bytes = fs::read(file).map_err(unreadable)?;
            let any_chip = accepted.contains(&Exception::ChipOfBackup);
            Content::backup(&bytes, any_chip).map_err(unusable)?
        }
    };
    let summary = Summary {
        // Of the bytes that get written, and not of another read of the file.
        digest: content.digest(),
        target: content.target().to_owned(),
        build: content.build_id(),
    };
    Ok((content, summary))
}

/// Work that the thread with the port does for the window.
#[derive(Debug)]
pub enum Job {
    /// Reads the flash of the only board in the boot loader. Changes nothing.
    Look,
    Update(Box<UpdateJob>),
}

#[derive(Debug)]
pub struct UpdateJob {
    pub board: Board,
    pub source: Source,
    /// Content that the user has confirmed.
    pub summary: Summary,
    pub accepted: Vec<Exception>,
    /// Directory for the backup; `None` writes none.
    pub backups: Option<PathBuf>,
}

/// Request to stop a job. Clones are of the same job.
///
/// The step to the new content and the request exclude each other, so a request is either in
/// time or has no effect.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicU8>);

/// Neither a request nor the new content yet.
const OPEN: u8 = 0;
const REQUESTED: u8 = 1;
/// The write has begun, or the board has the content already.
const CLOSED: u8 = 2;

impl Cancel {
    /// Asks the job to stop at its next event. Returns `false` without any effect once the write
    /// has begun or was found to be needless: the board then has to start its content.
    pub fn request(&self) -> bool {
        self.exchange(REQUESTED) != Err(CLOSED)
    }

    pub fn is_requested(&self) -> bool {
        self.0.load(Ordering::Acquire) == REQUESTED
    }

    /// Returns whether the job stops at an event.
    fn is_due_at(&self, event: &Event) -> bool {
        match event {
            Event::Writing { .. } | Event::FlashUnchanged => self.exchange(CLOSED).is_err(),
            _ => self.is_requested(),
        }
    }

    fn exchange(&self, next: u8) -> Result<u8, u8> {
        self.0
            .compare_exchange(OPEN, next, Ordering::AcqRel, Ordering::Acquire)
    }
}

/// Stop of a job by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

/// Message of the thread about its job. `Ended` is the last one.
#[derive(Debug)]
pub enum Report {
    Event(Event),
    /// Progress of the work since the last event.
    Progress(Progress),
    Ended(Ended),
}

#[derive(Debug)]
pub enum Ended {
    Look(Result<Box<Looked>, Reason<Cancelled>>),
    Update(Result<Updated, Unfinished>),
}

/// Update without the new content on the board, or without a sign of it.
#[derive(Debug)]
pub enum Unfinished {
    /// Nothing was asked from the board.
    Unstarted(Unstarted),
    Failed(Box<Failed<Cancelled>>),
}

#[derive(Debug)]
pub enum Unstarted {
    Cancelled,
    /// The connection has ended before the thread had the job.
    Link,
    /// The source has no content to write.
    Unusable(Unusable),
    /// The source has another content than the user has confirmed.
    Changed(PathBuf),
    /// The directory for the backup cannot be created.
    Directory(PathBuf, io::Error),
    /// The backup has no place.
    Backup(Failure),
}

impl Unstarted {
    /// Returns the messages; none for a cancel.
    pub fn messages(&self) -> Vec<String> {
        match self {
            Self::Cancelled => Vec::new(),
            Self::Link => {
                vec!["[update error]: Link to device lost before start of update".to_owned()]
            }
            Self::Unusable(unusable) => unusable.messages(),
            Self::Changed(path) => vec![format!(
                "[update error]: Changed content since question, {}",
                path.display()
            )],
            Self::Directory(path, error) => vec![directory_error(path, error)],
            Self::Backup(failure) => failure.messages(),
        }
    }
}

/// Does a job on the thread of the caller, and reports each event and the end.
pub fn run<C: Connector>(
    connector: &C,
    job: &Job,
    cancel: &Cancel,
    report: &mut dyn FnMut(Report),
) {
    let mut reporter = Reporter {
        cancel,
        report,
        told: None,
    };
    let ended = match job {
        Job::Look if cancel.is_requested() => Ended::Look(Err(Reason::Stopped(Cancelled))),
        Job::Look => Ended::Look(look(connector, &mut reporter).map(Box::new)),
        Job::Update(job) => Ended::Update(job.run(connector, &mut reporter)),
    };
    report(Report::Ended(ended));
}

impl UpdateJob {
    fn run<C: Connector>(
        &self,
        connector: &C,
        reporter: &mut Reporter<'_>,
    ) -> Result<Updated, Unfinished> {
        let (content, path) = self
            .prepare(reporter.cancel)
            .map_err(Unfinished::Unstarted)?;
        let backup = match &path {
            Some(path) => BackupPlace::File(
                NewFile::new(path).map_err(|e| Unfinished::Unstarted(Unstarted::Backup(e)))?,
            ),
            None => BackupPlace::None,
        };
        let reach = self.board.reach(self.accepted.contains(&Exception::Port));
        let options = Options { reach, backup };
        update(connector, &content, options, reporter).map_err(Unfinished::Failed)
    }

    /// Reads the content and finds the place of the backup, before the board changes its state.
    fn prepare(&self, cancel: &Cancel) -> Result<(Content, Option<PathBuf>), Unstarted> {
        let (content, summary) = read(&self.source, &self.accepted).map_err(Unstarted::Unusable)?;
        if summary != self.summary {
            return Err(Unstarted::Changed(self.source.path().to_owned()));
        }
        let path = match &self.backups {
            None => None,
            Some(directory) => {
                fs::create_dir_all(directory)
                    .map_err(|error| Unstarted::Directory(directory.clone(), error))?;
                let board = self.board.name().unwrap_or(self.board.target());
                let now = SystemTime::now();
                Some(free_path(directory, board, self.board.build(), now))
            }
        };
        if cancel.is_requested() {
            return Err(Unstarted::Cancelled);
        }
        Ok((content, path))
    }
}

struct Reporter<'a> {
    cancel: &'a Cancel,
    report: &'a mut dyn FnMut(Report),
    /// Step and percentage of the last report of a progress.
    told: Option<(Step, usize)>,
}

impl Observer<Event> for Reporter<'_> {
    type Stop = Cancelled;

    fn event(&mut self, event: Event) -> Result<(), Cancelled> {
        let is_due = self.cancel.is_due_at(&event);
        // A write that does not begin is no event for the window.
        if !(is_due && matches!(event, Event::Writing { .. })) {
            (self.report)(Report::Event(event));
        }
        if is_due { Err(Cancelled) } else { Ok(()) }
    }

    fn progress(&mut self, progress: Progress) {
        let now = (progress.step, progress.done * 100 / progress.total);
        if self.told.replace(now) != Some(now) {
            (self.report)(Report::Progress(progress));
        }
    }
}
