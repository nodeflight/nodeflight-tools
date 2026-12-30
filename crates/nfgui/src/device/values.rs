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

//! Values of the params of the device beside those of the project.

use std::sync::Arc;

use nf_device::build::Build;
use nf_device::difference::{Change, Difference, ProjectChange, SinceStart};
use nf_device::parameters::Parameters;
use nf_device::running::RunningConfiguration;
use nf_device::values::is_same;
use nf_diagram::Edit;
use nfcp::param::{ParameterName, Value};

use super::worker::{DeviceParameters, Run, Ticket, Unread};
use crate::inspector::Entry;

/// Value of a param that the user has seen on a device.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub run: Run,
    pub name: ParameterName,
    pub value: Value,
}

impl Seen {
    /// Returns whether both are the same value in the same run of the device.
    pub fn is_same(&self, other: &Self) -> bool {
        self.run == other.run && self.name == other.name && is_same(self.value, other.value)
    }
}

/// Change of a value on the device that the user has asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct Write {
    pub seen: Seen,
    pub new: Value,
}

/// Param whose value on the device is another one than in the project, as the user has seen
/// it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub seen: Seen,
    /// Value of the project.
    pub project: Value,
    pub since_start: SinceStart,
}

/// What the thread does for the user on the values of the device.
#[derive(Debug)]
pub enum Goal {
    /// Writes the entry of a field.
    Field {
        name: ParameterName,
        new: Value,
        entry: Entry,
    },
    /// Writes the value of the project.
    Revert { name: ParameterName, new: Value },
    /// Finds out whether the edit has the present values of the device.
    Keep {
        names: Vec<ParameterName>,
        edit: Box<Edit>,
    },
}

/// Work that the thread has not ended.
#[derive(Debug)]
pub struct Pending {
    pub ticket: Ticket,
    pub goal: Goal,
}

impl Pending {
    fn is_about(&self, name: &str) -> bool {
        match &self.goal {
            Goal::Field { name: own, .. } | Goal::Revert { name: own, .. } => own.as_str() == name,
            Goal::Keep { names, .. } => names.iter().any(|own| own.as_str() == name),
        }
    }

    /// Returns whether the user has asked for a value of a param.
    fn is_for(&self, name: &str, value: Value) -> bool {
        match &self.goal {
            Goal::Field { name: own, new, .. } | Goal::Revert { name: own, new } => {
                own.as_str() == name && is_same(*new, value)
            }
            Goal::Keep { .. } => false,
        }
    }
}

/// Configuration that the device runs, as far as the window knows it.
#[derive(Default)]
pub(super) enum Running {
    #[default]
    Unasked,
    Asked {
        ticket: Ticket,
        source: Source,
    },
    Known(Arc<RunningConfiguration>),
    Failed {
        /// Lines.
        reasons: Vec<String>,
        source: Source,
    },
}

/// Files that a [`RunningConfiguration`] is read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    /// The card of the device.
    Card,
    /// The build of the project, which has the digest of the device.
    Project,
}

/// What the window knows of the values of the device since its last load.
#[derive(Default)]
pub(super) struct Values {
    pub parameters: DeviceParameters,
    running: Running,
    /// Follows from the others and from the project. A comparison takes too long for every
    /// frame.
    compared: Option<Compared>,
}

struct Compared {
    build: Arc<Build>,
    parameters: Arc<Parameters>,
    /// The build is the one of the present state of the project.
    is_current: bool,
    /// Lines with the reason when the configurations differ.
    difference: Result<Difference, Vec<String>>,
}

/// Values of a device that has the configuration of the project apart from them.
#[derive(Clone, Copy)]
pub struct Matched<'a> {
    pub run: &'a Run,
    parameters: &'a Parameters,
    pub difference: &'a Difference,
    is_current: bool,
    pending: &'a [Pending],
    /// Why the user can have meant another value than the present one, just after a change.
    hold: Option<&'static str>,
}

