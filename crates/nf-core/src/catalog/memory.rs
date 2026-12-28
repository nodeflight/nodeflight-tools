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

//! Memory of a chip: the `flash` and `ram` nodes of `.nfchip` files.
//!
//! The `ram` nodes are checked only: the tools have no use for them.

use std::ops::Range;

use nf_kdl::{Node, Span};

use super::family::MemoryKind;
use crate::reader::{HARDWARE, Reader, integer, property};

/// First address after the address space.
const END: u64 = 1 << 32;
/// Region of data and stack, which every chip has.
const MAIN_RAM: &str = "RAM";

/// Region of the memory map.
struct Region {
    name: String,
    start: u64,
    end: u64,
    /// Of the node.
    span: Option<Span>,
}

/// Flash of a chip: the program, and the disk `/int` in the sectors at the end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flash {
    start: u64,
    sectors: Sectors,
    /// Bytes of the sectors of `/int`.
    internal: u64,
}

impl Flash {
    /// Returns the addresses of the flash.
    pub fn range(&self) -> Range<u64> {
        self.start..self.start + self.sectors.total()
    }

    /// Returns the addresses of the sectors before those of `/int`.
    pub fn program(&self) -> Range<u64> {
        self.start..self.internal().start
    }

    /// Returns the addresses of the sectors of `/int`.
    pub fn internal(&self) -> Range<u64> {
        let end = self.range().end;
        end - self.internal..end
    }

    /// Returns size and number of equal sectors in a row, in address order.
    pub fn sectors(&self) -> impl Iterator<Item = (u64, u64)> {
        self.sectors.0.iter().map(|run| (run.size, run.count))
    }
}

/// Checks the memory nodes of the chip `name`. Returns the flash; `None` for a
/// chip without one, or after an error.
pub(super) fn read(
    reader: &mut Reader<'_>,
    chip: &Node,
    name: &str,
    kind: MemoryKind,
) -> Option<Flash> {
    let named = |word| {
        let children = chip.children().iter();
        children.filter(move |child| child.name().value.as_str() == word)
    };
    if kind == MemoryKind::Host {
        for node in named("flash").chain(named("ram")) {
            let word = &node.name().value;
            let headline = format!("Unexpected {word} in chip {name} with memory=host");
            reader.node_error(node, HARDWARE, headline);
        }
        return None;
    }
    let errors = reader.error_count();
    let node = reader.single(chip, "flash");
    let flash = node.and_then(|node| Some((flash(reader, node)?, node.name().span)));
    let mut regions = Vec::new();
    if let Some((flash, span)) = &flash {
        let areas = [
            ("FLASH_APP", flash.program()),
            ("FLASH_L1CONF", flash.internal()),
        ];
        regions.extend(areas.map(|(name, area)| Region {
            name: name.to_owned(),
            start: area.start,
            end: area.end,
            span: *span,
        }));
    }
    regions.extend(named("ram").filter_map(|node| ram(reader, node)));
    if reader.error_count() > errors {
        return None;
    }
    if !regions.iter().any(|region| region.name == MAIN_RAM) {
        reader.missing_node(chip, "ram ram");
    }
    check_regions(reader, &mut regions);
    flash.map(|(flash, _)| flash)
}

fn check_regions(reader: &mut Reader<'_>, regions: &mut [Region]) {
    for (index, region) in regions.iter().enumerate() {
        let name = &region.name;
        if regions[..index].iter().any(|other| other.name == *name) {
            reader.duplicate(region.span, "region", name);
        }
        if region.end > END {
            let headline = format!(
                "Invalid region {name}, end {:#x} above {END:#x}",
                region.end
            );
            reader.error(region.span, HARDWARE, headline);
        }
    }
    regions.sort_by_key(|region| region.start);
    for pair in regions.windows(2) {
        if let [first, second] = pair
            && second.start < first.end
        {
            let headline = format!("Overlapping regions {} and {}", first.name, second.name);
            reader.error(second.span, HARDWARE, headline);
        }
    }
}

