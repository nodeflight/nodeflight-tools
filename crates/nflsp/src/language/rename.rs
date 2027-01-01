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

//! New names for the items of graphs and hardware files.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use nf_core::compile::Computed;
use nf_core::diagnostic::{Diagnostic, Severity};
use nf_core::format::{FileKind, Format};
use nf_core::model::{MAX_NAME_BYTES, Name};
use nf_core::{Shown, Span};
use nf_kdl::Word;

use super::document::Document;
use super::edit::{TextEdit, apply};
use super::left_out::{is_left_out, left_out};
use super::navigate::{places, related_files};
use super::path;
use super::project::{first_text, text_of};
use super::shown::{self, NewName};
use super::snapshot::Snapshot;
use super::symbol::{self, BlockType, Instances, Local, LocalKind, Role, Symbol, Tag, block_types};

/// Reason why a name cannot change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal(String);

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[rename error]: {}", self.0)
    }
}

impl std::error::Error for Refusal {}

fn refuse<T>(headline: String) -> Result<T, Refusal> {
    Err(Refusal(headline))
}

/// Item that a rename supports.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Item {
    Local(Local),
    Tag(Tag),
}

impl Item {
    /// Returns the path of the file that defines the name.
    fn scope(&self) -> &str {
        match self {
            Self::Local(local) => &local.scope,
            Self::Tag(tag) => &tag.scope,
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Local(local) => &local.name,
            Self::Tag(tag) => &tag.name,
        }
    }

    /// Returns the word that stands for the kind in messages.
    fn word(&self) -> &'static str {
        match self {
            Self::Local(local) => word(local.kind),
            Self::Tag(_) => "tag",
        }
    }

    fn symbol(&self) -> Symbol {
        match self.clone() {
            Self::Local(local) => Symbol::Local(local),
            Self::Tag(tag) => Symbol::Tag(tag),
        }
    }

    /// Returns the items that must not exist when this one gets the name `new`. Blocks
    /// and labels share their names.
    fn rivals(&self, new: &str) -> Vec<Self> {
        match self {
            Self::Local(Local { scope, kind, .. }) => {
                let kinds = match kind {
                    LocalKind::Block => &[LocalKind::Block, LocalKind::Label][..],
                    LocalKind::Label => &[LocalKind::Label, LocalKind::Block],
                    _ => std::slice::from_ref(kind),
                };
                let rivals = kinds.iter().map(|kind| Local::new(scope, *kind, new));
                rivals.map(Self::Local).collect()
            }
            Self::Tag(tag) => vec![Self::Tag(Tag {
                name: new.to_owned(),
                ..tag.clone()
            })],
        }
    }

    /// Returns the name when other files can use it; those of labels and tags have no
    /// meaning outside of their graph.
    fn shared(&self) -> Option<&Local> {
        match self {
            Self::Local(local) if local.kind != LocalKind::Label => Some(local),
            Self::Local(_) | Self::Tag(_) => None,
        }
    }
}

/// Returns the word that stands for a kind in messages.
fn word(kind: LocalKind) -> &'static str {
    match kind {
        LocalKind::Block => "block",
        LocalKind::Label => "label",
        LocalKind::Param => "param",
        LocalKind::Schedule => "schedule",
        LocalKind::Inport => "inport",
        LocalKind::Outport => "outport",
        LocalKind::Peripheral => "peripheral",
        LocalKind::Stage => "stage",
    }
}

/// Returns the range of the name at `offset` when it can change.
pub fn prepare(snapshot: &Snapshot, path: &str, offset: usize) -> Result<(Span, String), Refusal> {
    let (span, item) = target(snapshot, path, offset)?;
    Ok((span, item.name().to_owned()))
}

