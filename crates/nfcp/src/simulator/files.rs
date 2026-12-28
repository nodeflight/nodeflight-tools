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

//! Volumes in memory and the class `FILE` of the device.

use super::device::Status;
use super::faults::Fault;

/// Volume of a simulated device.
#[derive(Debug, Clone)]
pub struct Volume {
    name: String,
    access: Access,
    /// Entries in the order of their creation. Directories precede their
    /// contents.
    entries: Vec<Entry>,
}

#[derive(Debug, Clone)]
enum Access {
    ReadOnly,
    Writable { capacity: usize, usb: Usb },
}

/// USB disk of a volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Usb {
    None,
    /// The device has the volume.
    NoMedium,
    /// The USB host has the volume.
    Exported,
}

#[derive(Debug, Clone)]
struct Entry {
    /// Path within the volume, without a separator at the start.
    path: String,
    content: Content,
}

#[derive(Debug, Clone)]
enum Content {
    Directory,
    File(Vec<u8>),
}

impl Volume {
    /// Creates an empty volume that refuses changes.
    pub fn read_only(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            access: Access::ReadOnly,
            entries: Vec::new(),
        }
    }

    /// Creates an empty volume without a USB disk, with 1 GiB.
    pub fn writable(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            access: Access::Writable {
                capacity: 1 << 30,
                usb: Usb::None,
            },
            entries: Vec::new(),
        }
    }

    /// Limits the bytes of all files, and allows changes.
    pub fn with_capacity(mut self, bytes: usize) -> Self {
        let usb = self.usb();
        self.access = Access::Writable {
            capacity: bytes,
            usb,
        };
        self
    }

    /// Adds a USB disk for `FILE EXPORT`, and allows changes.
    pub fn with_usb_disk(mut self) -> Self {
        let capacity = self.capacity().unwrap_or(1 << 30);
        self.access = Access::Writable {
            capacity,
            usb: Usb::NoMedium,
        };
        self
    }

    /// Adds a file with its directories. `path` starts below the volume.
    pub fn with_file(mut self, path: &str, content: &[u8]) -> Self {
        self.put(path, content);
        self
    }

    fn usb(&self) -> Usb {
        match self.access {
            Access::ReadOnly => Usb::None,
            Access::Writable { usb, .. } => usb,
        }
    }

    fn capacity(&self) -> Option<usize> {
        match self.access {
            Access::ReadOnly => None,
            Access::Writable { capacity, .. } => Some(capacity),
        }
    }

    fn set_usb(&mut self, state: Usb) {
        if let Access::Writable { usb, .. } = &mut self.access
            && *usb != Usb::None
        {
            *usb = state;
        }
    }

    fn put(&mut self, path: &str, content: &[u8]) {
        for (end, _) in path.match_indices('/') {
            if self.find(&path[..end]).is_none() {
                self.add(&path[..end], Content::Directory);
            }
        }
        let content = Content::File(content.to_vec());
        match self.find(path) {
            Some(place) => self.entries[place].content = content,
            None => self.add(path, content),
        }
    }

    fn add(&mut self, path: &str, content: Content) {
        self.entries.push(Entry {
            path: path.to_owned(),
            content,
        });
    }

    /// FAT and exFAT compare names without case.
    fn find(&self, path: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.path.eq_ignore_ascii_case(path))
    }

    fn is_directory(&self, path: &str) -> bool {
        path.is_empty()
            || self
                .find(path)
                .is_some_and(|place| matches!(self.entries[place].content, Content::Directory))
    }

    /// Returns the bytes of all files but the one at `except`.
    fn used(&self, except: &str) -> usize {
        self.entries
            .iter()
            .filter(|entry| !entry.path.eq_ignore_ascii_case(except))
            .map(|entry| match &entry.content {
                Content::Directory => 0,
                Content::File(content) => content.len(),
            })
            .sum()
    }

    /// Returns the entries of a directory, without the entries below them.
    fn children<'a>(&'a self, directory: &'a str) -> impl Iterator<Item = (&'a str, &'a Entry)> {
        self.entries.iter().filter_map(move |entry| {
            let (parent, name) = split_name(&entry.path);
            parent
                .eq_ignore_ascii_case(directory)
                .then_some((name, entry))
        })
    }
}

/// Splits a path within a volume into directory and name.
fn split_name(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

#[derive(Debug)]
struct OpenFile {
    volume: usize,
    path: String,
    writable: bool,
    /// Content with the writes since the open. The volume gets it at the close.
    content: Vec<u8>,
}

#[derive(Debug)]
pub struct Files {
    volumes: Vec<Volume>,
    open: Option<OpenFile>,
}

/// What a request can use at its time.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    pub session: bool,
    pub loading: bool,
    pub max_packet: usize,
    pub faults: &'a [Fault],
}

