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
use nf_core::netlist::{Load, Loaded, Statement};
use nf_device::build::Build;
use nf_device::configuration::{self, External};
use nf_device::connect::{Connector, Port};
use nf_device::{compatibility, restart, values};
use nf_kdl::{Float, Integer, Node, Text, Word};
use nfcp::identity::{Configuration, Digest, LoadEnd};
use nfcp::param::Value;
use nfcp::state::LoadStatus;
use nfcp::{Clock, Error, Session, Transport};

use crate::cli::PullArgs;
use crate::connect;
use crate::console::Console;
use crate::failure::Failure;
use crate::{Status, local, show};

/// Value of the device for the project.
#[derive(Debug, Clone, PartialEq)]
struct Change {
    name: String,
    old: Value,
    new: Value,
}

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
        let ours = compatibility::check_digests(session, &own)?;
        let running = running(session, &ours, deployed.as_ref())?;
        check_same(&ours, &running)?;
        compare(session, &ours, &running, arguments.all, console)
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

/// Returns the configuration that the device runs, with the values from its
/// start. The device reports only the digest, so the files come from the
/// project, from `--build`, or from the device, where they may have changed
/// since the start.
fn running<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    ours: &Loaded,
    deployed: Option<&Build>,
) -> Result<Loaded, Failure> {
    let load = restart::wait_loaded(session)?;
    if load == LoadStatus::Loading {
        return Err(Error::LoadTimeout.into());
    }
    let digest = match session.identity()?.configuration {
        Configuration::Loaded {
            end: LoadEnd::Complete,
            config_digest,
            ..
        } => config_digest,
        _ => {
            let load = show::load(&load);
            return Err(Failure::refused(format!(
                "[load error]: Load of device {load}"
            )));
        }
    };
    let is_running = |loaded: &Loaded| Digest(*loaded.config_digest().as_bytes()) == digest;
    if deployed.is_none() && is_running(ours) {
        return Ok(ours.clone());
    }
    let (external, reason) = match deployed {
        Some(build) => (External::Build(build), "other than build of --build"),
        None => (
            External::Device,
            "other than files of device, comparison needs --build",
        ),
    };
    match configuration::load_from(session, external) {
        Ok(Load::Complete(loaded)) if is_running(&loaded) => Ok(loaded),
        Ok(_) | Err(nf_device::Failure::Incompatible(_)) => Err(Failure::refused(format!(
            "[compatibility error]: Device runs configuration {digest}, {reason}"
        ))),
        Err(failure) => Err(failure.into()),
    }
}

/// Returns the values of the `var` lines outside of `/int`, or of those in it.
fn vars(loaded: &Loaded, is_internal: bool) -> impl Iterator<Item = (&str, Value)> {
    let internal: Vec<&str> = loaded
        .files()
        .iter()
        .filter(|file| is_in_firmware(file.device_path.as_deref()))
        .flat_map(|file| file.netlist.statements())
        .filter(|statement| statement.name.value == "var")
        .filter_map(|statement| Some(statement.arguments.first()?.value.as_str()))
        .collect();
    let vars = loaded
        .vars()
        .filter(move |(name, _)| internal.contains(name) == is_internal);
    vars.map(|(name, value)| (name, values::of_var(value)))
}

/// Reports whether the firmware image holds a file. The start file of a load
/// has no path and is one of them.
fn is_in_firmware(path: Option<&str>) -> bool {
    path.is_none_or(|path| path.trim_start_matches('/').starts_with("int/"))
}

/// Compares every executed line, apart from the values of the parameters of
/// the project. The ranges are part of the comparison, so that every value of
/// the device is a valid one of the project.
fn check_same(ours: &Loaded, running: &Loaded) -> Result<(), Failure> {
    let names: Vec<&str> = vars(ours, false).map(|(name, _)| name).collect();
    let lines = |loaded: &Loaded| -> Vec<(String, String)> {
        let files = loaded.files().iter();
        let lines = files.flat_map(|file| {
            let place = file.device_path.as_deref().unwrap_or(configuration::BOOT);
            let statements = file.netlist.statements();
            statements.map(move |statement| (place.to_owned(), statement))
        });
        lines
            .map(|(place, statement)| (place, text(statement, &names)))
            .collect()
    };
    let (ours, running) = (lines(ours), lines(running));
    let mut pairs = ours.iter().zip(&running);
    let (expected, found) = match pairs.find(|(ours, running)| ours.1 != running.1) {
        Some((ours, running)) => (Some(ours), Some(running)),
        None if ours.len() == running.len() => return Ok(()),
        None => (ours.get(running.len()), running.get(ours.len())),
    };
    let show = |line: Option<&(String, String)>| match line {
        Some((place, text)) => format!("`{text}` in {place}"),
        None => "end of configuration".to_owned(),
    };
    Err(Failure::Refused(vec![
        "[compatibility error]: Device runs other configuration than project".to_owned(),
        format!("project: {}", show(expected)),
        format!("device: {}", show(found)),
    ]))
}

/// Returns the words of a line, with `*` for the value of a parameter in
/// `names`.
fn text(statement: &Statement, names: &[&str]) -> String {
    let mut words: Vec<&str> = statement.words().map(|word| word.value.as_str()).collect();
    if let ["var", name, _, value, ..] = words.as_mut_slice()
        && names.contains(name)
    {
        *value = "*";
    }
    words.join(" ")
}

/// Returns the values that differ from the project, and prints those that stay
/// out of it.
fn compare<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    ours: &Loaded,
    running: &Loaded,
    all: bool,
    console: &mut Console<'_>,
) -> Result<Vec<Change>, Failure> {
    let parameters = session.parameters()?;
    let values: BTreeMap<&str, Value> = parameters
        .iter()
        .map(|parameter| (parameter.name.as_str(), parameter.setting.value()))
        .collect();
    let start: BTreeMap<&str, Value> = vars(running, false).collect();
    let mut changes = Vec::new();
    let mut missing = Vec::new();
    for (name, old) in vars(ours, false) {
        let (Some(new), Some(start)) = (values.get(name), start.get(name)) else {
            missing.push(format!(
                "[parameter error]: Missing parameter {name} on device"
            ));
            continue;
        };
        if values::is_same(old, *new) {
            continue;
        }
        if values::is_same(*start, *new) && !all {
            let (old, new) = (show::value(old), show::value(*new));
            console.message(format!(
                "[pull info]: Kept {name} {old} of project, {new} of device unchanged since \
                 its start, taken with --all"
            ));
            continue;
        }
        changes.push(Change {
            name: name.to_owned(),
            old,
            new: *new,
        });
    }
    if !missing.is_empty() {
        return Err(Failure::Refused(missing));
    }
    for (name, old) in vars(running, true) {
        if let Some(new) = values.get(name)
            && !values::is_same(old, *new)
        {
            let (old, new) = (show::value(old), show::value(*new));
            console.message(format!(
                "[pull info]: Changed parameter {name} of firmware, {old} -> {new}, not in project"
            ));
        }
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
