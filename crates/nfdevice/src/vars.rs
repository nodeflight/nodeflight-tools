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

//! `nfdevice vars`.

use std::collections::BTreeSet;

use nfcp::param::{Parameter, ParameterName, Setting, Value};
use nfcp::{Clock, Error, Session, Transport};

use crate::cli::{Assignment, VarsArgs, VarsCommand};
use crate::connect::{Connector, Port};
use crate::console::Console;
use crate::failure::Failure;
use crate::{Status, show, values};

pub fn run<C: Connector>(
    arguments: &VarsArgs,
    port: &Port<'_, C>,
    console: &mut Console<'_>,
) -> Result<Status, Failure> {
    port.session(|session| {
        match &arguments.command {
            None => list(session, console)?,
            Some(VarsCommand::Get { name }) => get(session, name, console)?,
            Some(VarsCommand::Set { assignments }) => set(session, assignments, console)?,
        }
        Ok(Status::Success)
    })
}

fn list<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    console: &mut Console<'_>,
) -> Result<(), Failure> {
    let mut parameters = session.parameters()?;
    parameters.sort_by(|a, b| a.name.cmp(&b.name));
    let titles = ["name", "type", "value", "min", "max"];
    let mut rows = vec![titles.map(str::to_owned).to_vec()];
    for Parameter { name, setting } in &parameters {
        let kind = match setting {
            Setting::Float { .. } => "float",
            Setting::Bool { .. } => "bool",
            Setting::Int { .. } => "int",
        };
        let (min, max) = values::limits(*setting);
        let value = show::value(setting.value());
        rows.push(vec![name.to_string(), kind.to_owned(), value, min, max]);
    }
    for line in show::table(&rows) {
        console.line(line)?;
    }
    Ok(())
}

fn get<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    name: &ParameterName,
    console: &mut Console<'_>,
) -> Result<(), Failure> {
    match session.parameter(name) {
        Ok(value) => console.line(show::value(value)),
        Err(error) if error.failure() == Some(nfcp::Failure::NotFound) => {
            Err(Failure::refused(unknown(name)))
        }
        Err(error) => Err(error.into()),
    }
}

/// Checks every value against type and range of its parameter, then writes
/// them.
fn set<T: Transport, C: Clock>(
    session: &mut Session<'_, T, C>,
    assignments: &[Assignment],
    console: &mut Console<'_>,
) -> Result<(), Failure> {
    let parameters = session.parameters()?;
    let mut errors = Vec::new();
    let mut names = BTreeSet::new();
    let mut changes: Vec<(&ParameterName, Value, Value)> = Vec::new();
    for Assignment { name, value } in assignments {
        if !names.insert(name) {
            errors.push(format!("[parameter error]: Duplicate parameter {name}"));
            continue;
        }
        let Some(parameter) = parameters.iter().find(|p| p.name == *name) else {
            errors.push(unknown(name));
            continue;
        };
        match values::parse(value, parameter.setting) {
            Ok(value) => changes.push((name, parameter.setting.value(), value)),
            Err(reason) => errors.push(format!("[parameter error]: {name}: {reason}")),
        }
    }
    if !errors.is_empty() {
        return Err(Failure::Refused(errors));
    }
    for (name, old, new) in changes {
        let stored = session
            .set_parameter(name, new)
            .map_err(|error| match error {
                // The code alone does not name the parameter.
                Error::Failure { failure, .. } => {
                    Failure::refused(format!("[device error]: Cannot set {name}: {failure}"))
                }
                error => error.into(),
            })?;
        if !show::is_same(stored, new) {
            let (stored, new) = (show::value(stored), show::value(new));
            let message = format!("[parameter error]: Expected {new} for {name}, found {stored}");
            return Err(Failure::refused(message));
        }
        console.line(format!(
            "{name}: {} -> {}",
            show::value(old),
            show::value(new)
        ))?;
    }
    Ok(())
}

fn unknown(name: &ParameterName) -> String {
    format!("[parameter error]: Unknown parameter {name}")
}
