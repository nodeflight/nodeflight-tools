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
//! The nodes are checked only: the tools have no use for the memory map.

use nf_kdl::{Node, Span};

use super::family::MemoryKind;
use crate::reader::{HARDWARE, Reader, integer};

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

/// Checks the memory nodes of the chip `name`.
pub(super) fn check(reader: &mut Reader<'_>, chip: &Node, name: &str, kind: MemoryKind) {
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
        return;
    }
    let errors = reader.error_count();
    let mut regions = Vec::new();
    if let Some(node) = reader.single(chip, "flash") {
        regions.extend(flash(reader, node).into_iter().flatten());
    }
    regions.extend(named("ram").filter_map(|node| ram(reader, node)));
    if reader.error_count() > errors {
        return;
    }
    if !regions.iter().any(|region| region.name == MAIN_RAM) {
        reader.missing_node(chip, "ram ram");
    }
    check_regions(reader, &mut regions);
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

/// Reads a `flash` node: the region of the program and, in the last sector,
/// the one of the files of `/int`.
fn flash(reader: &mut Reader<'_>, node: &Node) -> Option<[Region; 2]> {
    const PROPERTIES: [&str; 3] = ["origin", "size", "sectors"];
    reader.arguments::<0>(node);
    reader.properties(node, &PROPERTIES);
    reader.children(node, &[]);
    let start = origin(reader, node);
    let size = size(reader, node);
    let value = reader.required(node, "sectors");
    let sectors = value
        .as_ref()
        .and_then(|value| reader.parse("sectors", value, |value| parse_sectors(&value.as_text()?)));
    let (start, size, (total, last)) = (start?, size?, sectors?);
    if total != size {
        let headline = format!("Invalid sectors, {total} bytes in all, expected {size}");
        reader.error(value?.span, HARDWARE, headline);
        return None;
    }
    let split = start + (total - last);
    let region = |name: &str, start, end| Region {
        name: name.to_owned(),
        start,
        end,
        span: node.name().span,
    };
    Some([
        region("FLASH_APP", start, split),
        region("FLASH_L1CONF", split, split + last),
    ])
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

/// Parses `<size>[*<count>] ...`, at least two sectors. Returns the size of
/// all and the one of the last.
fn parse_sectors(text: &str) -> Option<(u64, u64)> {
    let mut total: u64 = 0;
    let mut sectors: u64 = 0;
    let mut last = 0;
    for item in text.split_ascii_whitespace() {
        let (size, count) = match item.split_once('*') {
            Some((size, count)) if !count.starts_with(['0', '+']) => (size, count.parse().ok()?),
            Some(_) => return None,
            None => (item, 1),
        };
        last = parse_size(size)?;
        total = total.checked_add(last.checked_mul(count)?)?;
        sectors = sectors.checked_add(count)?;
    }
    (sectors >= 2 && total <= END).then_some((total, last))
}

#[cfg(test)]
mod tests {
    use super::{parse_sectors, parse_size};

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
        let expected = Some((512 * 1024, 128 * 1024));
        assert_eq!(parse_sectors("16K*4 64K 128K*3"), expected);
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
}
