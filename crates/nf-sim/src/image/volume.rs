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

//! Bytes of the FAT12 file system.
//!
//! One boot sector, two file allocation tables of one sector, the root
//! directory in as many sectors as it needs, and clusters of one sector.

use std::collections::BTreeSet;

use super::ImageError;
use super::name::{self, ShortName};
use super::tree::{Directory, Item, Node};

pub(super) const SECTOR_BYTES: usize = 512;
pub(super) const SECTORS: usize = 256;

const TABLES: usize = 2;
/// Sectors before the root directory.
const FIRST_SECTORS: usize = 1 + TABLES;
const ENTRY_BYTES: usize = 32;
/// Number of the first cluster.
const FIRST_CLUSTER: usize = 2;
/// Mark of the last cluster of a chain.
const END_OF_CHAIN: usize = 0xfff;
const MEDIA: u8 = 0xf8;

/// Label and serial number of the images of the firmware.
const LABEL: &ShortName = b"NFL1CONF   ";
const SERIAL: u32 = 0x4e46_4c31;
/// 1980-01-02. The time is 00:00:00.
const DATE: u16 = 0x0022;

const DIRECTORY: u8 = 0x10;
const ARCHIVE: u8 = 0x20;
const VOLUME_LABEL: u8 = 0x08;
const LONG_NAME: u8 = 0x0f;

/// Characters of a long name in one entry.
const LONG_NAME_CHARACTERS: usize = 13;
/// Mark of the entry with the end of a long name, the first one on the disk.
const LAST_LONG_ENTRY: usize = 0x40;

/// Writes the file system with the files of `root`.
pub(super) fn write(root: &Directory<'_>) -> Result<Vec<u8>, ImageError> {
    let root_sectors = ((1 + entry_count(root)) * ENTRY_BYTES).div_ceil(SECTOR_BYTES);
    let needed = FIRST_SECTORS + root_sectors + cluster_count(root);
    if needed > SECTORS {
        return Err(ImageError::Size {
            needed: needed * SECTOR_BYTES,
            available: SECTORS * SECTOR_BYTES,
        });
    }

    let mut clusters = Clusters::default();
    let mut entries = entry(LABEL, VOLUME_LABEL, 0, 0).to_vec();
    entries.extend(clusters.directory(root, 0));

    let mut image = boot_sector(root_sectors);
    let table = clusters.table();
    for _ in 0..TABLES {
        image.extend_from_slice(&table);
    }
    image.extend(entries);
    image.resize((FIRST_SECTORS + root_sectors) * SECTOR_BYTES, 0);
    image.extend(clusters.data);
    image.resize(SECTORS * SECTOR_BYTES, 0);
    Ok(image)
}

/// Returns the number of entries of a directory, without those of a volume
/// label and of the directories `.` and `..`.
fn entry_count(directory: &Directory<'_>) -> usize {
    let entries = directory.entries.values();
    entries.map(|item| 1 + long_entry_count(item.name)).sum()
}

fn long_entry_count(name: &str) -> usize {
    match name::exact(name) {
        Some(_) => 0,
        None => name.len().div_ceil(LONG_NAME_CHARACTERS),
    }
}

/// Returns the number of clusters of everything below a directory.
fn cluster_count(directory: &Directory<'_>) -> usize {
    let count = |item: &Item<'_>| match &item.node {
        Node::File(content) => content.len().div_ceil(SECTOR_BYTES),
        Node::Directory(inner) => {
            let entries = (2 + entry_count(inner)) * ENTRY_BYTES;
            entries.div_ceil(SECTOR_BYTES) + cluster_count(inner)
        }
    };
    directory.entries.values().map(count).sum()
}

fn boot_sector(root_sectors: usize) -> Vec<u8> {
    let mut sector = vec![0; SECTOR_BYTES];
    let mut put = |offset: usize, bytes: &[u8]| {
        sector[offset..offset + bytes.len()].copy_from_slice(bytes);
    };
    // Jump over the parameters to a loop: no computer starts from the disk.
    put(0, &[0xeb, 0x3c, 0x90]);
    put(3, b"NODEFLT ");
    put(11, &low_u16(SECTOR_BYTES));
    // Sectors per cluster, sectors before the tables, tables.
    put(13, &[1, 1, 0, 2]);
    put(17, &low_u16(root_sectors * SECTOR_BYTES / ENTRY_BYTES));
    put(19, &low_u16(SECTORS));
    put(21, &[MEDIA]);
    // Sectors per table, sectors per track, heads.
    put(22, &[1, 0, 32, 0, 2, 0]);
    // Number of the drive, and the signature of the fields after it.
    put(36, &[0x80, 0, 0x29]);
    put(39, &SERIAL.to_le_bytes());
    put(43, LABEL);
    put(54, b"FAT12   ");
    put(62, &[0xeb, 0xfe]);
    put(510, &[0x55, 0xaa]);
    sector
}

