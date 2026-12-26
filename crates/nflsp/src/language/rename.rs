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

use std::collections::BTreeMap;
use std::fmt;

use nf_core::diagnostic::{Diagnostic, Severity};
use nf_core::format::{FileKind, Format};
use nf_core::model::{MAX_NAME_BYTES, Name};
use nf_core::{Shown, Span};
use nf_kdl::Word;

use super::document::Document;
use super::edit::{TextEdit, apply};
use super::navigate::{places, related_files};
use super::path;
use super::project::first_text;
use super::snapshot::Snapshot;
use super::symbol::{self, BlockType, Local, LocalKind, Role, Symbol, block_types};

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

/// Returns the word that stands for a kind in messages, for the kinds that a
/// rename supports.
fn word(kind: LocalKind) -> &'static str {
    match kind {
        LocalKind::Block => "block",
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
    let (span, local) = target(snapshot, path, offset)?;
    Ok((span, local.name))
}

fn target(snapshot: &Snapshot, path: &str, offset: usize) -> Result<(Span, Local), Refusal> {
    if FileKind::of_path(path) == Some(FileKind::Netlist) {
        return refuse("Unsupported rename in netlist".to_owned());
    }
    let names = symbol::at(snapshot, path, offset);
    let Some(name) = names.into_iter().find(|name| name.role != Role::Value) else {
        return refuse("Missing name at position".to_owned());
    };
    let of_catalog = |kind: &str, name: &str| {
        refuse(format!(
            "Cannot rename {kind} {}, defined in catalog",
            Shown(name)
        ))
    };
    let local = match name.symbol {
        Symbol::Local(local) => local,
        Symbol::Module(name) => return of_catalog("module", &name),
        Symbol::Argument { name, .. } => return of_catalog("argument", &name),
        Symbol::Output { name, .. } => return of_catalog("output", &name),
        Symbol::PeripheralType(name) => return of_catalog("peripheral type", &name),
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
    let kind = word(local.kind);
    let shown = Shown(&local.name);
    // A library belongs to its own repository, also when the workspace holds
    // it as a submodule.
    for project in snapshot.projects_of(&local.scope).iter() {
        let is_own = project.own_files().any(|file| *file == local.scope);
        if !is_own {
            let file = path::relative(&project.directory, &local.scope);
            return refuse(format!(
                "Cannot rename {kind} {shown}, defined in library, {file}"
            ));
        }
    }
    let files = [local.scope.clone()];
    if places(
        snapshot,
        &files,
        &Symbol::Local(local.clone()),
        is_definition,
    )
    .is_empty()
    {
        return refuse(format!("Unknown {kind} {shown}"));
    }
    Ok((name.span, local))
}

fn is_definition(role: Role) -> bool {
    role == Role::Definition
}

/// Returns the edits, by file, that give the item at `offset` the name `new`
/// in every file of the projects that contain it.
///
/// Refuses a name that is not valid or that would cause an error, and an item
/// with uses that are not certain.
pub fn rename(
    snapshot: &Snapshot,
    path: &str,
    offset: usize,
    new: &str,
) -> Result<BTreeMap<String, Vec<TextEdit>>, Refusal> {
    let (_, local) = target(snapshot, path, offset)?;
    if new == local.name {
        return Ok(BTreeMap::new());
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
    let kind = word(local.kind);
    let taken = Symbol::Local(Local::new(&local.scope, local.kind, new));
    let scope = [local.scope.clone()];
    if !places(snapshot, &scope, &taken, is_definition).is_empty() {
        return refuse(format!("Duplicate {kind} {new}"));
    }

    let projects = snapshot.projects_of(&local.scope);
    // A file with a syntax error can hide a use of the name.
    let project_files = projects.iter().flat_map(|project| project.own_files());
    for file in project_files.chain([&local.scope]) {
        if let Ok(document) = snapshot.document(file) {
            let shown = path::name(file);
            if !document.has_valid_syntax() {
                return refuse(format!(
                    "Cannot rename {kind} {}, syntax error in {shown}",
                    local.name
                ));
            }
            if let Some((block, module)) = uncertain_use(snapshot, &document, &local) {
                let name = &local.name;
                return refuse(format!(
                    "Cannot rename {kind} {name}, unknown module {} of block {} in {shown}",
                    Shown(&module),
                    Shown(&block)
                ));
            }
        }
    }

    let mut edits: BTreeMap<String, Vec<TextEdit>> = BTreeMap::new();
    let files = related_files(snapshot, &local.scope);
    for place in places(snapshot, &files, &Symbol::Local(local), |role| {
        role != Role::Value
    }) {
        edits.entry(place.path.clone()).or_default().push(TextEdit {
            span: place.range(),
            text: new.to_owned(),
        });
    }

    let texts = edits.iter().filter_map(|(path, edits)| {
        let document = snapshot.document(path).ok()?;
        Some((path.as_str(), apply(document.text(), edits)))
    });
    let renamed = snapshot.with_texts(texts);
    for project in projects.iter() {
        let before = snapshot.analysis(&project.path);
        let after = renamed.analysis(&project.path);
        if let Some(error) = new_error(before.diagnostics(), after.diagnostics()) {
            return refuse(format!("Invalid name {new}, {error}"));
        }
    }
    Ok(edits)
}

/// Returns the headline of an error that only `after` has. A name in the
/// headline of an error can change, so the numbers of errors count.
fn new_error(before: &[Diagnostic], after: &[Diagnostic]) -> Option<String> {
    let errors = |all: &[Diagnostic]| -> Vec<Diagnostic> {
        let errors = all.iter().filter(|d| d.severity == Severity::Error);
        errors.cloned().collect()
    };
    let (before, after) = (errors(before), errors(after));
    if after.len() <= before.len() {
        return None;
    }
    let known = |error: &Diagnostic| before.iter().any(|b| b.headline == error.headline);
    let error = after.iter().find(|error| !known(error)).or(after.first())?;
    Some(error.headline.clone())
}

/// Returns a block with a module that the catalog does not have, one of whose
/// arguments may use the name.
fn uncertain_use(
    snapshot: &Snapshot,
    document: &Document,
    local: &Local,
) -> Option<(String, String)> {
    let is_candidate = match local.kind {
        LocalKind::Schedule => document.path() == local.scope,
        LocalKind::Peripheral => true,
        _ => false,
    };
    if !is_candidate || document.format() != Some(Format::Graph) {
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
        is_used.then(|| (block, module.clone()))
    })
}
