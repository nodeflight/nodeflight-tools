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

//! Comparison of the device with the open project.

use nf_device::build::Build;
use nf_device::state::{Compared, Comparison, Digests, State};
use nfcp::identity::Configuration;
use nfcp::state::LoadStatus;

use crate::document::{Compiled, Document};

/// What the state of a device means for the open project.
pub struct Verdict {
    pub relation: Relation,
    /// Build IDs of the device and of the catalog of the project, when they differ.
    pub firmware: Option<OtherFirmware>,
}

/// Configuration of the device beside the one of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Relation {
    NoProject,
    /// The load of the device runs.
    Loading,
    /// The load has stopped, so the digests are those of a part.
    Stopped,
    /// The compiler runs.
    Checking,
    ProjectErrors,
    /// The compiler has no output that can be compared, for these reasons.
    NoOutput(Vec<String>),
    Same(Basis),
    /// Same netlist, and params of the device have been set to other values since its load.
    OtherValues(Basis),
    /// Same netlist, and the device reports no digest of its values.
    UnknownValues(Basis),
    OtherConfiguration(Basis),
}

/// Files of the project behind a comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    Saved,
    /// Texts of the window that differ from the saved files.
    Unsaved,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherFirmware {
    pub device: String,
    pub catalog: String,
}

impl Relation {
    /// Returns the text for the panel.
    pub fn text(&self) -> String {
        match self {
            Self::NoProject => "No open project to compare with".to_owned(),
            Self::Loading => "Load still runs, comparison follows".to_owned(),
            Self::Stopped => "Load stopped, device runs no complete configuration".to_owned(),
            Self::Checking => "Checking the project, comparison follows".to_owned(),
            Self::ProjectErrors => "Project has errors, so it cannot be compared".to_owned(),
            Self::NoOutput(reasons) => {
                format!("Project cannot be compared:\n{}", reasons.join("\n"))
            }
            Self::Same(_) => "Device runs this project".to_owned(),
            Self::OtherValues(_) => "Device runs this configuration with other values".to_owned(),
            Self::UnknownValues(_) => {
                "Device runs this configuration, its values are not known".to_owned()
            }
            Self::OtherConfiguration(_) => {
                "Device runs another configuration: blocks, wires or start values differ".to_owned()
            }
        }
    }

    /// Returns the text for the status bar, after the name of the target.
    pub fn short(&self) -> &'static str {
        match self {
            Self::NoProject => "connected",
            Self::Loading => "loading",
            Self::Stopped => "load stopped",
            Self::Checking => "comparing",
            Self::ProjectErrors => "project has errors",
            Self::NoOutput(_) => "not comparable",
            Self::Same(_) => "runs the project",
            Self::OtherValues(_) => "other values",
            Self::UnknownValues(_) => "values not known",
            Self::OtherConfiguration(_) => "other configuration",
        }
    }

    /// Returns the texts that the result is for; `None` without a comparison.
    pub fn basis(&self) -> Option<Basis> {
        match self {
            Self::Same(basis)
            | Self::OtherValues(basis)
            | Self::UnknownValues(basis)
            | Self::OtherConfiguration(basis) => Some(*basis),
            _ => None,
        }
    }

    fn new(state: &State, document: Option<&Document>) -> Self {
        match state.load {
            _ if state.identity.configuration == Configuration::Loading => return Self::Loading,
            LoadStatus::Loading => return Self::Loading,
            LoadStatus::Complete => {}
            LoadStatus::StoppedAtFile { .. }
            | LoadStatus::StoppedAtLine { .. }
            | LoadStatus::StoppedAtLink { .. }
            | LoadStatus::StoppedAtSchedule { .. } => return Self::Stopped,
        }
        let Some(document) = document else {
            return Self::NoProject;
        };
        let build = match document.compiled() {
            Compiled::Checking(_) => return Self::Checking,
            Compiled::Errors => return Self::ProjectErrors,
            Compiled::Invalid(reasons) => return Self::NoOutput(reasons.to_vec()),
            Compiled::Built(build) => build,
        };
        let basis = if document.unsaved().is_empty() {
            Basis::Saved
        } else {
            Basis::Unsaved
        };
        let compared = Comparison::new(&build.manifest, &state.identity).configuration;
        if !compared.config.is_equal() {
            return Self::OtherConfiguration(basis);
        }
        let has_values = Digests::of(&state.identity).is_some_and(|own| own.parameters.is_some());
        if compared.is_equal() {
            Self::Same(basis)
        } else if has_values {
            Self::OtherValues(basis)
        } else {
            Self::UnknownValues(basis)
        }
    }
}

impl Verdict {
    pub(super) fn new(state: &State, document: Option<&Document>) -> Self {
        let build = document.and_then(last_build);
        let firmware = build.and_then(|build| {
            match Comparison::new(&build.manifest, &state.identity).firmware {
                Compared::Equal => None,
                Compared::Differs { expected, found } => Some(OtherFirmware {
                    device: found.to_string(),
                    catalog: expected.to_string(),
                }),
            }
        });
        Self {
            relation: Relation::new(state, document),
            firmware,
        }
    }
}

/// Returns the output of the compiler, or the one of the last state while it runs. The
/// digests of its files tell whether it fits the device.
fn last_build(document: &Document) -> Option<&Build> {
    match document.compiled() {
        Compiled::Built(build) => Some(build),
        Compiled::Checking(last) => last,
        Compiled::Errors | Compiled::Invalid(_) => None,
    }
}
