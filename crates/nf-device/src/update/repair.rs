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

//! Board after an update that failed, and how to know it again.
//!
//! An update erases and writes one sector after the other, and writes blocks in
//! ascending order. When it ends early, every sector is in one of these states:
//!
//! - The old content: the update did not come to the sector, or the sector is
//!   write-protected.
//! - The new content, with erased bytes in place of the parts that were not
//!   written: the end of the sector, blocks of 0xff, the start of the program, and
//!   the boot sector of a disk.
//!
//! A loss of power can cut one operation of the whole update besides, so one place
//! in the flash can be in between:
//!
//! - An erase only sets bits, so its sector has every set bit of the old content.
//! - A write only clears bits, so the cells that it was at have every set bit of
//!   the new content.

use std::fmt;

use nf_dfu::{Layout, Port as UsbPort};
use nfcp::state::ChipId;

use super::disk::is_disk;
use super::flash;
use super::left::Recovery;

/// Most bytes that a chip programs at a time: a double word on the STM32F4 and
/// STM32F7, by "Flash programming sequences" in RM0090 rev 23, RM0383 rev 4, RM0390
/// rev 9, RM0385 rev 9 and RM0431 rev 5. A cut write of a larger unit is refused.
const WRITE_UNIT: usize = 8;

/// Content of a flash and what is whole in it.
pub struct Content {
    pub flash: Vec<u8>,
    pub whole: Whole,
}

/// Parts of a flash that no interrupted update left behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Whole {
    /// The program is there and starts.
    pub program: bool,
    /// Every disk with a boot sector is whole.
    pub disks: bool,
}

impl Whole {
    /// Judges a flash alone, without knowledge of an update that failed. The
    /// start of the program and the boot sector of a disk are written last.
    pub fn of(flash: &[u8]) -> Self {
        Self {
            program: flash::has_start(flash),
            disks: true,
        }
    }
}

/// What a board in the boot loader is known by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identity {
    /// The boot loader tells the ID of the chip.
    Chip(ChipId),
    /// The boot loader does not tell it. The content of the flash has to fit too.
    UsbPort(UsbPort),
}

/// Board that an update began to change and did not finish, for another update
/// that goes on from the boot loader.
///
/// Holds the old and the new content of the flash. Lives in memory only.
pub struct Repair {
    pub(super) recovery: Recovery,
    pub(super) board: Option<String>,
    pub(super) identity: Identity,
    pub(super) before: Content,
    /// What the update was to write. Whole.
    pub(super) written: Vec<u8>,
}

/// Leaves out the content of the flash.
impl fmt::Debug for Repair {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Repair")
            .field("recovery", &self.recovery)
            .field("board", &self.board)
            .field("identity", &self.identity)
            .finish_non_exhaustive()
    }
}

impl Repair {
    /// Returns the target and the backup of the update that failed.
    pub fn recovery(&self) -> &Recovery {
        &self.recovery
    }

    /// Returns what is whole in a flash that the update can have left; `None` for
    /// a flash that it cannot have left.
    pub(super) fn examine(&self, layout: &Layout, found: &[u8]) -> Option<Whole> {
        let (before, written) = (&self.before.flash, &self.written);
        if !can_be_left(layout, before, written, found) {
            return None;
        }
        let is_whole = |start: usize| {
            found[start..] == written[start..]
                || self.before.whole.disks && found[start..] == before[start..]
        };
        let starts = layout.sectors().skip(1);
        let mut starts = starts.map(|sector| sector.offsets(layout).start);
        Some(Whole {
            program: found == written || self.before.whole.program && found == before,
            disks: starts.all(|start| !is_disk(&found[start..]) || is_whole(start)),
        })
    }
}

