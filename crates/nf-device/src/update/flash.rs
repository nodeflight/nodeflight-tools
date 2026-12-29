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

//! Replacement of the content of a flash, in an order that leaves no program
//! which starts and is incomplete.

use std::ops::Range;

use nf_dfu::{Client, Device, Error, Layout, Sector};
use nfcp::Clock;

use super::disk::{BOOT_SECTOR, is_disk};
use super::meter::Meter;
use crate::observer::{Progress, Step};

/// Stack pointer and reset vector. A chip whose reset vector is erased runs no
/// program.
const START: usize = 8;

/// Part of the size of a sector that its erase counts in [`Step::Write`]. An
/// estimate: only the pace of the progress depends on it.
const ERASE_DIVISOR: usize = 8;

/// Header of the note with the build ID: lengths of name and ID, type, name.
const NOTE: &[u8; 16] = b"\x04\0\0\0\x14\0\0\0\x03\0\0\0GNU\0";

/// Returns the build ID of a program; `None` for another firmware.
pub fn build_id(flash: &[u8]) -> Option<String> {
    let words = (0..flash.len()).step_by(4);
    let mut places = words.filter(|&at| flash[at..].starts_with(NOTE));
    let start = places.next()? + NOTE.len();
    let id = flash.get(start..start + 20)?;
    Some(id.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Reports whether a flash starts with a stack pointer and a reset vector.
pub fn has_start(flash: &[u8]) -> bool {
    let words = flash[..START].as_chunks::<4>().0;
    words.iter().all(|word| *word != [0xff; 4])
}

/// What a write left in the flash when it failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extent {
    /// The old content.
    Unchanged,
    /// The device did not tell whether a change of the first sector happened.
    Unknown,
    /// The start of the program is erased.
    Incomplete,
}

/// Failure of a write.
#[derive(Debug)]
pub struct WriteError {
    pub cause: WriteCause,
    pub extent: Extent,
}

#[derive(Debug)]
pub enum WriteCause {
    BootLoader(Error),
    /// The flash has another content than was written, from this address on.
    Differs(u32),
}

impl From<Error> for WriteCause {
    fn from(error: Error) -> Self {
        Self::BootLoader(error)
    }
}

/// Sectors to erase, by their index.
struct Changes {
    /// First sectors of disks, not the first one of the flash.
    disks: Vec<usize>,
    /// All other sectors whose content differs.
    others: Vec<usize>,
}

impl Changes {
    /// Finds the disks at the starts of sectors, in the old and in the new
    /// content: a backup does not tell the place of `/int`, and either content
    /// can be the one of another firmware. A disk reaches to the end of the
    /// flash, and changes with any sector from its start on.
    fn new(layout: &Layout, current: &[u8], wanted: &[u8]) -> Self {
        let sectors = layout.sectors();
        let differing: Vec<usize> = sectors
            .filter(|sector| current[sector.offsets(layout)] != wanted[sector.offsets(layout)])
            .map(|sector| sector.index())
            .collect();
        let last = differing.last().copied();
        let disks: Vec<usize> = layout
            .sectors()
            .skip(1)
            .filter(|sector| Some(sector.index()) <= last)
            .filter(|sector| {
                let start = sector.offsets(layout).start;
                is_disk(&current[start..]) || is_disk(&wanted[start..])
            })
            .map(|sector| sector.index())
            .collect();
        let others = differing.into_iter().filter(|index| !disks.contains(index));
        Self {
            others: others.collect(),
            disks,
        }
    }

    fn count(&self) -> usize {
        self.disks.len() + self.others.len()
    }

    /// Returns the part of a sector that is written before the comparison;
    /// `None` for a sector that stays. The first sector always changes.
    fn part(&self, sector: Sector, layout: &Layout) -> Option<Range<usize>> {
        let index = sector.index();
        let Range { start, end } = sector.offsets(layout);
        if index == 0 {
            Some(START..end)
        } else if self.others.contains(&index) {
            Some(start..end)
        } else if self.disks.contains(&index) {
            Some(start + BOOT_SECTOR..end)
        } else {
            None
        }
    }

    /// Returns the total of [`Step::Write`]. Every sector with a part is erased
    /// once.
    fn work<D: Device, C: Clock>(&self, client: &Client<D, C>, wanted: &[u8]) -> usize {
        let layout = client.layout();
        let sectors = layout.sectors();
        let work = sectors.filter_map(|sector| {
            let part = self.part(sector, layout)?;
            Some(erase_work(sector) + client.write_size(part.start, &wanted[part]))
        });
        work.sum()
    }
}

/// Returns the share of an erase in [`Step::Write`].
fn erase_work(sector: Sector) -> usize {
    (sector.size() as usize).div_ceil(ERASE_DIVISOR)
}

/// Returns the number of sectors that [`replace`] changes, without a first
/// sector that gets its old content again.
pub fn changed_sectors(layout: &Layout, current: &[u8], wanted: &[u8]) -> usize {
    Changes::new(layout, current, wanted).count()
}

/// Changes the content of the flash from `current` to `wanted`, with the sectors
/// that differ, the first one, and the first one of a disk that changes.
///
/// Erases the first sector first and writes the start of the program last, after
/// the comparison of the whole flash. An interruption in between leaves a chip
/// that starts no program, and never one that starts a part of it. The
/// comparison is the only way to find a write-protected sector, whose erase and
/// write report success (AN3156, sections 5.1 and 5.3).
///
/// Erases the boot sector of a disk before the rest of the disk, and writes it
/// after the comparison. A later update that keeps `/int` takes every disk with
/// a boot sector for a whole one.
///
/// `report` takes the progress of [`Step::Write`] and [`Step::Compare`]. The boot
/// sectors and the start of the program, which follow the comparison, do not
/// count.
pub fn replace<D: Device, C: Clock>(
    client: &mut Client<D, C>,
    current: &[u8],
    wanted: &[u8],
    report: &mut dyn FnMut(Progress),
) -> Result<(), WriteError> {
    let changes = Changes::new(client.layout(), current, wanted);
    if changes.count() == 0 {
        return Ok(());
    }
    let mut writing = Meter::new(Step::Write, changes.work(client, wanted), report);
    erase_first(client, current, &mut writing)?;
    fill(client, &changes, wanted, writing).map_err(|cause| WriteError {
        cause,
        extent: Extent::Incomplete,
    })?;
    write_start(client, wanted)
}

/// Erases the first sector and checks that it is erased.
fn erase_first<D: Device, C: Clock>(
    client: &mut Client<D, C>,
    current: &[u8],
    writing: &mut Meter<'_>,
) -> Result<(), WriteError> {
    let layout = client.layout();
    let sector = layout.sectors().next().expect("layout has a sector");
    let first = sector.offsets(layout);
    let result = client.erase(0);
    // Also after an error: the sector tells what happened to it.
    let found = client.read(first.clone());
    let extent = match &found {
        Ok(found) if *found == current[first.clone()] => Extent::Unchanged,
        Ok(found) if !has_start(found) => Extent::Incomplete,
        _ => Extent::Unknown,
    };
    let cause = match (result, found) {
        (Err(error), _) | (Ok(()), Err(error)) => error.into(),
        (Ok(()), Ok(found)) => match found.iter().position(|&byte| byte != 0xff) {
            None => {
                writing.advance(erase_work(sector));
                return Ok(());
            }
            Some(place) => WriteCause::Differs(client.layout().address(place)),
        },
    };
    Err(WriteError { cause, extent })
}

/// Writes everything but the start of the program, the boot sectors of disks
/// after the comparison of the flash.
fn fill<D: Device, C: Clock>(
    client: &mut Client<D, C>,
    changes: &Changes,
    wanted: &[u8],
    mut writing: Meter<'_>,
) -> Result<(), WriteCause> {
    let layout = client.layout().clone();
    let boot_sectors = layout
        .sectors()
        .filter(|sector| changes.disks.contains(&sector.index()))
        .map(|sector| (sector, sector.offsets(&layout).start))
        .map(|(sector, start)| (sector, start..start + BOOT_SECTOR));
    let boot_sectors: Vec<_> = boot_sectors.collect();

    // Content for the comparison, without the parts that are written later.
    let mut expected = wanted.to_vec();
    expected[..START].fill(0xff);
    for (sector, place) in &boot_sectors {
        expected[place.clone()].fill(0xff);
        client.erase(sector.index())?;
        writing.advance(erase_work(*sector));
        // The rest of a disk whose boot sector stays must not change.
        compare(client, place.start, &expected[place.clone()])?;
    }
    for sector in layout.sectors() {
        let Some(part) = changes.part(sector, &layout) else {
            continue;
        };
        let index = sector.index();
        // The first sector and those of `disks` are erased already.
        if index != 0 && changes.others.contains(&index) {
            client.erase(index)?;
            writing.advance(erase_work(sector));
        }
        client.write_with(part.start, &wanted[part], |bytes| writing.advance(bytes))?;
    }
    let mut comparing = writing.next(Step::Compare, expected.len());
    let found = client.read_with(0..expected.len(), |bytes| comparing.advance(bytes))?;
    check(client.layout(), 0, &found, &expected)?;

    for (_, place) in boot_sectors {
        let result = client.write(place.start, &wanted[place.clone()]);
        // The content counts, also when the answer to the write was a failure.
        compare(client, place.start, &wanted[place]).map_err(|cause| match result {
            Ok(()) => cause,
            Err(error) => error.into(),
        })?;
    }
    Ok(())
}

/// Reads a part of the flash and compares it.
fn compare<D: Device, C: Clock>(
    client: &mut Client<D, C>,
    offset: usize,
    expected: &[u8],
) -> Result<(), WriteCause> {
    let found = client.read(offset..offset + expected.len())?;
    check(client.layout(), offset, &found, expected)
}

/// Compares the content of a part of the flash, which starts at `offset`.
fn check(layout: &Layout, offset: usize, found: &[u8], expected: &[u8]) -> Result<(), WriteCause> {
    match found.iter().zip(expected).position(|(a, b)| a != b) {
        None => Ok(()),
        Some(place) => Err(WriteCause::Differs(layout.address(offset + place))),
    }
}

fn write_start<D: Device, C: Clock>(
    client: &mut Client<D, C>,
    wanted: &[u8],
) -> Result<(), WriteError> {
    let result = client.write(0, &wanted[..START]);
    let found = client.read(0..START);
    let (cause, extent) = match (result, found) {
        // The content counts, also when the answer to the write was a failure.
        (_, Ok(found)) if found == wanted[..START] => return Ok(()),
        (result, Ok(found)) => {
            let extent = if has_start(&found) {
                Extent::Unknown
            } else {
                Extent::Incomplete
            };
            let place = client.layout().origin();
            let differs = WriteCause::Differs(place);
            (result.err().map_or(differs, WriteCause::from), extent)
        }
        (Err(error), Err(_)) | (Ok(()), Err(error)) => (error.into(), Extent::Unknown),
    };
    Err(WriteError { cause, extent })
}
