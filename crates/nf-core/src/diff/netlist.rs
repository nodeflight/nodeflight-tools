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

//! Difference of two netlists.

use std::collections::BTreeMap;

use crate::netlist::{Netlist, Statement};

/// Line that only one version of a netlist has at its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineChange<'a> {
    Added(&'a Statement),
    Removed(&'a Statement),
}

/// Compares the lines of two netlists by their words, without comments and
/// blank lines. The order counts, since the device executes the lines in it:
/// a line that moved is removed and added. The changes are in the order of
/// the lines.
pub fn netlist<'a>(old: Option<&'a Netlist>, new: Option<&'a Netlist>) -> Vec<LineChange<'a>> {
    let statements = |netlist: Option<&'a Netlist>| -> Vec<&'a Statement> {
        netlist.into_iter().flat_map(Netlist::statements).collect()
    };
    let (old, new) = (statements(old), statements(new));
    // Equal lines have equal numbers.
    let mut numbers: BTreeMap<Vec<&str>, usize> = BTreeMap::new();
    let mut number = |statement: &&'a Statement| {
        let words = statement.words().map(|word| word.value.as_str());
        let next = numbers.len();
        *numbers.entry(words.collect()).or_insert(next)
    };
    let old_numbers: Vec<usize> = old.iter().map(&mut number).collect();
    let new_numbers: Vec<usize> = new.iter().map(&mut number).collect();

    let mut common = Vec::new();
    common_lines(&old_numbers, &new_numbers, (0, 0), &mut common);
    common.push((old.len(), new.len()));
    let mut changes = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (next_i, next_j) in common {
        let removed = old[i..next_i].iter().map(|line| LineChange::Removed(line));
        let added = new[j..next_j].iter().map(|line| LineChange::Added(line));
        changes.extend(removed.chain(added));
        (i, j) = (next_i + 1, next_j + 1);
    }
    changes
}

/// Appends the indices of a longest common subsequence of `a` and `b`, which
/// start at `offset`. Needs memory for one row of lengths, as Hirschberg's
/// algorithm does.
fn common_lines(a: &[usize], b: &[usize], offset: (usize, usize), pairs: &mut Vec<(usize, usize)>) {
    let start = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    pairs.extend((0..start).map(|index| (offset.0 + index, offset.1 + index)));
    let (a, b) = (&a[start..], &b[start..]);
    let offset = (offset.0 + start, offset.1 + start);
    let ends = a.iter().rev().zip(b.iter().rev());
    let end = ends.take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[..a.len() - end], &b[..b.len() - end]);

    if let [line] = a {
        let found = b.iter().position(|other| other == line);
        pairs.extend(found.map(|index| (offset.0, offset.1 + index)));
    } else if !a.is_empty() && !b.is_empty() {
        let (first, second) = a.split_at(a.len() / 2);
        let before = lengths(first.iter(), b.iter());
        let after = lengths(second.iter().rev(), b.iter().rev());
        let length = |split: &usize| before[*split] + after[b.len() - split];
        // The first of the best splits, so that the result is defined.
        let split = (0..=b.len()).rev().max_by_key(length).unwrap_or(0);
        common_lines(first, &b[..split], offset, pairs);
        let offset = (offset.0 + first.len(), offset.1 + split);
        common_lines(second, &b[split..], offset, pairs);
    }

    let offset = (offset.0 + a.len(), offset.1 + b.len());
    pairs.extend((0..end).map(|index| (offset.0 + index, offset.1 + index)));
}

/// Returns the length of the longest common subsequence of `a` and each start
/// of `b`, by the length of the start.
fn lengths<'n>(
    a: impl Iterator<Item = &'n usize>,
    b: impl ExactSizeIterator<Item = &'n usize> + Clone,
) -> Vec<usize> {
    let mut row = vec![0; b.len() + 1];
    for line in a {
        let mut diagonal = 0;
        for (index, other) in b.clone().enumerate() {
            let above = row[index + 1];
            row[index + 1] = if line == other {
                diagonal + 1
            } else {
                above.max(row[index])
            };
            diagonal = above;
        }
    }
    row
}
