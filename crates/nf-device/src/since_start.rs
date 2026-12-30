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

//! Parameters that changed since the start of a device, for a project of any wiring.

use std::collections::BTreeMap;

use nf_core::netlist::{Instruction, Loaded, Netlist, VarValue};
use nfcp::param::{Setting, Value};

use crate::build::Build;
use crate::difference;
use crate::parameters::Parameters;
#[cfg(doc)]
use crate::running::RunningConfiguration;
use crate::values;

/// Result of [`RunningConfiguration::changes_since_start`]. Names are in the order of the
/// load.
#[derive(Debug, Clone, PartialEq)]
pub struct Changes {
    /// Parameters with another value than at the start.
    pub changed: Vec<ChangedParameter>,
    /// Parameters of the configuration that the device does not report. Whether they changed
    /// is not known.
    pub missing: Vec<String>,
    /// Parameters that the device reports and the configuration does not have. Their values
    /// from the start are not known. With one, the parameters are of another configuration.
    pub unknown: Vec<String>,
}

/// Parameter that was set on the running device.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangedParameter {
    pub name: String,
    /// Value from the start.
    pub start: Value,
    /// Present value of the device.
    pub device: Value,
    pub project: InProject,
}

/// What a project has for a parameter of the device, and whether it can keep the value of
/// the device. The variants after `Keepable` are the reasons against it. The first one that
/// applies counts, in their order.
#[derive(Debug, Clone, PartialEq)]
pub enum InProject {
    /// The project has the param for the same inputs of the same modules, and the value of the
    /// device is valid for it.
    Keepable {
        /// Value of the project.
        value: Value,
    },
    /// The parameter belongs to a file of `/int`. A project has no place for its value.
    Firmware,
    /// The project has no param of this name.
    MissingParam,
    /// The param has another type.
    OtherType {
        /// Value of the project.
        value: Value,
    },
    /// The modules cannot be compared: an instance without a name uses the parameter, or no
    /// module of either side uses it.
    UnknownModule,
    /// Other modules use the param, or the same ones for another input. A side without a
    /// module has an empty list.
    OtherUse { device: Vec<Use>, project: Vec<Use> },
    /// The value of the device is outside of the range of the project, or no `var` line can
    /// have it.
    OutOfRange {
        /// Value and range of the project.
        project: Setting,
    },
}

/// Argument of a named instance of a module that has a parameter, from a `mod` line.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Use {
    /// Name of the instance, with those of the graphs around it, such as `lp/rate`.
    pub instance: String,
    /// Type of the module, such as `mul_f`.
    pub module: String,
    /// Place among the arguments of the module, from 1.
    pub argument: usize,
}

/// Uses of a parameter, sorted; `None` for an instance without a name.
type Uses = Vec<Option<Use>>;

/// Compares the present values with those from the start, and each changed one with
/// `project`.
pub(crate) fn between(running: &Loaded, project: &Build, parameters: &Parameters) -> Changes {
    let netlists = project.parsed();
    let project = Side::new(&netlists);
    let device = Side::new(running.files().iter().map(|file| &file.netlist));
    let firmware = difference::firmware_vars(running);

    let mut result = Changes {
        changed: Vec::new(),
        missing: Vec::new(),
        unknown: Vec::new(),
    };
    for (name, start) in running.vars() {
        let start = values::of_var(start);
        let Some(present) = parameters.get(name) else {
            result.missing.push(name.to_owned());
            continue;
        };
        let present = present.setting.value();
        if values::is_same(start, present) {
            continue;
        }
        let project = if firmware.contains(name) {
            InProject::Firmware
        } else {
            in_project(name, present, &device, &project)
        };
        result.changed.push(ChangedParameter {
            name: name.to_owned(),
            start,
            device: present,
            project,
        });
    }
    let names = parameters.iter().map(|parameter| parameter.name.as_str());
    let unknown = names.filter(|name| !device.vars.contains_key(name));
    result.unknown = unknown.map(str::to_owned).collect();
    result
}

fn in_project(name: &str, value: Value, device: &Side<'_>, project: &Side<'_>) -> InProject {
    let Some(&var) = project.vars.get(name) else {
        return InProject::MissingParam;
    };
    let own = values::of_var(var);
    if own.value_type() != value.value_type() {
        return InProject::OtherType { value: own };
    }
    let (Some(on_device), Some(in_project)) = (device.uses(name), project.uses(name)) else {
        return InProject::UnknownModule;
    };
    if on_device != in_project {
        return InProject::OtherUse {
            device: on_device,
            project: in_project,
        };
    }
    if on_device.is_empty() {
        return InProject::UnknownModule;
    }
    if !values::is_valid(value, var) {
        let project = values::setting(var);
        return InProject::OutOfRange { project };
    }
    InProject::Keepable { value: own }
}

/// Parameters of a device or a project, and their uses by modules.
struct Side<'a> {
    vars: BTreeMap<&'a str, VarValue>,
    uses: BTreeMap<&'a str, Uses>,
}

impl<'a> Side<'a> {
    /// Takes the executed lines only, which the digest of a device covers. The annotation
    /// `#@ origin` is a comment, so nothing confirms the one in a file of a device.
    fn new(netlists: impl IntoIterator<Item = &'a Netlist>) -> Self {
        let mut vars = BTreeMap::new();
        let mut uses: BTreeMap<&str, Uses> = BTreeMap::new();
        for statement in netlists.into_iter().flat_map(Netlist::statements) {
            match statement.instruction() {
                Ok(Instruction::Var { name, value }) => {
                    vars.insert(name.value.as_str(), value);
                }
                Ok(Instruction::Mod {
                    name,
                    module,
                    arguments,
                }) => {
                    for (argument, word) in (1..).zip(arguments) {
                        let Some(link) = word.value.strip_prefix('@') else {
                            continue;
                        };
                        let of = name.map(|name| Use {
                            instance: name.value.clone(),
                            module: module.value.clone(),
                            argument,
                        });
                        uses.entry(link).or_default().push(of);
                    }
                }
                _ => {}
            }
        }
        for uses in uses.values_mut() {
            uses.sort();
        }
        Self { vars, uses }
    }

    /// Returns the uses of a parameter; `None` when an instance without a name has one.
    fn uses(&self, name: &str) -> Option<Vec<Use>> {
        let uses = self.uses.get(name).into_iter().flatten();
        uses.cloned().collect()
    }
}
