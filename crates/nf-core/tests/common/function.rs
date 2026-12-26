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

//! Comparison of netlists by their function.

use std::collections::{BTreeMap, BTreeSet};

/// Returns the words of the lines without comments, one line each.
pub fn stream(text: &str) -> String {
    let lines = text.lines().map(|line| line.split_whitespace().collect());
    let lines = lines.filter(|words: &Vec<&str>| !words.is_empty() && !words[0].starts_with('#'));
    lines.map(|words| words.join(" ") + "\n").collect()
}

/// Function of a netlist: what its lines define, without the order of the
/// lines and the names that nothing refers to.
#[derive(Debug, PartialEq, Eq)]
pub struct Function {
    /// Lines other than `mod` and those of stages.
    pub definitions: BTreeSet<String>,
    /// Module and arguments by name of the block; sources of schedules, whose
    /// names nothing reads, by module.
    pub blocks: BTreeMap<String, Vec<String>>,
    /// Wires that read the value of the run before: block and output.
    pub delays: BTreeSet<(String, String)>,
}

impl Function {
    pub fn new(texts: &[&str]) -> Self {
        let lines: String = texts.iter().map(|text| stream(text)).collect();
        let mut function = Self {
            definitions: BTreeSet::new(),
            blocks: BTreeMap::new(),
            delays: BTreeSet::new(),
        };
        let mut order: Vec<(String, String)> = Vec::new();
        for line in lines.lines() {
            let words: Vec<_> = line.split(' ').map(str::to_owned).collect();
            match words[0].as_str() {
                "begin" | "end" | "inc" => {}
                "mod" => {
                    let is_source = words[2].starts_with("sch_");
                    let name = if is_source { &words[2] } else { &words[1] };
                    order.push((name.clone(), words[3].clone()));
                    let previous = function.blocks.insert(name.clone(), words[2..].to_vec());
                    assert_eq!(previous, None, "{line}");
                }
                _ => assert!(function.definitions.insert(line.to_owned()), "{line}"),
            }
        }
        for (place, (reader, schedule)) in order.iter().enumerate() {
            for argument in &function.blocks[reader] {
                let Some((driver, _)) = argument.split_once('.') else {
                    continue;
                };
                let found = order.iter().position(|(name, _)| name == driver);
                // Numbers contain a point as well.
                if found.is_some_and(|found| found >= place && order[found].1 == *schedule) {
                    function.delays.insert((reader.clone(), argument.clone()));
                }
            }
        }
        function
    }
}
