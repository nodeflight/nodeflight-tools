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

//! Changes of texts, and formatting.

use nf_core::Span;
use nf_core::format::Format;
use nf_core::model;

use super::document::{Document, span};

/// Replacement of a part of a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub span: Span,
    pub text: String,
}

/// Returns `text` with the edits, which are sorted and do not overlap.
pub fn apply(text: &str, edits: &[TextEdit]) -> String {
    let mut result = String::new();
    let mut end = 0;
    for edit in edits {
        result += text.get(end..edit.span.start).unwrap_or_default();
        result += &edit.text;
        end = edit.span.end;
    }
    result + text.get(end..).unwrap_or_default()
}

/// Returns the edits that give a document the canonical form of `nfutil fmt`.
///
/// There are none for a file with errors, and none for a manifest, whose text
/// is the output of the compiler.
pub fn format(document: &Document) -> Vec<TextEdit> {
    let format = document.format().filter(|f| *f != Format::Manifest);
    let canonical = format.and_then(|f| model::canonical(&document.source(), f).ok());
    canonical.map_or_else(Vec::new, |text| difference(document.text(), &text))
}

/// Limit of the table of [`difference`], in pairs of lines.
const MAX_CELLS: usize = 1 << 20;

/// Returns the edits, by whole lines, that turn `old` into `new`.
pub fn difference(old: &str, new: &str) -> Vec<TextEdit> {
    let from: Vec<&str> = old.split_inclusive('\n').collect();
    let to: Vec<&str> = new.split_inclusive('\n').collect();
    let pairs = from.iter().zip(&to);
    let before = pairs.take_while(|(a, b)| a == b).count();
    let rest = from[before..].iter().rev().zip(to[before..].iter().rev());
    let after = rest.take_while(|(a, b)| a == b).count();
    let mut offset: usize = from[..before].iter().map(|line| line.len()).sum();
    let from = &from[before..from.len() - after];
    let to = &to[before..to.len() - after];

    let mut edits: Vec<TextEdit> = Vec::new();
    let mut edit = |start: usize, removed: &str, added: &str| {
        let end = start + removed.len();
        match edits.last_mut() {
            Some(last) if last.span.end == start => {
                last.span.end = end;
                last.text += added;
            }
            _ => edits.push(TextEdit {
                span: span(start, end),
                text: added.to_owned(),
            }),
        }
    };
    if from.is_empty() && to.is_empty() {
        return Vec::new();
    }
    let width = to.len() + 1;
    if (from.len() + 1).saturating_mul(width) > MAX_CELLS {
        edit(offset, &from.concat(), &to.concat());
        return edits;
    }
    // Length of the longest common subsequence of the lines from a pair on.
    let mut common = vec![0_u32; (from.len() + 1) * width];
    for a in (0..from.len()).rev() {
        for b in (0..to.len()).rev() {
            common[a * width + b] = if from[a] == to[b] {
                common[(a + 1) * width + b + 1] + 1
            } else {
                common[(a + 1) * width + b].max(common[a * width + b + 1])
            };
        }
    }
    let (mut a, mut b) = (0, 0);
    while a < from.len() || b < to.len() {
        if a < from.len() && b < to.len() && from[a] == to[b] {
            offset += from[a].len();
            a += 1;
            b += 1;
        } else if b == to.len()
            || (a < from.len() && common[(a + 1) * width + b] >= common[a * width + b + 1])
        {
            edit(offset, from[a], "");
            offset += from[a].len();
            a += 1;
        } else {
            edit(offset, "", to[b]);
            b += 1;
        }
    }
    edits
}

#[cfg(test)]
mod tests {
    use super::{TextEdit, apply, difference};
    use crate::language::document::span;

    #[test]
    fn edits_cover_the_changed_lines() {
        let (old, new) = ("a\nb\nc\nd\ne\n", "a\nB\nc\nd\nx\ne\n");
        let edits = difference(old, new);
        let edit = |start, end, text: &str| TextEdit {
            span: span(start, end),
            text: text.to_owned(),
        };
        assert_eq!(edits, [edit(2, 4, "B\n"), edit(8, 8, "x\n")]);
        assert_eq!(apply(old, &edits), new);
        assert!(difference(old, old).is_empty());
    }

    #[test]
    fn edits_give_the_new_text() {
        let texts = [
            "",
            "a",
            "a\n",
            "b\na\n",
            "a\n\nb\nc",
            "c\nb\na\n\n",
            "\n\n\n",
        ];
        for old in texts {
            for new in texts {
                assert_eq!(apply(old, &difference(old, new)), new, "{old:?} {new:?}");
            }
        }
        let long: String = (0..3000).map(|n| format!("{n}\n")).collect();
        let other: String = (0..3000).rev().map(|n| format!("{n}\n")).collect();
        assert_eq!(apply(&long, &difference(&long, &other)), other);
    }
}
