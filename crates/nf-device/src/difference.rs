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

//! Comparison of the values of a device with a project.

use std::collections::BTreeMap;

use nf_core::netlist::{Content, Load, Loaded, Statement};
use nfcp::identity::{Configuration, Digest, LoadEnd};
use nfcp::param::Value;
use nfcp::state::LoadStatus;
use nfcp::{Clock, Error, Session, Transport};

use crate::build::Build;
use crate::compatibility;
use crate::configuration::{self, External};
use crate::failure::Failure;
use crate::restart;
use crate::values;

/// Values in which a device differs from a project with the same configuration.
#[derive(Debug, Clone, PartialEq)]
pub struct Difference {
    /// Parameters of the project with another value on the device, in the order
    /// of the load.
    pub project: Vec<ProjectChange>,
    /// Parameters of the firmware that changed since the start of the device. The
    /// project has no place for their values.
    pub firmware: Vec<Change>,
    /// Parameters of the project that the device does not report. With one, the
    /// comparison is not complete, and a caller takes no value.
    pub missing: Vec<String>,
}

/// Parameter with two values.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// Name of the parameter.
    pub name: String,
    /// Value of the project or of the firmware.
    pub old: Value,
    /// Value of the device.
    pub new: Value,
}

/// Parameter of the project with another value on the device.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectChange {
    /// Value of the project and of the device.
    pub change: Change,
    /// Which side moved.
    pub since_start: SinceStart,
}

/// Value of a device, compared with the one from its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SinceStart {
    /// The value was set on the running device.
    Changed,
    /// The device has the value from its start, so the project changed since the
    /// deployment.
    Unchanged,
}

/// Files that the configuration of a device was compared with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reference {
    /// The files of the device, which can have changed since its start.
    Device,
    /// The deployed build that the caller gave.
    Deployed,
}

/// First difference between the lines of a project and those that a device
/// executed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OtherConfiguration {
    /// Both have a line, and they differ.
    Lines { project: Line, device: Line },
    /// The device has no further line.
    DeviceEnds { project: Line },
    /// The project has no further line.
    ProjectEnds { device: Line },
}

/// Line of a netlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Path of the file on the device.
    pub path: String,
    /// Number of the line, from 1. [`Build::origin`] returns where a line of the
    /// project comes from.
    pub number: u32,
    /// Words of the line, with `*` for the value of a parameter of the project.
    pub text: String,
}

impl Change {
    fn new(name: &str, old: Value, new: Value) -> Self {
        Self {
            name: name.to_owned(),
            old,
            new,
        }
    }
}

impl OtherConfiguration {
    /// Returns the line of the project; `None` at its end.
    pub fn project(&self) -> Option<&Line> {
        match self {
            Self::Lines { project, .. } | Self::DeviceEnds { project } => Some(project),
            Self::ProjectEnds { .. } => None,
        }
    }

    /// Returns the line of the device; `None` at its end.
    pub fn device(&self) -> Option<&Line> {
        match self {
            Self::Lines { device, .. } | Self::ProjectEnds { device } => Some(device),
            Self::DeviceEnds { .. } => None,
        }
    }

    pub(crate) fn messages(&self) -> Vec<String> {
        let show = |line: Option<&Line>| match line {
            Some(Line { path, text, .. }) => format!("`{text}` in {path}"),
            None => "end of configuration".to_owned(),
        };
        vec![
            "[compatibility error]: Device runs other configuration than project".to_owned(),
            format!("project: {}", show(self.project())),
            format!("device: {}", show(self.device())),
        ]
    }
}

/// Compares the values of a device with those of a project, whose build is
/// `project`. The device has to run the configuration of the project; only the
/// values of the parameters may differ. Changes nothing.
///
/// `deployed` is the build that the device started with. Without it, the values
/// from the start come from the project or from the files of the device, as far
/// as these are what the device runs.
pub fn compare<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    project: &Build,
    deployed: Option<&Build>,
) -> Result<Difference, Failure> {
    let ours = compatibility::check_digests(session, project)?;
    let running = running(session, &ours, deployed)?;
    check_same(&ours, &running)?;
    values(session, &ours, &running)
}

/// Returns the configuration that the device runs, with the values from its
/// start. The device reports only the digest, so the files come from the
/// project, from `deployed`, or from the device, where they may have changed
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
        _ => return Err(Failure::NotLoaded(load)),
    };
    let is_running = |loaded: &Loaded| Digest(*loaded.config_digest().as_bytes()) == digest;
    if deployed.is_none() && is_running(ours) {
        return Ok(ours.clone());
    }
    let (external, reference) = match deployed {
        Some(build) => (External::Build(build), Reference::Deployed),
        None => (External::Device, Reference::Device),
    };
    match configuration::load_from(session, external) {
        Ok(Load::Complete(loaded)) if is_running(&loaded) => Ok(loaded),
        Ok(_) | Err(Failure::Incompatible(_)) => Err(Failure::UnknownConfiguration {
            found: digest,
            reference,
        }),
        Err(failure) => Err(failure),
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
    let (ours, running) = (lines(ours, &names), lines(running, &names));
    let mut pairs = ours.iter().zip(&running);
    let (project, device) = match pairs.find(|(ours, running)| ours.text != running.text) {
        Some((ours, running)) => (Some(ours), Some(running)),
        None => (ours.get(running.len()), running.get(ours.len())),
    };
    let other = match (project.cloned(), device.cloned()) {
        (None, None) => return Ok(()),
        (Some(project), Some(device)) => OtherConfiguration::Lines { project, device },
        (Some(project), None) => OtherConfiguration::DeviceEnds { project },
        (None, Some(device)) => OtherConfiguration::ProjectEnds { device },
    };
    Err(Failure::OtherConfiguration(Box::new(other)))
}

/// Returns the executed lines, with `*` for the values of the parameters in
/// `names`.
fn lines(loaded: &Loaded, names: &[&str]) -> Vec<Line> {
    let files = loaded.files().iter();
    let lines = files.flat_map(|file| {
        let path = file.device_path.as_deref().unwrap_or(configuration::BOOT);
        let lines = (1..).zip(file.netlist.lines());
        lines.filter_map(move |(number, line)| match &line.content {
            Content::Statement(statement) => Some(Line {
                path: path.to_owned(),
                number,
                text: text(statement, names),
            }),
            Content::Blank | Content::Comment(_) => None,
        })
    });
    lines.collect()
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

/// Compares the present values with those of the project and with those from the
/// start.
fn values<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    ours: &Loaded,
    running: &Loaded,
) -> Result<Difference, Failure> {
    let parameters = session.parameters()?;
    let present: BTreeMap<&str, Value> = parameters
        .iter()
        .map(|parameter| (parameter.name.as_str(), parameter.setting.value()))
        .collect();
    let start: BTreeMap<&str, Value> = vars(running, false).collect();
    let mut difference = Difference {
        project: Vec::new(),
        firmware: Vec::new(),
        missing: Vec::new(),
    };
    for (name, old) in vars(ours, false) {
        let (Some(&new), Some(&start)) = (present.get(name), start.get(name)) else {
            difference.missing.push(name.to_owned());
            continue;
        };
        if !values::is_same(old, new) {
            difference.project.push(ProjectChange {
                change: Change::new(name, old, new),
                since_start: if values::is_same(start, new) {
                    SinceStart::Unchanged
                } else {
                    SinceStart::Changed
                },
            });
        }
    }
    for (name, old) in vars(running, true) {
        if let Some(&new) = present.get(name)
            && !values::is_same(old, new)
        {
            difference.firmware.push(Change::new(name, old, new));
        }
    }
    Ok(difference)
}