type Reply = Result<Vec<u8>, Status>;

impl Files {
    pub fn new(volumes: Vec<Volume>) -> Self {
        Self {
            volumes,
            open: None,
        }
    }

    pub fn content(&self, path: &str) -> Option<Vec<u8>> {
        let (volume, path) = self.locate(path).ok()?;
        let volume = &self.volumes[volume];
        match &volume.entries[volume.find(path)?].content {
            Content::File(content) => Some(content.clone()),
            Content::Directory => None,
        }
    }

    pub fn paths(&self) -> Vec<String> {
        let mut paths = Vec::new();
        for volume in &self.volumes {
            for entry in &volume.entries {
                if matches!(entry.content, Content::File(_)) {
                    paths.push(format!("/{}/{}", volume.name, entry.path));
                }
            }
        }
        paths
    }

    pub fn put(&mut self, path: &str, content: &[u8]) {
        let (volume, path) = self.locate(path).expect("volume of the path exists");
        self.volumes[volume].put(path, content);
    }

    pub fn replace_volume(&mut self, volume: Volume) {
        let place = self.volumes.iter_mut().find(|v| v.name == volume.name);
        *place.expect("volume of the name exists") = volume;
    }

    pub fn eject(&mut self, name: &str) {
        for volume in &mut self.volumes {
            if volume.name == name {
                volume.set_usb(Usb::NoMedium);
            }
        }
    }

    /// Loses the open file and returns the volumes of the USB host.
    pub fn restart(&mut self) {
        self.open = None;
        for volume in &mut self.volumes {
            volume.set_usb(Usb::NoMedium);
        }
    }

    /// Writes the open file to its volume and closes it.
    pub fn close(&mut self) {
        if let Some(open) = self.open.take()
            && open.writable
        {
            self.volumes[open.volume].put(&open.path, &open.content);
        }
    }

    pub fn answer(&mut self, op: u8, payload: &[u8], context: Context<'_>) -> Reply {
        match op {
            0 => self.stat(payload),
            1 => self.list(payload, context),
            2 => self.open(payload, context),
            3 => self.read(payload, context),
            4 => self.write(payload, context),
            5 => self.close_request(payload, context),
            6 => self.rename(payload, context),
            7 => self.remove(payload, context),
            8 => self.make_directory(payload, context),
            9 => self.checksum(payload),
            10 => self.export(payload, context),
            _ => unreachable!("the device rejects other operations"),
        }
    }

