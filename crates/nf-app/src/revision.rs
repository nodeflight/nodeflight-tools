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

//! Identifiers of states and steps, so that an edit or an undo made from an
//! outdated view fails in place of changing something else.

use std::collections::BTreeMap;
use std::fmt;

use nf_core::digest::Digest;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Bytes of an identifier. They tell apart the few contents that a file has
/// while a client works on it, and are no protection against forgery.
const LENGTH: usize = 6;

/// Defines a type of [`LENGTH`] bytes of a SHA-256 digest. `Display` and the
/// JSON form are lowercase hexadecimal digits.
macro_rules! identifier {
    ($(#[$doc:meta])* $name:ident, $kind:literal) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct $name([u8; LENGTH]);

        impl $name {
            /// Computes the identifier of `data`.
            pub(crate) fn of(data: impl AsRef<[u8]>) -> Self {
                let digest = Digest::of(data);
                let mut bytes = [0; LENGTH];
                bytes.copy_from_slice(&digest.as_bytes()[..LENGTH]);
                Self(bytes)
            }

            /// Reads what `Display` writes; `None` for any other text.
            pub fn parse(text: &str) -> Option<Self> {
                let is_digit = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
                if text.len() != 2 * LENGTH || !text.bytes().all(is_digit) {
                    return None;
                }
                let mut bytes = [0; LENGTH];
                for (index, byte) in bytes.iter_mut().enumerate() {
                    *byte = u8::from_str_radix(&text[2 * index..2 * index + 2], 16).ok()?;
                }
                Some(Self(bytes))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(json: D) -> Result<Self, D::Error> {
                let text = String::deserialize(json)?;
                Self::parse(&text).ok_or_else(|| {
                    let text = nf_core::Shown(&text);
                    serde::de::Error::custom(format!(concat!("Invalid ", $kind, " {}"), text))
                })
            }
        }
    };
}

identifier! {
    /// Content of a file: equal for equal bytes.
    Revision, "revision"
}

identifier! {
    /// Step of the undo history. A step keeps it while it is undone and applied
    /// again.
    StepId, "step"
}

/// Revisions of files by project path.
pub type Revisions = BTreeMap<String, Revision>;

/// Files that the maker of an edit has read. The edit does not apply when one
/// of them has another revision by now.
#[derive(Debug, Clone, Copy)]
pub enum Basis<'a> {
    /// The commands may address further files, whatever their content.
    Partial(&'a Revisions),
    /// Every file that a command addresses has a revision.
    Complete(&'a Revisions),
}

impl<'a> Basis<'a> {
    pub(crate) fn revisions(self) -> &'a Revisions {
        match self {
            Self::Partial(revisions) | Self::Complete(revisions) => revisions,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Revision;

    #[test]
    fn parse_reads_what_display_writes() {
        let revision = Revision::of("a");
        assert_eq!(revision.to_string(), "ca978112ca1b");
        assert_eq!(Revision::parse("ca978112ca1b"), Some(revision));
        for text in [
            "",
            "ca978112ca1",
            "ca978112ca1bb",
            "CA978112CA1B",
            "+a978112ca1b",
            "ä978112ca1b",
        ] {
            assert_eq!(Revision::parse(text), None, "{text}");
        }
    }
}