/// Reads a `flash` node.
fn flash(reader: &mut Reader<'_>, node: &Node) -> Option<Flash> {
    const PROPERTIES: [&str; 4] = ["origin", "size", "sectors", "l1conf"];
    reader.arguments::<0>(node);
    reader.properties(node, &PROPERTIES);
    reader.children(node, &[]);
    let start = origin(reader, node);
    let size = size(reader, node);
    let value = reader.required(node, "sectors");
    let sectors = value
        .as_ref()
        .and_then(|value| reader.parse("sectors", value, |value| parse_sectors(&value.as_text()?)));
    // Outer `None`: invalid value. Inner `None`: property absent.
    let l1conf = match property(node, "l1conf") {
        Some(value) => reader
            .parse("size", &value, |value| parse_size(&value.as_text()?))
            .map(|size| Some((size, value.span))),
        None => Some(None),
    };
    let (start, size, sectors, l1conf) = (start?, size?, sectors?, l1conf?);
    let total = sectors.total();
    if total != size {
        let headline = format!("Invalid sectors, {total} bytes in all, expected {size}");
        reader.error(value?.span, HARDWARE, headline);
        return None;
    }
    let internal = match l1conf {
        None => sectors.last(),
        Some((disk, span)) => {
            let expected = match sectors.tail(disk) {
                Tail::Sectors => None,
                Tail::All => Some("at least one sector left for program"),
                Tail::Partial => Some("whole sectors at end of flash"),
            };
            if let Some(expected) = expected {
                let headline = format!("Invalid l1conf, {disk} bytes, expected {expected}");
                reader.error(span, HARDWARE, headline);
                return None;
            }
            disk
        }
    };
    Some(Flash {
        start,
        sectors,
        internal,
    })
}

fn ram(reader: &mut Reader<'_>, node: &Node) -> Option<Region> {
    let name = reader.arguments(node).and_then(|[value]| {
        reader.parse("name", value, |value| {
            let name = crate::reader::identifier(value)?;
            // The region has the name in capitals.
            let is_lowercase = !name.contains(|c: char| c.is_ascii_uppercase());
            (is_lowercase && !name.starts_with('_')).then_some(name)
        })
    });
    reader.properties(node, &["origin", "size"]);
    reader.children(node, &[]);
    let start = origin(reader, node);
    let size = size(reader, node);
    let start = start?;
    Some(Region {
        name: name?.to_ascii_uppercase(),
        start,
        end: start + size?,
        span: node.name().span,
    })
}

fn origin(reader: &mut Reader<'_>, node: &Node) -> Option<u64> {
    let value = reader.required(node, "origin")?;
    reader.parse("address", &value, |value| {
        u64::try_from(integer(value)?).ok().filter(|a| *a < END)
    })
}

fn size(reader: &mut Reader<'_>, node: &Node) -> Option<u64> {
    let value = reader.required(node, "size")?;
    reader.parse("size", &value, |value| parse_size(&value.as_text()?))
}

/// Parses `<n>`, `<n>K` or `<n>M`. No size above the address space is valid,
/// so sums of sizes do not overflow.
fn parse_size(text: &str) -> Option<u64> {
    let (digits, unit) = match text.as_bytes().last()? {
        b'K' => (&text[..text.len() - 1], 1 << 10),
        b'M' => (&text[..text.len() - 1], 1 << 20),
        _ => (text, 1),
    };
    let is_number = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
    let number: u64 = is_number.then(|| digits.parse().ok())??;
    number
        .checked_mul(unit)
        .filter(|size| (1..=END).contains(size))
}

/// Sectors of a flash in address order, as runs of one size. A count can be
/// billions, so the runs are not expanded.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sectors(Vec<Run>);

/// `count` sectors of `size` bytes, neither zero.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Run {
    size: u64,
    count: u64,
}

impl Run {
    /// Returns the size of all sectors of the run, at most [`END`].
    fn bytes(&self) -> u64 {
        self.size * self.count
    }
}