    /// Finds the volume of a path. Returns its number and the path within it.
    fn locate<'a>(&self, path: &'a str) -> Result<(usize, &'a str), Status> {
        let path = path.strip_prefix('/').ok_or(Status::INVALID)?;
        let (name, rest) = path.split_once('/').unwrap_or((path, ""));
        let volume = self.volumes.iter().position(|volume| volume.name == name);
        Ok((volume.ok_or(Status::NOT_FOUND)?, rest))
    }

    /// Checks the path of a request and finds its volume.
    fn resolve<'a>(&self, path: &'a [u8]) -> Result<(usize, &'a str), Status> {
        let path = check_path(path)?;
        if path == "/" {
            return Err(Status::INVALID);
        }
        let (volume, rest) = self.locate(path)?;
        if self.volumes[volume].usb() == Usb::Exported {
            return Err(Status::BUSY);
        }
        Ok((volume, rest))
    }

    /// Finds the volume of a path that the request changes.
    fn resolve_change<'a>(
        &self,
        path: &'a [u8],
        context: Context<'_>,
    ) -> Result<(usize, &'a str), Status> {
        let (volume, path) = self.resolve(path)?;
        if matches!(self.volumes[volume].access, Access::ReadOnly) {
            return Err(Status::READ_ONLY);
        }
        if context.loading {
            return Err(Status::BUSY);
        }
        Ok((volume, path))
    }

    fn entry(&self, volume: usize, path: &str) -> Result<Vec<u8>, Status> {
        let volume = &self.volumes[volume];
        if path.is_empty() {
            return Ok(encode_entry(volume, &Content::Directory));
        }
        let place = volume.find(path).ok_or(Status::NOT_FOUND)?;
        Ok(encode_entry(volume, &volume.entries[place].content))
    }

    fn stat(&self, payload: &[u8]) -> Reply {
        let (volume, path) = self.resolve(payload)?;
        self.entry(volume, path)
    }

    fn list(&self, payload: &[u8], context: Context<'_>) -> Reply {
        let (index, path) = payload.split_first_chunk().ok_or(Status::INVALID)?;
        let index = usize::from(u16::from_be_bytes(*index));
        let item = if path == b"/" {
            self.volumes.get(index).map(|volume| {
                let entry = encode_entry(volume, &Content::Directory);
                (volume.name.as_str(), entry)
            })
        } else {
            let (volume, path) = self.resolve(path)?;
            let volume = &self.volumes[volume];
            if !path.is_empty() && volume.find(path).is_none() {
                return Err(Status::NOT_FOUND);
            }
            if !volume.is_directory(path) {
                return Err(Status::DENIED);
            }
            volume
                .children(path)
                .nth(index)
                .map(|(name, entry)| (name, encode_entry(volume, &entry.content)))
        };
        let Some((name, mut reply)) = item else {
            return Ok(vec![0; 6]);
        };
        // Header, status and entry precede the name.
        let mut end = name.len().min(context.max_packet - 3 - 1 - 6);
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        if end < name.len() {
            reply[1] |= 2;
        }
        reply.extend(&name.as_bytes()[..end]);
        Ok(reply)
    }

    fn open(&mut self, payload: &[u8], context: Context<'_>) -> Reply {
        if !context.session {
            return Err(Status::NO_SESSION);
        }
        self.close();
        let (mode, path) = payload.split_first().ok_or(Status::INVALID)?;
        let writable = match mode {
            0 => false,
            1 => true,
            _ => return Err(Status::INVALID),
        };
        let (volume, path) = if writable {
            self.resolve_change(path, context)?
        } else {
            self.resolve(path)?
        };
        let target = &mut self.volumes[volume];
        if target.is_directory(path) {
            return Err(Status::DENIED);
        }
        let content = if writable {
            if !target.is_directory(split_name(path).0) {
                return Err(Status::NOT_FOUND);
            }
            target.put(path, &[]);
            Vec::new()
        } else {
            let place = target.find(path).ok_or(Status::NOT_FOUND)?;
            match &target.entries[place].content {
                Content::File(content) => content.clone(),
                Content::Directory => return Err(Status::DENIED),
            }
        };
        let size = content.len() as u32;
        self.open = Some(OpenFile {
            volume,
            path: path.to_owned(),
            writable,
            content,
        });
        Ok(size.to_be_bytes().to_vec())
    }

    fn read(&self, payload: &[u8], context: Context<'_>) -> Reply {
        let &[a, b, c, d, e, f] = payload else {
            return Err(Status::INVALID);
        };
        let open = self.open.as_ref().ok_or(Status::NOT_OPEN)?;
        let offset = u32::from_be_bytes([a, b, c, d]) as usize;
        let length = usize::from(u16::from_be_bytes([e, f])).min(context.max_packet - 8);
        let rest = open.content.get(offset..).unwrap_or_default();
        let data = &rest[..rest.len().min(length)];
        Ok([&crc32fast::hash(data).to_be_bytes(), data].concat())
    }

    fn write(&mut self, payload: &[u8], context: Context<'_>) -> Reply {
        if context.loading {
            return Err(Status::BUSY);
        }
        let open = self.open.as_mut().ok_or(Status::NOT_OPEN)?;
        if !open.writable {
            return Err(Status::DENIED);
        }
        let (offset, rest) = payload.split_first_chunk().ok_or(Status::INVALID)?;
        let (crc32, data) = rest.split_first_chunk().ok_or(Status::INVALID)?;
        if data.is_empty() {
            return Err(Status::INVALID);
        }
        if crc32fast::hash(data) != u32::from_be_bytes(*crc32) {
            return Err(Status::CHECKSUM);
        }
        let offset = u32::from_be_bytes(*offset) as usize;
        if offset > open.content.len() {
            return Err(Status::RANGE);
        }
        let end = offset + data.len();
        let volume = &self.volumes[open.volume];
        let size = open.content.len().max(end);
        if volume
            .capacity()
            .is_some_and(|capacity| volume.used(&open.path) + size > capacity)
        {
            return Err(Status::FULL);
        }
        open.content.resize(size, 0);
        open.content[offset..end].copy_from_slice(data);
        Ok(Vec::new())
    }

    fn close_request(&mut self, payload: &[u8], context: Context<'_>) -> Reply {
        if !payload.is_empty() {
            return Err(Status::INVALID);
        }
        if context.faults.contains(&Fault::DamageFile)
            && let Some(open) = &mut self.open
            && let Some(byte) = open.content.last_mut()
        {
            *byte ^= 1;
        }
        self.close();
        Ok(Vec::new())
    }

    fn rename(&mut self, payload: &[u8], context: Context<'_>) -> Reply {
        let (&flags, paths) = payload.split_first().ok_or(Status::INVALID)?;
        let mut paths = paths.split(|&byte| byte == 0);
        let (Some(from), Some(to), None, 0 | 1) = (paths.next(), paths.next(), paths.next(), flags)
        else {
            return Err(Status::INVALID);
        };
        let (volume, from) = self.resolve_change(from, context)?;
        let (to_volume, to) = self.resolve_change(to, context)?;
        if volume != to_volume {
            return Err(Status::DENIED);
        }
        if self.open.is_some() {
            return Err(Status::BUSY);
        }
        let volume = &mut self.volumes[volume];
        if volume.find(from).is_none() || !volume.is_directory(split_name(to).0) {
            return Err(Status::NOT_FOUND);
        }
        if volume.is_directory(to) {
            return Err(Status::EXISTS);
        }
        if let Some(place) = volume.find(to) {
            if flags == 0 {
                return Err(Status::EXISTS);
            }
            volume.entries.remove(place);
        }
        if context.faults.contains(&Fault::RestartWithinRename) {
            return Ok(Vec::new());
        }
        for entry in &mut volume.entries {
            let below = entry.path.get(from.len()..).unwrap_or_default();
            let matches = entry
                .path
                .get(..from.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(from));
            if matches && (below.is_empty() || below.starts_with('/')) {
                entry.path = format!("{to}{below}");
            }
        }
        Ok(Vec::new())
    }

    fn remove(&mut self, payload: &[u8], context: Context<'_>) -> Reply {
        let (volume, path) = self.resolve_change(payload, context)?;
        if self.open.is_some() {
            return Err(Status::BUSY);
        }
        let volume = &mut self.volumes[volume];
        if path.is_empty() || volume.children(path).next().is_some() {
            return Err(Status::DENIED);
        }
        let place = volume.find(path).ok_or(Status::NOT_FOUND)?;
        volume.entries.remove(place);
        Ok(Vec::new())
    }

    fn make_directory(&mut self, payload: &[u8], context: Context<'_>) -> Reply {
        let (volume, path) = self.resolve_change(payload, context)?;
        let volume = &mut self.volumes[volume];
        if path.is_empty() || volume.find(path).is_some() {
            return Err(Status::EXISTS);
        }
        if !volume.is_directory(split_name(path).0) {
            return Err(Status::NOT_FOUND);
        }
        volume.add(path, Content::Directory);
        Ok(Vec::new())
    }

    fn checksum(&self, payload: &[u8]) -> Reply {
        let (offset, rest) = payload.split_first_chunk().ok_or(Status::INVALID)?;
        let (length, path) = rest.split_first_chunk().ok_or(Status::INVALID)?;
        let (volume, path) = self.resolve(path)?;
        let volume = &self.volumes[volume];
        if volume.is_directory(path) {
            return Err(Status::DENIED);
        }
        let place = volume.find(path).ok_or(Status::NOT_FOUND)?;
        let Content::File(content) = &volume.entries[place].content else {
            return Err(Status::DENIED);
        };
        let offset = u32::from_be_bytes(*offset) as usize;
        let length = u32::from_be_bytes(*length).min(65536) as usize;
        let rest = content.get(offset..).unwrap_or_default();
        let range = &rest[..rest.len().min(length)];
        let covered = range.len() as u32;
        Ok([covered.to_be_bytes(), crc32fast::hash(range).to_be_bytes()].concat())
    }

    fn export(&mut self, payload: &[u8], context: Context<'_>) -> Reply {
        if payload.is_empty() || payload.len() > 59 || payload.iter().any(|b| b"/\0".contains(b)) {
            return Err(Status::INVALID);
        }
        if !context.session {
            return Err(Status::NO_SESSION);
        }
        let place = self
            .volumes
            .iter()
            .position(|volume| volume.name.as_bytes() == payload && volume.usb() != Usb::None)
            .ok_or(Status::NOT_FOUND)?;
        let in_use = self.open.as_ref().is_some_and(|open| open.volume == place);
        if in_use || context.loading {
            return Err(Status::BUSY);
        }
        self.volumes[place].set_usb(Usb::Exported);
        Ok(Vec::new())
    }
}

/// Returns type, flags and size.
fn encode_entry(volume: &Volume, content: &Content) -> Vec<u8> {
    let flags = u8::from(matches!(volume.access, Access::ReadOnly));
    let (kind, size) = match content {
        Content::File(content) => (1, content.len() as u32),
        Content::Directory => (2, 0),
    };
    [&[kind, flags][..], &size.to_be_bytes()].concat()
}

/// Checks the rules on paths. The root is valid here.
fn check_path(path: &[u8]) -> Result<&str, Status> {
    let path = std::str::from_utf8(path).map_err(|_| Status::INVALID)?;
    let components = path.strip_prefix('/').ok_or(Status::INVALID)?;
    let bad_component = |name: &str| name.is_empty() || name == "." || name == "..";
    let invalid = path.len() > 60
        || path.bytes().any(|byte| byte == 0 || byte == b'\\')
        || (!components.is_empty() && components.split('/').any(bad_component));
    if invalid {
        Err(Status::INVALID)
    } else {
        Ok(path)
    }
}
