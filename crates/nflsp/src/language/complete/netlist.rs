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

//! Suggestions in netlists.

use nf_core::catalog::{ArgumentKind, Constant, DisplayUnit, Measure, Omission, ValueType};
use nf_core::netlist::{Content, Keyword};

use super::{Completion, CompletionKind, Form, Suggestions};
use crate::language::describe;
use crate::language::document::{Document, span};
use crate::language::snapshot::Snapshot;

pub fn complete(snapshot: &Snapshot, document: &Document, offset: usize) -> Vec<Completion> {
    let lines = document.netlist().lines();
    // The position after a newline belongs to the next line.
    let index = lines.partition_point(|line| line.span.end <= offset);
    let line = lines.get(index);
    let last = lines.last().filter(|_| !document.bytes().ends_with(b"\n"));
    let words: Vec<_> = match line.or(last).map(|line| &line.content) {
        Some(Content::Comment(comment)) if comment.marker.span.start < offset => {
            return Vec::new();
        }
        Some(Content::Statement(statement)) => statement.words().collect(),
        _ => Vec::new(),
    };
    let current = words
        .iter()
        .position(|word| word.span.start <= offset && offset <= word.span.end);
    let before = words.iter().take_while(|word| word.span.end < offset);
    let index = current.unwrap_or_else(|| before.count());
    let place = current.map_or(span(offset, offset), |index| words[index].span);
    let mut found = Suggestions::new(place, false);

    let text = |index: usize| words.get(index).map_or("", |word| word.value.as_str());
    let keyword = Keyword::ALL.into_iter().find(|k| k.as_str() == text(0));
    match (index, keyword) {
        (0, _) => {
            for keyword in Keyword::ALL {
                let detail = usage(keyword);
                found.add(
                    Form::Plain,
                    CompletionKind::Keyword,
                    keyword.as_str(),
                    detail,
                );
            }
        }
        (1, Some(Keyword::End)) => {
            let stages = document.netlist().statements().filter(|statement| {
                statement.keyword() == Ok(Keyword::Begin) && statement.name.span.start < offset
            });
            if let Some(name) = stages.last().and_then(|begin| begin.arguments.first()) {
                found.add(Form::Plain, CompletionKind::Name, &name.value, "stage");
            }
        }
        (1, Some(Keyword::Inc)) => {
            for file in snapshot.device_files(document.path()) {
                found.add(Form::Plain, CompletionKind::File, &file, "netlist");
            }
        }
        (1, Some(Keyword::Mod)) => {
            found.add(Form::Plain, CompletionKind::Word, "-", "unnamed instance");
        }
        (2, Some(Keyword::Var)) => {
            for kind in ValueType::WORDS {
                found.add(Form::Plain, CompletionKind::Word, kind, "type");
            }
        }
        (3, Some(Keyword::Var)) if text(2) == "bool" => booleans(&mut found),
        (2, Some(Keyword::Mod)) => modules(snapshot, document, &mut found),
        (2, Some(Keyword::Per)) => {
            let catalog = snapshot.catalog_of(document.path());
            let hardware = catalog
                .as_ref()
                .and_then(|catalog| catalog.known()?.hardware());
            for (name, instance) in hardware.into_iter().flat_map(|h| h.instances()) {
                let peripheral = instance.peripheral_type();
                let (detail, doc) = (&peripheral.name, &peripheral.doc);
                found.add_with(Form::Plain, CompletionKind::Hardware, name, detail, doc);
            }
        }
        (3.., Some(Keyword::Per)) => {
            let catalog = snapshot.catalog_of(document.path());
            let hardware = catalog
                .as_ref()
                .and_then(|catalog| catalog.known()?.hardware());
            let instance = hardware.and_then(|hardware| hardware.instance(text(2)));
            let slot = instance.and_then(|instance| instance.slots().nth(index - 3));
            if let Some((slot, resources)) = slot {
                for resource in resources {
                    let (label, doc) = (resource.to_string(), &slot.doc);
                    let kind = CompletionKind::Hardware;
                    found.add_with(Form::Plain, kind, &label, &slot.name, doc);
                }
            }
        }
        (3.., Some(Keyword::Mod)) => {
            argument(snapshot, document, text(2), index - 3, &mut found);
        }
        _ => {}
    }
    found.items
}

fn usage(keyword: Keyword) -> &'static str {
    match keyword {
        Keyword::Begin => "begin <stage> <version>",
        Keyword::End => "end <stage>",
        Keyword::Per => "per <tag> <peripheral> <resource>...",
        Keyword::Mod => "mod <name> <module> <argument>...",
        Keyword::Sch => "sch <schedule> <priority>",
        Keyword::Var => "var <name> <type> <value> [<min> <max>]",
        Keyword::Inc => "inc <path>",
    }
}

