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

//! Names in netlists.

use std::collections::BTreeMap;

use nf_core::Span;
use nf_core::catalog::{ArgumentKind, Module};
use nf_core::netlist::{Keyword, Statement, Word};

use super::{Collector, FamilyType, LocalKind, Occurrence, Role, Symbol, local};
use crate::language::document::{Document, span};
use crate::language::snapshot::Snapshot;

pub fn collect(snapshot: &Snapshot, document: &Document) -> Vec<Occurrence> {
    let load = snapshot.load_of(document.path());
    let catalog = snapshot.catalog_of(document.path());
    let mut names = Names {
        document,
        scope: &load.start,
        modules: snapshot.netlist_modules(&load.files()),
        found: Collector::new(),
    };
    for statement in document.netlist().statements() {
        let Ok(keyword) = statement.keyword() else {
            continue;
        };
        let arguments = &statement.arguments[..];
        match (keyword, arguments) {
            (Keyword::Begin, [name, ..]) => names.local(name, LocalKind::Stage, Role::Definition),
            (Keyword::End, [name, ..]) => names.local(name, LocalKind::Stage, Role::Reference),
            (Keyword::Sch, [name, ..]) => names.local(name, LocalKind::Schedule, Role::Definition),
            (Keyword::Var, [name, ..]) => names.local(name, LocalKind::Param, Role::Definition),
            (Keyword::Inc, [path, ..]) => {
                if let Some(file) = snapshot.device_file(document.path(), &path.value) {
                    names.add(path, Symbol::File(file), Role::Reference);
                }
            }
            (Keyword::Per, [tag, instance, resources @ ..]) => {
                names.local(tag, LocalKind::Peripheral, Role::Definition);
                names.add(
                    instance,
                    Symbol::Instance(instance.value.clone()),
                    Role::Reference,
                );
                let known = catalog.as_ref().and_then(|catalog| {
                    let instance = catalog.known()?.hardware()?.instance(&instance.value)?;
                    let peripheral = FamilyType::of_target(catalog, instance.peripheral_type());
                    Some((instance, peripheral))
                });
                for (index, resource) in resources.iter().enumerate() {
                    let symbol = Symbol::Resource(resource.value.clone());
                    names.add(resource, symbol, Role::Reference);
                    if let Some((instance, peripheral)) = &known
                        && let Some((slot, _)) = instance.slots().nth(index)
                    {
                        let symbol = Symbol::Slot {
                            peripheral: peripheral.clone(),
                            name: slot.name.clone(),
                        };
                        names.add(resource, symbol, Role::Value);
                    }
                }
            }
            (Keyword::Mod, [name, module, arguments @ ..]) => {
                if name.value != "-" {
                    names.local(name, LocalKind::Block, Role::Definition);
                }
                names.add(
                    module,
                    Symbol::Module(module.value.clone()),
                    Role::Reference,
                );
                let known = catalog.as_ref().and_then(|c| c.module(&module.value));
                match known {
                    Some(module) => names.arguments(module, arguments),
                    None => {
                        for word in arguments {
                            names.link(word);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    names.found.occurrences
}

struct Names<'d> {
    document: &'d Document,
    scope: &'d str,
    /// Module types of the instances of the load.
    modules: BTreeMap<String, String>,
    found: Collector,
}

impl Names<'_> {
    /// Adds the symbol of a whole word.
    fn add(&mut self, word: &Word, symbol: Symbol, role: Role) {
        let span = self.document.inner(&word.value, word.span);
        self.found.add(span.unwrap_or(word.span), symbol, role);
    }

    fn local(&mut self, word: &Word, kind: LocalKind, role: Role) {
        self.add(word, local(self.scope, kind, &word.value), role);
    }

    fn arguments(&mut self, module: &Module, words: &[Word]) {
        for (index, word) in words.iter().enumerate() {
            let Some(argument) = module.argument_at(index) else {
                break;
            };
            let symbol = Symbol::Argument {
                module: module.name.clone(),
                name: argument.name.clone(),
            };
            self.add(word, symbol, Role::Value);
            if argument.kind.is_optional() && word.value == "-" {
                continue;
            }
            match argument.kind {
                ArgumentKind::Peripheral { .. } => {
                    self.local(word, LocalKind::Peripheral, Role::Reference);
                }
                ArgumentKind::Schedule { .. } => {
                    self.local(word, LocalKind::Schedule, Role::Reference);
                }
                ArgumentKind::Link { .. } => self.link(word),
                ArgumentKind::Instance { .. } => {
                    self.local(word, LocalKind::Block, Role::Reference);
                }
                ArgumentKind::Const(_) | ArgumentKind::Text { .. } => {}
            }
        }
    }

    /// Adds the names of a link, `@<var>` or `<instance>.<output>`.
    fn link(&mut self, word: &Word) {
        let Some(inner) = self.document.inner(&word.value, word.span) else {
            return;
        };
        let part = |start: usize, len: usize| -> Span {
            span(inner.start + start, inner.start + start + len)
        };
        if let Some(name) = word.value.strip_prefix('@') {
            let symbol = local(self.scope, LocalKind::Param, name);
            self.found.add(part(1, name.len()), symbol, Role::Reference);
            return;
        }
        let Some((instance, output)) = word.value.split_once('.') else {
            return;
        };
        // A number is not a link.
        if !instance.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
            return;
        }
        let symbol = local(self.scope, LocalKind::Block, instance);
        self.found
            .add(part(0, instance.len()), symbol, Role::Reference);
        if let Some(module) = self.modules.get(instance).cloned() {
            let symbol = Symbol::Output {
                module,
                name: output.to_owned(),
            };
            let start = instance.len() + 1;
            self.found
                .add(part(start, output.len()), symbol, Role::Reference);
        }
    }
}

impl Snapshot {
    /// Returns the statements of the files of a load with their files.
    pub fn statements<T>(
        &self,
        files: &[&str],
        mut read: impl FnMut(&Document, &Statement) -> Option<T>,
    ) -> Vec<T> {
        let mut found = Vec::new();
        for file in files {
            if let Ok(document) = self.document(file) {
                let statements = document.netlist().statements();
                found.extend(statements.filter_map(|statement| read(&document, statement)));
            }
        }
        found
    }

    /// Returns the module types of the named instances of a load. The first
    /// line of a name counts.
    pub fn netlist_modules(&self, files: &[&str]) -> BTreeMap<String, String> {
        let instances = self.statements(files, |_, statement| {
            match (statement.keyword(), &statement.arguments[..]) {
                (Ok(Keyword::Mod), [name, module, ..]) if name.value != "-" => {
                    Some((name.value.clone(), module.value.clone()))
                }
                _ => None,
            }
        });
        instances.into_iter().rev().collect()
    }
}