fn target(snapshot: &Snapshot, path: &str, offset: usize) -> Result<(Span, Item), Refusal> {
    if FileKind::of_path(path) == Some(FileKind::Netlist) {
        return refuse("Unsupported rename in netlist".to_owned());
    }
    let names = symbol::at(snapshot, path, offset);
    let mut names: Vec<_> = names
        .into_iter()
        .filter(|n| n.role != Role::Value)
        .collect();
    // Of the meanings in several projects, one with a definition.
    let known = names.iter().position(|name| match &name.symbol {
        Symbol::Local(local) => is_defined(snapshot, &Item::Local(local.clone())),
        Symbol::Tag(tag) => is_defined(snapshot, &Item::Tag(tag.clone())),
        _ => true,
    });
    let Some(name) = (!names.is_empty()).then(|| names.swap_remove(known.unwrap_or(0))) else {
        return refuse("Missing name at position".to_owned());
    };
    let of_catalog = |kind: &str, name: &str| {
        refuse(format!(
            "Cannot rename {kind} {}, defined in catalog",
            Shown(name)
        ))
    };
    let item = match name.symbol {
        Symbol::Local(local) => Item::Local(local),
        Symbol::Tag(tag) => Item::Tag(tag),
        Symbol::Module(name) => return of_catalog("module", &name),
        Symbol::Argument { name, .. } => return of_catalog("argument", &name),
        Symbol::Output { name, .. } => return of_catalog("output", &name),
        Symbol::PeripheralType(described) => {
            return of_catalog("peripheral type", &described.name);
        }
        Symbol::Slot { name, .. } => return of_catalog("slot", &name),
        Symbol::Instance(name) => return of_catalog("peripheral", &name),
        Symbol::Resource(name) => return of_catalog("resource", &name),
        Symbol::Quantity(name) => return of_catalog("quantity", &name),
        Symbol::Target(name) => return of_catalog("target", &name),
        Symbol::File(file) => {
            let name = path::name(&file);
            return refuse(format!("Unsupported rename of file {}", Shown(name)));
        }
    };
    let kind = item.word();
    let shown = Shown(item.name());
    // A library belongs to its own repository, also when the workspace holds
    // it as a submodule.
    for project in snapshot.projects_of(item.scope()).iter() {
        let is_own = project.own_files().any(|file| file == item.scope());
        if !is_own {
            let file = path::relative(&project.directory, item.scope());
            return refuse(format!(
                "Cannot rename {kind} {shown}, defined in library, {file}"
            ));
        }
    }
    if !is_defined(snapshot, &item) {
        return refuse(format!("Unknown {kind} {shown}"));
    }
    Ok((name.span, item))
}

fn is_defined(snapshot: &Snapshot, item: &Item) -> bool {
    let scope = [item.scope().to_owned()];
    let definitions = places(snapshot, &scope, &item.symbol(), |role| {
        role == Role::Definition
    });
    !definitions.is_empty()
}

/// Returns whether a param has the name `new` that an inport gets.
fn is_covered(snapshot: &Snapshot, item: &Item, new: &str) -> bool {
    match item {
        Item::Local(Local {
            scope,
            kind: LocalKind::Inport,
            ..
        }) => {
            let param = Local::new(scope, LocalKind::Param, new);
            is_defined(snapshot, &Item::Local(param))
        }
        Item::Local(_) | Item::Tag(_) => false,
    }
}

/// Edits of a rename that is not refused.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Renamed {
    /// By file.
    pub edits: BTreeMap<String, Vec<TextEdit>>,
    pub warnings: Vec<Warning>,
}

/// Effect of a rename that its edits do not show.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Warning {
    /// Schedule whose blocks run in another order. The compiler orders blocks
    /// that do not depend on each other by name.
    Reordered {
        /// Name of the project file.
        project: String,
        schedule: String,
    },
    /// Scenario with a syntax error, which keeps the old name.
    LeftOut {
        /// Path relative to the directory of the project, or the file name.
        scenario: String,
    },
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[rename warning]: ")?;
        match self {
            Self::Reordered { project, schedule } => {
                write!(
                    f,
                    "Changed execution order of schedule {schedule} in {project}"
                )
            }
            Self::LeftOut { scenario } => {
                write!(f, "Syntax error in scenario {scenario}, not renamed")
            }
        }
    }
}