fn booleans(found: &mut Suggestions) {
    for word in ["true", "false"] {
        found.add(Form::Plain, CompletionKind::Word, word, "bool");
    }
}

fn modules(snapshot: &Snapshot, document: &Document, found: &mut Suggestions) {
    let catalog = snapshot.catalog_of(document.path());
    let known = catalog.as_ref().and_then(|catalog| catalog.known());
    let modules = known.and_then(|catalog| catalog.modules());
    for module in modules.into_iter().flat_map(|modules| modules.iter()) {
        let arguments = module.arguments.iter().map(|argument| {
            let dots = argument.kind.least().map_or("", |_| "...");
            format!("{}{dots}", argument.name)
        });
        let arguments: Vec<String> = arguments.collect();
        let detail = arguments.join(" ");
        let kind = CompletionKind::Module;
        let doc = describe::module_doc(module);
        found.add_with(Form::Plain, kind, &module.name, &detail, &doc);
    }
}

/// Suggests the names of the load that fit an argument of a module.
fn argument(
    snapshot: &Snapshot,
    document: &Document,
    module: &str,
    index: usize,
    found: &mut Suggestions,
) {
    let Some(catalog) = snapshot.catalog_of(document.path()) else {
        return;
    };
    let argument = catalog.module(module).and_then(|m| m.argument_at(index));
    let Some(argument) = argument else { return };
    let load = snapshot.load_of(document.path());
    let files = load.files();
    let hardware = catalog.known().and_then(|catalog| catalog.hardware());
    let names = |keyword: Keyword| {
        snapshot.statements(&files, |_, statement| {
            let is_own = statement.keyword() == Ok(keyword);
            let mut words = statement.arguments.iter().map(|word| word.value.clone());
            is_own.then(|| Some((words.next()?, words.next()?)))?
        })
    };
    match &argument.kind {
        ArgumentKind::Peripheral { request, .. } => {
            let accepts = request.filter();
            for (tag, instance) in names(Keyword::Per) {
                let known = hardware.and_then(|hardware| hardware.instance(&instance));
                if known.is_none_or(|i| accepts.accepts(i.peripheral_type().interface)) {
                    found.add(Form::Plain, CompletionKind::Hardware, &tag, &instance);
                }
            }
        }
        ArgumentKind::Schedule { .. } => {
            for (name, priority) in names(Keyword::Sch) {
                let detail = format!("schedule, priority {priority}");
                found.add(Form::Plain, CompletionKind::Name, &name, &detail);
            }
        }
        ArgumentKind::Link { signal, .. } => {
            let units = catalog.known().and_then(|catalog| catalog.units());
            let link_type = signal.link_type();
            for (instance, module) in names(Keyword::Mod) {
                let outputs = catalog.module(&module).map(|module| &module.outputs);
                for output in outputs.into_iter().flatten() {
                    if instance != "-" && output.signal.link_type() == link_type {
                        let label = format!("{instance}.{}", output.name);
                        let detail = describe::output_kind(output, units);
                        let kind = CompletionKind::Output;
                        found.add_with(Form::Plain, kind, &label, &detail, &output.doc);
                    }
                }
            }
            for (name, kind) in names(Keyword::Var) {
                if kind == link_type.as_str() {
                    let label = format!("@{name}");
                    found.add(Form::Plain, CompletionKind::Name, &label, &kind);
                }
            }
        }
        ArgumentKind::Const(constant) => {
            let default = match constant {
                Constant::Bool { omission } => {
                    booleans(found);
                    default(omission)
                }
                Constant::Float { omission, .. } => default(omission),
                Constant::Int { omission, .. } => default(omission),
            };
            if let Some(default) = default {
                let unit = constant.measure().and_then(Measure::unit);
                let detail = default_detail(unit, &default);
                found.add(Form::Plain, CompletionKind::Word, &default, &detail);
            }
        }
        ArgumentKind::Instance { module } => {
            for (name, _) in names(Keyword::Mod).iter().filter(|(_, own)| own == module) {
                found.add(Form::Plain, CompletionKind::Name, name, module);
            }
        }
        ArgumentKind::Text { .. } => {}
    }
    if argument.kind.is_optional() {
        found.add(Form::Plain, CompletionKind::Word, "-", "not used");
    }
}

/// Returns the words beside a suggested default: its value in the chosen unit.
pub fn default_detail(unit: Option<DisplayUnit>, value: &str) -> String {
    match describe::converted(unit, value) {
        Some(value) => format!("default, {value}"),
        None => "default".to_owned(),
    }
}

/// Returns the default of a constant as text.
pub fn default<T: ToString>(omission: &Omission<T>) -> Option<String> {
    match omission {
        Omission::Default(value) => Some(value.to_string()),
        Omission::Invalid | Omission::Dash => None,
    }
}
