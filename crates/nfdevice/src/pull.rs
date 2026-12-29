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

//! `nfdevice pull`.

use std::collections::BTreeMap;
use std::path::Path;

use nf_core::compile::compile;
use nf_core::model::{File, LoadedProject, SourceFile, Variables};
use nf_device::build::Build;
use nf_device::connect::{Connector, Port};
use nf_device::difference::{self, Change, Difference, ProjectChange, SinceStart};
use nf_device::values;
use nf_kdl::{Float, Integer, Node, Text, Word};
use nfcp::param::Value;

use crate::cli::PullArgs;
use crate::connect;
use crate::console::Console;
use crate::failure::Failure;
use crate::{Status, local, show};

/// Variables file with new values.
struct Edit<'p> {
    file: &'p File<Variables>,
    text: String,
    changes: Vec<&'p Change>,
}

/// Takes the values of the device into the variables files of the project.
pub fn run<C: Connector>(
    arguments: &PullArgs,
    port: &Port<'_, C>,
    console: &mut Console<'_>,
) -> Result<Status, Failure> {
    let path = &arguments.project;
    let project = LoadedProject::open(path).map_err(Failure::diagnostics)?;
    // The warnings of the compiler belong to a build.
    let compiled = compile(&project).map_err(Failure::diagnostics)?;
    let own = Build::of_project(path, &compiled)?;
    let deployed = arguments.build.as_deref().map(Build::read).transpose()?;

    let changes = connect::session(port, |session| {
        let difference = difference::compare(session, &own, deployed.as_ref())?;
        select(difference, arguments.all, console)
    })?;
    if changes.is_empty() {
        console.line("variables: unchanged")?;
        return Ok(Status::Success);
    }

    let edits = edit(path, &project, &changes)?;
    verify(path, &project, &edits, &changes)?;
    let directory = path.parent().unwrap_or(Path::new(""));
    for edit in &edits {
        let source = edit.file.source();
        if !arguments.dry_run {
            let target = directory.join(&source.name);
            // An editor may have written the file meanwhile.
            if local::read(&target)? != source.bytes {
                let headline = format!("Changed file {} during pull", target.display());
                return Err(Failure::Target(headline));
            }
            local::replace(&target, edit.text.as_bytes())
                .map_err(|error| Failure::Write(target, error))?;
        }
        for Change { name, old, new } in &edit.changes {
            let (old, new) = (show::value(*old), show::value(*new));
            console.line(format!("{}: {name} {old} -> {new}", source.name))?;
        }
    }
    if arguments.dry_run {
        console.message("[pull info]: No file written with --dry-run");
    }
    Ok(Status::Success)
}

/// Returns the changes to take. Prints the values that stay out of the project.
fn select(
    difference: Difference,
    all: bool,
    console: &mut Console<'_>,
) -> Result<Vec<Change>, Failure> {
    let mut changes = Vec::new();
    for ProjectChange {
        change,
        since_start,
    } in difference.project
    {
        if all || since_start != SinceStart::Unchanged {
            changes.push(change);
            continue;
        }
        let Change { name, old, new } = change;
        let (old, new) = (show::value(old), show::value(new));
        console.message(format!(
            "[pull info]: Kept {name} {old} of project, {new} of device unchanged since \
             its start, taken with --all"
        ));
    }
    if !difference.missing.is_empty() {
        let names = difference.missing.iter();
        let message = |name| format!("[parameter error]: Missing parameter {name} on device");
        return Err(Failure::Refused(names.map(message).collect()));
    }
    for Change { name, old, new } in difference.firmware {
        let (old, new) = (show::value(old), show::value(new));
        console.message(format!(
            "[pull info]: Changed parameter {name} of firmware, {old} -> {new}, not in project"
        ));
    }
    Ok(changes)
}

