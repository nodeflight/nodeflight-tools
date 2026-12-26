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

//! Text that an editor shows between the words of a file.

use nf_core::Span;
use nf_core::catalog::Quantity;
use nf_core::format::{FileKind, Format};
use nf_core::netlist::Keyword;

use super::describe;
use super::document::Document;
use super::project::first_text;
use super::snapshot::Snapshot;

/// Text at a place of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    pub offset: usize,
    pub label: String,
    pub side: Side,
}

/// Word that a hint belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// Name of the word after it.
    Before,
    /// Value of the word before it.
    After,
}

/// Returns the hints within `range`, sorted by place:
///
/// - in a netlist, the names of the arguments of `mod` and of the slots of
///   `per`
/// - in the top graph of a project, the quantity of each input that the wires
///   determine, and the place of each block in the execution order
pub fn hints(snapshot: &Snapshot, path: &str, range: Span) -> Vec<Hint> {
    let Ok(document) = snapshot.document(path) else {
        return Vec::new();
    };
    let mut hints = match document.kind() {
        Some(FileKind::Netlist) => netlist(snapshot, &document),
        Some(FileKind::Kdl(Format::Graph)) => graph(snapshot, &document),
        _ => Vec::new(),
    };
    hints.retain(|hint| range.start <= hint.offset && hint.offset <= range.end);
    hints.sort_by_key(|hint| hint.offset);
    hints
}

fn netlist(snapshot: &Snapshot, document: &Document) -> Vec<Hint> {
    let mut hints = Vec::new();
    let Some(catalog) = snapshot.catalog_of(document.path()) else {
        return hints;
    };
    let hardware = catalog.known().and_then(|catalog| catalog.hardware());
    for statement in document.netlist().statements() {
        let [_, kind, words @ ..] = &statement.arguments[..] else {
            continue;
        };
        let names: Vec<&str> = match statement.keyword() {
            Ok(Keyword::Mod) => match catalog.module(&kind.value) {
                Some(module) => module.arguments.iter().map(|a| a.name.as_str()).collect(),
                None => continue,
            },
            Ok(Keyword::Per) => match hardware.and_then(|h| h.instance(&kind.value)) {
                Some(instance) => instance
                    .slots()
                    .map(|(slot, _)| slot.name.as_str())
                    .collect(),
                None => continue,
            },
            _ => continue,
        };
        // The name adds nothing to a word that is the same.
        let pairs = names.iter().zip(words);
        let pairs = pairs.filter(|(name, word)| **name != word.value);
        hints.extend(pairs.map(|(name, word)| Hint {
            offset: word.span.start,
            label: format!("{name}:"),
            side: Side::Before,
        }));
    }
    hints
}

fn graph(snapshot: &Snapshot, document: &Document) -> Vec<Hint> {
    let mut hints = Vec::new();
    let path = document.path();
    let projects = snapshot.projects_of(path);
    let is_top = |project: &&std::sync::Arc<super::project::ProjectView>| {
        project.top.as_deref() == Some(path)
    };
    let Some(project) = projects.iter().find(is_top) else {
        return hints;
    };
    let analysis = snapshot.analysis(&project.path);
    let Some(computed) = analysis.computed() else {
        return hints;
    };
    let catalog = snapshot.catalog_of(path);
    let units = catalog
        .as_ref()
        .and_then(|catalog| catalog.known()?.units());
    let quantities: std::collections::BTreeMap<(&str, &str), &Quantity> = computed
        .quantities
        .iter()
        .map(|((block, argument), quantity)| ((block.as_str(), argument.as_str()), quantity))
        .collect();
    let blocks = document.nodes().iter();
    for node in blocks.filter(|node| node.name().value.as_str() == "block") {
        let Some(block) = first_text(node) else {
            continue;
        };
        let mut places = computed.places.iter();
        let place = places.find(|(name, _)| ***name == block);
        let name = node.args().next().and_then(|name| name.span);
        if let (Some((_, place)), Some(name)) = (place, name) {
            hints.push(Hint {
                offset: name.end,
                label: format!("{} #{}", place.schedule, place.place),
                side: Side::After,
            });
        }
        for input in node.children() {
            if input.name().value.as_str() != "input" {
                continue;
            }
            let Some(argument) = first_text(input) else {
                continue;
            };
            let quantity = quantities.get(&(block.as_str(), argument.as_str()));
            let source = input.prop("from").or_else(|| input.prop("param"));
            if let (Some(quantity), Some(source)) = (quantity, source.and_then(|s| s.span)) {
                hints.push(Hint {
                    offset: source.end,
                    label: describe::quantity(quantity, units),
                    side: Side::After,
                });
            }
        }
    }
    hints
}