/// Reports whether an update from `before` to `written` can leave `found`, by the
/// states in the description of the module.
fn can_be_left(layout: &Layout, before: &[u8], written: &[u8], found: &[u8]) -> bool {
    if [before.len(), written.len(), found.len()] != [layout.size(); 3] {
        return false;
    }
    // One operation runs at a time.
    let mut is_cut = false;
    layout.sectors().all(|sector| {
        let part = sector.offsets(layout);
        let [before, written, found] = [before, written, found].map(|all| &all[part.clone()]);
        if found == before {
            return true;
        }
        let units = found.chunks(WRITE_UNIT).zip(written.chunks(WRITE_UNIT));
        let mut others = units.filter(|(found, written)| {
            let mut bytes = found.iter().zip(*written);
            !bytes.all(|(found, written)| found == written || *found == 0xff)
        });
        let is_write = match (others.next(), others.next()) {
            (None, _) => return true,
            (Some((found, written)), None) => has_bits_of(found, written),
            (Some(_), Some(_)) => false,
        };
        let is_first = !std::mem::replace(&mut is_cut, true);
        is_first && (is_write || has_bits_of(found, before))
    })
}

/// Reports whether every set bit of `from` is set in `found`.
fn has_bits_of(found: &[u8], from: &[u8]) -> bool {
    let mut bytes = found.iter().zip(from);
    bytes.all(|(found, from)| found & from == *from)
}

#[cfg(test)]
mod tests {
    use nf_dfu::Layout;

    use super::can_be_left;

    /// Three sectors of 1024 bytes.
    fn flashes() -> (Layout, Vec<u8>, Vec<u8>) {
        let layout = "0x08000000 1K*3".parse().unwrap();
        let mut random = fastrand::Rng::with_seed(4);
        let mut flash = || (0..3072).map(|_| random.u8(..0xff)).collect();
        (layout, flash(), flash())
    }

    #[test]
    fn old_new_and_erased_parts() {
        let (layout, old, new) = flashes();
        let expect = |found: &[u8], expected| {
            assert_eq!(can_be_left(&layout, &old, &new, found), expected);
        };
        expect(&old, true);
        expect(&new, true);
        let mut found = [&[0xff; 1024], &new[1024..2048], &old[2048..]].concat();
        expect(&found, true);
        found[1500..2048].fill(0xff);
        expect(&found, true);
        // Old and new bytes in one sector.
        found[1500..2048].copy_from_slice(&old[1500..2048]);
        expect(&found, false);
        expect(&[0; 3072], false);
        expect(&old[..2048], false);
    }

    #[test]
    fn one_erase_can_be_cut() {
        let (layout, old, new) = flashes();
        let is_left = |found: &[u8]| can_be_left(&layout, &old, &new, found);
        let mut found = old.clone();
        found[1024..2048].iter_mut().for_each(|byte| *byte |= 0x24);
        assert!(is_left(&found));
        // A cleared bit is no part of an erase.
        let place = (1024..2048).find(|&at| old[at] & 1 != 0).unwrap();
        found[place] &= !1;
        assert!(!is_left(&found));
        found[place] |= 1;
        found[..1024].iter_mut().for_each(|byte| *byte |= 0x24);
        assert!(!is_left(&found));
    }

    #[test]
    fn one_write_can_be_cut() {
        let (layout, old, new) = flashes();
        let is_left = |found: &[u8]| can_be_left(&layout, &old, &new, found);
        let mut found = old.clone();
        found[1024..1536].copy_from_slice(&new[1024..1536]);
        found[1536..2048].fill(0xff);
        found[1536] = new[1536] | 0x24;
        found[1537] = new[1537] | 0x42;
        assert!(is_left(&found));
        // Another unit of the same sector, and an erase besides.
        let mut second = found.clone();
        second[1600] = 0;
        assert!(!is_left(&second));
        found[..1024].iter_mut().for_each(|byte| *byte |= 0x24);
        assert!(!is_left(&found));
    }

    #[test]
    fn a_cut_write_is_in_one_unit() {
        let (layout, old, mut new) = flashes();
        new[1536..1552].fill(0);
        let mut found = old.clone();
        found[1024..1536].copy_from_slice(&new[1024..1536]);
        found[1536..2048].fill(0xff);
        // First and last byte of a unit.
        found[1536] = 0x24;
        found[1543] = 0x42;
        assert!(can_be_left(&layout, &old, &new, &found));
        // First byte of the next one.
        found[1544] = 0x24;
        assert!(!can_be_left(&layout, &old, &new, &found));
    }
}