/// Clusters in use. A file or directory has consecutive ones.
#[derive(Default)]
struct Clusters {
    data: Vec<u8>,
    /// Next cluster per cluster.
    chain: Vec<usize>,
}

impl Clusters {
    /// Takes clusters for `bytes` bytes. Returns the number of the first one; 0
    /// for no bytes, as in the entry of an empty file.
    fn take(&mut self, bytes: usize) -> usize {
        if bytes == 0 {
            return 0;
        }
        let first = FIRST_CLUSTER + self.chain.len();
        let end = first + bytes.div_ceil(SECTOR_BYTES);
        self.chain.extend(first + 1..end);
        self.chain.push(END_OF_CHAIN);
        self.data.resize((end - FIRST_CLUSTER) * SECTOR_BYTES, 0);
        first
    }

    /// Writes to clusters that [`take`](Self::take) returned.
    fn put(&mut self, first: usize, bytes: &[u8]) {
        if !bytes.is_empty() {
            let start = (first - FIRST_CLUSTER) * SECTOR_BYTES;
            self.data[start..start + bytes.len()].copy_from_slice(bytes);
        }
    }

    /// Writes everything below a directory. Returns the entries of the
    /// directory, whose first cluster is `cluster`, 0 for the root.
    fn directory(&mut self, directory: &Directory<'_>, cluster: usize) -> Vec<u8> {
        let mut taken: BTreeSet<String> = directory.entries.keys().cloned().collect();
        let mut entries = Vec::new();
        for item in directory.entries.values() {
            let short = name::exact(item.name).unwrap_or_else(|| {
                let short = name::alias(item.name, &taken);
                entries.extend(long_entries(item.name, &short));
                short
            });
            taken.insert(name::text(&short));
            entries.extend(match &item.node {
                Node::File(content) => {
                    let first = self.take(content.len());
                    self.put(first, content);
                    entry(&short, ARCHIVE, first, content.len())
                }
                Node::Directory(inner) => {
                    let first = self.take((2 + entry_count(inner)) * ENTRY_BYTES);
                    let mut content = entry(b".          ", DIRECTORY, first, 0).to_vec();
                    content.extend(entry(b"..         ", DIRECTORY, cluster, 0));
                    content.extend(self.directory(inner, first));
                    self.put(first, &content);
                    entry(&short, DIRECTORY, first, 0)
                }
            });
        }
        entries
    }

    /// Returns a file allocation table: 12 bits per cluster.
    fn table(&self) -> [u8; SECTOR_BYTES] {
        let mut table = [0; SECTOR_BYTES];
        let first = [0xf00 | usize::from(MEDIA), END_OF_CHAIN];
        for (index, next) in first.iter().chain(&self.chain).enumerate() {
            let start = index * 3 / 2;
            let [low, high] = low_u16(if index % 2 == 0 { *next } else { next << 4 });
            table[start] |= low;
            table[start + 1] |= high;
        }
        table
    }
}

/// Returns the entry of a file or directory, or the volume label.
fn entry(short: &ShortName, attributes: u8, cluster: usize, size: usize) -> [u8; ENTRY_BYTES] {
    let mut entry = [0; ENTRY_BYTES];
    entry[..short.len()].copy_from_slice(short);
    entry[11] = attributes;
    // Dates of creation, access and change.
    for offset in [16, 18, 24] {
        entry[offset..offset + 2].copy_from_slice(&DATE.to_le_bytes());
    }
    entry[26..28].copy_from_slice(&low_u16(cluster));
    // The size is below the one of the disk.
    let size = u32::try_from(size).unwrap_or(u32::MAX);
    entry[28..].copy_from_slice(&size.to_le_bytes());
    entry
}

/// Returns the entries of a long name, which come before the one of the short
/// name, the end of the name first.
fn long_entries(name: &str, short: &ShortName) -> Vec<u8> {
    let bytes = name.as_bytes();
    let count = bytes.len().div_ceil(LONG_NAME_CHARACTERS);
    let parts = bytes.chunks(LONG_NAME_CHARACTERS).enumerate().rev();
    let entries = parts.flat_map(|(index, part)| {
        let last = if index + 1 == count {
            LAST_LONG_ENTRY
        } else {
            0
        };
        let mut entry = [0; ENTRY_BYTES];
        [entry[0], _] = low_u16(last | (index + 1));
        entry[11] = LONG_NAME;
        entry[13] = name::checksum(short);
        // After the name, one 0x0000, then 0xffff.
        let units = part.iter().map(|byte| u16::from(*byte));
        let units = units.chain([0]).chain(std::iter::repeat(0xffff));
        let offsets = (1..11).chain(14..26).chain(28..32).step_by(2);
        for (offset, unit) in offsets.zip(units) {
            entry[offset..offset + 2].copy_from_slice(&unit.to_le_bytes());
        }
        entry
    });
    entries.collect()
}

/// Returns the lower 16 bits in the byte order of the file system. Every number
/// of an image of this size fits.
fn low_u16(value: usize) -> [u8; 2] {
    let [low, high, ..] = value.to_le_bytes();
    [low, high]
}