/// Returns the edits that give the item at `offset` the name `new` in every
/// file of the projects that contain it.
///
/// Refuses a name that is not valid or that would cause an error, an item with
/// uses that are not certain, and one whose uses are in a file that must not
/// change.
pub fn rename(
    snapshot: &Snapshot,
    path: &str,
    offset: usize,
    new: &str,
) -> Result<Renamed, Refusal> {
    let (_, item) = target(snapshot, path, offset)?;
    if new == item.name() {
        return Ok(Renamed::default());
    }
    if new.is_empty() {
        return refuse("Missing name".to_owned());
    }
    if Name::new(new).is_none() || Word::new(new).is_none() {
        let headline = format!(
            "Invalid name {}, expected identifier of at most {MAX_NAME_BYTES} bytes",
            Shown(new)
        );
        return refuse(headline);
    }
    let kind = item.word();
    let mut rivals = item.rivals(new).into_iter();
    if let Some(rival) = rivals.find(|rival| is_defined(snapshot, rival)) {
        return refuse(format!("Duplicate {} {new}", rival.word()));
    }

    let name = item.name();
    // A file with a syntax error can hide a use of the name.
    let mut files: BTreeSet<String> = [item.scope().to_owned()].into();
    if item.shared().is_some() {
        for scope in snapshot.scopes_of(item.scope()) {
            files.extend(scope.own_files().into_iter().cloned());
        }
    }
    for file in &files {
        if let Ok(document) = snapshot.document(file) {
            let shown = path::name(file);
            if !document.has_valid_syntax() {
                return refuse(format!(
                    "Cannot rename {kind} {name}, syntax error in {shown}"
                ));
            }
            let shared = item.shared();
            if let Some(reason) = shared.and_then(|local| uncertain_use(snapshot, &document, local))
            {
                return refuse(format!("Cannot rename {kind} {name}, {reason} in {shown}"));
            }
        }
    }

    let mut uses: BTreeMap<String, Vec<Span>> = BTreeMap::new();
    let files = related_files(snapshot, item.scope());
    for place in places(snapshot, &files, &item.symbol(), |role| role != Role::Value) {
        let range = place.range();
        uses.entry(place.path).or_default().push(range);
    }
    let new_name = NewName {
        text: new,
        is_covered: is_covered(snapshot, &item, new),
    };
    let edits = uses.into_iter().filter_map(|(path, places)| {
        let document = snapshot.document(&path).ok()?;
        if is_left_out(&document) {
            return None;
        }
        Some((path, shown::edits(&document, places, new_name)))
    });
    let edits: BTreeMap<String, Vec<TextEdit>> = edits.collect();

    // Projects that share an edited file can give the name another meaning.
    let mut projects = BTreeSet::new();
    for file in edits.keys() {
        for project in snapshot.projects_of(file).iter() {
            let shown = || path::relative(&project.directory, file);
            if !project.own_files().any(|own| own == file) {
                let file = shown();
                return refuse(format!(
                    "Cannot rename {kind} {name}, used in library, {file}"
                ));
            }
            if project.locks(file) {
                let (file, project) = (shown(), path::name(&project.path));
                return refuse(format!(
                    "Cannot rename {kind} {name}, lock of {file} in {project}"
                ));
            }
            projects.insert(project.path.clone());
        }
    }

    let texts = edits.iter().filter_map(|(path, edits)| {
        let document = snapshot.document(path).ok()?;
        Some((path.as_str(), apply(document.text(), edits)))
    });
    let renamed = snapshot.with_texts(texts);
    let mut warnings = Vec::new();
    for path in &projects {
        let before = snapshot.analysis(path);
        let after = renamed.analysis(path);
        if matches!(&item, Item::Local(local) if local.kind == LocalKind::Block)
            && let (Some(before), Some(after)) = (before.computed(), after.computed())
        {
            warnings.extend(reordered(path::name(path), before, after));
        }
        let (before, after) = (before.diagnostics(), after.diagnostics());
        if let Some(error) = added(before, after, |d| d.severity == Severity::Error) {
            return refuse(format!("Invalid name {new}, {error}"));
        }
        // A value without its param is no error, and yet lost.
        if let Some(warning) = added(before, after, |d| d.code == VARIABLES) {
            let project = path::name(path);
            return refuse(format!(
                "Cannot rename {kind} {name}, {warning} in {project}"
            ));
        }
    }
    if let Some(local) = item.shared() {
        let scenarios = left_out(snapshot, &files, local).into_iter();
        warnings.extend(scenarios.map(|scenario| Warning::LeftOut { scenario }));
    }
    Ok(Renamed { edits, warnings })
}

/// Compares the execution orders before and after the rename of a block.
///
/// The blocks with another name are left out: they keep their order among each
/// other, so when one of them moves, a block that keeps its name moves too.
fn reordered(project: &str, before: &Computed, after: &Computed) -> BTreeSet<Warning> {
    let moved = before.places.iter().filter(|(name, place)| {
        let after = after.places.get(*name);
        after.is_some_and(|after| after != *place)
    });
    let schedules = moved.map(|(_, place)| Warning::Reordered {
        project: project.to_owned(),
        schedule: place.schedule.to_string(),
    });
    schedules.collect()
}

/// Code of the warning about a value without a param.
const VARIABLES: &str = "variables warning";

/// Returns the headline of a diagnostic of a kind that only `after` has. A
/// name in a headline can change, so the numbers count.
fn added(
    before: &[Diagnostic],
    after: &[Diagnostic],
    is_of_kind: impl Fn(&Diagnostic) -> bool,
) -> Option<String> {
    let of_kind = |all: &[Diagnostic]| -> Vec<Diagnostic> {
        let found = all.iter().filter(|d| is_of_kind(d));
        found.cloned().collect()
    };
    let (before, after) = (of_kind(before), of_kind(after));
    if after.len() <= before.len() {
        return None;
    }
    let known = |found: &Diagnostic| before.iter().any(|b| b.headline == found.headline);
    let new = after.iter().find(|found| !known(found)).or(after.first())?;
    Some(new.headline.clone())
}