/// Puts every value into the last variables file that defines the parameter,
/// whose value is the one that applies, else into the last file.
fn edit<'p>(
    path: &Path,
    project: &'p LoadedProject,
    changes: &'p [Change],
) -> Result<Vec<Edit<'p>>, Failure> {
    let files = project.variables();
    let Some(last) = files.len().checked_sub(1) else {
        let path = path.display();
        return Err(Failure::refused(format!(
            "[pull error]: Missing variables file in {path}"
        )));
    };
    let defines = |file: &File<Variables>, name: &str| file.content().values.get(name).is_some();
    let target = |change: &Change| {
        let index = files.iter().rposition(|file| defines(file, &change.name));
        index.unwrap_or(last)
    };
    let mut edits = Vec::new();
    for (index, file) in files.iter().enumerate() {
        let changes: Vec<&Change> = changes.iter().filter(|c| target(c) == index).collect();
        if !changes.is_empty() {
            let text = with_values(file, &changes)?;
            edits.push(Edit {
                file,
                text,
                changes,
            });
        }
    }
    Ok(edits)
}

/// Returns the text of a file with new values, and with its comments and its
/// layout.
fn with_values(file: &File<Variables>, changes: &[&Change]) -> Result<String, Failure> {
    let source = String::from_utf8_lossy(&file.source().bytes);
    let mut document = nf_kdl::parse(&source).into_result().map_err(|_| {
        let path = file.path();
        Failure::refused(format!("[pull error]: Cannot parse {path}"))
    })?;
    let name_of = |node: &Node| {
        let name = node
            .args()
            .next()
            .filter(|_| node.name().value.as_str() == "value");
        name.and_then(|name| name.value.as_text())
            .map(|name| name.into_owned())
    };
    for Change { name, new, .. } in changes {
        let value = match new {
            Value::Float(value) => Float::from_f32(*value).map(nf_kdl::Value::Float),
            Value::Int(value) => Some(nf_kdl::Value::Integer(Integer::from(i64::from(*value)))),
            Value::Bool(value) => Some(nf_kdl::Value::Bool(*value)),
        };
        let (Some(value), Some(keyword)) = (value, Word::new("value")) else {
            let new = show::value(*new);
            let message = format!("[pull error]: Invalid value {new} of {name}");
            return Err(Failure::refused(message));
        };
        let nodes = document.nodes_mut();
        let is_own = |node: &&mut Node| name_of(node).as_deref() == Some(name);
        if let Some(node) = nodes.iter_mut().find(is_own) {
            node.set_arg(1, value);
            continue;
        }
        let mut node = Node::new(keyword);
        node.push_arg(nf_kdl::Value::Text(Text::bare(name)));
        node.push_arg(value);
        // The canonical form sorts the values by name.
        let next = nodes
            .iter()
            .position(|node| name_of(node).is_some_and(|n| n > *name));
        nodes.insert(next.unwrap_or(nodes.len()), node);
    }
    Ok(document.to_source())
}

/// Compiles the project with the edited files, and checks that it has the new
/// values and no other change.
fn verify(
    path: &Path,
    project: &LoadedProject,
    edits: &[Edit<'_>],
    changes: &[Change],
) -> Result<(), Failure> {
    let inputs = project
        .inputs()
        .map(|file| (file.name.clone(), file.bytes.clone()));
    let mut files: BTreeMap<String, Vec<u8>> = inputs.collect();
    for edit in edits {
        files.insert(edit.file.path().to_owned(), edit.text.clone().into_bytes());
    }
    let start = SourceFile {
        name: project.project().path().to_owned(),
        bytes: project.project().source().bytes.clone(),
    };
    let edited = LoadedProject::load(start, &files).map_err(Failure::diagnostics)?;
    let compiled = |project: &LoadedProject| -> Result<BTreeMap<String, Value>, Failure> {
        let compiled = compile(project).map_err(Failure::diagnostics)?;
        Ok(Build::of_project(path, &compiled)?.vars())
    };
    let mut expected = compiled(project)?;
    expected.extend(changes.iter().map(|c| (c.name.clone(), c.new)));
    let found = compiled(&edited)?;
    let mut pairs = expected.iter().zip(&found);
    let is_equal = expected.len() == found.len()
        && pairs.all(|(a, b)| a.0 == b.0 && values::is_same(*a.1, *b.1));
    if is_equal {
        Ok(())
    } else {
        Err(Failure::refused(
            "[pull error]: Unexpected values after edit, no file written",
        ))
    }
}