/// Relation of a size at the end of a flash to its sectors.
#[derive(Debug, PartialEq, Eq)]
enum Tail {
    /// Whole sectors, not all of them.
    Sectors,
    /// Every sector.
    All,
    /// No whole number of sectors.
    Partial,
}

impl Sectors {
    fn total(&self) -> u64 {
        self.0.iter().map(Run::bytes).sum()
    }

    /// Returns the size of the last sector.
    fn last(&self) -> u64 {
        self.0.last().map_or(0, |run| run.size)
    }

    fn tail(&self, size: u64) -> Tail {
        let mut rest = size;
        for (index, run) in self.0.iter().enumerate().rev() {
            if rest < run.bytes() {
                return if rest.is_multiple_of(run.size) {
                    Tail::Sectors
                } else {
                    Tail::Partial
                };
            }
            rest -= run.bytes();
            if rest == 0 {
                return if index == 0 { Tail::All } else { Tail::Sectors };
            }
        }
        // Larger than the flash.
        Tail::Partial
    }
}

/// Parses `<size>[*<count>] ...`, at least two sectors, at most [`END`] bytes
/// in all.
fn parse_sectors(text: &str) -> Option<Sectors> {
    let mut total: u64 = 0;
    let mut runs = Vec::new();
    for item in text.split_ascii_whitespace() {
        let (size, count) = match item.split_once('*') {
            Some((size, count)) if !count.starts_with(['0', '+']) => (size, count.parse().ok()?),
            Some(_) => return None,
            None => (item, 1),
        };
        let size = parse_size(size)?;
        total = total.checked_add(size.checked_mul(count)?)?;
        runs.push(Run { size, count });
    }
    let is_single = matches!(runs[..], [] | [Run { count: 1, .. }]);
    (!is_single && total <= END).then_some(Sectors(runs))
}

#[cfg(test)]
mod tests {
    use super::{Tail, parse_sectors, parse_size};

    #[test]
    fn sizes_have_units() {
        assert_eq!(parse_size("16"), Some(16));
        assert_eq!(parse_size("16K"), Some(16 * 1024));
        assert_eq!(parse_size("2M"), Some(2 * 1024 * 1024));
        for text in [
            "",
            "K",
            "0K",
            "16k",
            "16Q",
            "-16K",
            "+1",
            "99999999999999999999",
        ] {
            assert_eq!(parse_size(text), None, "{text}");
        }
    }

    #[test]
    fn sectors_are_two_or_more() {
        let sectors = parse_sectors("16K*4 64K 128K*3").expect("valid sectors");
        assert_eq!((sectors.total(), sectors.last()), (512 * 1024, 128 * 1024));
        for text in [
            "16K",
            "16K*0 1K 1K",
            "16K*x 1K",
            "16K* 16K",
            "*2",
            "16K*2*2",
            "",
        ] {
            assert_eq!(parse_sectors(text), None, "{text}");
        }
    }

    #[test]
    fn tails_are_whole_sectors() {
        let sectors = parse_sectors("16K*4 64K 128K*3").expect("valid sectors");
        for (kib, tail) in [
            (128, Tail::Sectors),
            (384, Tail::Sectors),
            (448, Tail::Sectors),
            (464, Tail::Sectors),
            (496, Tail::Sectors),
            (512, Tail::All),
            (64, Tail::Partial),
            (192, Tail::Partial),
            (400, Tail::Partial),
            (513, Tail::Partial),
            (1024, Tail::Partial),
        ] {
            assert_eq!(sectors.tail(kib * 1024), tail, "{kib}K");
        }
        // A count that no list of sectors holds.
        let sectors = parse_sectors("1*4294967296").expect("valid sectors");
        assert_eq!(sectors.tail(1), Tail::Sectors);
        assert_eq!(sectors.tail((1 << 32) - 1), Tail::Sectors);
        assert_eq!(sectors.tail(1 << 32), Tail::All);
    }
}