/// Returns why a file may use the name in a way that nobody can tell: an
/// unknown module, one of whose arguments may use it, or an unknown graph,
/// which may be the one that defines it.
fn uncertain_use(snapshot: &Snapshot, document: &Document, local: &Local) -> Option<String> {
    match document.format()? {
        Format::Graph => unknown_module(snapshot, document, local)
            .or_else(|| unknown_graph(snapshot, document, local)),
        Format::Variables => unknown_instance(snapshot, document, local),
        _ => None,
    }
}

/// Returns whether a file is the top graph of a project, which has no
/// instance.
fn is_top(snapshot: &Snapshot, path: &str) -> bool {
    let projects = snapshot.projects_of(path);
    projects.iter().any(|p| p.top.as_deref() == Some(path))
}

fn graph_reason(reference: &str, block: &str) -> String {
    format!(
        "unknown graph {} of block {}",
        Shown(reference),
        Shown(block)
    )
}

/// Finds an instance whose reference names no graph, with a use of the name at
/// its interface.
fn unknown_graph(snapshot: &Snapshot, document: &Document, local: &Local) -> Option<String> {
    use LocalKind::{Inport, Outport, Param, Schedule};
    let is_port = matches!(local.kind, Inport | Outport | Param | Schedule);
    if !is_port || is_top(snapshot, &local.scope) {
        return None;
    }
    let uses = |node: &nf_kdl::Node, block: &str| {
        let is_wire = |node: &nf_kdl::Node| {
            let from = text_of(node, "from");
            from.is_some_and(|from| from.split_once('.') == Some((block, &local.name)))
        };
        let is_own = first_text(node).as_deref() == Some(block);
        let mut children = node.children().iter();
        match local.kind {
            LocalKind::Outport if is_wire(node) || node.children().iter().any(is_wire) => true,
            _ if !is_own => false,
            LocalKind::Schedule => children
                .filter(|child| child.name().value.as_str() == "arg")
                .any(|child| child.prop(&local.name).is_some()),
            _ => children.any(|child| {
                let word = match local.kind {
                    LocalKind::Inport => "input",
                    LocalKind::Outport => "output",
                    _ => "param",
                };
                child.name().value.as_str() == word
                    && first_text(child).as_ref() == Some(&local.name)
            }),
        }
    };
    snapshot
        .scopes_of(document.path())
        .iter()
        .find_map(|scope| {
            let types = block_types(document, Some(scope)).into_iter();
            types.into_iter().find_map(|(block, kind)| match kind {
                // A graph of a library has another reference.
                BlockType::Graph {
                    reference,
                    path: None,
                } if !reference.contains('/') => {
                    let is_used = document.nodes().iter().any(|node| uses(node, &block));
                    is_used.then(|| graph_reason(&reference, &block))
                }
                _ => None,
            })
        })
}

/// Finds a value whose name leads through an instance without a known graph
/// to the name of the item.
fn unknown_instance(snapshot: &Snapshot, document: &Document, local: &Local) -> Option<String> {
    let is_block = local.kind == LocalKind::Block;
    if !(is_block || local.kind == LocalKind::Param) || is_top(snapshot, &local.scope) {
        return None;
    }
    snapshot
        .scopes_of(document.path())
        .iter()
        .find_map(|scope| {
            let mut instances = Instances::new(snapshot, Some(scope));
            document.nodes().iter().find_map(|node| {
                let name = first_text(node)?;
                let followed = instances.follow(&name);
                let (block, reference) = followed.unresolved?;
                let rest: Vec<&str> = name.split('/').skip(followed.symbols.len()).collect();
                let is_used = if is_block {
                    rest[..rest.len().saturating_sub(1)].contains(&local.name.as_str())
                } else {
                    rest.last() == Some(&local.name.as_str())
                };
                is_used.then(|| graph_reason(&reference, &block))
            })
        })
}

/// Finds a block with a module that the catalog does not have, one of whose
/// arguments may use the name.
fn unknown_module(snapshot: &Snapshot, document: &Document, local: &Local) -> Option<String> {
    let is_candidate = match local.kind {
        LocalKind::Schedule => document.path() == local.scope,
        LocalKind::Peripheral => true,
        _ => false,
    };
    if !is_candidate {
        return None;
    }
    let catalog = snapshot.catalog_of(document.path());
    let types = block_types(document, None);
    document.nodes().iter().find_map(|node| {
        let block = first_text(node)?;
        let Some(BlockType::Module(module)) = types.get(&block) else {
            return None;
        };
        if catalog.as_ref().is_some_and(|c| c.module(module).is_some()) {
            return None;
        }
        let children = node.children().iter();
        let mut values = children
            .filter(|child| child.name().value.as_str() == "arg")
            .flat_map(|arguments| arguments.props().map(|(_, value)| &value.value));
        let is_used = values.any(|value| value.as_text().is_some_and(|t| t == *local.name));
        is_used.then(|| {
            format!(
                "unknown module {} of block {}",
                Shown(module),
                Shown(&block)
            )
        })
    })
}
