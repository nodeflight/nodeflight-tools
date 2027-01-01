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

//! Names in files: what each one stands for, where it is defined and used.

pub mod kdl;
mod netlist;

pub use kdl::{BlockType, Followed, Instances, block_types};

use nf_core::Span;
use nf_core::catalog::PeripheralType;
use nf_core::format::FileKind;

use super::catalog::CatalogSet;
use super::document::Document;
use super::snapshot::Snapshot;

/// Thing that a name stands for. Two names with equal symbols mean the same
/// thing, also in different files.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Symbol {
    Module(String),
    /// Argument of a module type.
    Argument {
        module: String,
        name: String,
    },
    /// Output of a module type.
    Output {
        module: String,
        name: String,
    },
    PeripheralType(FamilyType),
    /// Slot of a peripheral type.
    Slot {
        peripheral: FamilyType,
        name: String,
    },
    /// Peripheral of the target, such as `uart3`.
    Instance(String),
    /// Pin or DMA channel.
    Resource(String),
    Quantity(String),
    Target(String),
    /// File at an absolute path.
    File(String),
    Local(Local),
    Tag(Tag),
}

/// Peripheral type of a family. Several families can describe a type with one name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FamilyType {
    /// Path of the file that describes it; `None` when no file of the catalog does.
    pub file: Option<String>,
    pub name: String,
}

/// Name of a configuration.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Local {
    /// Path of the file that holds the names: the graph for its items, the
    /// hardware file for peripherals, the first file of the load for the names
    /// of netlists.
    pub scope: String,
    pub kind: LocalKind,
    pub name: String,
}

/// Tag of a label of a graph.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Tag {
    /// Path of the graph file.
    pub scope: String,
    pub label: String,
    pub name: String,
}

/// Kind of a [`Local`]. The names of each kind are separate, apart from those of the
/// blocks and labels of a graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LocalKind {
    /// Block of a graph, or instance of a netlist.
    Block,
    /// Label of a graph.
    Label,
    /// Param of a graph, or `var` of a netlist.
    Param,
    Schedule,
    Inport,
    Outport,
    /// Peripheral of a hardware file, or `per` tag of a netlist.
    Peripheral,
    Stage,
}

/// Relation of a name to its symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Definition,
    Reference,
    /// The word is the value of the symbol, an argument or a slot, which it
    /// does not name.
    Value,
}

/// Name in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    /// Range of the name, without quotes.
    pub span: Span,
    pub symbol: Symbol,
    pub role: Role,
}

/// Returns the names in a document, sorted by place.
pub fn collect(snapshot: &Snapshot, document: &Document) -> Vec<Occurrence> {
    let mut occurrences = match document.kind() {
        Some(FileKind::Kdl(format)) => kdl::collect(snapshot, document, format),
        Some(FileKind::Netlist) => netlist::collect(snapshot, document),
        None => Vec::new(),
    };
    occurrences.sort_by_key(|o| (o.span.start, o.span.end, o.role));
    occurrences
}

/// Returns the names at an offset, the ones that name something first. The
/// end of a name counts as a part of it.
pub fn at(snapshot: &Snapshot, path: &str, offset: usize) -> Vec<Occurrence> {
    let occurrences = snapshot.occurrences(path);
    let found = occurrences.iter();
    let mut found: Vec<Occurrence> = found
        .filter(|o| o.span.start <= offset && offset <= o.span.end)
        .cloned()
        .collect();
    // Between two adjacent names, the second one.
    if let Some(start) = found.iter().map(|o| o.span.start).max()
        && start == offset
    {
        found.retain(|o| o.span.start == offset);
    }
    found.sort_by_key(|o| o.role);
    found
}

/// Returns the symbols that the name at an offset stands for, the most certain
/// role first. There are several when projects that share the file give the
/// name different meanings.
pub fn named(snapshot: &Snapshot, path: &str, offset: usize) -> Vec<Symbol> {
    let found = at(snapshot, path, offset);
    let role = found.first().map(|occurrence| occurrence.role);
    let found = found.into_iter().filter(|o| Some(o.role) == role);
    found.map(|occurrence| occurrence.symbol).collect()
}

/// Collects the names of a file.
struct Collector {
    occurrences: Vec<Occurrence>,
}

impl Collector {
    fn new() -> Self {
        Self {
            occurrences: Vec::new(),
        }
    }

    fn add(&mut self, span: Span, symbol: Symbol, role: Role) {
        self.occurrences.push(Occurrence { span, symbol, role });
    }
}

impl FamilyType {
    /// Returns the type of a peripheral of the target of a catalog.
    fn of_target(catalog: &CatalogSet, peripheral: &PeripheralType) -> Self {
        Self {
            file: catalog.file_of_type(peripheral).map(str::to_owned),
            name: peripheral.name.clone(),
        }
    }
}

impl Local {
    pub fn new(scope: &str, kind: LocalKind, name: &str) -> Self {
        Self {
            scope: scope.to_owned(),
            kind,
            name: name.to_owned(),
        }
    }
}

/// Builds the symbol of a name of a configuration.
fn local(scope: &str, kind: LocalKind, name: &str) -> Symbol {
    Symbol::Local(Local::new(scope, kind, name))
}

/// Builds the symbol of a tag of a label.
fn tag(scope: &str, label: &str, name: &str) -> Symbol {
    Symbol::Tag(Tag {
        scope: scope.to_owned(),
        label: label.to_owned(),
        name: name.to_owned(),
    })
}

/// Returns the letters-and-digits words of a quantity expression that name a
/// quantity, with their offsets.
fn quantity_names(expression: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut start = 0;
    let words = expression.split(['*', '/']).map(move |word| {
        let at = start;
        start += word.len() + 1;
        (at, word)
    });
    // A single letter is a variable, and `1` no quantity.
    words.filter(|(_, word)| word.len() > 1)
}
