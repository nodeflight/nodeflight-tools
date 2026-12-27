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

//! Names of directory entries: long names, and the short names that every entry
//! has beside them.

use std::collections::BTreeSet;

/// Longest name, in characters.
const MAX_NAME_CHARACTERS: usize = 255;
const BASE_BYTES: usize = 8;
const SUFFIX_BYTES: usize = 3;

/// Short name of an entry: 8 bytes, and 3 of the suffix, padded with spaces.
pub(super) type ShortName = [u8; BASE_BYTES + SUFFIX_BYTES];

/// Returns whether the file system can hold a file with the name, and the
/// firmware can open it.
///
/// Names are ASCII: the firmware compares other characters by its code page.
pub(super) fn is_valid(name: &str) -> bool {
    let is_allowed = |c: char| (c == ' ' || c.is_ascii_graphic()) && !r#""*/:<>?\|"#.contains(c);
    // The firmware drops dots and spaces at the end of a path.
    (1..=MAX_NAME_CHARACTERS).contains(&name.len())
        && name.chars().all(is_allowed)
        && !name.ends_with(['.', ' '])
}

/// Returns the short name that is equal to `name`; `None` for a name that needs
/// a long one, such as every name in lower case.
pub(super) fn exact(name: &str) -> Option<ShortName> {
    let (base, suffix) = name.rsplit_once('.').unwrap_or((name, ""));
    let fits = (1..=BASE_BYTES).contains(&base.len())
        && suffix.len() <= SUFFIX_BYTES
        && (name.contains('.') != suffix.is_empty());
    (fits && base.bytes().chain(suffix.bytes()).all(is_short)).then(|| join(base, suffix))
}

/// Returns a short name for an entry with the long name `name`, other than those
/// of `taken`.
///
/// `taken` has the names of the directory in upper case: the firmware finds a
/// file by its short name too, which must not be the name of another one.
pub(super) fn alias(name: &str, taken: &BTreeSet<String>) -> ShortName {
    let (base, suffix) = match name.rsplit_once('.') {
        Some((base, suffix)) if !base.is_empty() => (base, suffix),
        _ => (name, ""),
    };
    let base = shorten(base);
    let mut suffix = shorten(suffix);
    suffix.truncate(SUFFIX_BYTES);
    let mut number = 1_u32;
    loop {
        let tail = format!("~{number}");
        let kept = base.len().min(BASE_BYTES - tail.len());
        let short = join(&format!("{}{tail}", &base[..kept]), &suffix);
        if !taken.contains(&text(&short)) {
            return short;
        }
        number += 1;
    }
}

/// Returns a short name as a path has it.
pub(super) fn text(short: &ShortName) -> String {
    let (base, suffix) = short.split_at(BASE_BYTES);
    let part = |bytes| String::from_utf8_lossy(bytes).trim_end().to_owned();
    let (base, suffix) = (part(base), part(suffix));
    if suffix.is_empty() {
        base
    } else {
        format!("{base}.{suffix}")
    }
}

/// Returns the checksum that ties the entries of a long name to the short one.
pub(super) fn checksum(short: &ShortName) -> u8 {
    let add = |sum: u8, byte: &u8| sum.rotate_right(1).wrapping_add(*byte);
    short.iter().fold(0, add)
}

fn is_short(byte: u8) -> bool {
    byte.is_ascii_uppercase() || byte.is_ascii_digit() || b"!#$%&'()-@^_`{}~".contains(&byte)
}

/// Writes a part of a long name with the characters of a short one.
fn shorten(part: &str) -> String {
    let bytes = part.bytes().filter(|byte| !b" .".contains(byte));
    let bytes = bytes.map(|byte| byte.to_ascii_uppercase());
    bytes
        .map(|byte| char::from(if is_short(byte) { byte } else { b'_' }))
        .collect()
}

/// Pads the parts, which are not longer than their fields.
fn join(base: &str, suffix: &str) -> ShortName {
    let mut short = [b' '; BASE_BYTES + SUFFIX_BYTES];
    short[..base.len()].copy_from_slice(base.as_bytes());
    short[BASE_BYTES..BASE_BYTES + suffix.len()].copy_from_slice(suffix.as_bytes());
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taken(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| name.to_ascii_uppercase()).collect()
    }

    #[test]
    fn exact_names_are_in_upper_case() {
        assert_eq!(exact("BOOT.NET").as_ref(), Some(b"BOOT    NET"));
        assert_eq!(exact("A").as_ref(), Some(b"A          "));
        for name in ["boot.net", "BOOT.NFNET", "A.B.C", ".A", "A B", "ABCDEFGHI"] {
            assert_eq!(exact(name), None, "{name}");
        }
    }

    #[test]
    fn aliases_differ_from_every_name() {
        let alias = |name, names: &[&str]| text(&alias(name, &taken(names)));
        assert_eq!(alias("boot.nfnet", &[]), "BOOT~1.NFN");
        assert_eq!(alias("boot.nfnet", &["boot~1.nfn"]), "BOOT~2.NFN");
        assert_eq!(alias("defaults.nfnet", &[]), "DEFAUL~1.NFN");
        assert_eq!(alias("a b+c.d.e", &[]), "AB_CD~1.E");
        assert_eq!(alias(".hidden", &[]), "HIDDEN~1");
        let many: Vec<_> = (1..=9).map(|n| format!("DEFAUL~{n}")).collect();
        let many: Vec<_> = many.iter().map(String::as_str).collect();
        assert_eq!(alias("defaults", &many), "DEFAU~10");
    }

    #[test]
    fn names_that_the_firmware_cannot_open_are_invalid() {
        for name in ["", ".", "..", "a.", "a ", "a:b", "a\\b", "å", "a\tb"] {
            assert!(!is_valid(name), "{name}");
        }
        assert!(!is_valid(&"n".repeat(256)));
        for name in ["a", " a", ".a", "a b.c+d", &"n".repeat(255)] {
            assert!(is_valid(name), "{name}");
        }
    }
}
