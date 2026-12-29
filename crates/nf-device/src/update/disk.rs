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

//! Files of the FAT file system in the flash region of `/int`.

use std::collections::BTreeMap;

/// Label of the disk of the firmware, filled up with spaces.
const LABEL: &[u8; 11] = b"NFL1CONF   ";

/// Length of the boot sector, with the label and the signature at its end.
pub const BOOT_SECTOR: usize = 512;

/// Last bytes of the boot sector.
const SIGNATURE: &[u8; 2] = &[0x55, 0xaa];

const ENTRY: usize = 32;

/// Depth of directories. A damaged disk can contain itself.
const MAX_DEPTH: usize = 8;

/// The disk has the label, and its content cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Damaged;

/// Reports whether a disk of the firmware starts here.
///
/// The signature counts as well: bytes are written in ascending order, so a
/// boot sector that was cut off has the label without it.
pub fn is_disk(bytes: &[u8]) -> bool {
    bytes.get(43..54) == Some(LABEL) && bytes.get(510..BOOT_SECTOR) == Some(SIGNATURE)
}

/// Reads the files of a disk by their path below its root. `None` without a
/// disk of the firmware, such as in the flash of another firmware.
pub fn read(bytes: &[u8]) -> Result<Option<BTreeMap<String, Vec<u8>>>, Damaged> {
    if !is_disk(bytes) {
        return Ok(None);
    }
    let volume = Volume::new(bytes).ok_or(Damaged)?;
    let mut files = BTreeMap::new();
    volume
        .directory(volume.root, "", 0, &mut files)
        .ok_or(Damaged)?;
    Ok(Some(files))
}

#[derive(Clone, Copy)]
enum Width {
    Fat12,
    Fat16,
}

struct Volume<'a> {
    table: &'a [u8],
    width: Width,
    root: &'a [u8],
    /// Content from cluster 2 on.
    data: &'a [u8],
    cluster: usize,
    clusters: usize,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at + 2)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]).into())
}

fn u32_at(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at + 4)?;
    let value = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    usize::try_from(value).ok()
}

impl<'a> Volume<'a> {
    fn new(bytes: &'a [u8]) -> Option<Self> {
        let sector = u16_at(bytes, 11)?;
        let cluster = sector * usize::from(bytes[13]);
        let reserved = u16_at(bytes, 14)? * sector;
        let tables = usize::from(bytes[16]);
        let root = u16_at(bytes, 17)? * ENTRY;
        let total = match u16_at(bytes, 19)? {
            0 => u32_at(bytes, 32)?,
            total => total,
        };
        let table = u16_at(bytes, 22)? * sector;
        if cluster == 0 || table == 0 || tables == 0 {
            return None;
        }
        let bytes = bytes.get(..total.checked_mul(sector)?)?;
        let root_start = reserved + tables * table;
        let data = bytes.get(root_start + root..)?;
        let clusters = data.len() / cluster;
        Some(Self {
            table: bytes.get(reserved..reserved + table)?,
            // The number of clusters alone tells the types apart.
            width: match clusters {
                ..4085 => Width::Fat12,
                4085..65525 => Width::Fat16,
                _ => return None,
            },
            root: &bytes[root_start..root_start + root],
            data,
            cluster,
            clusters,
        })
    }

    /// Returns the cluster that follows; `None` when the table has no entry.
    fn next(&self, cluster: usize) -> Option<usize> {
        match self.width {
            Width::Fat16 => u16_at(self.table, cluster * 2),
            Width::Fat12 => {
                let pair = u16_at(self.table, cluster + cluster / 2)?;
                Some(if cluster.is_multiple_of(2) {
                    pair & 0xfff
                } else {
                    pair >> 4
                })
            }
        }
    }

    /// Returns the content of a chain of clusters.
    fn chain(&self, first: usize) -> Option<Vec<u8>> {
        let mut content = Vec::new();
        let mut cluster = first;
        for _ in 0..self.clusters {
            let index = cluster
                .checked_sub(2)
                .filter(|&index| index < self.clusters)?;
            content.extend(&self.data[index * self.cluster..][..self.cluster]);
            cluster = self.next(cluster)?;
            let end = match self.width {
                Width::Fat12 => 0xff8,
                Width::Fat16 => 0xfff8,
            };
            if cluster >= end {
                return Some(content);
            }
        }
        None
    }