/// State of the comparison of the values.
pub(super) enum Match<'a> {
    /// The window or the thread has not all that it needs.
    Unknown,
    /// The project has another configuration, or the one of the device is not known.
    None(&'a [String]),
    Same(&'a Difference),
}

impl Values {
    /// Returns the files from which the configuration of the device has to be read now.
    /// `is_deployed` tells that the build of the project has the digest of the device.
    pub fn wanted(&self, is_deployed: bool) -> Option<Source> {
        let source = match is_deployed {
            true => Source::Project,
            false => Source::Card,
        };
        match &self.running {
            Running::Unasked => Some(source),
            // The card can have other files since the start.
            Running::Failed {
                source: Source::Card,
                ..
            } if is_deployed => Some(source),
            Running::Asked { .. } | Running::Known(_) | Running::Failed { .. } => None,
        }
    }

    pub fn ask(&mut self, ticket: Ticket, source: Source) {
        self.running = Running::Asked { ticket, source };
    }

    /// Takes an answer of the thread, unless the window waits for another one.
    pub fn take(&mut self, of: Ticket, running: Result<Arc<RunningConfiguration>, Unread>) {
        let Running::Asked { ticket, source } = self.running else {
            return;
        };
        if ticket != of {
            return;
        }
        self.running = match running {
            Ok(running) => Running::Known(running),
            Err(Unread::Interrupted) => Running::Unasked,
            Err(Unread::Failed(reasons)) => Running::Failed { reasons, source },
        };
        self.compared = None;
    }

    /// Compares the values with a build of the project, unless that is done. `is_current`
    /// tells that it is the one of the present state.
    pub fn compare(&mut self, build: Option<&Arc<Build>>, is_current: bool) {
        let (Some(build), Running::Known(running), DeviceParameters::Known(parameters)) =
            (build, &self.running, &self.parameters)
        else {
            self.compared = None;
            return;
        };
        if let Some(own) = &mut self.compared
            && Arc::ptr_eq(&own.build, build)
            && Arc::ptr_eq(&own.parameters, parameters)
        {
            own.is_current = is_current;
            return;
        }
        let difference = match running.compare(build, parameters) {
            // Without one of them, the comparison is not complete.
            Ok(Difference { missing, .. }) if !missing.is_empty() => Err(missing
                .iter()
                .map(|name| format!("[parameter error]: Missing parameter {name} on device"))
                .collect()),
            Ok(difference) => Ok(difference),
            Err(failure) => Err(failure.messages()),
        };
        self.compared = Some(Compared {
            build: build.clone(),
            parameters: parameters.clone(),
            is_current,
            difference,
        });
    }

    pub fn state(&self) -> Match<'_> {
        match (&self.compared, &self.running, &self.parameters) {
            (Some(own), ..) => match &own.difference {
                Ok(difference) => Match::Same(difference),
                Err(reasons) => Match::None(reasons),
            },
            (None, Running::Failed { reasons, .. }, _) => Match::None(reasons),
            (None, _, DeviceParameters::Refused(reason)) => {
                Match::None(std::slice::from_ref(reason))
            }
            (None, ..) => Match::Unknown,
        }
    }

    pub fn matched<'a>(&'a self, run: &'a Run, pending: &'a [Pending]) -> Option<Matched<'a>> {
        let own = self.compared.as_ref()?;
        Some(Matched {
            run,
            parameters: &own.parameters,
            difference: own.difference.as_ref().ok()?,
            is_current: own.is_current,
            pending,
            hold: None,
        })
    }

    /// Returns whether `new` has a value that the window has not shown, and that is not the
    /// result of a change in `pending`.
    pub fn is_changed_by(&self, new: &DeviceParameters, pending: &[Pending]) -> bool {
        let DeviceParameters::Known(new) = new else {
            return false;
        };
        let last = match &self.parameters {
            DeviceParameters::Known(last) => Some(last),
            DeviceParameters::Unknown | DeviceParameters::Refused(_) => None,
        };
        new.iter().any(|own| {
            let (name, value) = (own.name.as_str(), own.setting.value());
            let last = last.and_then(|last| last.get(name));
            let is_kept = last.is_some_and(|last| is_same(last.setting.value(), value));
            !is_kept && !pending.iter().any(|own| own.is_for(name, value))
        })
    }
}

impl Matched<'_> {
    /// Holds the actions on rows back, for a reason if there is one.
    pub fn held(self, hold: Option<&'static str>) -> Self {
        Self { hold, ..self }
    }

    /// Returns the value of a param of the project on the device.
    pub fn seen(&self, name: &str) -> Option<Seen> {
        let own = self.parameters.get(name)?;
        Some(Seen {
            run: self.run.clone(),
            name: own.name.clone(),
            value: own.setting.value(),
        })
    }

    /// Returns the params whose values differ, in the order of the load.
    pub fn rows(&self) -> impl Iterator<Item = Row> {
        self.difference.project.iter().filter_map(|own| {
            let ProjectChange {
                change: Change { name, old, .. },
                since_start,
            } = own;
            Some(Row {
                seen: self.seen(name)?,
                project: *old,
                since_start: *since_start,
            })
        })
    }

    pub fn row(&self, name: &str) -> Option<Row> {
        self.rows().find(|row| row.seen.name.as_str() == name)
    }

    /// Returns whether the thread works on a param.
    pub fn is_pending(&self, name: &str) -> bool {
        self.pending.iter().any(|own| own.is_about(name))
    }

    /// Returns why nothing can be done with a value that the user has seen, if there is a
    /// reason. The device has the last word on its present value.
    pub fn barrier(&self, seen: &Seen) -> Option<&'static str> {
        if let Some(reason) = self.run.change_since(&seen.run) {
            return Some(reason);
        }
        let is_pending = self.is_pending(seen.name.as_str());
        is_pending.then_some("[device error]: Earlier change of value not done")
    }

    /// Returns why the rows are not the present ones, if they are not.
    pub fn barrier_of(&self, rows: &[Row]) -> Option<&'static str> {
        if !self.is_current {
            return Some("[conflict error]: Project changed, comparison with device not done");
        }
        if self.hold.is_some() {
            return self.hold;
        }
        rows.iter().find_map(|row| {
            let present = self.row(row.seen.name.as_str());
            let is_present = present.is_some_and(|present| {
                is_same(present.project, row.project) && is_same(present.seen.value, row.seen.value)
            });
            let changed = "[conflict error]: Value changed since display";
            self.barrier(&row.seen).or((!is_present).then_some(changed))
        })
    }
}
