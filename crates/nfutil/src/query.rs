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

//! `nfutil query`.

use std::io::{self, Write};

use nf_app::query::Query;
use nf_app::{Error, Origin, Storage};
use nf_core::diagnostic::Severity;
use serde::Serialize;

use crate::check::print_text;
use crate::cli::{QueryArgs, Subject};
use crate::workspace;
use crate::{Failure, Status};

/// Prints an answer as JSON on one line, and the errors of the project. A
/// project with errors is described as far as it is known.
pub fn run(arguments: &QueryArgs) -> Result<Status, Failure> {
    let workspace = match workspace::open(&arguments.project) {
        Ok(workspace) => workspace,
        Err(error) => return Ok(workspace::refuse(&error)?),
    };
    let view = workspace.view(Origin::User).map_err(Failure::Project)?;
    let answer = answer(&view.query(), arguments);
    let refused = match answer {
        Ok(json) => {
            writeln!(io::stdout(), "{}", json?)?;
            None
        }
        Err(error) => Some(error),
    };
    let mut diagnostics = workspace.diagnostics();
    let status = workspace::status(&diagnostics);
    if !matches!(arguments.subject, Subject::Diagnostics) {
        diagnostics.retain(|diagnostic| diagnostic.severity == Severity::Error);
        print_text(&diagnostics)?;
    }
    match refused {
        None => Ok(status),
        Some(error) if error.is_unknown_name() => Err(Failure::Project(error)),
        // The errors of the project tell why.
        Some(error) => Ok(workspace::refuse(&error.to_string())?),
    }
}

fn answer<S: Storage>(
    query: &Query<'_, '_, S>,
    arguments: &QueryArgs,
) -> Result<Result<String, Failure>, Error> {
    Ok(match &arguments.subject {
        Subject::Project => json(&query.project()),
        Subject::Graph { graph } => json(&query.graph(graph.as_deref())?),
        Subject::Block { graph, block } => json(&query.block(graph, block)?),
        Subject::Params => json(&query.params()),
        Subject::Peripherals => json(&query.peripherals()),
        Subject::Catalog => json(&query.catalog()?),
        Subject::Module { module } => json(&query.module(module)?),
        Subject::Chip { instance: None } => json(&query.chip_resources()?),
        Subject::Chip {
            instance: Some(instance),
        } => json(&query.chip(instance)?),
        Subject::Diagnostics => json(&query.diagnostics()),
    })
}

fn json(answer: &impl Serialize) -> Result<String, Failure> {
    serde_json::to_string(answer).map_err(|error| Failure::Output(error.into()))
}
