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

//! Netlists without the names of blocks and params.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use nf_core::compile::Compiled;

fn hash(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// Returns a value that is equal for netlists that differ in the names of
/// blocks and params and in the order of the lines: the sorted labels of the
/// blocks, where a label covers the module, the arguments, and the labels of
/// everything that the block reads.
///
/// It is independent of the comparison that the crate makes itself.
pub fn shape(compiled: &Compiled) -> Vec<u64> {
    let mut lines: Vec<(String, Vec<String>)> = Vec::new();
    let mut delays: BTreeSet<(String, String)> = BTreeSet::new();
    for file in compiled.files.iter().filter(|f| f.name.ends_with(".nfnet")) {
        let text = String::from_utf8_lossy(&file.bytes);
        let mut inputs: Vec<String> = Vec::new();
        for line in text.lines() {
            let words: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
            match words.first().map(String::as_str) {
                Some("#@") if words[1] == "feedback" => inputs.push(words[3].clone()),
                Some("mod") => {
                    let block = words[1].clone();
                    delays.extend(inputs.drain(..).map(|input| (block.clone(), input)));
                    lines.push((file.name.clone(), words));
                }
                Some(word) if !word.starts_with('#') => lines.push((file.name.clone(), words)),
                _ => {}
            }
        }
    }
    let params = lines.iter().filter(|(_, words)| words[0] == "var");
    let mut labels: BTreeMap<String, u64> = params
        .map(|(_, words)| (format!("@{}", words[1]), hash(&&words[2..])))
        .collect();
    let blocks: Vec<_> = lines
        .iter()
        .filter(|(_, words)| words[0] == "mod")
        .collect();
    for (_, words) in &blocks {
        labels.insert(words[1].clone(), 0);
    }
    for _ in 0..=blocks.len() {
        let next = blocks.iter().map(|(file, words)| {
            let arguments: Vec<_> = words[3..]
                .iter()
                .map(|word| {
                    let is_delayed = delays.contains(&(words[1].clone(), word.clone()));
                    let source = match word.rsplit_once('.') {
                        Some(source) => Some(source),
                        None => word.starts_with('@').then_some((word.as_str(), "")),
                    };
                    let (source, output) = source.unwrap_or_default();
                    match labels.get(source) {
                        Some(label) => (label.to_string(), output.to_owned(), is_delayed),
                        None => (word.clone(), String::new(), is_delayed),
                    }
                })
                .collect();
            (words[1].clone(), hash(&(file, &words[2], arguments)))
        });
        let next: Vec<_> = next.collect();
        labels.extend(next);
    }
    let others = lines
        .iter()
        .filter(|(_, words)| !matches!(words[0].as_str(), "mod" | "var"));
    let mut shape: Vec<u64> = others.map(hash).chain(labels.into_values()).collect();
    shape.sort_unstable();
    shape
}
