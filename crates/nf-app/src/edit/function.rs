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

//! Comparison of the netlists of two states of a project.
//!
//! The order of the lines depends on names, and so does the place of the delay
//! in a feedback loop when several fit. The first changes nothing on the
//! device, since the compiler orders by data. The second does, and refuses the
//! command.

use std::collections::BTreeSet;

use nf_core::catalog::ArgumentKind;
use nf_core::compile::compile;
use nf_core::model::Name;

use super::names::{Item, Symbol};
use super::{Draft, Outcome};
use crate::error::Error;

/// Part of a netlist line that is a name of the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Hierarchical name of a block.
    Block,
    /// Hierarchical name of a param.
    Param,
    Schedule,
    Peripheral,
}

/// Lines of the netlists of a project with the name of their file, without
/// comments and order.
#[derive(Debug, PartialEq, Eq)]
pub struct Function(BTreeSet<(String, Vec<String>)>);

/// Returns the name in the state before the change of a name in the netlists.
type Former<'a> = &'a dyn Fn(Part, &str) -> String;

impl Draft<'_> {
    /// Compiles the project. An error is the headline of the first diagnostic.
    pub fn function(&self, former: Former<'_>) -> Result<Function, String> {
        // The base is loaded already.
        let compiled = if self.is_unchanged() {
            compile(self.base)
        } else {
            self.load().and_then(|project| {
                let compiled = compile(&project);
                self.loaded.replace(Some(project));
                compiled
            })
        };
        let compiled = compiled.map_err(|errors| {
            let mut errors = errors.into_iter();
            let error = errors.find(|d| d.severity == nf_core::diagnostic::Severity::Error);
            error.map_or_else(String::new, |error| error.headline)
        })?;
        let mut lines = BTreeSet::new();
        let netlists = compiled.files.iter();
        for file in netlists.filter(|f| f.name != nf_core::compile::MANIFEST_FILE) {
            let text = String::from_utf8_lossy(&file.bytes);
            let mut delays: Vec<String> = Vec::new();
            for line in text.lines() {
                let words: Vec<&str> = line.split_whitespace().collect();
                if let ["#@", "feedback", input, ..] = words[..] {
                    delays.push(input.to_owned());
                }
                if words.first().is_none_or(|word| word.starts_with('#')) {
                    continue;
                }
                let mut line = self.former_line(&words, former);
                line.push(delays.join(","));
                delays.clear();
                lines.insert((file.name.clone(), line));
            }
        }
        Ok(Function(lines))
    }

    /// Returns whether no command has changed a file so far.
    fn is_unchanged(&self) -> bool {
        self.sources.iter().all(|(path, source)| {
            let mut inputs = self.base.inputs();
            inputs.any(|file| file.name == **path && file.bytes == source.file.bytes)
        })
    }

    fn former_line(&self, words: &[&str], former: Former<'_>) -> Vec<String> {
        let mut parts: Vec<Option<Part>> = vec![None; words.len()];
        match words {
            ["var", _, ..] => parts[1] = Some(Part::Param),
            ["sch", _, ..] => parts[1] = Some(Part::Schedule),
            ["per", _, ..] => parts[1] = Some(Part::Peripheral),
            ["mod", _, module, arguments @ ..] => {
                parts[1] = Some(Part::Block);
                let module = self.base.catalog().modules.get(module);
                let argument = |index| module.and_then(|module| module.argument_at(index));
                for (index, (part, word)) in parts[3..].iter_mut().zip(arguments).enumerate() {
                    let Some(argument) = argument(index) else {
                        break;
                    };
                    *part = match argument.kind {
                        ArgumentKind::Schedule { .. } => Some(Part::Schedule),
                        ArgumentKind::Peripheral { .. } => Some(Part::Peripheral),
                        ArgumentKind::Link { .. } if word.starts_with('@') => Some(Part::Param),
                        ArgumentKind::Link { .. } | ArgumentKind::Instance { .. } => {
                            Some(Part::Block)
                        }
                        ArgumentKind::Const(_) | ArgumentKind::Text { .. } => None,
                    };
                }
            }
            _ => {}
        }
        let words = words.iter().zip(parts);
        let words = words.map(|(word, part)| match part {
            None => (*word).to_owned(),
            Some(part) => match (word.strip_prefix('@'), word.split_once('.')) {
                (Some(param), _) => format!("@{}", former(part, param)),
                (None, Some((block, output))) => format!("{}.{output}", former(part, block)),
                (None, None) => former(part, word),
            },
        });
        words.collect()
    }

    /// Returns the name before the item had the name of `item`, which was
    /// `old`.
    pub fn former(&self, item: &Item<'_>, old: &Name, part: Part, text: &str) -> String {
        match part {
            Part::Block => self.respelled(item, text, false, old),
            Part::Param => self.respelled(item, text, true, old),
            Part::Schedule => {
                let is_item =
                    item.symbol == Symbol::Schedule && self.is_top(item.scope) && text == item.name;
                if is_item { old } else { text }.to_owned()
            }
            Part::Peripheral => {
                let is_item = item.symbol == Symbol::Peripheral && text == item.name;
                if is_item { old } else { text }.to_owned()
            }
        }
    }

    /// Refuses the command `action` when it changes the netlists.
    pub fn expect_same(
        &self,
        before: &Function,
        after: Result<Function, String>,
        action: &str,
    ) -> Outcome {
        let reason = match after {
            Ok(after) if after == *before => return Ok(()),
            Ok(_) => "changed delay of feedback loop".to_owned(),
            Err(error) => error,
        };
        Err(Error::edit(format!("Cannot {action}, {reason}")))
    }
}
