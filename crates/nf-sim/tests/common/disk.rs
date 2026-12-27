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

//! Reader of a FAT12 file system, written apart from the writer. It checks what
//! a file system check does, and that every byte outside of the files is 0.

use std::collections::BTreeMap;

const SECTOR: usize = 512;

/// Content per path. A directory ends with `/` and has no content.
pub type Listing = BTreeMap<String, Vec<u8>>;

struct Disk<'a> {
    bytes: &'a [u8],
    /// First sector of cluster 2.
    data: usize,
    clusters: usize,
    used: Vec<bool>,
}

fn u16_at(bytes: &[u8], offset: usize) -> usize {
    usize::from(bytes[offset]) + 256 * usize::from(bytes[offset + 1])
}

/// Reads every file of an image.
pub fn read(bytes: &[u8]) -> Listing {
    assert_eq!(bytes.len(), 131_072);
    assert_eq!(&bytes[510..512], [0x55, 0xaa]);
    assert_eq!(u16_at(bytes, 11), SECTOR);
    assert_eq!(bytes[13], 1, "sectors per cluster");
    let reserved = u16_at(bytes, 14);
    let tables = usize::from(bytes[16]);
    let root_sectors = u16_at(bytes, 17) * 32 / SECTOR;
    assert_eq!(u16_at(bytes, 17) % 16, 0);
    assert_eq!(u16_at(bytes, 19), bytes.len() / SECTOR);
    let table_sectors = u16_at(bytes, 22);
    assert_eq!(&bytes[54..62], b"FAT12   ");

    let table = |index: usize| {
        let start = (reserved + index * table_sectors) * SECTOR;
        &bytes[start..start + table_sectors * SECTOR]
    };
    assert_eq!(table(0)[..3], [bytes[21], 0xff, 0xff]);
    assert!((1..tables).all(|index| table(index) == table(0)));

    let root = (reserved + tables * table_sectors) * SECTOR;
    let data = root / SECTOR + root_sectors;
    let clusters = bytes.len() / SECTOR - data;
    assert!((clusters + 2) * 3 / 2 < table_sectors * SECTOR);
    let mut disk = Disk {
        bytes,
        data,
        clusters,
        used: vec![false; clusters + 2],
    };
    let mut listing = Listing::new();
    let entries = &bytes[root..data * SECTOR];
    assert_eq!(&entries[..12], b"NFL1CONF   \x08");
    disk.directory(&entries[32..], "", 0, &mut listing);
    for cluster in 2..clusters + 2 {
        if !disk.used[cluster] {
            assert_eq!(disk.next(cluster), 0, "lost cluster {cluster}");
            assert!(disk.cluster(cluster).iter().all(|byte| *byte == 0));
        }
    }
    listing
}

impl Disk<'_> {
    fn next(&self, cluster: usize) -> usize {
        // The first table is in the second sector.
        let value = u16_at(self.bytes, SECTOR + cluster + cluster / 2);
        if cluster.is_multiple_of(2) {
            value % 4096
        } else {
            value / 16
        }
    }

    fn cluster(&self, cluster: usize) -> &[u8] {
        let start = (self.data + cluster - 2) * SECTOR;
        &self.bytes[start..start + SECTOR]
    }

    fn chain(&mut self, first: usize) -> Vec<u8> {
        let mut content = Vec::new();
        let mut cluster = first;
        while cluster < 0xff8 {
            assert!((2..self.clusters + 2).contains(&cluster));
            assert!(!self.used[cluster], "cluster {cluster} used twice");
            self.used[cluster] = true;
            content.extend_from_slice(self.cluster(cluster));
            cluster = self.next(cluster);
        }
        content
    }

    fn directory(&mut self, entries: &[u8], path: &str, parent: usize, listing: &mut Listing) {
        let mut long: Vec<(u8, u8, Vec<u16>)> = Vec::new();
        let mut names = Vec::new();
        let mut entries = entries.chunks(32);
        for entry in entries.by_ref() {
            if entry[0] == 0 {
                assert_eq!(entry, [0; 32]);
                break;
            }
            if entry[11] == 0x0f {
                let units = [1..11, 14..26, 28..32].into_iter().flat_map(|range| {
                    let units = entry[range].chunks(2).map(|unit| u16_at(unit, 0) as u16);
                    units.collect::<Vec<_>>()
                });
                long.push((entry[0], entry[13], units.collect()));
                continue;
            }
            for date in [16, 18, 24] {
                assert_eq!(u16_at(entry, date), 0x22, "1980-01-02");
            }
            assert_eq!((entry[13], u16_at(entry, 14), u16_at(entry, 22)), (0, 0, 0));
            let part = |bytes: &[u8]| {
                let text = String::from_utf8(bytes.to_vec()).expect("name is ASCII");
                text.trim_end().to_owned()
            };
            let mut short = part(&entry[..8]);
            if entry[8] != b' ' {
                short = format!("{short}.{}", part(&entry[8..11]));
            }
            let name = long_name(&std::mem::take(&mut long), &entry[..11]);
            let name = name.unwrap_or_else(|| short.clone());
            let first = u16_at(entry, 26);
            let size = u16_at(entry, 28) + 65536 * u16_at(entry, 30);
            if entry[11] == 0x10 {
                assert_eq!(size, 0);
                let content = self.chain(first);
                let (dots, inner) = content.split_at(64);
                assert_eq!(
                    (&dots[..12], u16_at(dots, 26)),
                    (&b".          \x10"[..], first)
                );
                assert_eq!(
                    (&dots[32..44], u16_at(dots, 58)),
                    (&b"..         \x10"[..], parent)
                );
                let path = format!("{path}{name}/");
                self.directory(inner, &path, first, listing);
                listing.insert(path, Vec::new());
            } else {
                assert_eq!(entry[11], 0x20);
                let mut content = if first == 0 {
                    Vec::new()
                } else {
                    self.chain(first)
                };
                assert_eq!(content.len(), size.next_multiple_of(SECTOR));
                assert!(content.split_off(size).iter().all(|byte| *byte == 0));
                listing.insert(format!("{path}{name}"), content);
            }
            if short != name {
                names.push(short);
            }
            names.push(name.to_ascii_uppercase());
        }
        assert!(long.is_empty());
        assert!(entries.all(|entry| entry == [0; 32]));
        names.sort();
        let count = names.len();
        names.dedup();
        assert_eq!(names.len(), count, "two entries with one name");
    }
}

/// Puts the parts of a long name together; `None` without any.
fn long_name(parts: &[(u8, u8, Vec<u16>)], short: &[u8]) -> Option<String> {
    let mut sum = 0_u8;
    for byte in short {
        sum = (sum / 2 + sum % 2 * 128).wrapping_add(*byte);
    }
    let count = parts.len();
    let mut units = Vec::new();
    for (index, (order, checksum, part)) in parts.iter().rev().enumerate() {
        let last = if index + 1 == count { 0x40 } else { 0 };
        assert_eq!(usize::from(*order), last + index + 1);
        assert_eq!(*checksum, sum);
        units.extend(part);
    }
    if let Some(end) = units.iter().position(|unit| *unit == 0) {
        let padding = units.split_off(end);
        assert!(padding[1..].iter().all(|unit| *unit == 0xffff));
        assert!(padding.len() <= 13);
    }
    (count > 0).then(|| String::from_utf16(&units).expect("name is UTF-16"))
}
