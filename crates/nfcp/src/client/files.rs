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

//! Transfers and changes of files.

use std::time::Duration;

use super::Session;
use crate::clock::Clock;
use crate::error::{Error, Failure, ReplaceError, ReplaceOutcome};
use crate::file::{
    Attributes, Checksum, Close, DevicePath, Directory, Entry, Existing, Export, List,
    MAX_CHECKSUM_RANGE, MakeDirectory, Mode, Open, READ_OVERHEAD, Read, Remove, Rename, Stat,
    VolumeName, WRITE_OVERHEAD, Write,
};
use crate::transport::Transport;

/// Largest chunk of a transfer. A frame of twice the size, with every byte
/// stuffed, takes 0.4 s at 230400 baud and stays within the reply timeout.
const MAX_CHUNK: u16 = 4096;

/// Time for a restarted device to load its configuration, during which it
/// refuses changes of files.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(10);

/// Number of attempts of a request that only a restarted device refuses.
const SETTLE_ATTEMPTS: u32 = 3;

/// Comparison of a stored file with local data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparison {
    Same,
    /// The range that starts at `offset` is the first with a difference.
    Differs {
        offset: u32,
    },
}

/// Checked file under a temporary name, from
/// [`Session::stage_file`]. [`Session::commit_file`] gives it the name of its
/// target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedFile {
    temporary: DevicePath,
    target: DevicePath,
    /// The target existed when the file was staged.
    replaces: bool,
}

impl StagedFile {
    /// Returns the path that the file has now.
    pub fn temporary(&self) -> &DevicePath {
        &self.temporary
    }

    /// Returns the path that the file is for.
    pub fn target(&self) -> &DevicePath {
        &self.target
    }
}

/// Open file of the session, which [`Session::read_part`] reads from its start to its end.
///
/// A session has one open file on the device. Any other operation that opens a file, such as
/// [`Session::read_file`] and [`Session::write_file`], closes this one, and the next part
/// would come from another file or fail. Listings, checksums and the requests of the other
/// classes leave it open.
#[derive(Debug)]
pub struct FileRead {
    size: u32,
    position: u32,
}

impl FileRead {
    /// Returns the size of the file when it was opened.
    pub fn size(&self) -> u32 {
        self.size
    }

    /// Returns the number of bytes that were read.
    pub fn position(&self) -> u32 {
        self.position
    }

    pub fn is_complete(&self) -> bool {
        self.position >= self.size
    }
}

/// Failure of an upload.
enum UploadError {
    /// The device refused to open the file and changed nothing.
    NotOpened(Error),
    /// The file may exist with a part of the data.
    Incomplete(Error),
}

impl UploadError {
    fn into_cause(self) -> Error {
        match self {
            Self::NotOpened(error) | Self::Incomplete(error) => error,
        }
    }
}