    /// Adds the files of a directory, given as its entries.
    fn directory(
        &self,
        entries: &[u8],
        prefix: &str,
        depth: usize,
        files: &mut BTreeMap<String, Vec<u8>>,
    ) -> Option<()> {
        let mut long = LongName::default();
        for entry in entries.as_chunks::<ENTRY>().0 {
            let attributes = entry[11];
            match entry[0] {
                0 => break,
                0xe5 => {
                    long = LongName::default();
                    continue;
                }
                _ => {}
            }
            if attributes & 0x3f == 0x0f {
                long.push(entry);
                continue;
            }
            let name = std::mem::take(&mut long).finish(entry);
            let is_label = attributes & 0x08 != 0;
            if is_label || entry[0] == b'.' {
                continue;
            }
            let path = format!("{prefix}{}", name.unwrap_or_else(|| short_name(entry)));
            let first = u16_at(entry, 26)?;
            if attributes & 0x10 != 0 {
                if depth == MAX_DEPTH {
                    return None;
                }
                let entries = self.chain(first)?;
                self.directory(&entries, &format!("{path}/"), depth + 1, files)?;
                continue;
            }
            let size = u32_at(entry, 28)?;
            let mut content = match size {
                0 => Vec::new(),
                _ => self.chain(first)?,
            };
            if content.len() < size {
                return None;
            }
            content.truncate(size);
            files.insert(path, content);
        }
        Some(())
    }
}

/// Long name that precedes its entry, the last part first.
#[derive(Default)]
struct LongName {
    /// UTF-16 units, each part before those already there.
    units: Vec<u16>,
    checksum: u8,
}

impl LongName {
    fn push(&mut self, entry: &[u8; ENTRY]) {
        if entry[0] & 0x40 != 0 {
            self.units.clear();
        }
        self.checksum = entry[13];
        let places = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
        let part = places.map(|at| u16::from_le_bytes([entry[at], entry[at + 1]]));
        self.units.splice(0..0, part);
    }

    /// Returns the name if it belongs to `entry`.
    fn finish(self, entry: &[u8; ENTRY]) -> Option<String> {
        let checksum = entry[..11]
            .iter()
            .fold(0u8, |sum, &byte| sum.rotate_right(1).wrapping_add(byte));
        if self.units.is_empty() || checksum != self.checksum {
            return None;
        }
        let units = self.units.into_iter().take_while(|&unit| unit != 0);
        String::from_utf16(&units.collect::<Vec<_>>()).ok()
    }
}

fn short_name(entry: &[u8; ENTRY]) -> String {
    // Windows marks a lower-case name of eight and three characters here.
    let part = |bytes: &[u8], lower: bool| {
        let text = String::from_utf8_lossy(bytes).trim_end().to_owned();
        if lower { text.to_lowercase() } else { text }
    };
    let base = part(&entry[..8], entry[12] & 0x08 != 0);
    let suffix = part(&entry[8..11], entry[12] & 0x10 != 0);
    if suffix.is_empty() {
        base
    } else {
        format!("{base}.{suffix}")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use nf_sim::Image;

    use super::{BOOT_SECTOR, Damaged, read};

    fn files() -> BTreeMap<String, Vec<u8>> {
        let long = (0..5000u32).map(|n| (n % 251) as u8).collect();
        [
            ("boot.nfnet", b"inc /int/a.nfnet\n".to_vec()),
            ("modules/a_long_name_of_a_module.nfmod", long),
            ("modules/build.id", b"0123\n".to_vec()),
            ("README", Vec::new()),
        ]
        .map(|(path, bytes)| (path.to_owned(), bytes))
        .into()
    }

    fn image() -> Vec<u8> {
        let files = files();
        let files = files
            .iter()
            .map(|(path, bytes)| (path.as_str(), &bytes[..]));
        Image::new(files).unwrap().as_bytes().to_vec()
    }

    #[test]
    fn files_of_an_image() {
        let mut image = image();
        // The region of the flash is larger.
        image.resize(256 << 10, 0xff);
        assert_eq!(read(&image), Ok(Some(files())));
    }

    #[test]
    fn other_content_is_no_disk() {
        assert_eq!(read(&[]), Ok(None));
        assert_eq!(read(&[0xff; 4096]), Ok(None));
        let mut image = image();
        image[43] = b'X';
        assert_eq!(read(&image), Ok(None));
    }

    #[test]
    fn a_cut_boot_sector_is_no_disk() {
        let image = image();
        for written in 0..BOOT_SECTOR {
            let mut cut = image.clone();
            cut[written..BOOT_SECTOR].fill(0xff);
            assert_eq!(read(&cut), Ok(None), "{written} bytes written");
        }
    }

    #[test]
    fn damaged_disks_do_not_panic() {
        let original = image();
        assert_eq!(read(&original[..2048]), Err(Damaged));
        let mut random = fastrand::Rng::with_seed(1);
        for _ in 0..3000 {
            let mut image = original.clone();
            for _ in 0..random.usize(1..20) {
                // Boot sector, tables and directories are at the start.
                let place = random.usize(..8192);
                image[place] = random.u8(..);
            }
            let _ = read(&image);
        }
    }
}