impl<T: Transport, C: Clock> Session<'_, T, C> {
    /// Requests type, size and access of a path.
    pub fn stat(&mut self, path: &DevicePath) -> Result<Attributes, Error> {
        self.call(&Stat { path })
    }

    /// Requests every entry of a directory, or every volume of the root.
    pub fn list<'p>(&mut self, directory: impl Into<Directory<'p>>) -> Result<Vec<Entry>, Error> {
        let directory = directory.into();
        let mut entries = Vec::new();
        for index in 0..=u16::MAX {
            match self.call(&List { index, directory })? {
                Some(entry) => entries.push(entry),
                None => return Ok(entries),
            }
        }
        Err(Error::DirectoryTooLong)
    }

    /// Reads a whole file. The CRC-32 of every chunk is checked.
    pub fn read_file(&mut self, path: &DevicePath) -> Result<Vec<u8>, Error> {
        let mut file = self.open_file(path)?;
        let data = self.read_rest(&mut file);
        self.close_after(data)
    }

    fn read_rest(&mut self, file: &mut FileRead) -> Result<Vec<u8>, Error> {
        let mut data = Vec::new();
        while !file.is_complete() {
            data.extend(self.read_part(file)?);
        }
        Ok(data)
    }

    /// Opens a file to read it in parts, between which the caller can do other work in the
    /// session. [`close_file`](Self::close_file) closes it, also before its end.
    pub fn open_file(&mut self, path: &DevicePath) -> Result<FileRead, Error> {
        let mode = Mode::Read;
        let size = self.call(&Open { mode, path })?;
        Ok(FileRead { size, position: 0 })
    }

    /// Reads the next part of a file with one request, and checks its CRC-32. Returns no
    /// bytes at the end of the file only.
    pub fn read_part(&mut self, file: &mut FileRead) -> Result<Vec<u8>, Error> {
        if file.is_complete() {
            return Ok(Vec::new());
        }
        let offset = file.position;
        let chunk = (self.information.max_packet - READ_OVERHEAD).min(MAX_CHUNK);
        let length = u16::try_from(file.size - offset).map_or(chunk, |rest| rest.min(chunk));
        let read = self.call(&Read { offset, length })?;
        if read.is_empty() {
            return Err(Error::FileEnded { offset });
        }
        // The reply is at most `length`, so the sum is at most `size`.
        file.position += read.len() as u32;
        Ok(read)
    }

    /// Closes a file on the device.
    pub fn close_file(&mut self, _file: FileRead) -> Result<(), Error> {
        self.call(&Close)
    }

    /// Closes the open file and returns `result`, or the failure of the close.
    fn close_after<R>(&mut self, result: Result<R, Error>) -> Result<R, Error> {
        if result.as_ref().is_err_and(Error::is_unreachable) {
            return result;
        }
        let closed = self.call(&Close);
        let value = result?;
        closed.map(|()| value)
    }

    /// Writes a whole file and compares its checksum. A failure leaves a part
    /// of the data under `path`; [`replace_file`](Self::replace_file) does not.
    pub fn write_file(&mut self, path: &DevicePath, data: &[u8]) -> Result<(), Error> {
        self.upload(path, data).map_err(UploadError::into_cause)
    }

    fn upload(&mut self, path: &DevicePath, data: &[u8]) -> Result<(), UploadError> {
        if u32::try_from(data.len()).is_err() {
            return Err(UploadError::NotOpened(Error::FileTooLarge));
        }
        let mode = Mode::Write;
        self.call(&Open { mode, path }).map_err(|error| {
            if error.failure().is_some() {
                UploadError::NotOpened(error)
            } else {
                UploadError::Incomplete(error)
            }
        })?;
        let written = self.write_open_file(data);
        self.close_after(written)
            .and_then(|()| self.compare_file(path, data))
            // CLOSE succeeds without an open file, so only the comparison shows
            // that the data survived a restart before the CLOSE.
            .and_then(|comparison| match comparison {
                Comparison::Same => Ok(()),
                Comparison::Differs { offset } => Err(Error::ContentDiffers { offset }),
            })
            .map_err(UploadError::Incomplete)
    }

    fn write_open_file(&mut self, data: &[u8]) -> Result<(), Error> {
        let mut offset = 0;
        let mut rest = data;
        while !rest.is_empty() {
            let chunk = (self.information.max_packet - WRITE_OVERHEAD).min(MAX_CHUNK);
            let (data, after) = rest.split_at(rest.len().min(chunk.into()));
            self.call(&Write { offset, data })?;
            offset += data.len() as u32;
            rest = after;
        }
        Ok(())
    }

    /// Compares a stored file with `data` by the CRC-32 of its ranges.
    pub fn compare_file(&mut self, path: &DevicePath, data: &[u8]) -> Result<Comparison, Error> {
        let length = MAX_CHECKSUM_RANGE;
        let mut offset: u32 = 0;
        let mut rest = data;
        loop {
            let (range, after) = rest.split_at(rest.len().min(length as usize));
            let covered = self.call(&Checksum {
                offset,
                length,
                path,
            })?;
            if covered.length as usize != range.len() || covered.crc32 != crc32fast::hash(range) {
                return Ok(Comparison::Differs { offset });
            }
            // A full range does not show the end of the stored file. The range
            // after it does, with 0 bytes for data of a multiple of the range.
            if covered.length < length {
                return Ok(Comparison::Same);
            }
            offset = offset.checked_add(length).ok_or(Error::FileTooLarge)?;
            rest = after;
        }
    }

    /// Renames a file or directory within its volume.
    pub fn rename(
        &mut self,
        from: &DevicePath,
        to: &DevicePath,
        existing: Existing,
    ) -> Result<(), Error> {
        self.call(&Rename { from, to, existing })
    }

    /// Removes a file or an empty directory.
    pub fn remove(&mut self, path: &DevicePath) -> Result<(), Error> {
        self.call(&Remove { path })
    }

    /// Creates a directory in an existing one.
    pub fn make_directory(&mut self, path: &DevicePath) -> Result<(), Error> {
        self.call(&MakeDirectory { path })
    }

    /// Hands a volume to the USB host of the device.
    pub fn export(&mut self, volume: &VolumeName) -> Result<(), Error> {
        self.call(&Export { volume })
    }

    /// Writes `data` to [`DevicePath::temporary`] of `target`, compares its
    /// checksum and renames it over `target`.
    ///
    /// The target changes only in the rename. The rename is not atomic on the
    /// device: a restart within it leaves the new content under the temporary
    /// name and no target. The error tells which files are left.
    pub fn replace_file(&mut self, target: &DevicePath, data: &[u8]) -> Result<(), ReplaceError> {
        let temporary = target.temporary().map_err(|error| ReplaceError {
            cause: error.into(),
            outcome: ReplaceOutcome::Unchanged { leftover: None },
        })?;
        let staged = self.stage_file(target, temporary, data)?;
        self.commit_file(staged)
    }

    /// Writes `data` to `temporary` and compares its checksum, the first half
    /// of [`replace_file`](Self::replace_file). An existing file with the
    /// temporary name is overwritten. The target stays as it is; the outcome of
    /// an error is always [`ReplaceOutcome::Unchanged`].
    pub fn stage_file(
        &mut self,
        target: &DevicePath,
        temporary: DevicePath,
        data: &[u8],
    ) -> Result<StagedFile, ReplaceError> {
        let unchanged = |cause, leftover| ReplaceError {
            cause,
            outcome: ReplaceOutcome::Unchanged { leftover },
        };
        match self.upload(&temporary, data) {
            Ok(()) => {}
            Err(UploadError::NotOpened(cause)) => return Err(unchanged(cause, None)),
            Err(UploadError::Incomplete(cause)) => {
                let leftover = self.discard(temporary, &cause);
                return Err(unchanged(cause, leftover));
            }
        }
        match self.exists(target) {
            Ok(replaces) => Ok(StagedFile {
                temporary,
                target: target.clone(),
                replaces,
            }),
            Err(cause) => {
                let leftover = self.discard(temporary, &cause);
                Err(unchanged(cause, leftover))
            }
        }
    }

    /// Renames a staged file over its target, the second half of
    /// [`replace_file`](Self::replace_file). Sends one request, besides a
    /// refresh of the session, unless the rename fails.
    pub fn commit_file(&mut self, staged: StagedFile) -> Result<(), ReplaceError> {
        let StagedFile {
            temporary,
            target,
            replaces,
        } = staged;
        self.rename(&temporary, &target, Existing::Replace)
            .map_err(|cause| {
                let outcome = self.failed_rename(temporary, &target, replaces, &cause);
                ReplaceError { cause, outcome }
            })
    }

    fn exists(&mut self, path: &DevicePath) -> Result<bool, Error> {
        match self.stat(path) {
            Ok(_) => Ok(true),
            Err(error) if error.failure() == Some(Failure::NotFound) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Finds out what a rename without a successful reply did.
    fn failed_rename(
        &mut self,
        temporary: DevicePath,
        target: &DevicePath,
        had_target: bool,
        cause: &Error,
    ) -> ReplaceOutcome {
        if cause.is_unreachable() {
            return ReplaceOutcome::Unknown { temporary };
        }
        let found = self.settled(|session| {
            let temporary = session.exists(&temporary)?;
            Ok((temporary, session.exists(target)?))
        });
        match found {
            Ok((false, true)) => ReplaceOutcome::Replaced,
            Ok((true, false)) if had_target => ReplaceOutcome::TargetMissing { temporary },
            Ok((true, _)) => ReplaceOutcome::Unchanged {
                leftover: self.discard(temporary, cause),
            },
            Ok((false, false)) | Err(_) => ReplaceOutcome::Unknown { temporary },
        }
    }

    /// Removes a temporary file after the failure `cause`. Returns the path if
    /// the file may be left.
    fn discard(&mut self, temporary: DevicePath, cause: &Error) -> Option<DevicePath> {
        if cause.is_unreachable() {
            return Some(temporary);
        }
        let removed = self.settled(|session| {
            // The device removes no file while one is open.
            session.call(&Close)?;
            session.remove(&temporary)
        });
        match removed {
            Ok(()) => None,
            Err(error) if error.failure() == Some(Failure::NotFound) => None,
            Err(_) => Some(temporary),
        }
    }

    /// Runs `operation`, again after the load of the configuration when the
    /// device has restarted.
    fn settled<R>(
        &mut self,
        mut operation: impl FnMut(&mut Self) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let mut result = operation(self);
        for _ in 1..SETTLE_ATTEMPTS {
            match &result {
                Err(Error::SessionRestarted) => {}
                Err(error) if error.failure() == Some(Failure::Busy) => {}
                _ => break,
            }
            match self.wait_loaded(SETTLE_TIMEOUT) {
                Ok(_) | Err(Error::SessionRestarted) => {}
                Err(error) => return Err(error),
            }
            result = operation(self);
        }
        result
    }
}
